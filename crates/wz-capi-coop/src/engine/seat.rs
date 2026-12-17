// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The seat of a session's one reader: whoever reads the session's links sits in it for as long as
//! it reads (the read task for its whole run, a program's read for one read, the open for its
//! handshake's turns), and holds while it sits what only the reader reaches: the buffer its waits
//! are gathered in, and what its last pass left. A read that finds the seat taken reads nothing
//! and answers at once: the reader in it already reads those links, so no face is handed from one
//! reader to another and no read waits behind another's wait. zenoh-pico has no second reader to
//! answer in either arm (its read task alone reads where it has threads; a read from inside a
//! callback of its single-threaded arm is undefined there), so the answer at once adds nothing to
//! its behaviour and waits on nothing.
//!
//! The seat is a mark in the session's state, under the session's lock ([`SeatMark`],
//! [`SeatMonitor`]): a reader sits by taking the lock, finding the mark clear and setting it, and
//! lets the lock go; it stands up by clearing the mark under the lock. Only the two readers that
//! must read wait for the seat, on the condition that lock pairs with: the open, before which
//! nothing reads, and the read task, which sits once a program's read in it stood up and gives the
//! wait up when its run is over. A build of one thread waits for nothing: the sitter is then on the
//! calling thread.
//!
//! What the reader owns stays where the seat holds it; sitting marks the seat taken and lends it
//! there, so no sit or stand-up moves it or drops what it held.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::Ordering;

use crate::atomic::portable::AtomicUsize;

use wz_runtime_coop::sync::{HoldRank, RankHeld};

/// The word of no thread: what the seat notes while nobody sits in it.
const NOBODY: usize = 0;

/// The word of the calling thread as the seat notes its sitter: the thread's own where threads
/// call the session, and the one thread's, never [`NOBODY`], where one does.
#[cfg(feature = "threads")]
pub(super) fn this_thread() -> usize {
    wz_platform::os::current_word()
}

/// [`this_thread`] in a build of one thread.
#[cfg(not(feature = "threads"))]
pub(super) const fn this_thread() -> usize {
    1
}

/// The seat's mark in the session's state, read and written under the session's lock.
pub(crate) struct SeatMark {
    /// Whether a reader sits in the seat.
    seated: bool,
    /// How many readers wait for the seat on the session's condition: a stand-up with none
    /// waiting tells nobody, which on a host is a call of the system saved at every read.
    #[cfg(feature = "threads")]
    waiting: u32,
    /// Whether a read of the program's is the session's one reader ([`SoleRead`]).
    #[cfg(wz_leaders)]
    program_reads: bool,
    /// The threads of the read task in their run, together the session's one reader
    /// ([`SoleRead`]).
    #[cfg(wz_leaders)]
    task_reads: u32,
}

// A seat nobody sits in or waits for, `Self::new`.
wz_session_core::zero_empty!(SeatMark {
    seated,
    #[cfg(feature = "threads")]
    waiting,
    #[cfg(wz_leaders)]
    program_reads,
    #[cfg(wz_leaders)]
    task_reads,
});

impl SeatMark {
    /// The mark of a seat nobody sits in or waits for, as an open leaves it zero (`ZeroEmpty`).
    #[cfg(all(test, feature = "std"))]
    pub(crate) const fn new() -> Self {
        Self {
            seated: false,
            #[cfg(feature = "threads")]
            waiting: 0,
            #[cfg(wz_leaders)]
            program_reads: false,
            #[cfg(wz_leaders)]
            task_reads: 0,
        }
    }

    /// Whether a reader sits in the seat.
    #[cfg(any(
        all(wz_told_at_once, not(wz_in_place)),
        all(
            test,
            feature = "std",
            wz_leaders,
            feature = "listen",
            feature = "query",
            feature = "queryable"
        )
    ))]
    pub(crate) const fn seated(&self) -> bool {
        self.seated
    }
}

