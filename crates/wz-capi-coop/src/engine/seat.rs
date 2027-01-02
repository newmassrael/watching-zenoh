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
//! The seat's mark is one word, the sitter's own (`ReaderSeat::sitter`): a reader sits by an
//! exchange that finds it clear and stands up by clearing it, with no lock taken. Only the two
//! readers that must read wait for the seat, on the condition the session's lock pairs with
//! ([`SeatMonitor`]): the open, before which nothing reads, and the read task, which sits once a
//! program's read in it stood up and gives the wait up when its run is over. A build of one thread
//! waits for nothing: the sitter is then on the calling thread.
//!
//! What the reader owns stays where the seat holds it; sitting marks the seat taken and lends it
//! there, so no sit or stand-up moves it or drops what it held.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::Ordering;

#[cfg(feature = "threads")]
use crate::atomic::fence;
#[cfg(feature = "threads")]
use crate::atomic::portable::AtomicU32;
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

/// What the seat asks of its session where threads call it: the session's lock and the condition
/// paired with it, which a reader that waits for the seat waits on. The seat's mark is the seat's
/// own word, so a sit that finds it free and a stand-up nobody waits for take no lock. Nothing is
/// asked in a build of one thread, where no reader waits for another.
pub(super) trait SeatMonitor {
    /// A hold of the lock.
    #[cfg(feature = "threads")]
    type Held<'a>
    where
        Self: 'a;

    /// Wait until the lock is the calling thread's.
    #[cfg(feature = "threads")]
    fn hold(&self) -> Self::Held<'_>;

    /// Let the lock of `held` go, wait on the condition until told, and hold the lock again. A
    /// wake may come untold: the caller waits in a loop on its own condition.
    #[cfg(feature = "threads")]
    fn wait<'a>(&'a self, held: Self::Held<'a>) -> Self::Held<'a>;

