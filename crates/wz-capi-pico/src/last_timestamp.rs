// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The last time a session gave through `z_timestamp_new`: pico's `_last_timestamp`, and the
//! mutex pico keeps beside it (`vendor/zenoh-pico/src/api/api.c` @
//! `_Z_RETURN_IF_ERR(_z_session_last_timestamp_mutex_lock(s));`).
//!
//! pico gives a program a time strictly greater than any it gave on the same session before: the
//! time read when it is later than the last one given, and the last one plus one otherwise
//! (`vendor/zenoh-pico/src/api/api.c` @ `time = s->_last_timestamp + 1;`), so a clock that stands
//! still, steps back, or is read by two threads in the same instant still yields distinct, ordered
//! stamps. Once the last time given is the greatest one there is, there is no greater to give,
//! and pico refuses (`vendor/zenoh-pico/src/api/api.c` @
//! `_Z_ERROR_RETURN(_Z_ERR_TIMESTAMP_GENERATION_FAILED);`).
//!
//! Every time the session gives passes through one order ([`SessionTime`]), whichever clock
//! it was read from and whoever asked: a program (`z_timestamp_new`) and the session's advanced
//! publisher alike, as pico's advanced publisher stamps each sample with `z_timestamp_new`
//! (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
//! `_Z_CLEAN_RETURN_IF_ERR(z_timestamp_new(timestamp, &sess_rc), _z_session_rc_drop(&sess_rc));`).
//! A program may register a clock and remove it again on a live session, and the session's stamps
//! go forward across that as they do across a clock that steps.
//!
//! pico has no node clock beside it; a wz session may have one (the HLC its advanced publisher
//! proposes stamps from, and a registered clock is read through). The last time given is then the
//! last stamp of that clock, one word for both: a stamp of the clock is given as it was made, a
//! time read elsewhere is given by the clock (`NodeHlcRef::give_word`), and each time given is past
//! what other nodes' times the clock absorbed. The clock is not held here: each give is lent it by
//! its caller, which reaches the session's engine (`crate::session_ext::NodeClockHold`). A session
//! whose node holds no clock keeps the word here ([`LastTimestamp`]).
//!
//! A session whose program set it a history clock keeps the word here too, from that call on: a
//! history clock may run on a time of its own (a recording's, a simulation's), which the node's
//! clock and the times it absorbs are not to pull forward, nor be pulled by.
//!
//! The word is advanced by one compare-and-swap, for what pico holds its mutex for is one
//! comparison and one store. A library entered by one thread (`single-thread`) loads and stores it.
//!
//! A session holds its time once, in the value its engine keeps (`crate::session_value`), which the
//! handle and each entity that stamps from it apart from the handle reach (the advanced publisher,
//! a publisher that timestamps its writes). It takes no memory of the heap.

#[cfg(any(feature = "advanced", feature = "clock-source"))]
use wz_node_time::node_clock::NodeHlcRef;
#[cfg(feature = "advanced")]
use wz_node_time::program_closure::{self, Closure, Locked, Place};
#[cfg(feature = "advanced")]
use wz_platform::sync::Lock;

#[cfg(all(feature = "advanced", not(all(feature = "model", feature = "os-host"))))]
use core::sync::atomic::AtomicBool;
use core::sync::atomic::Ordering;
#[cfg(all(feature = "advanced", feature = "model", feature = "os-host"))]
use wz_host_sync::atomic::AtomicBool;
#[cfg(all(feature = "model", feature = "os-host"))]
use wz_host_sync::atomic::AtomicU64;
#[cfg(not(all(feature = "model", feature = "os-host")))]
use wz_session_core::atomic64::AtomicU64;

/// The time a session is to give the next of, by whose order it stands in already.
#[cfg(any(feature = "advanced", feature = "clock-source"))]
#[derive(Clone, Copy)]
pub(crate) enum Reading {
    /// A stamp the session's node clock just made, past every one before it.
    Stamped(u64),
    /// What a clock that keeps no order reads.
    Read(u64),
}

/// The order [`SessionTime::gave`] is said in: a build of one thread asks no order between threads,
/// so it writes the word with no locked instruction.
#[cfg(feature = "advanced")]
const SAID: Ordering = if cfg!(feature = "single-thread") {
    Ordering::Relaxed
} else {
    Ordering::SeqCst
};