/// The session's lock as the seat takes it: the lock whose state holds the seat's mark and, in a
/// build of threads, the condition paired with it, which a wait for the seat lets the lock go on.
pub(crate) trait SeatMonitor {
    /// A hold of the lock, which reaches the seat's mark until it drops.
    type Held<'a>: DerefMut<Target = SeatMark>
    where
        Self: 'a;

    /// Wait until the lock is the calling thread's.
    fn hold(&self) -> Self::Held<'_>;

    /// Let the lock of `held` go, wait on the condition until told, and hold the lock again. A
    /// wake may come untold: the caller waits in a loop on its own condition.
    #[cfg(feature = "threads")]
    fn wait<'a>(&'a self, held: Self::Held<'a>) -> Self::Held<'a>;

    /// Wake every thread that waits on the condition, by the hold that changed what it waits for,
    /// before that hold lets the lock go.
    #[cfg(feature = "threads")]
    fn tell(&self, held: &Self::Held<'_>);

    /// Note `waiting`, how many readers wait for the seat now, by the hold that changed it: what a
    /// reader in the seat reads with no lock where it decides whether a face is left to the reader
    /// that leads next. A lock that reads nothing of it notes nothing.
    #[cfg(feature = "threads")]
    #[inline(always)]
    fn note_waiting(&self, _waiting: u32) {}
}

/// Tell the readers that wait for the seat that the reason one of them waits for may have ended
/// (the read task's run is over): each looks again at its own condition. Nothing is told where none
/// waits.
#[cfg(feature = "threads")]
pub(crate) fn tell_waiting<M: SeatMonitor>(monitor: &M) {
    let held = monitor.hold();
    if held.waiting > 0 {
        monitor.tell(&held);
    }
}

/// The session's one reader where reads lead and follow each other (`leader_seat`) and the
/// session's `concurrent-reads` policy is off, as zenoh-pico runs one read task a session: the read
/// task, every thread of its team, for its whole run, or one read of the program's at a time. The
/// read it admits leads and follows on the seat as any read does, with no reader of another kind
/// beside it. Its mark lies in [`SeatMark`], under the session's lock; it is let go of as it
/// drops, and a reader that waits for it is told then.
#[cfg(wz_leaders)]
pub(crate) struct SoleRead<'m, M: SeatMonitor> {
    monitor: &'m M,
    /// Whether a thread of the read task holds it, else a read of the program's.
    task: bool,
}

#[cfg(wz_leaders)]
impl<'m, M: SeatMonitor> SoleRead<'m, M> {
    /// A read of the program's, admitted where neither the read task runs nor another read of the
    /// program's reads; `None` at once otherwise, as a read that finds the seat taken is refused
    /// where reads do not lead and follow each other ([`ReaderSeat::sit`]).
    pub(crate) fn program(monitor: &'m M) -> Option<Self> {
        let mut mark = monitor.hold();
        if mark.program_reads || mark.task_reads > 0 {
            return None;
        }
        mark.program_reads = true;
        drop(mark);
        Some(Self {
            monitor,
            task: false,
        })
    }

    /// A thread of the read task, for its run: it waits while a read of the program's reads and
    /// `keep` holds, as the read task waits for the seat where reads do not lead and follow each
    /// other ([`ReaderSeat::sit_while`]); `None` where `keep` stopped holding first. `keep` is
    /// read under the session's lock, and whatever ends it tells the waiting readers
    /// ([`tell_waiting`]) after it changed.
    pub(crate) fn task(monitor: &'m M, mut keep: impl FnMut() -> bool) -> Option<Self> {
        let _waits = crate::form::rank_waited(HoldRank::Seat);
        let mut mark = monitor.hold();
        while mark.program_reads && keep() {
            mark.waiting = mark.waiting.saturating_add(1);
            mark = monitor.wait(mark);
            mark.waiting = mark.waiting.saturating_sub(1);
        }
        if mark.program_reads {
            return None;
        }
        mark.task_reads = mark.task_reads.saturating_add(1);
        drop(mark);
        Some(Self {
            monitor,
            task: true,
        })
    }
}

