// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's time, made once for every C ABI over this engine: the clock every timer of the
//! session reads, the program's word that it moved (`time-base`), and the links made over that
//! clock as the argument of the one engine the open assembles of them
//! ([`Session::assemble_timed`]). A scout's window, which lives no longer than its call, runs on
//! the same clock ([`TimedLinks::within_call`]).
//!
//! A clock on the program's time base reads it through a reference that holds nothing
//! ([`crate::time_base::TimeBaseClock`]): the session's hold of the time base is the room its word
//! is watched from, which its engine lets go of after every other part of its state. So the clock
//! and every copy of it must go where the word goes, and nowhere else: the clock is made here, kept
//! here, handed to the links that [`MakeLinks`] makes and to the engine with the word, and read back
//! by nothing outside the engine, whose scouting starts on it (`scout::scouted::start_on_session_clock`).

use crate::arena::{OpenStorage, RegionSet};
use crate::open_source::OpenInput;
use crate::{ClockSource, CoopLinks, EngineHold, OpenError, OpenKeyIds, Session};
use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::session_runtime::LinksEntropy;
use wz_session_core::policy::SessionPolicy;

/// The clock a session whose host's clock is `H` runs on: the time base the program supplies where
/// its open hands one, and the host's otherwise.
#[cfg(feature = "time-base")]
pub type SessionClock<H> = crate::time_base::TimeBaseClock<H>;
/// The host's clock: a build without `time-base` has no clock a program moves.
#[cfg(not(feature = "time-base"))]
pub type SessionClock<H> = H;

/// The program's time base a session's open is handed ([`TimedLinks::time_base`]).
#[cfg(feature = "time-base")]
pub type TimeBaseHold = wz_node_time::time_base::TimeBaseHold;
/// What [`TimedLinks::time_base`] holds in a build without `time-base`: no program supplies a
/// time base, so the type has no value and an open hands `None`, the same text in either build.
#[cfg(not(feature = "time-base"))]
pub enum TimeBaseHold {}

/// What makes the links of a session over the clock its timers read: each ABI's own links, or a
/// scout's window, which runs within its call ([`TimedLinks::within_call`]).
///
/// # Safety
///
/// [`Self::make`] keeps the clock it is handed, and every copy of it, in the links it answers alone:
/// those go to the engine that holds the session's word, and a copy kept anywhere else could read
/// a time base whose last hold is gone. A maker run within a call answers nothing (`()`), so it
/// keeps no copy past its `make`.
pub unsafe trait MakeLinks<C> {
    /// The links made.
    type Links;
    /// Why they could not be made, which refuses the open.
    type Refused;

    /// The links of the session, their timers reading `clock`.
    fn make(self, clock: &C) -> Result<Self::Links, Self::Refused>;
}

/// The time a session's links are made on: the program's time base its open hands, or the host's
/// clock where it hands none, and what makes the links over that clock. Nothing is made of it
/// until the engine is assembled ([`Session::assemble_timed`]), whose argument the links are made
/// as, or a scout's window is run ([`Self::within_call`]).
pub struct TimedLinks<'t, H, M> {
    /// The program's time base, or `None` for a session on the host's clock.
    pub time_base: Option<&'t TimeBaseHold>,
    /// The host's clock, which a session handed no time base reads.
    pub host: H,
    /// What makes the links over the session's clock.
    pub links: M,
}

/// The clock of a session handed `time_base`, or `host` where it was handed none: the one place a
/// clock on a program's time base is made.
///
/// # Safety
///
/// As `TimeBaseClock::of`: the clock and every copy of it are read only while a hold of the time
/// base stands.
#[cfg(feature = "time-base")]
#[inline]
unsafe fn clock_of<H>(time_base: Option<&TimeBaseHold>, host: H) -> SessionClock<H> {
    // SAFETY: the caller's.
    unsafe { crate::time_base::TimeBaseClock::of(time_base, host) }
}

/// The host's clock: a build without `time-base` is handed no time base.
///
/// # Safety
///
/// None beyond the build with `time-base`'s, whose text the callers share.
#[cfg(not(feature = "time-base"))]
#[inline]
unsafe fn clock_of<H>(time_base: Option<&TimeBaseHold>, host: H) -> SessionClock<H> {
    if let Some(none) = time_base {
        match *none {}
    }
    host
}

impl<H, M> TimedLinks<'_, H, M>
where
    M: MakeLinks<SessionClock<H>, Links = ()>,
{
    /// Run the maker over the session's clock within this call, as a scout's window runs: no word
    /// is set aside, as the borrow of the time base holds it for the call.
    // Inlined into its one caller per ABI, a body of its own would only hand its arguments on.
    #[inline(always)]
    pub fn within_call(self) -> Result<(), M::Refused> {
        let TimedLinks {
            time_base,
            host,
            links,
        } = self;
        // SAFETY: the time base is borrowed for this call, and the maker answers nothing that
        // could keep the clock and keeps no copy past its `make` (`MakeLinks`).
        let clock = unsafe { clock_of(time_base, host) };
        links.make(&clock)
    }
}

