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
//! Every time the session gives passes through this one value ([`SessionTime`]), whichever clock
//! it was read from and whoever asked: a program (`z_timestamp_new`) and the session's advanced
//! publisher alike, as pico's advanced publisher stamps each sample with `z_timestamp_new`
//! (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
//! `_Z_CLEAN_RETURN_IF_ERR(z_timestamp_new(timestamp, &sess_rc), _z_session_rc_drop(&sess_rc));`).
//! A program may register a clock and remove it again on a live session, and the session's stamps
//! go forward across that as they do across a clock that steps.
//!
//! pico has no node clock beside it; wz's session has one (the HLC its advanced publisher
//! proposes stamps from, and a registered clock is read through), so the session's node clock
//! learns every time given (`NodeHlcRef::absorb_word`), and its own next reading is past it: the
//! two are one order, and the last time given has to step in only where the clock could not learn.
//! The clock is not held here: each give that it learns is lent it by its caller, which reaches the
//! session's engine (`crate::session_ext::NodeClockHold`).
//!
//! The lock is the port's short one ([`Lock`]) rather than the kernel's mutex: the work under it is
//! one comparison and one store, and an MCU image then needs no kernel object per session for it.
//!
//! Only the advanced plane holds the time beside the session, so only a build with it shares the
//! time through a counted block of the heap. Any other build keeps it in the session's own state,
//! in the handle's place the open lends from the session's arena, and its open takes no memory
//! of the heap for it.

#[cfg(any(feature = "advanced", feature = "clock-source"))]
use wz_node_time::node_clock::NodeHlcRef;
use wz_platform::sync::Lock;

/// Every time one session gives; see the module doc.
///
/// With the advanced plane it is cloned into each handle of the session that stamps (the advanced
/// publisher's plane), and every clone is the same session's: one last time given. Without it the
/// session's state is its one holder.
#[cfg_attr(feature = "advanced", derive(Clone))]
pub(crate) struct SessionTime {
    #[cfg(feature = "advanced")]
    last: shared::SharedLast,
    #[cfg(not(feature = "advanced"))]
    last: LastTimestamp,
}

impl SessionTime {
    /// [`Self::try_new`], on the test's heap.
    #[cfg(all(test, feature = "advanced"))]
    pub(crate) fn new() -> Self {
        Self::try_new().expect("the test's heap")
    }

    /// A session that has given no time yet, or `None` when the heap has no room for the block
    /// its clones share: what a session's open answers with its out-of-memory code.
    #[cfg(feature = "advanced")]
    pub(crate) fn try_new() -> Option<Self> {
        Some(Self {
            last: shared::SharedLast::try_new()?,
        })
    }

    /// A session that has given no time yet, its last time given held where the session holds
    /// this value.
    #[cfg(not(feature = "advanced"))]
    pub(crate) fn new() -> Self {
        Self {
            last: LastTimestamp::new(),
        }
    }

    /// The time to give for a clock that reads `reading` ([`LastTimestamp::give`]), learned by no
    /// clock. `None` when the session has no greater time to give.
    pub(crate) fn give(&self, reading: u64) -> Option<u64> {
        self.last.give(reading)
    }

    /// [`Self::give`], which `clock`, the session's node clock, then learns.
    #[cfg(any(feature = "advanced", feature = "clock-source"))]
    pub(crate) fn give_learned(&self, reading: u64, clock: NodeHlcRef<'_>) -> Option<u64> {
        let given = self.give(reading)?;
        // A time further ahead of the clock's own reading than the clock accepts leaves the clock
        // as it was; the last time given still orders the next stamp, whichever clock reads it.
        let _ = clock.absorb_word(given);
        Some(given)
    }

    /// Set the clock the session's advanced publishers stamp their samples with, in place of the
    /// node clock's proposal; `None` gives the stamps back to the node clock. Every clone of the
    /// session's time reads the one setting.
    #[cfg(feature = "advanced")]
    pub(crate) fn set_history_clock(&self, clock: Option<HistoryClock>) {
        self.last.history_clock().with(|set| *set = clock);
    }

    /// The time word the next sample of one of the session's advanced publishers carries: the
    /// session's history clock's reading when one is set, else what `clock`, the session's node
    /// clock lent for the stamp, proposes, ordered after every time the session gave and learned by
    /// the node clock ([`Self::order_data_stamp`]). A history clock that cannot say
    /// the time refuses the sample (`PublishError::ClockUntrusted`), as the node clock's policy
    /// refuses one it withholds: a sample is not stamped from a clock the program did not choose.
    /// The program's clock is its own choice, so the node clock's `trusted-only` standing does
    /// not hold it back.
    #[cfg(feature = "advanced")]
    pub(crate) fn history_stamp(
        &self,
        clock: NodeHlcRef<'_>,
    ) -> Result<u64, wz_session_core::publish_options::PublishError> {
        // Copied out, so the program's clock is called with no lock held.
        let set = self.last.history_clock().with(|set| *set);
        let proposed = match set {
            Some(history) => history
                .read_ntp64()
                .ok_or(wz_session_core::publish_options::PublishError::ClockUntrusted)?,
            None => wz_ext_pubsub::advanced_publisher::proposed_stamp(clock)?,
        };
        self.order_data_stamp(proposed, clock)
    }