#[cfg(wz_leaders)]
impl<M: SeatMonitor> Drop for SoleRead<'_, M> {
    /// Let the session's one reader go: a thread of the read task counted out, a read of the
    /// program's cleared, and a reader that waits told before the lock is let go.
    fn drop(&mut self) {
        let mut mark = self.monitor.hold();
        if self.task {
            mark.task_reads = mark.task_reads.saturating_sub(1);
        } else {
            mark.program_reads = false;
        }
        if mark.waiting > 0 {
            self.monitor.tell(&mark);
        }
    }
}

/// The seat of a session's one reader, holding `T`, what the reader owns, in place.
pub(crate) struct ReaderSeat<T> {
    /// What the reader owns, reached through the one [`Seated`] that marked the seat taken.
    own: UnsafeCell<T>,
    /// The word of the thread that sits in the seat, none while nobody does
    /// ([`Self::sits_here`]).
    sitter: AtomicUsize,
}

// SAFETY: `own` is reached only through a `Seated`, and one is made only by a sit that found the
// mark clear and set it, under the session's lock; the stand-up clears the mark under that lock
// after the last reach, so each sitter's reach is ordered after the one before it by the lock, on
// whichever thread.
unsafe impl<T: Send> Sync for ReaderSeat<T> {}

impl<T> ReaderSeat<T> {
    /// A seat holding `own`, made in `at`, whose mark the session's state holds clear.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped.
    pub(crate) unsafe fn init_at(at: NonNull<Self>, own: T) {
        // SAFETY: `at` is valid for writes of a `Self` (the caller's contract).
        unsafe {
            addr_of_mut!((*at.as_ptr()).own).write(UnsafeCell::new(own));
            addr_of_mut!((*at.as_ptr()).sitter).write(AtomicUsize::new(NOBODY));
        }
    }

    /// Whether the calling thread sits in the seat: the session's reader, whose sends, its
    /// callbacks' among them, may not wait for a link's room, as the read that makes the room on
    /// the other side of a link pair may be waiting for this reader's own. Read with no lock: only
    /// the sitter writes its own word here, so a thread that does not sit never finds its word.
    #[cfg(any(all(test, feature = "std"), wz_behind_waiters))]
    pub(crate) fn sits_here(&self) -> bool {
        self.sitter.load(Ordering::Relaxed) == this_thread()
    }

    /// [`Self::sits_here`] for the thread whose word (`this_thread`) its caller read already, to
    /// ask more than the seat of it.
    #[inline(always)]
    #[cfg(wz_room_asks)]
    pub(crate) fn sits(&self, me: usize) -> bool {
        self.sitter.load(Ordering::Relaxed) == me
    }

    /// The seat is taken by the calling thread, its mark set: its word noted.
    fn seat_taken(&self) {
        self.sitter.store(this_thread(), Ordering::Relaxed);
    }

    /// Sit in the seat where it is free; `None` at once where a reader sits in it. A try waits
    /// for no reader, so it is made under any lock that comes before the session's.
    // Out of line: the reads, the close and a step sit through this one body, where a copy at each
    // was measured larger.
    #[inline(never)]
    pub(crate) fn sit<'s, M: SeatMonitor>(&'s self, monitor: &'s M) -> Option<Seated<'s, T, M>> {
        let rank = crate::form::rank_tried(HoldRank::Seat);
        let mut mark = monitor.hold();
        if mark.seated {
            return None;
        }
        mark.seated = true;
        drop(mark);
        self.seat_taken();
        Some(Seated {
            seat: self,
            monitor,
            _rank: rank.naming(self),
        })
    }

