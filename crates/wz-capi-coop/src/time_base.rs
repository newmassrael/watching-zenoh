// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A clock the program moves: a time base it supplies (`wz-node-time`'s `time_base`), as the
//! clock a session of this engine reads and the word its reads wait on beside their links. Every
//! C ABI over this engine opens a session on a time base through these two, so the ABIs hold one
//! behaviour.

use wz_node_time::time_base::{TimeBaseHold, TimeBaseRef};

use crate::{ClockMovesWord, ClockSource};

/// The clock a session runs on: the host's `H`, or the time base the program supplies. Every
/// timer of the engine reads it (its runtime's timer queue, its sessions' deadlines, its own
/// handshake, redial and get deadlines).
///
/// A copy, holding no time base: every generic body of the engine copies and drops its clock, and
/// a hold's count and its last drop would be linked into each of them. A session on a time base
/// holds it through the watch of its word, made of [`clock_moves`], which its engine keeps
/// for as long as it runs and lets go of after every other part of its state; the clock reads
/// past every deadline once no hold remains.
#[derive(Clone, Copy)]
pub enum TimeBaseClock<H> {
    /// The host's clock, which moves by itself.
    Host(H),
    /// The program's time base, which moves when the program's time does, with the host's clock
    /// it stands in for: a time base counts from an epoch of the program's choosing, so the wall
    /// clock is still the host clock's to tell.
    Program(TimeBaseRef, H),
}

impl<H: ClockSource> ClockSource for TimeBaseClock<H> {
    // One body for every read: inlined, the match is linked into each timer of the engine.
    #[inline(never)]
    fn now_us(&self) -> u64 {
        match self {
            Self::Host(clock) => clock.now_us(),
            Self::Program(time_base, _) => time_base.now_ns() / 1_000,
        }
    }

    #[inline(always)]
    fn tells_the_wall() -> bool {
        H::tells_the_wall()
    }

    #[inline(always)]
    fn wall_ns(&self) -> Option<u64> {
        match self {
            Self::Host(clock) | Self::Program(_, clock) => clock.wall_ns(),
        }
    }
}

impl<H> TimeBaseClock<H> {
    /// The clock of a session given `time_base`, or `host` when it was given none.
    ///
    /// # Safety
    ///
    /// As `TimeBaseHold::time`: every reading of the clock and of its copies happens before the
    /// last hold of the time base is dropped, whose memory is then the program's to free. An engine
    /// opened with the clock and with the hold of the same time base ([`clock_moves`]) keeps it:
    /// every copy of the clock lies in the session's state or in a thread that holds the engine, and
    /// the state lets go of the word's watch, a hold, after every other part of it.
    pub unsafe fn of(time_base: Option<&TimeBaseHold>, host: H) -> Self {
        match time_base {
            // SAFETY: the caller's.
            Some(time_base) => Self::Program(unsafe { time_base.time() }, host),
            None => Self::Host(host),
        }
    }
}

/// What tells a read of a session on `time_base` that its clock moved on
/// (`OpenAsks::clock_moves`): a hold of the program's time base, for a session on one; none for
/// one on the host's clock, which moves by itself. The open makes the session's watch of the word
/// of it where the session's state holds it, and the watch takes no memory of the time base.
pub fn clock_moves(time_base: Option<&TimeBaseHold>) -> Option<ClockMovesWord> {
    time_base.cloned()
}