    /// Wake every thread that waits on the condition, under the hold `held`.
    #[cfg(feature = "threads")]
    fn tell(&self, held: &Self::Held<'_>);

    /// A reader stood up: the seat is free, and what its pass wrote is written, ahead of the stand-up's
    /// fence.
    #[cfg(all(wz_behind_waiters, feature = "send-wait"))]
    fn stood_up(&self) {}

    /// [`Self::tell`] where `waits` finds, under the lock, that a thread does.
    #[cfg(feature = "threads")]
    fn tell_if(&self, waits: impl Fn() -> bool) {
        let held = self.hold();
        if waits() {
            self.tell(&held);
        }
    }
}

/// Tell the readers that wait for the seat that the reason one of them waits for may have ended
/// (the seat is free, the read task's run is over): each looks again at its own condition. Nothing is told where none
/// waits.
// Out of line: a stand-up seldom finds a reader waiting, and every read stands up.
#[cfg(feature = "threads")]
#[cold]
#[inline(never)]
pub(super) fn tell_waiting<T, M: SeatMonitor>(seat: &ReaderSeat<T>, monitor: &M) {
    monitor.tell_if(|| seat.waiting() > 0);
}

/// A mark of a session's close, kept in the word that counts the readers that wait
/// ([`ReaderSeat::leave`]): a walk that lets the rows go sleeps on the session's wake, or was woken off it
/// and has not told the others yet, which wait on `Session::changed` meanwhile
/// (`Session::wait_for_a_holder`).
#[cfg(all(wz_leaders, wz_close_waits_place))]
pub(super) const WALK_LED: u32 = 1 << 29;
/// A walk of the closed session's rows, asked while another thread's walk sat in the seat, which that
/// one makes once it stood up (`Session::let_go_link`).
#[cfg(wz_close_hands_on)]
pub(super) const LEFT_WALK: u32 = 1 << 31;
/// What a close that released the session and ran out of its time left of itself, which the next close
/// of the session goes on with.
#[cfg(wz_close_hands_on)]
pub(super) const LEFT_REST: u32 = 1 << 30;
/// A close that ended passed over a row whose send place a thread held, which that thread reads once it
/// let go of the place (`Session::close_after_a_holder`): never taken, as more may hold one.
#[cfg(wz_close_hands_on)]
pub(super) const LEFT_ROWS: u32 = 1 << 27;
/// A close that could not take the session did not count what its groups were never told, which the
/// thread that finishes it does.
#[cfg(all(wz_close_hands_on, feature = "group", feature = "link-facts"))]
pub(super) const LEFT_UNTOLD: u32 = 1 << 28;
/// The bits of that word the marks of a close take, above any count of waiting readers.
#[cfg(all(wz_leaders, wz_close_waits_place))]
const MARKS: u32 = 0x1F << 27;

/// The seat of a session's one reader, holding `T`, what the reader owns, in place.
pub(super) struct ReaderSeat<T> {
    /// What the reader owns, reached through the one [`Seated`] that marked the seat taken.
    own: UnsafeCell<T>,
    /// The word of the thread that sits in the seat, none while nobody does: the seat's one mark,
    /// taken and let go of with no lock.
    sitter: AtomicUsize,
    /// How many readers wait for the seat on the session's condition, counted under the session's
    /// lock and read by a stand-up with none: with none waiting it tells nobody, which on a host
    /// is a call of the system saved at every read. Its high bits are the marks of a close, set from the
    /// session's close on alone, so the word of an open one is that count.
    #[cfg(feature = "threads")]
    waiting: AtomicU32,
    /// The sits made in the seat, which a test counts.
    #[cfg(test)]
    sits_made: core::sync::atomic::AtomicUsize,
}

// SAFETY: `own` is reached only through a `Seated`, and one is made only by a sit whose exchange
// found the word clear and set it, acquiring; the stand-up clears the word after the last reach,
// releasing, so each sitter's reach is ordered after the one before it by the word, on whichever
// thread.
unsafe impl<T: Send> Sync for ReaderSeat<T> {}

impl<T> ReaderSeat<T> {
    /// A seat holding `own`, made in `at`, that nobody sits in or waits for.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped.
    pub(super) unsafe fn init_at(at: NonNull<Self>, own: T) {
        // SAFETY: `at` is valid for writes of a `Self` (the caller's contract).
        unsafe {
            addr_of_mut!((*at.as_ptr()).own).write(UnsafeCell::new(own));
            addr_of_mut!((*at.as_ptr()).sitter).write(AtomicUsize::new(NOBODY));
            #[cfg(feature = "threads")]
            addr_of_mut!((*at.as_ptr()).waiting).write(AtomicU32::new(0));
            #[cfg(test)]
            addr_of_mut!((*at.as_ptr()).sits_made).write(core::sync::atomic::AtomicUsize::new(0));
        }
    }