    /// Sit in the seat, waiting for it as long as a reader sits in it and `keep` holds; `None`
    /// where `keep` stopped holding first. `keep` is read under the session's lock, and whatever
    /// ends it tells the waiting readers ([`tell_waiting`]) after it changed.
    // Marked as a wait: a wait for the seat under a face's slot, a send place or the session's
    // lock would close a cycle with the sitter, and fails a debug build here.
    #[cfg(feature = "threads")]
    pub(crate) fn sit_while<'s, M: SeatMonitor>(
        &'s self,
        monitor: &'s M,
        mut keep: impl FnMut() -> bool,
    ) -> Option<Seated<'s, T, M>> {
        let rank = crate::form::rank_waited(HoldRank::Seat);
        let mut mark = monitor.hold();
        while mark.seated && keep() {
            mark.waiting = mark.waiting.saturating_add(1);
            monitor.note_waiting(mark.waiting);
            mark = monitor.wait(mark);
            mark.waiting = mark.waiting.saturating_sub(1);
            monitor.note_waiting(mark.waiting);
        }
        if mark.seated {
            return None;
        }
        mark.seated = true;
        drop(mark);
        self.seat_taken();
        Some(Seated {
            seat: self,
            monitor,
            _rank: rank.naming(self),
        })
    }

    /// Sit in the seat as the session's first reader: what the open takes, which no other read
    /// can come before. A build of threads waits for a reader that sits in it. One of one thread has
    /// no other reader: a seat taken there is a read from inside the open's own call, which the
    /// build's contract excludes, and the open then waits on itself for good, as a take of the
    /// lock of one thread on its holder does (`wz_host_sync::Flag`); a debug build fails there.
    pub(crate) fn sit_when_free<'s, M: SeatMonitor>(&'s self, monitor: &'s M) -> Seated<'s, T, M> {
        loop {
            #[cfg(feature = "threads")]
            let seated = self.sit_while(monitor, || true);
            #[cfg(not(feature = "threads"))]
            let seated = self.sit(monitor);
            debug_assert!(
                seated.is_some(),
                "the open sits in a seat no reader of its thread holds"
            );
            if let Some(seated) = seated {
                return seated;
            }
            wz_host_sync::spin_loop();
        }
    }
}

/// A reader sitting in its seat, which reaches what the seat holds until it stands up as it drops.
pub(crate) struct Seated<'s, T, M: SeatMonitor> {
    seat: &'s ReaderSeat<T>,
    /// The session's lock the stand-up clears the mark under.
    monitor: &'s M,
    /// Dropped after the seat is free again.
    _rank: RankHeld,
}

impl<T, M: SeatMonitor> Deref for Seated<'_, T, M> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        // SAFETY: this sitter set the mark and no other is made until it stands up.
        unsafe { &*self.seat.own.get() }
    }
}

impl<T, M: SeatMonitor> DerefMut for Seated<'_, T, M> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as for `deref`, and the one sitter's reach is through `self` alone.
        unsafe { &mut *self.seat.own.get() }
    }
}