/// Every time one session gives; see the module doc.
pub(crate) struct SessionTime {
    /// The last time given, of a session whose node holds no clock or that is apart from it.
    last: LastTimestamp,
    /// Whether the node's clock gave one of the session's times.
    #[cfg(feature = "advanced")]
    gave: AtomicBool,
    /// Whether the session's times are ordered apart from its node's clock: from the first history
    /// clock set on it, for good. Written under `history_clock`.
    #[cfg(feature = "advanced")]
    apart: AtomicBool,
    /// The clock the session's history stamps are read from, when the program set one.
    #[cfg(feature = "advanced")]
    history_clock: Lock<Place<HistoryReadFn>>,
}

// SAFETY: the lock lends the one place to one caller at a time, and nothing else reaches it.
#[cfg(feature = "advanced")]
unsafe impl Locked<Place<HistoryReadFn>> for SessionTime {
    fn with<R>(&self, f: impl FnOnce(&mut Place<HistoryReadFn>) -> R) -> R {
        self.history_clock.with(f)
    }
}

impl SessionTime {
    /// A session that has given no time yet, and has no history clock set.
    pub(crate) const fn new() -> Self {
        Self {
            last: LastTimestamp::new(),
            #[cfg(feature = "advanced")]
            gave: AtomicBool::new(false),
            #[cfg(feature = "advanced")]
            apart: AtomicBool::new(false),
            #[cfg(feature = "advanced")]
            history_clock: Lock::new(Place::new()),
        }
    }

    /// The time to give for a clock that reads `reading` ([`LastTimestamp::give`]), on a session
    /// whose node holds no clock. `None` when the session has no greater time to give.
    #[cfg(any(test, not(any(feature = "advanced", feature = "clock-source"))))]
    pub(crate) fn give(&self, reading: u64) -> Option<u64> {
        self.last.give(reading)
    }

    /// The next time of the session for `reading`, after every time it gave, with `clock` the
    /// session's node clock. `None` when the session has no greater time to give.
    #[cfg(any(feature = "advanced", feature = "clock-source"))]
    pub(crate) fn give_by(&self, reading: Reading, clock: NodeHlcRef<'_>) -> Option<u64> {
        let stamp = match reading {
            // The greatest word is the one stamp the clock makes again.
            Reading::Stamped(u64::MAX) => return None,
            Reading::Stamped(stamp) => stamp,
            Reading::Read(read) if !clock.is_stamping() => return self.last.give(read),
            Reading::Read(read) => clock.give_word(read)?,
        };
        #[cfg(feature = "advanced")]
        {
            // The stamp is made, then `gave` is said, then `apart` is read; `set_history_clock`
            // says `apart`, then reads `gave` and the clock's last stamp. In the one order of the
            // four, either this reads `apart` or the other's reading holds this stamp.
            if !self.gave.load(Ordering::SeqCst) {
                self.gave.store(true, SAID);
            }
            if self.apart.load(Ordering::SeqCst) {
                return self.give_apart(stamp, clock);
            }
        }
        Some(stamp)
    }

    /// The next time of a session ordered apart from its node's clock, for a clock that reads
    /// `reading`, which the node's clock then learns.
    #[cfg(feature = "advanced")]
    fn give_apart(&self, reading: u64, clock: NodeHlcRef<'_>) -> Option<u64> {
        // Under the lock, so not before `set_history_clock` has carried over what the node's clock
        // gave: a time stepped to from the last one here could be one of those.
        let given = self.history_clock.with(|_| self.last.give(reading))?;
        if clock.last_word().is_none_or(|last| last < given) {
            // A time further ahead of the clock's own reading than the clock accepts leaves the
            // clock as it was; the last time given still orders the next stamp.
            let _ = clock.absorb_word(given);
        }
        Some(given)
    }

    /// Set the clock the session's advanced publishers stamp their samples with, in place of the
    /// proposal of `node`, the session's node clock; `None` gives the stamps back to the node
    /// clock. Every reader of the session's time reads the one setting. The clock it replaces is let
    /// go of with no lock held, by this or by the last read of it (`program_closure`).
    #[cfg(feature = "advanced")]
    pub(crate) fn set_history_clock(
        &self,
        clock: Option<Closure<HistoryReadFn>>,
        node: NodeHlcRef<'_>,
    ) {
        let let_go = self.history_clock.with(|set| {
            if clock.is_some() && !self.apart.load(Ordering::SeqCst) {
                self.apart.store(true, Ordering::SeqCst);
                // Only where the session gave one: a time the node's clock absorbed from another
                // node is not the session's, and does not pull a history clock behind it forward.
                if self.gave.load(Ordering::SeqCst) {
                    if let Some(last) = node.last_word() {
                        let _ = self.last.give(last);
                    }
                }
            }
            set.put(clock)
        });
        drop(let_go);
    }