impl<L, H, Abi> Session<L, SessionClock<H>, Abi>
where
    L: CoopLinks + 'static,
    SessionClock<H>: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// [`Self::assemble`] on the session's `time`: the word's room set aside first, so a heap that
    /// refuses it refuses the open before a link is made, then the clock, then the links, made as
    /// the assembly's argument itself, and the config given the word. The one way a session of
    /// any C ABI is assembled.
    ///
    /// `Err` is the maker's refusal of the links. `Ok` is the engine's answer, as
    /// [`Self::assemble`] gives it, with a heap that refuses the word's room answered as
    /// [`OpenError::HeapRefused`]: an ABI reads the engine's answer where it read it before.
    // Inlined into its one caller per ABI: a body of its own would only hand its arguments on, a
    // copy of the open's input among them.
    #[inline(always)]
    pub fn assemble_timed<M, S: RegionSet + ?Sized>(
        time: TimedLinks<'_, H, M>,
        entropy: <L as LinksEntropy>::Source,
        input: OpenInput<'_>,
        policy: SessionPolicy,
        key_ids: OpenKeyIds,
        storage: OpenStorage<S>,
    ) -> Result<Result<EngineHold<Self>, OpenError>, M::Refused>
    where
        M: MakeLinks<SessionClock<H>, Links = L>,
    {
        let TimedLinks {
            time_base,
            host,
            links,
        } = time;
        // The word goes into the config the ABI built; a build without `time-base` has none to give.
        #[cfg(feature = "time-base")]
        let mut input = input;
        #[cfg(feature = "time-base")]
        match crate::time_base::clock_moves(time_base) {
            Ok(moves) => input.config.clock_moves = moves,
            Err(_) => return Ok(Err(OpenError::HeapRefused)),
        }
        // SAFETY: the clock goes to the links the maker makes, which keep it there alone
        // (`MakeLinks`), and with them to the engine assembled here, whose config holds the word of
        // the same time base, which keeps the contract (`TimeBaseClock::of`). A refusal drops them
        // within this call, while the caller's borrow of the time base holds it.
        let clock = unsafe { clock_of(time_base, host) };
        Ok(Self::assemble(
            // Made as the argument itself, never a value of this frame that is read and then
            // handed on: a value read once is copied where it is handed on by value.
            links.make(&clock)?,
            clock,
            entropy,
            input,
            policy,
            key_ids,
            storage,
        ))
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A host clock that reads one time, so a read of it is told from a read of the program's.
    #[derive(Clone, Copy)]
    struct Host(u64);

    impl ClockSource for Host {
        fn now_us(&self) -> u64 {
            self.0
        }
    }

    /// A window that writes the time it reads into `read`, or is refused with `refuse` where it
    /// is set.
    struct Window<'a> {
        read: &'a Cell<Option<u64>>,
        refuse: bool,
    }

    // SAFETY: the clock is read within `make` alone, and nothing is answered.
    unsafe impl<C: ClockSource> MakeLinks<C> for Window<'_> {
        type Links = ();
        type Refused = &'static str;

        fn make(self, clock: &C) -> Result<(), &'static str> {
            if self.refuse {
                return Err("refused");
            }
            self.read.set(Some(clock.now_us()));
            Ok(())
        }
    }

    /// A window given no time base runs on the host's clock, and one that is refused answers its
    /// reason. Turned red by a clock other than the host's handed the window, or a refusal lost.
    #[test]
    fn a_window_given_no_time_base_runs_on_the_hosts_clock() {
        let read = Cell::new(None);
        let time = TimedLinks {
            time_base: None,
            host: Host(5),
            links: Window {
                read: &read,
                refuse: false,
            },
        };
        assert_eq!(time.within_call(), Ok(()));
        assert_eq!(read.get(), Some(5), "the window read the host's clock");
        let refused = TimedLinks {
            time_base: None,
            host: Host(5),
            links: Window {
                read: &read,
                refuse: true,
            },
        };
        assert_eq!(refused.within_call(), Err("refused"));
    }

    /// A window on a time base runs on the program's time, not the host's. Turned red by a window
    /// handed the host's clock where the program hands a time base.
    #[cfg(feature = "time-base")]
    #[test]
    fn a_window_on_a_time_base_runs_on_the_programs_time() {
        use core::ffi::c_void;
        use std::sync::atomic::{AtomicU64, Ordering};

        unsafe extern "C" fn now(context: *mut c_void) -> u64 {
            // SAFETY: the test's own time, alive for the test.
            unsafe { (*(context as *const AtomicU64)).load(Ordering::SeqCst) }
        }
        let now_ns = AtomicU64::new(4_000_000);
        let context = &now_ns as *const AtomicU64 as *mut c_void;
        // SAFETY: `now_ns` outlives every hold of the time base.
        let time_base = unsafe { wz_node_time::time_base::over_calls(context, now, None) };
        let read = Cell::new(None);
        let time = TimedLinks {
            time_base: Some(&time_base),
            host: Host(5),
            links: Window {
                read: &read,
                refuse: false,
            },
        };
        assert_eq!(time.within_call(), Ok(()));
        assert_eq!(
            read.get(),
            Some(4_000),
            "the window read the program's time"
        );
    }
}
