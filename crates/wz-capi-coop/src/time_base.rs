// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A clock the program moves: a time base it supplies (`wz-node-time`'s `time_base`), as the
//! clock a session of this engine reads and the word its reads wait on beside their links. Every
//! C ABI over this engine opens a session on a time base through these two, so the ABIs hold one
//! behaviour.

use alloc::sync::Arc;

use wz_node_time::time_base::{MoveWatch, RoomRefused, TimeBaseHold, TimeBaseRef, TimeBaseRoom};
use wz_platform::sync::Lock;

use crate::{ClockMoves, ClockMovesWord, ClockSource};

/// The clock a session runs on: the host's `H`, or the time base the program supplies. Every
/// timer of the engine reads it (its runtime's timer queue, its sessions' deadlines, its own
/// handshake, redial and get deadlines).
///
/// A copy, holding no time base: every generic body of the engine copies and drops its clock, and
/// a hold's count and its last drop would be linked into each of them. A session on a time base
/// holds it through the room its word is watched from ([`clock_moves`]), which its engine keeps
/// for as long as it runs; the clock reads past every deadline once no hold remains.
#[derive(Clone, Copy)]
pub enum TimeBaseClock<H> {
    /// The host's clock, which moves by itself.
    Host(H),
    /// The program's time base, which moves when the program's time does.
    Program(TimeBaseRef),
}

impl<H: ClockSource> ClockSource for TimeBaseClock<H> {
    // One body for every read: inlined, the match is linked into each timer of the engine.
    #[inline(never)]
    fn now_us(&self) -> u64 {
        match self {
            Self::Host(clock) => clock.now_us(),
            Self::Program(time_base) => time_base.now_ns() / 1_000,
        }
    }
}

impl<H> TimeBaseClock<H> {
    /// The clock of a session given `time_base`, or `host` when it was given none.
    pub fn of(time_base: Option<&TimeBaseHold>, host: H) -> Self {
        match time_base {
            Some(time_base) => Self::Program(time_base.time()),
            None => Self::Host(host),
        }
    }
}

/// The program's word, as a read of this engine waits on it: the room the session set aside in its
/// time base when it opened, and the one watch of it that wakes the wake the session's reads wait
/// on beside their links.
struct TimeBaseMoves {
    watch: Lock<Option<MoveWatch>>,
    /// The slot of the watch, and the session's hold of its time base, which its clock reads.
    room: TimeBaseRoom,
}

impl ClockMoves for TimeBaseMoves {
    fn watch(&self, waker: core::task::Waker) {
        // The watch this takes the place of goes first, so the room's one slot is free for this
        // one, and after the lock: its drop takes the time base's.
        let earlier = self.watch.with(Option::take);
        drop(earlier);
        // A watch the room has no slot for is counted by the time base; the session's reads then
        // end at their bound and read the clock again, as on a clock that moves by itself.
        let watch = self.room.watch(waker).ok();
        let displaced = self.watch.with(|held| core::mem::replace(held, watch));
        drop(displaced);
    }
}

/// What tells a read of a session on `time_base` that its clock moved on
/// (`CoopConfig::clock_moves`): the program's word, for a session on a time base; none for one on
/// the host's clock, which moves by itself. The room the word is watched from is the session's hold
/// of its time base.
///
/// The one watch the open makes of it ([`ClockMoves::watch`]) is set aside in the time base here,
/// at the open, so no word of the program's after it takes memory; `NoMemory` when the heap
/// refuses that room, which refuses the open.
pub fn clock_moves(
    time_base: Option<&TimeBaseHold>,
) -> Result<Option<ClockMovesWord>, RoomRefused> {
    let Some(time_base) = time_base else {
        return Ok(None);
    };
    let moves: ClockMovesWord = Arc::new(TimeBaseMoves {
        watch: Lock::new(None),
        room: time_base.reserve(0, 1)?,
    });
    Ok(Some(moves))
}

/// The sleep of its time base that the opens of a session over the program's transport wait on:
/// one wait, in the slot the session set aside in the time base when it opened, armed again in
/// this one place by each open, so an open after the session's (a dial again, a group joined
/// again) takes no memory.
#[cfg(feature = "app-transport")]
struct TimeBaseOpenSleep {
    /// The armed wait, none between two opens. Declared before `room`, so that it leaves the time
    /// base before the room gives its slot back.
    sleep: Lock<Option<wz_node_time::time_base::ProgramSleep>>,
    /// The watch that wakes the links' waits at each move of the time, in the room's one slot for
    /// a watch; declared before `room` for the same reason.
    watch: Lock<Option<MoveWatch>>,
    room: TimeBaseRoom,
    time: TimeBaseRef,
}

#[cfg(feature = "app-transport")]
impl crate::app_link::OpenSleep for TimeBaseOpenSleep {
    fn arm(&self, ms: u64) {
        let deadline_ns = self
            .time
            .now_ns()
            .saturating_add(ms.saturating_mul(1_000_000));
        let armed = self.room.sleep_until(deadline_ns);
        // The wait this takes the place of goes after the lock: its drop takes the time base's.
        let earlier = self.sleep.with(|sleep| sleep.replace(armed));
        drop(earlier);
    }