    /// Let go of the history clock, if one is set: the session closed, and stamps no sample more.
    /// Where a thread is stopped with the clock's place in its hands, which every other has for a few
    /// instructions alone, the clock goes with the session's memory, as these times drop: that thread
    /// reads it no more by then, and a close waits for none such (`HOLDER_NS`).
    #[cfg(feature = "advanced")]
    pub(crate) fn let_go_of_history_clock(&self) {
        /// How long a holder that runs may take to let go.
        const HOLDER_NS: u64 = 10_000_000;
        let let_go = (self.history_clock).with_within(HOLDER_NS, |set| set.put(None));
        drop(let_go);
    }

    /// The time word the next sample of one of the session's advanced publishers carries: the
    /// session's history clock's reading when one is set, else what `clock`, the session's node
    /// clock lent for the stamp, proposes, given after every time the session gave
    /// ([`Self::give_by`]). A session with no greater time left refuses the sample, as pico refuses
    /// the put whose `z_timestamp_new` failed. A history clock that cannot say the time refuses the sample (`PublishError::ClockUntrusted`), as the node clock's policy
    /// refuses one it withholds: a sample is not stamped from a clock the program did not choose.
    /// The program's clock is its own choice, so the node clock's `trusted-only` standing does
    /// not hold it back.
    #[cfg(feature = "advanced")]
    pub(crate) fn history_stamp(
        &self,
        clock: NodeHlcRef<'_>,
    ) -> Result<u64, wz_session_core::publish_options::PublishError> {
        let given = match program_closure::call(self, |_| Some(()), read_ntp64) {
            Some(read) => {
                let read =
                    read.ok_or(wz_session_core::publish_options::PublishError::ClockUntrusted)?;
                self.give_apart(read, clock)
            }
            None => {
                let reading = match wz_ext_pubsub::advanced_publisher::clock_proposal(clock)? {
                    Some(stamp) => Reading::Stamped(stamp),
                    None => Reading::Read(wz_node_time::timestamp_source::wall_clock_ntp64()),
                };
                self.give_by(reading, clock)
            }
        };
        given.ok_or(wz_session_core::publish_options::PublishError::TimestampExhausted)
    }
}

/// What a program's history clock is read through: the time since the Unix epoch as whole seconds
/// and the nanoseconds within the second, then the context (rule C1), `Z_OK` with both written,
/// any other code when the clock cannot say the time. A registered clock's read
/// (`zext_clock_read_fn`).
#[cfg(feature = "advanced")]
pub(crate) type HistoryReadFn = unsafe extern "C" fn(
    secs: *mut u64,
    nanos: *mut u32,
    context: *mut core::ffi::c_void,
) -> crate::result::ZResult;

/// The reading of a session's history clock `read`, called with `context`, as an NTP64 word, or `None`
/// when it cannot say the time: a read that answers non-zero, or one that names a nanosecond past
/// the second.
#[cfg(feature = "advanced")]
fn read_ntp64(read: HistoryReadFn, context: *mut core::ffi::c_void) -> Option<u64> {
    let (mut secs, mut nanos) = (0u64, 0u32);
    // SAFETY: the pointers are to locals that outlive the call; the read is the program's, under
    // the contract of its closure (`Closure::new`).
    let code = unsafe { read(&mut secs, &mut nanos, context) };
    (code == crate::result::Z_OK && nanos < 1_000_000_000)
        .then(|| wz_session_core::ntp64::Ntp64::from_unix(secs, nanos).as_word())
}

/// The last time a session gave; see the module doc.
pub(crate) struct LastTimestamp(AtomicU64);

impl LastTimestamp {
    /// A session that has given no time yet. pico starts its session at 0
    /// (`vendor/zenoh-pico/src/session/utils.c` @ `zn->_last_timestamp = 0;`), so the first time
    /// given is at least 1.
    pub(crate) const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    /// The time to give for a clock that reads `reading`, now the last one given: `reading` when
    /// it is later than the last, the last plus one otherwise. `None` when the last one given is
    /// `u64::MAX`, which leaves the last one as it was.
    pub(crate) fn give(&self, reading: u64) -> Option<u64> {
        // Relaxed: the word publishes nothing but itself, and the order of the times given is the
        // one order its writes have.
        let mut last = self.0.load(Ordering::Relaxed);
        loop {
            let given = if reading > last {
                reading
            } else {
                last.checked_add(1)?
            };
            match self.replace(last, given) {
                Ok(()) => return Some(given),
                Err(seen) => last = seen,
            }
        }
    }