    /// Sit in the seat for a close that marked what a reader is to do as it stands up, `None` while a
    /// reader sits there: either this sit finds the seat free, or that reader, once it stood up
    /// ([`Seated`]'s drop, whose fence this one is paired with), reads the mark. A close that tried
    /// the seat before it marked could find the reader in it, and the reader find no mark.
    #[cfg(feature = "threads")]
    pub(super) fn sit_after_a_mark<'a, M: SeatMonitor>(
        &'a self,
        monitor: &'a M,
    ) -> Option<Seated<'a, T, M>> {
        fence(Ordering::SeqCst);
        self.sit(monitor)
    }

    /// Whether the calling thread sits in the seat: the session's reader, whose sends, its
    /// callbacks' among them, may not wait for a link's room, as the read that makes the room on
    /// the other side of a link pair may be waiting for this reader's own. Read with no lock: only
    /// the sitter writes its own word here, so a thread that does not sit never finds its word.
    #[cfg(any(all(test, feature = "std"), wz_behind_waiters, feature = "threads"))]
    pub(super) fn sits_here(&self) -> bool {
        self.sitter.load(Ordering::Relaxed) == this_thread()
    }

    /// [`Self::sits_here`] for the thread whose word (`this_thread`) its caller read already, to
    /// ask more than the seat of it.
    #[inline(always)]
    #[cfg(wz_room_asks)]
    pub(super) fn sits(&self, me: usize) -> bool {
        self.sitter.load(Ordering::Relaxed) == me
    }

    /// Whether a reader sits in the seat.
    #[cfg(any(all(test, feature = "std"), all(wz_told_at_once, not(wz_in_place))))]
    pub(super) fn seated(&self) -> bool {
        self.sitter.load(Ordering::Relaxed) != NOBODY
    }

    /// How many sits were made in the seat.
    #[cfg(all(
        test,
        feature = "std",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn sits_made(&self) -> usize {
        self.sits_made.load(Ordering::SeqCst)
    }

    /// How many readers wait for the seat now.
    #[cfg(feature = "threads")]
    #[inline(always)]
    pub(super) fn waiting(&self) -> u32 {
        let waiting = self.waiting.load(Ordering::Relaxed);
        #[cfg(all(wz_leaders, wz_close_waits_place))]
        let waiting = waiting & !MARKS;
        waiting
    }

    /// Leave the mark `left` for the next that takes it ([`Self::take_left`]): whether it was left
    /// already.
    #[cfg(all(wz_leaders, wz_close_waits_place))]
    pub(super) fn leave(&self, left: u32) -> bool {
        self.waiting.fetch_or(left, Ordering::SeqCst) & left != 0
    }

    /// Whether the mark `left` is left.
    #[cfg(wz_close_hands_on)]
    pub(super) fn is_left(&self, left: u32) -> bool {
        self.waiting.load(Ordering::SeqCst) & left != 0
    }

    /// Take the mark `left` where it was left: whether it was, for this caller alone.
    #[cfg(all(wz_leaders, wz_close_waits_place))]
    pub(super) fn take_left(&self, left: u32) -> bool {
        self.waiting.load(Ordering::SeqCst) & left != 0
            && self.waiting.fetch_and(!left, Ordering::SeqCst) & left != 0
    }

    /// Mark the seat taken by the calling thread, whose word (`this_thread`) is `me`, where it is
    /// free: whether it was. One exchange where threads call the session; a build of one thread reads
    /// and writes the word, its one sitter's whatever `me` is.
    #[inline(always)]
    fn take(&self, me: usize) -> bool {
        #[cfg(feature = "threads")]
        {
            self.sitter
                .compare_exchange(NOBODY, me, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        }
        #[cfg(not(feature = "threads"))]
        {
            let _ = me;
            let free = self.sitter.load(Ordering::Relaxed) == NOBODY;
            if free {
                self.sitter.store(this_thread(), Ordering::Relaxed);
            }
            free
        }
    }

    /// The calling thread sits in the seat it took (`Self::take`).
    fn sat<'s, M: SeatMonitor>(&'s self, monitor: &'s M) -> Seated<'s, T, M> {
        #[cfg(test)]
        self.sits_made.fetch_add(1, Ordering::SeqCst);
        Seated {
            seat: self,
            monitor,
            _rank: crate::form::rank_tried(HoldRank::Seat, self),
        }
    }

    /// Sit in the seat where it is free; `None` at once where a reader sits in it. A try waits
    /// for no reader, so it is made under any lock that comes before the session's.
    #[inline(always)]
    pub(super) fn sit<'s, M: SeatMonitor>(&'s self, monitor: &'s M) -> Option<Seated<'s, T, M>> {
        self.sit_as(this_thread(), monitor)
    }

    /// [`Self::sit`] of the calling thread whose word (`this_thread`) its caller read already.
    // Out of line where a sit is an exchange: the reads, the close and a step sit through this one
    // body, where a copy at each was measured larger. A build of one thread reads and writes a word,
    // which is no more than the call.
    #[cfg_attr(feature = "threads", inline(never))]
    #[cfg_attr(not(feature = "threads"), inline(always))]
    pub(super) fn sit_as<'s, M: SeatMonitor>(
        &'s self,
        me: usize,
        monitor: &'s M,
    ) -> Option<Seated<'s, T, M>> {
        self.take(me).then(|| self.sat(monitor))
    }

    /// Sit in the seat, waiting for it as long as a reader sits in it and `keep` holds; `None`
    /// where `keep` stopped holding first. A free seat is sat in with no lock taken. `keep` is read under the session's lock, and whatever
    /// ends it tells the waiting readers ([`tell_waiting`]) after it changed.
    // Checked as a wait: a wait for the seat under a face's slot, a send place or the session's
    // lock would close a cycle with the sitter, and fails a debug build here.
    #[cfg(feature = "threads")]
    pub(super) fn sit_while<'s, M: SeatMonitor>(
        &'s self,
        monitor: &'s M,
        mut keep: impl FnMut() -> bool,
    ) -> Option<Seated<'s, T, M>> {
        self.sit_resting(monitor, |held| match keep() {
            true => Ok(monitor.wait(held)),
            false => Err(held),
        })
    }

    /// [`Self::sit_while`], each rest of a wait made by `rest`: handed the lock with the seat found
    /// taken under it, it lets the lock go and answers a hold of it made after, `Err` with the hold it
    /// was handed where the wait is given up. A hold made anew loses no wake: the seat is tried under it
    /// before the next rest, and a stand-up frees the seat before it tells.
    #[cfg(feature = "threads")]
    pub(super) fn sit_resting<'s, M: SeatMonitor>(
        &'s self,
        monitor: &'s M,
        mut rest: impl FnMut(M::Held<'s>) -> Result<M::Held<'s>, M::Held<'s>>,
    ) -> Option<Seated<'s, T, M>> {
        crate::form::check_wait(HoldRank::Seat);
        let me = this_thread();
        let mut taken = self.take(me);
        if !taken {
            let mut held = monitor.hold();
            self.waiting.fetch_add(1, Ordering::Relaxed);
            // Paired with the stand-up's: either this reader's take finds the seat free, or the
            // stand-up reads that it waits and tells it, once it waits and lets the lock go.
            fence(Ordering::SeqCst);
            taken = self.take(me);
            // Held until the wait is counted out.
            let _held = loop {
                if taken {
                    break held;
                }
                held = match rest(held) {
                    Ok(held) => held,
                    Err(held) => break held,
                };
                taken = self.take(me);
            };
            self.waiting.fetch_sub(1, Ordering::Relaxed);
        }
        taken.then(|| self.sat(monitor))
    }

    /// Sit in the seat as the session's first reader: what the open takes, which no other read
    /// can come before. A build of threads waits for a reader that sits in it. One of one thread has
    /// no other reader: a seat taken there is a read from inside the open's own call, which the
    /// build's contract excludes, and the open then waits on itself for good, as a take of the
    /// lock of one thread on its holder does (`wz_host_sync::Flag`); a debug build fails there.
    pub(super) fn sit_when_free<'s, M: SeatMonitor>(&'s self, monitor: &'s M) -> Seated<'s, T, M> {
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
pub(super) struct Seated<'s, T, M: SeatMonitor> {
    seat: &'s ReaderSeat<T>,
    /// Where a reader that waits for the seat is told of the stand-up.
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
    /// Stand up: the word cleared, and a reader that waits for the seat told under the session's
    /// lock, which none does is read with none.
    fn drop(&mut self) {
        self.seat.sitter.store(NOBODY, Ordering::Release);
        #[cfg(not(feature = "threads"))]
        let _ = self.monitor;
        #[cfg(feature = "threads")]
        {
            // Paired with a waiting reader's (`ReaderSeat::sit_while`) and with a close's
            // (`Session::let_go_link`): either that one finds the seat free, or this stand-up, and
            // the reading of the closed word after it, finds what that one wrote.
            fence(Ordering::SeqCst);
            // The whole word, a close's marks with the count, which the tell reads apart.
            if self.seat.waiting.load(Ordering::Relaxed) != 0 {
                tell_waiting(self.seat, self.monitor);
            }
            #[cfg(all(wz_behind_waiters, feature = "send-wait"))]
            self.monitor.stood_up();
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

    use super::{ReaderSeat, SeatMonitor};

    /// The session's lock as a test holds it and the condition paired with it, counting the takes
    /// and the tells.
    struct Monitor {
        #[cfg(feature = "threads")]
        lock: std::sync::Mutex<()>,
        #[cfg(feature = "threads")]
        holds: AtomicUsize,
        #[cfg(feature = "threads")]
        changed: std::sync::Condvar,
        #[cfg(feature = "threads")]
        tells: AtomicUsize,
    }

    impl Monitor {
        fn new() -> Self {
            Self {
                #[cfg(feature = "threads")]
                lock: std::sync::Mutex::new(()),
                #[cfg(feature = "threads")]
                holds: AtomicUsize::new(0),
                #[cfg(feature = "threads")]
                changed: std::sync::Condvar::new(),
                #[cfg(feature = "threads")]
                tells: AtomicUsize::new(0),
            }
        }
    }

    impl SeatMonitor for Monitor {
        #[cfg(feature = "threads")]
        type Held<'a> = std::sync::MutexGuard<'a, ()>;

        #[cfg(feature = "threads")]
        fn hold(&self) -> Self::Held<'_> {
            self.holds.fetch_add(1, Ordering::SeqCst);
            self.lock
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
    fn until_waiting(seat: &ReaderSeat<u32>, monitor: &Monitor, count: u32) {
        loop {
            // Read under the lock: a reader counted there has let it go only to wait.
            let _held = monitor.hold();
            if seat.waiting() == count {
                return;
            }
            std::thread::yield_now();
        }
    }

    /// A free seat is sat in at once and hands its sitter what it holds, its mark set; what the
    /// sitter leaves there is the next sitter's, and the stand-up clears the mark, the session's
    /// lock taken by neither. Turned red by a seat that keeps what it holds from its sitter, a sit
    /// that leaves the mark clear, a stand-up that leaves it set, or either taking the lock.
    #[test]
    fn a_free_seat_is_sat_in_at_once_and_passes_on_what_it_holds() {
        let (seat, monitor) = (seat(7), Monitor::new());
        let mut first = seat.sit(&monitor).expect("a free seat is sat in at once");
        assert_eq!(*first, 7);
        *first = 8;
        assert!(seat.seated(), "the sit set the mark");
        drop(first);
        assert!(!seat.seated(), "standing up clears the mark");
        assert_eq!(
            *seat.sit(&monitor).expect("free again"),
            8,
            "the next sitter's"
        );
        #[cfg(feature = "threads")]
        assert_eq!(monitor.holds.load(Ordering::SeqCst), 0, "no lock taken");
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

    /// A sit by the word its caller read is the calling thread's as a sit that reads it is, refused
    /// while another sits. Turned red by a sit that notes another word than the one it was handed.
    #[test]
    fn a_sit_by_the_callers_word_is_the_callers() {
        let (seat, monitor) = (seat(1), Monitor::new());
        let me = super::this_thread();
        let held = seat
            .sit_as(me, &monitor)
            .expect("a free seat is sat in by the word");
        assert!(seat.sits_here(), "the sitter sits here");
        assert!(
            seat.sit_as(me, &monitor).is_none(),
            "a taken seat is not given"
        );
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
            until_waiting(&seat, &monitor, 1);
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
        assert!(!seat.seated(), "the waiting reader stood up in turn");
    }

    /// A stand-up and a wait for the seat that overlap in either order lose no wake: the sitter
    /// stands up before the waiter has looked at the mark, while it looks, or once it waits, and
    /// the waiter sits every time. A wake lost is told after a bound by a give-up (`keep`), so
    /// the test fails instead of hanging. Turned red by a waiter that looks at the mark before it
    /// counts itself as waiting, or a stand-up that reads the count before it clears the mark.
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
                    super::tell_waiting(seat, monitor);
                }
                sat
            });
            assert_eq!(
                sat,
                Ok(true),
                "round {round}: the waiter sat once the sitter stood up"
            );
            assert!(!seat.seated(), "round {round}: the waiter stood up in turn");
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
            until_waiting(&seat, &monitor, 1);
            run_over.store(true, Ordering::SeqCst);
            super::tell_waiting(&seat, &monitor);
            assert!(
                waiting.join().expect("the waiting reader"),
                "the wait is given up, not the seat taken"
            );
        });
        assert!(seat.seated(), "the sitter still sits");
        assert_eq!(seat.waiting(), 0, "the waiter counted itself out");
        drop(held);
    }

    /// A stand-up beside a wait for the seat, every schedule of the two and every stale read the
    /// memory model allows them run by the model checker, over the session's own lock and
    /// condition: a wake lost is a deadlock there.
    #[cfg(all(feature = "threads", feature = "model"))]
    mod searches {
        use wz_host_sync::model::{check, check_with, scope, Search, PREEMPTIONS};
        use wz_host_sync::{Condvar, Mutex, MutexGuard};

        use super::super::SeatMonitor;
        use super::seat;
        use crate::atomic::portable::AtomicU32;
        use core::sync::atomic::Ordering;

        /// The session's lock and its condition as the engine makes them, which the checker runs.
        struct Monitor {
            lock: Mutex<()>,
            changed: Condvar,
        }

        impl SeatMonitor for Monitor {
            type Held<'a> = MutexGuard<'a, ()>;

            fn hold(&self) -> Self::Held<'_> {
                self.lock.lock()
            }

            fn wait<'a>(&'a self, held: Self::Held<'a>) -> Self::Held<'a> {
                self.changed.wait(held)
            }

            fn tell(&self, _held: &Self::Held<'_>) {
                self.changed.notify_all();
            }
        }

        /// A reader that comes to wait for the seat as its sitter stands up sits in it: either it
        /// finds the seat free, or the stand-up finds it counted and wakes it. Turned red, as a
        /// deadlock, by either fence of the two left out (`ReaderSeat::sit_while`,
        /// `Seated::drop`), or by a waiter that tries the seat before it counts itself.
        #[test]
        fn a_stand_up_beside_a_waiter_loses_no_wake() {
            check(|| {
                let monitor = Monitor {
                    lock: Mutex::new(()),
                    changed: Condvar::new(),
                };
                let seat = seat(3);
                let held = seat.sit(&monitor).expect("CONTROL: a free seat is sat in");
                scope(|threads| {
                    let waiter =
                        threads.spawn(|| seat.sit_while(&monitor, || true).map(|own| *own));
                    drop(held);
                    assert_eq!(waiter.join(), Some(3), "the waiter sat");
                });
                assert!(!seat.seated(), "the waiter stood up in turn");
            });
        }

        /// A close that marks the session closed beside a reader that stands up leaves its rows to
        /// one of the two: the close sits in the seat, or the reader, once it stood up, reads the
        /// mark and closes them. Neither doing it would leave the peers of the links read by nobody
        /// and their sockets open. Turned red by the close's fence made after its sit or left out
        /// (`ReaderSeat::sit_after_a_mark`), by a close that marks after its sit, or by the
        /// stand-up's fence left out (`Seated::drop`). The reader sits before the close starts, and
        /// a run has one preemption more than a search's own: the close found the seat taken, the
        /// reader stood up before the close's late fence, and the reader read the word it had
        /// before the mark.
        #[test]
        fn a_close_beside_a_stand_up_leaves_the_rows_to_one_of_the_two() {
            let search = Search {
                preemptions: PREEMPTIONS + 1,
                ..Search::default()
            };
            check_with(search, || {
                let monitor = Monitor {
                    lock: Mutex::new(()),
                    changed: Condvar::new(),
                };
                let seat = seat(3);
                let closed = AtomicU32::new(0);
                let held = seat.sit(&monitor).expect("CONTROL: a free seat is sat in");
                scope(|threads| {
                    let close = threads.spawn(|| {
                        closed.store(1, Ordering::Relaxed);
                        seat.sit_after_a_mark(&monitor).is_some()
                    });
                    drop(held);
                    let reads = closed.load(Ordering::Relaxed) != 0;
                    let closes = close.join();
                    assert!(closes || reads, "nobody closes the rows");
                });
            });
        }
    }
}