    fn poll_armed(&self, cx: &mut core::task::Context<'_>) -> core::task::Poll<()> {
        // Polled out of its place and put back, so that the time base's lock, which a poll takes,
        // is never taken under this one.
        let Some(mut sleep) = self.sleep.with(Option::take) else {
            return core::task::Poll::Ready(());
        };
        let polled = core::future::Future::poll(core::pin::Pin::new(&mut sleep), cx);
        let displaced = self.sleep.with(|place| place.replace(sleep));
        drop(displaced);
        polled
    }

    fn disarm(&self) {
        let armed = self.sleep.with(Option::take);
        drop(armed);
    }

    fn now_ns(&self) -> u64 {
        self.time.now_ns()
    }

    fn watch_moves(&self, waker: core::task::Waker) {
        // As `TimeBaseMoves::watch`: the watch this takes the place of goes first, after the
        // lock, so the room's one slot is free for this one.
        let earlier = self.watch.with(Option::take);
        drop(earlier);
        let watch = self.room.watch(waker).ok();
        let displaced = self.watch.with(|held| core::mem::replace(held, watch));
        drop(displaced);
    }
}

/// What bounds an open over the program's transport for a session on `time_base`: the one sleep
/// of it its opens arm, and the clock every other bounded wait of its links counts on, woken at
/// each move of the time by a watch of its own, for a session on one; none for one on the host's
/// clock, whose waits count on the wall clock.
///
/// The slots of that sleep and that watch are set aside in the time base here, at the open, as
/// the watch of [`clock_moves`] is; `NoMemory` when the heap refuses them, which refuses the
/// open.
#[cfg(feature = "app-transport")]
pub fn open_bound(
    time_base: Option<&TimeBaseHold>,
) -> Result<Option<crate::app_link::OpenBound>, RoomRefused> {
    let Some(time_base) = time_base else {
        return Ok(None);
    };
    let bound: crate::app_link::OpenBound = Arc::new(TimeBaseOpenSleep {
        sleep: Lock::new(None),
        watch: Lock::new(None),
        room: time_base.reserve(1, 1)?,
        time: time_base.time(),
    });
    Ok(Some(bound))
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
    /// does not. Turned red by a clock that reads the host's time beside a time base.
    #[test]
    fn the_sessions_clock_is_the_programs_when_it_has_a_time_base() {
        let program = Program::default();
        program.now_ns.store(7_000_000, Ordering::SeqCst);
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives the clock and every hold of its time base.
        let time_base = unsafe { wz_node_time::time_base::over_calls(context, read, None) };
        let clock = TimeBaseClock::of(Some(&time_base), Host(1));
        assert_eq!(clock.now_us(), 7_000);
        program.now_ns.store(9_000_000, Ordering::SeqCst);
        assert_eq!(clock.now_us(), 9_000, "the program's time moved it");
        assert!(
            matches!(clock_moves(Some(&time_base)), Ok(Some(_))),
            "a session on a time base waits for the program's word"
        );

        let host = TimeBaseClock::of(None, Host(1));
        assert_eq!(
            host.now_us(),
            1,
            "CONTROL: without a time base the host's clock"
        );
        assert!(
            matches!(clock_moves(None), Ok(None)),
            "the host's clock moves by itself"
        );
    }

    /// The clock holds no time base: the room its word is watched from is the session's hold of
    /// it, so the clock reads the program's time after every other hold is gone, and past every
    /// deadline once that room goes too, when the program's drop runs. CONTROL: the clock reads the
    /// program's time while the program's own hold stands. Turned red by a word whose room holds
    /// no time base, or a clock that holds one itself.
    #[test]
    fn the_word_of_a_session_on_a_time_base_is_its_hold_of_it() {
        let program = Program::default();
        program.now_ns.store(3_000_000, Ordering::SeqCst);
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives the clock and every hold of its time base.
        let time_base =
            unsafe { wz_node_time::time_base::over_calls(context, read, Some(dropped)) };
        let clock = TimeBaseClock::of(Some(&time_base), Host(1));
        let moves = clock_moves(Some(&time_base))
            .expect("the heap gives the room of the word")
            .expect("a session on a time base has the program's word");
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
            "the word's room was the last hold"
        );
        assert_eq!(
            clock.now_us(),
            u64::MAX / 1_000,
            "a clock no hold keeps reads past every deadline"
        );
    }

    /// The program's word wakes the one watch a session keeps, a later watch taking the place of
    /// the earlier in the one slot the session set aside. CONTROL: before the word no waker is
    /// woken. Turned red by a word that wakes no watch, two watches kept for one session, or a
    /// later watch made before the earlier is let go, which the room refuses.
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
        let time_base = unsafe { wz_node_time::time_base::over_calls(context, read, None) };
        let moves = clock_moves(Some(&time_base))
            .expect("the heap gives the room of the word")
            .expect("a session on a time base has the program's word");
        let (first, first_waker) = counted();
        moves.watch(first_waker);
        assert_eq!(first.0.load(Ordering::SeqCst), 0, "CONTROL: no word yet");
        time_base.advanced();
        assert_eq!(first.0.load(Ordering::SeqCst), 1, "the word woke the watch");

        let (second, second_waker) = counted();
        moves.watch(second_waker);
        time_base.advanced();
        assert_eq!(
            first.0.load(Ordering::SeqCst),
            1,
            "the watch taken the place of was woken"
        );
        assert_eq!(second.0.load(Ordering::SeqCst), 1);
        assert_eq!(
            time_base.refused(),
            0,
            "the later watch took the slot the earlier gave back"
        );
    }
}