#[cfg(feature = "app-transport")]
impl<H> TimeBaseClock<H> {
    /// The clock every bounded wait over the program's transport counts on, an open's among them:
    /// the session's time base, for a session on one; none for one on the host's clock, whose
    /// waits count on the wall clock. A copy of this clock, read under the contract it was made
    /// under ([`Self::of`]), which holds none of the time base: each move of the time wakes the
    /// links' waits through the session's one watch of its word ([`clock_moves`]), armed with
    /// their wake, so the links take no memory and no watch of their own.
    pub fn link_clock(&self) -> Option<crate::app_link::LinkClock> {
        match self {
            Self::Program(time_base, _) => Some(*time_base),
            Self::Host(_) => None,
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use core::ffi::c_void;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    /// The program's time and how often its drop ran: the context the test's calls read.
    #[derive(Default)]
    struct Program {
        now_ns: AtomicU64,
        drops: AtomicUsize,
    }

    unsafe extern "C" fn read(context: *mut c_void) -> u64 {
        // SAFETY: the test's own context, alive for the test.
        unsafe { (*(context as *const Program)).now_ns.load(Ordering::SeqCst) }
    }

    unsafe extern "C" fn dropped(context: *mut c_void) {
        // SAFETY: as above.
        unsafe {
            (*(context as *const Program))
                .drops
                .fetch_add(1, Ordering::SeqCst)
        };
    }

    /// A host clock that reads one time, so a read of it is told from a read of the program's.
    #[derive(Clone, Copy)]
    struct Host(u64);

    impl ClockSource for Host {
        fn now_us(&self) -> u64 {
            self.0
        }
    }

    /// The clock reads the program's time, in microseconds, with a time base, and the host's
    /// without one; a session on a time base waits for the program's word, one on the host's clock
    /// does not, and so do the links over the program's transport. Turned red by a clock that reads
    /// the host's time beside a time base.
    #[test]
    fn the_sessions_clock_is_the_programs_when_it_has_a_time_base() {
        let program = Program::default();
        program.now_ns.store(7_000_000, Ordering::SeqCst);
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives the clock and every hold of its time base.
        let time_base = unsafe {
            wz_node_time::time_base::over_calls(
                Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
                context,
                read,
                None,
            )
        }
        .expect("a storage of its own");
        // SAFETY: the test reads the clock on its own thread alone, before the last hold goes or after
        // its drop returned.
        let clock = unsafe { TimeBaseClock::of(Some(&time_base), Host(1)) };
        assert_eq!(clock.now_us(), 7_000);
        program.now_ns.store(9_000_000, Ordering::SeqCst);
        assert_eq!(clock.now_us(), 9_000, "the program's time moved it");
        assert!(
            clock_moves(Some(&time_base)).is_some(),
            "a session on a time base waits for the program's word"
        );
        #[cfg(feature = "app-transport")]
        assert_eq!(
            clock.link_clock().map(|links| links.now_ns()),
            Some(9_000_000),
            "the links over the program's transport count on the program's time"
        );

        // SAFETY: no time base.
        let host = unsafe { TimeBaseClock::of(None, Host(1)) };
        assert_eq!(
            host.now_us(),
            1,
            "CONTROL: without a time base the host's clock"
        );
        assert!(
            clock_moves(None).is_none(),
            "the host's clock moves by itself"
        );
        #[cfg(feature = "app-transport")]
        assert!(
            host.link_clock().is_none(),
            "the links of a session on the host's clock count on the wall clock"
        );
    }

    /// The clock holds no time base: the hold the session's word is made of is, so the clock reads
    /// the program's time after every other hold is gone, and past every deadline once that hold
    /// goes too, when the program's drop runs. CONTROL: the clock reads the program's time while
    /// the program's own hold stands. Turned red by a word that holds no time base, or a clock that
    /// holds one itself.
    #[test]
    fn the_word_of_a_session_on_a_time_base_is_its_hold_of_it() {
        let program = Program::default();
        program.now_ns.store(3_000_000, Ordering::SeqCst);
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives the clock and every hold of its time base.
        let time_base = unsafe {
            wz_node_time::time_base::over_calls(
                Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
                context,
                read,
                Some(dropped),
            )
        }
        .expect("a storage of its own");
        // SAFETY: the test reads the clock on its own thread alone, before the last hold goes or after
        // its drop returned.
        let clock = unsafe { TimeBaseClock::of(Some(&time_base), Host(1)) };
        let moves =
            clock_moves(Some(&time_base)).expect("a session on a time base has the program's word");
        assert_eq!(clock.now_us(), 3_000, "CONTROL: the program's hold stands");

        drop(time_base);
        assert_eq!(
            clock.now_us(),
            3_000,
            "the session's word holds its time base"
        );
        assert_eq!(program.drops.load(Ordering::SeqCst), 0);

        drop(moves);
        assert_eq!(
            program.drops.load(Ordering::SeqCst),
            1,
            "the word's watch was the last hold"
        );
        assert_eq!(
            clock.now_us(),
            u64::MAX / 1_000,
            "a clock no hold keeps reads past every deadline"
        );
    }

    /// The session's word, the watch the open makes of it and the clock of its links over the
    /// program's transport take no memory: the word is a hold of the time base, which lies in the
    /// program's storage, the watch lies where the session's state holds it, and the links' clock
    /// is a copy. Turned red by a word, a watch or a links' clock made in an allocation of its own.
    #[test]
    fn the_sessions_word_and_its_watch_take_no_memory() {
        let program = Program::default();
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives every hold of its time base.
        let time_base = unsafe {
            wz_node_time::time_base::over_calls(
                Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
                context,
                read,
                None,
            )
        }
        .expect("a storage of its own");
        let taken = crate::tests::redial_heap::counted(|| {
            let word = clock_moves(Some(&time_base))
                .expect("a session on a time base has the program's word");
            let watch = core::pin::pin!(wz_node_time::time_base::TimeBaseWatch::new(&word));
            drop(word);
            watch.as_ref().watch(core::task::Waker::noop().clone());
            // SAFETY: read on this thread alone, while the test's hold stands.
            #[cfg(feature = "app-transport")]
            assert!(unsafe { TimeBaseClock::of(Some(&time_base), Host(1)) }
                .link_clock()
                .is_some_and(|clock| clock.now_ns() == 0));
        });
        assert_eq!(taken, 0, "the word or its watch took memory");
    }

    /// The program's word wakes the one watch a session keeps, a later waker taking the place of
    /// the earlier, which the watch lets go of. CONTROL: before the word no waker is woken. Turned
    /// red by a word that wakes no watch, or two wakers kept for one session.
    #[test]
    fn the_word_wakes_the_one_watch_a_session_on_a_time_base_keeps() {
        struct Counts(AtomicUsize);
        impl std::task::Wake for Counts {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let counted = || {
            let counts = std::sync::Arc::new(Counts(AtomicUsize::new(0)));
            (counts.clone(), core::task::Waker::from(counts))
        };
        let program = Program::default();
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives every hold of its time base.
        let time_base = unsafe {
            wz_node_time::time_base::over_calls(
                Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
                context,
                read,
                None,
            )
        }
        .expect("a storage of its own");
        let moves = Box::pin(wz_node_time::time_base::TimeBaseWatch::new(
            &clock_moves(Some(&time_base))
                .expect("a session on a time base has the program's word"),
        ));
        let (first, first_waker) = counted();
        moves.as_ref().watch(first_waker);
        assert_eq!(first.0.load(Ordering::SeqCst), 0, "CONTROL: no word yet");
        time_base.advanced();
        assert_eq!(first.0.load(Ordering::SeqCst), 1, "the word woke the watch");

        let (second, second_waker) = counted();
        moves.as_ref().watch(second_waker);
        time_base.advanced();
        assert_eq!(
            first.0.load(Ordering::SeqCst),
            1,
            "the watch taken the place of was woken"
        );
        assert_eq!(second.0.load(Ordering::SeqCst), 1);
        assert_eq!(
            std::sync::Arc::strong_count(&first),
            1,
            "the waker taken the place of was let go of"
        );
    }
}