    /// Make `given` the last time given where that is `last` still; else the one that is.
    #[cfg(not(feature = "single-thread"))]
    fn replace(&self, last: u64, given: u64) -> Result<(), u64> {
        self.0
            .compare_exchange_weak(last, given, Ordering::Relaxed, Ordering::Relaxed)
            .map(drop)
    }

    /// As the other build's: no other thread gives a time between the load and this.
    #[cfg(feature = "single-thread")]
    fn replace(&self, _last: u64, given: u64) -> Result<(), u64> {
        self.0.store(given, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{LastTimestamp, SessionTime};

    /// The clock a program set for a session stamps its history samples, ordered after the last
    /// time given; one that cannot say the time, or names a nanosecond past the second, refuses
    /// the sample; unset, the node clock proposes again; another session is not touched. Turned
    /// red by a clock kept apart from the session's time, a reading not passed through the
    /// session's order, or a failed read that falls back to the node clock.
    #[cfg(feature = "advanced")]
    #[test]
    fn a_history_clock_set_for_a_session_stamps_its_samples_and_no_other_sessions() {
        use super::HistoryReadFn;
        use core::ffi::c_void;
        use wz_node_time::node_clock::NodeHlc;
        use wz_node_time::program_closure::Closure;
        use wz_session_core::ntp64::Ntp64;
        use wz_session_core::publish_options::PublishError;

        unsafe extern "C" fn at_ten(secs: *mut u64, nanos: *mut u32, _: *mut c_void) -> i8 {
            // SAFETY: the library hands writable places.
            unsafe {
                *secs = 10;
                *nanos = 500_000_000;
            }
            0
        }
        unsafe extern "C" fn unset(_: *mut u64, _: *mut u32, _: *mut c_void) -> i8 {
            1
        }
        unsafe extern "C" fn past_the_second(
            secs: *mut u64,
            nanos: *mut u32,
            _: *mut c_void,
        ) -> i8 {
            // SAFETY: as `at_ten`.
            unsafe {
                *secs = 10;
                *nanos = 1_000_000_000;
            }
            0
        }
        let hlc = NodeHlc::disabled();
        let program = SessionTime::new();
        let publisher = &program;
        let other = SessionTime::new();
        // SAFETY: the reads touch no context and may be called from any thread.
        let clock =
            |read: HistoryReadFn| unsafe { Closure::new(read, None, core::ptr::null_mut()) };
        program.set_history_clock(Some(clock(at_ten)), hlc.view());
        let ten = Ntp64::from_unix(10, 500_000_000).as_word();
        assert_eq!(publisher.history_stamp(hlc.view()), Ok(ten));
        assert_eq!(
            publisher.history_stamp(hlc.view()),
            Ok(ten + 1),
            "a clock that stands still is ordered past the last time"
        );
        assert!(
            other.history_stamp(hlc.view()).expect("the wall clock") > ten + 1,
            "another session stamps from its node clock"
        );
        program.set_history_clock(Some(clock(unset)), hlc.view());
        assert_eq!(
            publisher.history_stamp(hlc.view()),
            Err(PublishError::ClockUntrusted)
        );
        program.set_history_clock(Some(clock(past_the_second)), hlc.view());
        assert_eq!(
            publisher.history_stamp(hlc.view()),
            Err(PublishError::ClockUntrusted)
        );
        program.set_history_clock(None, hlc.view());
        assert!(
            publisher.history_stamp(hlc.view()).expect("the wall clock") > ten + 1,
            "unset, the node clock proposes again"
        );
    }

    /// A history clock is dropped once, whichever way it leaves the session: another set in its place,
    /// a clear, the session's close, the session's times themselves, and a clear made from inside its
    /// own read, which drops it once that read has returned. Turned red by a way that drops it twice,
    /// never, or while it is read.
    #[cfg(feature = "advanced")]
    #[test]
    fn a_history_clock_is_dropped_once_by_whichever_way_it_leaves() {
        use super::HistoryReadFn;
        use core::cell::Cell;
        use core::ffi::c_void;
        use wz_node_time::node_clock::NodeHlc;
        use wz_node_time::program_closure::Closure;

        struct Program<'a> {
            time: &'a SessionTime,
            leaves: Cell<bool>,
            drops: Cell<usize>,
        }
        unsafe extern "C" fn read(secs: *mut u64, nanos: *mut u32, context: *mut c_void) -> i8 {
            // SAFETY: the library hands writable places and the context below, live over the read.
            let program = unsafe {
                *secs = 10;
                *nanos = 0;
                &*context.cast::<Program<'_>>()
            };
            if program.leaves.get() {
                program.time.let_go_of_history_clock();
                assert_eq!(program.drops.get(), 0, "its read has not returned");
            }
            0
        }
        unsafe extern "C" fn dropped(context: *mut c_void) {
            // SAFETY: as in `read`.
            let program = unsafe { &*context.cast::<Program<'_>>() };
            program.drops.set(program.drops.get() + 1);
        }
        let hlc = NodeHlc::disabled();
        let time = SessionTime::new();
        let program = |leaves| Program {
            time: &time,
            leaves: Cell::new(leaves),
            drops: Cell::new(0),
        };
        let clock = |program: &Program<'_>| {
            let context = core::ptr::from_ref(program).cast_mut().cast();
            // SAFETY: called and dropped on this thread, while `program` stands.
            unsafe { Closure::new(read as HistoryReadFn, Some(dropped), context) }
        };
        let (first, second, third, inside) = (
            program(false),
            program(false),
            program(false),
            program(true),
        );
        time.set_history_clock(Some(clock(&first)), hlc.view());
        assert!(time.history_stamp(hlc.view()).is_ok());
        assert_eq!(first.drops.get(), 0, "CONTROL: held");
        time.set_history_clock(Some(clock(&second)), hlc.view());
        assert_eq!(first.drops.get(), 1, "replaced");
        time.set_history_clock(None, hlc.view());
        assert_eq!(second.drops.get(), 1, "cleared");
        time.set_history_clock(Some(clock(&third)), hlc.view());
        time.let_go_of_history_clock();
        time.let_go_of_history_clock();
        assert_eq!(third.drops.get(), 1, "closed");
        time.set_history_clock(Some(clock(&inside)), hlc.view());
        assert!(time.history_stamp(hlc.view()).is_ok(), "the read stands");
        assert_eq!(inside.drops.get(), 1, "cleared from inside its read");
        let gone = SessionTime::new();
        let last = program(false);
        gone.set_history_clock(Some(clock(&last)), hlc.view());
        drop(gone);
        assert_eq!(last.drops.get(), 1, "the times went");
    }

    /// A session's time is made with the heap full, whatever the build, and gives as the session's
    /// last time given says. Turned red by `SessionTime::new` taking its last time given, or its
    /// history clock, from the heap, which the refusal leaves it without.
    #[test]
    fn a_sessions_time_takes_nothing_of_the_heap() {
        let time = crate::test_heap::refused(SessionTime::new);
        assert_eq!(time.give(4), Some(4));
        assert_eq!(time.give(4), Some(5), "the last time given is held");
        assert_eq!(time.give(9), Some(9));
    }

    #[test]
    fn a_reading_later_than_the_last_is_given_as_it_is() {
        let last = LastTimestamp::new();
        assert_eq!(last.give(10), Some(10));
        assert_eq!(last.give(25), Some(25));
    }

    #[test]
    fn a_clock_that_stands_still_still_gives_strictly_increasing_times() {
        let last = LastTimestamp::new();
        let given: Vec<u64> = (0..4).map(|_| last.give(7).expect("room above")).collect();
        assert_eq!(given, [7, 8, 9, 10]);
    }

    #[test]
    fn a_clock_that_steps_back_is_stamped_over_until_it_passes_the_last() {
        let last = LastTimestamp::new();
        assert_eq!(last.give(100), Some(100));
        assert_eq!(last.give(40), Some(101), "behind: the last plus one");
        assert_eq!(last.give(101), Some(102), "equal: the last plus one");
        assert_eq!(last.give(500), Some(500), "past it: the clock again");
    }

    #[test]
    fn a_session_that_has_given_nothing_gives_at_least_one_for_a_clock_at_zero() {
        let last = LastTimestamp::new();
        assert_eq!(last.give(0), Some(1));
        assert_eq!(last.give(0), Some(2));
    }

    #[test]
    fn the_greatest_time_is_given_once_and_then_refused_without_moving_back() {
        let last = LastTimestamp::new();
        assert_eq!(last.give(u64::MAX - 1), Some(u64::MAX - 1));
        assert_eq!(last.give(3), Some(u64::MAX));
        assert!(last.give(3).is_none(), "no greater time to give");
        assert!(last.give(u64::MAX).is_none(), "nor for a clock at the end");
        assert!(
            last.give(0).is_none(),
            "and the refusals moved nothing back"
        );
    }

    /// A let go of the history clock waits for no thread that stops with the clock's place in its
    /// hands: the clock is dropped once, as the times do. CONTROL: one that only passes is waited for.
    /// Turned red by a let go that waits for as long as the place is held, and by one that waits for
    /// none.
    #[cfg(all(feature = "advanced", feature = "model"))]
    #[test]
    fn a_let_go_of_the_history_clock_waits_for_no_holder_of_its_place() {
        use super::HistoryReadFn;
        use alloc::sync::Arc;
        use core::ffi::c_void;
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_node_time::node_clock::NodeHlc;
        use wz_node_time::program_closure::{Closure, Locked};

        unsafe extern "C" fn read(_: *mut u64, _: *mut u32, _: *mut c_void) -> i8 {
            0
        }
        unsafe extern "C" fn dropped(context: *mut c_void) {
            // SAFETY: the count the scene keeps past every drop.
            unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
        }
        for stops in [true, false] {
            wz_host_sync::model::check(move || {
                let drops = Arc::new(AtomicUsize::new(0));
                let time = Arc::new(SessionTime::new());
                let held = Arc::new(wz_host_sync::Parker::new());
                let closed = Arc::new(wz_host_sync::Parker::new());
                let context = Arc::as_ptr(&drops).cast_mut().cast();
                // SAFETY: the count outlives the times, which drop the clock at the latest.
                let clock = unsafe { Closure::new(read as HistoryReadFn, Some(dropped), context) };
                time.set_history_clock(Some(clock), NodeHlc::disabled().view());
                let holder = {
                    let (time, held, closed) =
                        (Arc::clone(&time), Arc::clone(&held), Arc::clone(&closed));
                    wz_host_sync::spawn_fn(move || {
                        time.with(|_| {
                            held.unpark();
                            if stops {
                                closed.park();
                            }
                        });
                    })
                    .expect("a thread of the model")
                };
                held.park();
                time.let_go_of_history_clock();
                let by_the_close = drops.load(Ordering::SeqCst);
                closed.unpark();
                holder.join();
                assert_eq!(by_the_close, usize::from(!stops), "stops: {stops}");
                drop(time);
                assert_eq!(drops.load(Ordering::SeqCst), 1, "stops: {stops}");
            });
        }
    }

    /// Threads that read the same instant at once are each given a time of their own, and each
    /// thread's own stamps go forward, in every schedule of them within the model checker's bound:
    /// the times given are exactly the run that starts at the reading, which a lost update would
    /// leave a duplicate in and a gap at the top of. The search must reach more than one schedule,
    /// or the word under the time was not one the model switches at.
    #[cfg(feature = "model")]
    #[test]
    fn threads_reading_one_instant_together_are_given_distinct_increasing_times() {
        const THREADS: u64 = 2;
        const EACH: u64 = 3;
        const READING: u64 = 1_000;
        use alloc::sync::Arc;
        let runs = wz_host_sync::model::check_with(wz_host_sync::model::Search::default(), || {
            let last = Arc::new(LastTimestamp::new());
            let threads: Vec<_> = (0..THREADS)
                .map(|_| {
                    let last = Arc::clone(&last);
                    let given = Arc::new(wz_platform::sync::Lock::new(Vec::new()));
                    let mine = Arc::clone(&given);
                    let thread = wz_host_sync::spawn_fn(move || {
                        for _ in 0..EACH {
                            let time = last.give(READING).expect("room above");
                            mine.with(|kept| kept.push(time));
                        }
                    })
                    .expect("a thread of the model");
                    (thread, given)
                })
                .collect();
            let mut all = Vec::new();
            for (thread, given) in threads {
                thread.join();
                let mine = given.with(core::mem::take);
                assert!(
                    mine.windows(2).all(|pair| pair[0] < pair[1]),
                    "one thread's stamps go forward"
                );
                all.extend(mine);
            }
            all.sort_unstable();
            let expected: Vec<u64> = (READING..READING + THREADS * EACH).collect();
            assert_eq!(all, expected);
        });
        assert!(runs > 1, "the search reached one schedule only");
    }
}