impl<T, M: SeatMonitor> Drop for Seated<'_, T, M> {
    /// Stand up: the mark cleared under the session's lock, and a reader that waits for the seat
    /// told before the lock is let go.
    fn drop(&mut self) {
        self.seat.sitter.store(NOBODY, Ordering::Relaxed);
        let mut mark = self.monitor.hold();
        mark.seated = false;
        #[cfg(feature = "threads")]
        if mark.waiting > 0 {
            self.monitor.tell(&mark);
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    extern crate std;

    use std::boxed::Box;
    #[cfg(feature = "threads")]
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    #[cfg(feature = "threads")]
    use std::time::Duration;

    use super::{ReaderSeat, SeatMark, SeatMonitor};

    /// The mark an open leaves as its zeroed image holds it is the mark of a seat nobody sits in or
    /// waits for. Turned red by a mark whose empty value is not all zero bytes.
    #[test]
    fn a_zeroed_mark_is_a_seat_nobody_sits_in() {
        // SAFETY: the mark is `ZeroEmpty`: all zero bytes are a valid value of it.
        let zeroed: SeatMark = unsafe { core::mem::zeroed() };
        let made = SeatMark::new();
        assert_eq!(zeroed.seated, made.seated);
        #[cfg(feature = "threads")]
        assert_eq!(zeroed.waiting, made.waiting);
        #[cfg(wz_leaders)]
        assert_eq!(
            (zeroed.program_reads, zeroed.task_reads),
            (made.program_reads, made.task_reads)
        );
    }

    /// The session's lock as a test holds it: a lock of the seat's mark and the condition paired
    /// with it, counting the tells.
    struct Monitor {
        mark: std::sync::Mutex<SeatMark>,
        #[cfg(feature = "threads")]
        changed: std::sync::Condvar,
        #[cfg(feature = "threads")]
        tells: AtomicUsize,
    }

    impl Monitor {
        fn new() -> Self {
            Self {
                mark: std::sync::Mutex::new(SeatMark::new()),
                #[cfg(feature = "threads")]
                changed: std::sync::Condvar::new(),
                #[cfg(feature = "threads")]
                tells: AtomicUsize::new(0),
            }
        }

        fn seated(&self) -> bool {
            self.hold().seated
        }
    }

    impl SeatMonitor for Monitor {
        type Held<'a> = std::sync::MutexGuard<'a, SeatMark>;

        fn hold(&self) -> Self::Held<'_> {
            self.mark
                .lock()
                .expect("no holder of the test's lock panics")
        }

        #[cfg(feature = "threads")]
        fn wait<'a>(&'a self, held: Self::Held<'a>) -> Self::Held<'a> {
            self.changed
                .wait(held)
                .expect("no holder of the test's lock panics")
        }

        #[cfg(feature = "threads")]
        fn tell(&self, _held: &Self::Held<'_>) {
            self.tells.fetch_add(1, Ordering::SeqCst);
            self.changed.notify_all();
        }
    }

    /// A seat holding `own`, made in a place of its own on the heap, where it stays.
    fn seat(own: u32) -> Box<ReaderSeat<u32>> {
        let mut place = Box::<ReaderSeat<u32>>::new_uninit();
        // SAFETY: the box's place is aligned for a seat, holds none and does not move.
        unsafe { ReaderSeat::init_at(core::ptr::NonNull::from(&mut *place).cast(), own) };
        // SAFETY: written whole above.
        unsafe { place.assume_init() }
    }

    /// Wait until `count` readers wait for the seat on the monitor's condition.
    #[cfg(feature = "threads")]
    fn until_waiting(monitor: &Monitor, count: u32) {
        while monitor.hold().waiting != count {
            std::thread::yield_now();
        }
    }

    /// A free seat is sat in at once and hands its sitter what it holds, its mark set under the
    /// lock; what the sitter leaves there is the next sitter's, and the stand-up clears the mark.
    /// Turned red by a seat that keeps what it holds from its sitter, a sit that leaves the mark
    /// clear, or a stand-up that leaves it set.
    #[test]
    fn a_free_seat_is_sat_in_at_once_and_passes_on_what_it_holds() {
        let (seat, monitor) = (seat(7), Monitor::new());
        let mut first = seat.sit(&monitor).expect("a free seat is sat in at once");
        assert_eq!(*first, 7);
        *first = 8;
        assert!(monitor.seated(), "the sit set the mark");
        drop(first);
        assert!(!monitor.seated(), "standing up clears the mark");
        assert_eq!(
            *seat.sit(&monitor).expect("free again"),
            8,
            "the next sitter's"
        );
    }

    /// The sitter alone finds itself seated, and nobody once it stood up; a thread that does not
    /// sit never does. Turned red by a seat that tells every thread it sits, or a stand-up that
    /// leaves the sitter's word.
    #[test]
    fn only_the_sitter_sits_here() {
        let (seat, monitor) = (seat(1), Monitor::new());
        assert!(!seat.sits_here(), "CONTROL: nobody sits");
        let held = seat.sit(&monitor).expect("a free seat is sat in");
        assert!(seat.sits_here(), "the sitter sits here");
        #[cfg(feature = "threads")]
        std::thread::scope(|scope| {
            let other = scope.spawn(|| seat.sits_here());
            assert!(
                !other.join().expect("the other thread"),
                "another thread does not"
            );
        });
        drop(held);
        assert!(!seat.sits_here(), "nobody once the sitter stood up");
    }

    /// A read that finds the seat taken is refused at once, in every form, and a stand-up nobody
    /// waits for tells nobody. Turned red by a seat given twice, or a stand-up that tells the
    /// condition with no reader waiting on it.
    #[test]
    fn a_taken_seat_is_refused_at_once() {
        let (seat, monitor) = (seat(5), Monitor::new());
        let held = seat.sit(&monitor).expect("CONTROL: a free seat is sat in");
        assert!(seat.sit(&monitor).is_none(), "a taken seat is not given");
        drop(held);
        assert_eq!(*seat.sit(&monitor).expect("freed by the stand-up"), 5);
        #[cfg(feature = "threads")]
        assert_eq!(monitor.tells.load(Ordering::SeqCst), 0, "nobody waited");
    }

    /// The open of a build of one thread finds the seat taken only by a read of its own thread,
    /// which the build's contract excludes: a debug build fails rather than wait on itself. Turned
    /// red by an open that hands the taken seat out a second time, or waits without looking.
    #[cfg(all(not(feature = "threads"), debug_assertions))]
    #[test]
    #[should_panic(expected = "the open sits in a seat no reader of its thread holds")]
    fn the_open_of_one_thread_fails_on_a_taken_seat() {
        let (seat, monitor) = (seat(5), Monitor::new());
        let _held = seat.sit(&monitor).expect("CONTROL: a free seat is sat in");
        let _open = seat.sit_when_free(&monitor);
    }

    /// A reader waiting for the seat sits in it once the sitter stands up, told by that stand-up.
    /// Turned red by a stand-up that tells no waiting reader, which then waits for good.
    #[cfg(feature = "threads")]
    #[test]
    fn a_waiting_reader_sits_once_the_sitter_stands_up() {
        let (seat, monitor) = (seat(3), Monitor::new());
        let held = seat.sit(&monitor).expect("CONTROL: a free seat is sat in");
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| seat.sit_while(&monitor, || true).map(|own| *own));
            until_waiting(&monitor, 1);
            drop(held);
            assert_eq!(
                waiting.join().expect("the waiting reader"),
                Some(3),
                "the waiting reader sits once the seat is freed"
            );
        });
        assert_eq!(
            monitor.tells.load(Ordering::SeqCst),
            1,
            "the stand-up told it"
        );
        assert!(!monitor.seated(), "the waiting reader stood up in turn");
    }

    /// A stand-up and a wait for the seat that overlap in either order lose no wake: the sitter
    /// stands up before the waiter has looked at the mark, while it looks, or once it waits, and
    /// the waiter sits every time. A wake lost is told after a bound by a give-up (`keep`), so
    /// the test fails instead of hanging. Turned red by a waiter that counts itself as waiting
    /// after it has let the lock go, or a stand-up that reads the count outside the lock.
    #[cfg(feature = "threads")]
    #[test]
    fn no_stand_up_is_lost_to_a_waiter_whatever_the_order() {
        let rounds: usize = if cfg!(miri) { 6 } else { 400 };
        let (seat, monitor) = (seat(0), Monitor::new());
        let give_up = AtomicBool::new(false);
        for round in 0..rounds {
            let held = seat
                .sit(&monitor)
                .expect("CONTROL: the seat is free between rounds");
            let sat = std::thread::scope(|scope| {
                let (sent, heard) = std::sync::mpsc::channel();
                let (seat, monitor, give_up) = (&seat, &monitor, &give_up);
                scope.spawn(move || {
                    let sat = seat.sit_while(monitor, || !give_up.load(Ordering::SeqCst));
                    let _ = sent.send(sat.is_some());
                });
                for _ in 0..round % 4 {
                    std::thread::yield_now();
                }
                drop(held);
                let sat = heard.recv_timeout(Duration::from_secs(20));
                if sat.is_err() {
                    give_up.store(true, Ordering::SeqCst);
                    super::tell_waiting(monitor);
                }
                sat
            });
            assert_eq!(
                sat,
                Ok(true),
                "round {round}: the waiter sat once the sitter stood up"
            );
            assert!(
                !monitor.seated(),
                "round {round}: the waiter stood up in turn"
            );
        }
    }

    /// A reader waiting for the seat gives the wait up once what it waits for has ended and it is
    /// told so, the seat left with its sitter. Turned red by a tell that wakes nobody, or a waiter
    /// that does not look at its own condition again after a wake.
    #[cfg(feature = "threads")]
    #[test]
    fn a_wait_for_the_seat_is_given_up_once_told_its_run_is_over() {
        let (seat, monitor) = (seat(0), Monitor::new());
        let held = seat.sit(&monitor).expect("CONTROL: a free seat is sat in");
        let run_over = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                seat.sit_while(&monitor, || !run_over.load(Ordering::SeqCst))
                    .is_none()
            });
            until_waiting(&monitor, 1);
            run_over.store(true, Ordering::SeqCst);
            super::tell_waiting(&monitor);
            assert!(
                waiting.join().expect("the waiting reader"),
                "the wait is given up, not the seat taken"
            );
        });
        assert!(monitor.seated(), "the sitter still sits");
        assert_eq!(monitor.hold().waiting, 0, "the waiter counted itself out");
        drop(held);
    }

    /// Where reads lead and follow each other and the session has one reader, a read of the
    /// program's is admitted alone: not beside another, and not beside the read task, whose
    /// threads are admitted together; each is admitted again once the reader before it let go.
    /// CONTROL: a first read of the program's is admitted. Turned red by a mark that admits two
    /// reads of the program's, a read of the program's beside the task, the task beside a read of
    /// the program's, or a let-go that leaves the mark set.
    #[cfg(wz_leaders)]
    #[test]
    fn the_sole_reader_is_the_read_task_or_one_read_of_the_programs() {
        use super::SoleRead;
        let monitor = Monitor::new();
        let program = SoleRead::program(&monitor).expect("CONTROL: a first read is admitted");
        assert!(
            SoleRead::program(&monitor).is_none(),
            "a second read of the program's is refused"
        );
        assert!(
            SoleRead::task(&monitor, || false).is_none(),
            "the task does not begin beside a read of the program's"
        );
        drop(program);
        let first = SoleRead::task(&monitor, || true).expect("the task begins once it returned");
        let second = SoleRead::task(&monitor, || true).expect("a second thread of the task too");
        assert!(
            SoleRead::program(&monitor).is_none(),
            "a read of the program's beside the task is refused"
        );
        drop(first);
        assert!(
            SoleRead::program(&monitor).is_none(),
            "refused while a thread of the task runs"
        );
        drop(second);
        assert!(
            SoleRead::program(&monitor).is_some(),
            "admitted once the task's run is over"
        );
        assert_eq!(monitor.tells.load(Ordering::SeqCst), 0, "nobody waited");
    }

    /// A thread of the read task that comes while a read of the program's reads waits for it and
    /// begins once it returned, told by its let-go; one whose run ends first gives the wait up
    /// once told. Turned red by a let-go that tells no waiting thread, which then waits for good,
    /// or a wait that does not look at its run again after a wake.
    #[cfg(wz_leaders)]
    #[test]
    fn the_read_task_begins_once_the_programs_read_returned() {
        use super::SoleRead;
        let monitor = Monitor::new();
        let program = SoleRead::program(&monitor).expect("CONTROL: a first read is admitted");
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| SoleRead::task(&monitor, || true).is_some());
            until_waiting(&monitor, 1);
            drop(program);
            assert!(
                waiting.join().expect("the task's thread"),
                "the task begins once the read returned"
            );
        });
        assert_eq!(
            monitor.tells.load(Ordering::SeqCst),
            1,
            "the let-go told it"
        );
        let program = SoleRead::program(&monitor).expect("admitted once the task let go");
        let run_over = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let waiting = scope
                .spawn(|| SoleRead::task(&monitor, || !run_over.load(Ordering::SeqCst)).is_none());
            until_waiting(&monitor, 1);
            run_over.store(true, Ordering::SeqCst);
            super::tell_waiting(&monitor);
            assert!(
                waiting.join().expect("the task's thread"),
                "a run over gives the wait up"
            );
        });
        assert_eq!(monitor.hold().waiting, 0, "the waiter counted itself out");
        drop(program);
    }
}