    /// The time word a sample of the session's advanced publisher carries, for the word its node
    /// clock `clock` proposes: the next time the session gives, which the clock learns, as pico's
    /// sample takes the session's `z_timestamp_new`. A session with no greater time left refuses
    /// the sample, as pico refuses the put.
    #[cfg(feature = "advanced")]
    pub(crate) fn order_data_stamp(
        &self,
        proposed: u64,
        clock: NodeHlcRef<'_>,
    ) -> Result<u64, wz_session_core::publish_options::PublishError> {
        self.give_learned(proposed, clock)
            .ok_or(wz_session_core::publish_options::PublishError::TimestampExhausted)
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

/// A clock a program set for one session's history stamps, and the context it is called with.
#[cfg(feature = "advanced")]
#[derive(Clone, Copy)]
pub(crate) struct HistoryClock {
    read: HistoryReadFn,
    context: *mut core::ffi::c_void,
}

// SAFETY: the program that set the clock answers for its read being callable from any thread and
// its context staying valid while it is set; the context is only handed back to the read.
#[cfg(feature = "advanced")]
unsafe impl Send for HistoryClock {}
// SAFETY: as `Send`.
#[cfg(feature = "advanced")]
unsafe impl Sync for HistoryClock {}

#[cfg(feature = "advanced")]
impl HistoryClock {
    /// The clock `read` reads, called with `context`.
    ///
    /// # Safety
    /// `read` is safe to call from any thread with `context` for as long as the clock is set.
    pub(crate) unsafe fn new(read: HistoryReadFn, context: *mut core::ffi::c_void) -> Self {
        Self { read, context }
    }

    /// The clock's reading as an NTP64 word, or `None` when it cannot say the time: a read that
    /// answers non-zero, or one that names a nanosecond past the second.
    fn read_ntp64(&self) -> Option<u64> {
        let (mut secs, mut nanos) = (0u64, 0u32);
        // SAFETY: the pointers are to locals that outlive the call; the read is the program's,
        // under the contract `Self::new` took.
        let code = unsafe { (self.read)(&mut secs, &mut nanos, self.context) };
        (code == crate::result::Z_OK && nanos < 1_000_000_000)
            .then(|| wz_session_core::ntp64::Ntp64::from_unix(secs, nanos).as_word())
    }
}

/// The last time a session gave; see the module doc.
pub(crate) struct LastTimestamp(Lock<u64>);

impl LastTimestamp {
    /// A session that has given no time yet. pico starts its session at 0
    /// (`vendor/zenoh-pico/src/session/utils.c` @ `zn->_last_timestamp = 0;`), so the first time
    /// given is at least 1.
    pub(crate) const fn new() -> Self {
        Self(Lock::new(0))
    }

    /// The time to give for a clock that reads `reading`, now the last one given: `reading` when
    /// it is later than the last, the last plus one otherwise. `None` when the last one given is
    /// `u64::MAX`, which leaves the last one as it was.
    pub(crate) fn give(&self, reading: u64) -> Option<u64> {
        self.0.with(|last| {
            let given = if reading > *last {
                reading
            } else {
                last.checked_add(1)?
            };
            *last = given;
            Some(given)
        })
    }
}

/// The time a session shares with its advanced plane: the last time given and the count of its
/// holders in one block of the heap.
#[cfg(feature = "advanced")]
mod shared {
    use alloc::boxed::Box;
    use core::ptr::NonNull;
    use core::sync::atomic::{fence, AtomicUsize, Ordering};

    use super::{HistoryClock, LastTimestamp};
    use wz_platform::sync::Lock;

    /// A count past which a count taken is given straight back: no program holds that many, so
    /// such a count is of holders forgotten, and the time is kept for ever rather than freed under
    /// one.
    const MOST_HOLDERS: usize = isize::MAX as usize;

    /// The last time a session gave and the count of the [`SessionTime`](super::SessionTime)s that
    /// hold it, in one block of the heap.
    struct Counted {
        holders: AtomicUsize,
        last: LastTimestamp,
        /// The clock the session's history stamps are read from, when the program set one.
        history_clock: Lock<Option<HistoryClock>>,
    }

    /// One holder of a session's last time given: `Arc`'s sharing, with a making that a full heap
    /// refuses rather than ends the program (`Arc` has no such making on a stable toolchain).
    pub(super) struct SharedLast(NonNull<Counted>);

    // SAFETY: a holder hands out only `&LastTimestamp`, whose lock makes it shareable across
    // threads, and the last holder frees the block on whichever thread lets go last, as an `Arc`
    // does.
    unsafe impl Send for SharedLast {}
    // SAFETY: as `Send`.
    unsafe impl Sync for SharedLast {}

    impl Counted {
        /// A session that has given no time yet, held once.
        const fn first() -> Self {
            Self {
                holders: AtomicUsize::new(1),
                last: LastTimestamp::new(),
                history_clock: Lock::new(None),
            }
        }
    }

    impl SharedLast {
        /// A session that has given no time yet, held once, or `None` when the heap has no room
        /// for the block.
        pub(super) fn try_new() -> Option<Self> {
            let block = crate::bytes::try_box(Counted::first()).ok()?;
            Some(Self(NonNull::from(Box::leak(block))))
        }

        fn counted(&self) -> &Counted {
            // SAFETY: a holder keeps the block, so it is live for as long as the holder is.
            unsafe { self.0.as_ref() }
        }
    }

    impl Clone for SharedLast {
        fn clone(&self) -> Self {
            let before = self.counted().holders.fetch_add(1, Ordering::Relaxed);
            if before > MOST_HOLDERS {
                self.counted().holders.fetch_sub(1, Ordering::Relaxed);
            }
            Self(self.0)
        }
    }

    impl Drop for SharedLast {
        fn drop(&mut self) {
            if self.counted().holders.fetch_sub(1, Ordering::Release) == 1 {
                // Every other holder's use of the time is ordered before the block is freed.
                fence(Ordering::Acquire);
                // SAFETY: the block was leaked from a `Box` by `try_new`, and no holder is
                // left to read it.
                drop(unsafe { Box::from_raw(self.0.as_ptr()) });
            }
        }
    }

    impl SharedLast {
        /// The session's history clock, which every holder reads.
        pub(super) fn history_clock(&self) -> &Lock<Option<HistoryClock>> {
            &self.counted().history_clock
        }
    }

    impl core::ops::Deref for SharedLast {
        type Target = LastTimestamp;

        fn deref(&self) -> &LastTimestamp {
            &self.counted().last
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{LastTimestamp, SessionTime};

    /// A session's time the heap has no room for is none, and one it has room for is shared by
    /// its clones as one made by `new` is, each dropped once. Turned red by `try_new` made with
    /// `Arc::new`, which ends the process on the refusal, or by a clone that does not count.
    #[cfg(feature = "advanced")]
    #[test]
    fn a_sessions_time_the_heap_has_no_room_for_is_none() {
        assert!(crate::test_heap::refused(SessionTime::try_new).is_none());
        let program = SessionTime::try_new().expect("room for the time");
        let publisher = program.clone();
        assert_eq!(program.give(4), Some(4));
        drop(program);
        assert_eq!(
            publisher.give(4),
            Some(5),
            "the clone outlives the first holder"
        );
    }

    /// A clone of a session's times is the same session's: what one gives, the other gives after.
    #[cfg(feature = "advanced")]
    #[test]
    fn every_clone_of_a_sessions_time_gives_after_the_others() {
        let program = SessionTime::new();
        let publisher = program.clone();
        assert_eq!(program.give(9), Some(9));
        assert_eq!(publisher.give(9), Some(10));
        assert_eq!(program.give(3), Some(11));
    }

    /// The clock a program set for a session stamps every clone's history samples, ordered after
    /// the last time given; one that cannot say the time, or names a nanosecond past the second,
    /// refuses the sample; unset, the node clock proposes again; another session is not touched.
    /// Turned red by a clock kept per clone rather than in the shared block, a reading not passed
    /// through the session's order, or a failed read that falls back to the node clock.
    #[cfg(feature = "advanced")]
    #[test]
    fn a_history_clock_set_for_a_session_stamps_every_clone_of_it_and_no_other() {
        use super::HistoryClock;
        use core::ffi::c_void;
        use wz_node_time::node_clock::NodeHlc;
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
        let publisher = program.clone();
        let other = SessionTime::new();
        // SAFETY: the reads touch no context and may be called from any thread.
        let clock = |read| unsafe { HistoryClock::new(read, core::ptr::null_mut()) };
        program.set_history_clock(Some(clock(at_ten)));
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
        program.set_history_clock(Some(clock(unset)));
        assert_eq!(
            publisher.history_stamp(hlc.view()),
            Err(PublishError::ClockUntrusted)
        );
        program.set_history_clock(Some(clock(past_the_second)));
        assert_eq!(
            publisher.history_stamp(hlc.view()),
            Err(PublishError::ClockUntrusted)
        );
        program.set_history_clock(None);
        assert!(
            publisher.history_stamp(hlc.view()).expect("the wall clock") > ten + 1,
            "unset, the node clock proposes again"
        );
    }

    /// A build without the advanced plane makes a session's time with the heap full, and the time
    /// gives as a shared one does. Turned red by `SessionTime::new` taking its last time given from
    /// the heap (the block a build with the plane shares), which the refusal leaves it without.
    #[cfg(not(feature = "advanced"))]
    #[test]
    fn a_sessions_time_without_the_advanced_plane_takes_nothing_of_the_heap() {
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

    /// Threads that read the same instant at once are each given a time of their own, and each
    /// thread's own stamps go forward, in every schedule of them within the model checker's bound:
    /// the times given are exactly the run that starts at the reading, which a lost update would
    /// leave a duplicate in and a gap at the top of. The search must reach more than one schedule,
    /// or the lock under the time was not one the model switches at.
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
