// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's time, made once for every C ABI over this engine: the clock every timer of the
//! session reads, the program's word that it moved (`time-base`), and the links made over that
//! clock where the one engine the open assembles of them keeps them
//! ([`Session::assemble_timed`]). A scout's window, which lives no longer than its call, runs on
//! the same clock ([`TimedLinks::within_call`]).
//!
//! A clock on the program's time base reads it through a reference that holds nothing
//! ([`crate::time_base::TimeBaseClock`]): the session's hold of the time base is the watch of its
//! word, which its engine lets go of after every other part of its state. So the clock
//! and every copy of it must go where the word goes, and nowhere else: the clock is made here, kept
//! here, handed to the links that [`MakeLinks`] makes and to the engine with the word, and read back
//! by nothing outside the engine, whose scouting starts on it (`scout::scouted::start_on_session_clock`).

use core::marker::PhantomData;
use core::mem::MaybeUninit;

use crate::arena::{OpenStorage, RegionSet};
use crate::open_source::OpenInput;
use crate::{ClockSource, CoopLinks, EngineHold, LinksAt, OpenError, OpenKeyIds, Session};
use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::session_drive::LinksShape;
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

/// What makes the links of a session over the clock its timers read, in two steps: every part of
/// them that may be refused first ([`Self::parts`]), then the links of those parts, which nothing
/// refuses ([`Self::links`]), written where the engine keeps them and never a value handed on.
/// Each ABI's own links, or a scout's window, which runs within its call
/// ([`TimedLinks::within_call`]).
///
/// # Safety
///
/// [`Self::parts`] and [`Self::links`] keep the clock they are handed, and every copy of it, in the
/// parts and the links they answer alone: the parts go to [`Self::links`] and the links to the
/// engine that holds the session's word, and a copy kept anywhere else could read a time base whose
/// last hold is gone. A maker run within a call answers nothing (`()`), so it keeps no copy past
/// its call. [`Self::links`] writes the links whole at the place it is handed.
pub unsafe trait MakeLinks<C> {
    /// What the links are made of once every part of them that may be refused is made: the maker
    /// itself where nothing of them is refused, the links themselves where a refusal may fall among
    /// them.
    type Parts;
    /// The links made.
    type Links;
    /// Why a part could not be made, which refuses the open.
    type Refused;

    /// Every part of the links that may be refused, made over `clock`.
    fn parts(self, clock: &C) -> Result<Self::Parts, Self::Refused>;

    /// Write the links of `parts` at `place`, their timers reading `clock`.
    fn links(parts: Self::Parts, clock: &C, place: &mut MaybeUninit<Self::Links>);
}

/// What an open's plan reads of the links a maker's parts make before they are made
/// ([`Session::assemble_timed`]): the links' own shape where the parts are the links.
pub trait LinksOf<L> {
    /// The shape of the links these parts make.
    fn shape(&self) -> LinksShape;
}

impl<L: CoopLinks> LinksOf<L> for L {
    fn shape(&self) -> LinksShape {
        LinksShape::of::<_, crate::LinkCount>(self)
    }
}

/// The parts of a session's links, which the engine's assembly makes the links of where it keeps
/// them ([`LinksAt`]) with the maker `M`.
struct TimedParts<C, M: MakeLinks<C>> {
    parts: M::Parts,
    maker: PhantomData<fn(&C) -> M>,
}

// SAFETY: the maker writes the links whole at their place (`MakeLinks::links`), and the parts
// answer the shape of the links they make (`LinksOf`).
unsafe impl<C, M: MakeLinks<C>> LinksAt<M::Links, C> for TimedParts<C, M>
where
    M::Parts: LinksOf<M::Links>,
{
    fn shape(&self) -> LinksShape {
        self.parts.shape()
    }

    // Inlined into the lend, its one caller, so the links are written at their place.
    #[inline(always)]
    fn make_at(self, clock: &C, place: &mut MaybeUninit<M::Links>) {
        M::links(self.parts, clock, place);
    }
}

/// The time a session's links are made on: the program's time base its open hands, or the host's
/// clock where it hands none, and what makes the links over that clock. Nothing is made of it
/// until its clock is ([`Self::clocked`]), for the engine's assembly
/// ([`Session::assemble_timed`]) or a scout's window ([`Self::within_call`]).
pub struct TimedLinks<'t, H, M> {
    /// The program's time base, or `None` for a session on the host's clock.
    pub time_base: Option<&'t TimeBaseHold>,
    /// The host's clock, which a session handed no time base reads.
    pub host: H,
    /// What makes the links over the session's clock.
    pub links: M,
}

/// A session's clock and the parts of its links made over it, which the engine's assembly is
/// handed ([`Session::assemble_timed`]). It borrows the time base, which holds the clock until then.
pub struct Clocked<'t, H, M: MakeLinks<SessionClock<H>>> {
    time_base: Option<&'t TimeBaseHold>,
    clock: SessionClock<H>,
    parts: M::Parts,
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

impl<'t, H, M> TimedLinks<'t, H, M>
where
    M: MakeLinks<SessionClock<H>>,
{
    /// The session's clock and the parts of its links made over it; `Err` where the maker refused
    /// a part.
    // Inlined into each caller, as each of its steps is: a body of its own would hand its values
    // on through its answer.
    #[inline(always)]
    pub fn clocked(self) -> Result<Clocked<'t, H, M>, M::Refused> {
        let TimedLinks {
            time_base,
            host,
            links,
        } = self;
        // SAFETY: the clock and its copies stay in the `Clocked` answered, which borrows the time
        // base, and go from it to the links the maker makes (`MakeLinks`) and with them to the
        // engine that holds the word of the same time base (`Session::assemble_timed`), or to a
        // window's call, which keeps none past it (`Self::within_call`). A refusal drops them here.
        let clock = unsafe { clock_of(time_base, host) };
        let parts = links.parts(&clock)?;
        Ok(Clocked {
            time_base,
            clock,
            parts,
        })
    }

    /// Run the maker over the session's clock within this call, as a scout's window runs: no word
    /// is set aside, as the borrow of the time base holds it for the call.
    #[inline(always)]
    pub fn within_call(self) -> Result<(), M::Refused>
    where
        M: MakeLinks<SessionClock<H>, Links = ()>,
    {
        let Clocked { clock, parts, .. } = self.clocked()?;
        M::links(parts, &clock, &mut MaybeUninit::uninit());
        Ok(())
    }
}

/// The word of the session's time base, `time_base`, given to the config of its `input`, the
/// one the ABI built, where it lies.
#[cfg(feature = "time-base")]
#[inline(always)]
fn give_word(input: &mut OpenInput<'_>, time_base: Option<&TimeBaseHold>) {
    input.config.clock_moves = crate::time_base::clock_moves(time_base);
}

/// A build without `time-base` has no word to give.
#[cfg(not(feature = "time-base"))]
#[inline(always)]
fn give_word(_input: &mut OpenInput<'_>, _time_base: Option<&TimeBaseHold>) {}

impl<L, H, Abi> Session<L, SessionClock<H>, Abi>
where
    L: CoopLinks + 'static,
    SessionClock<H>: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// [`Self::assemble_at`] on the session's `clocked` time: the links made of their parts where
    /// the engine keeps them, and the config given the word. The one way a session of any C ABI is
    /// assembled; the answer is the engine's own.
    // Inlined into its one caller per ABI: a body of its own would only hand its arguments on, a
    // copy of the open's input among them. The input comes first, so a caller that builds it in
    // its argument builds it before the clock and the links' parts, which are then made beside
    // it alone rather than held while it is built.
    // The input is written where it was handed, never bound anew: a new binding is a second
    // place of it in the caller's frame, which the copy into it fills.
    #[inline(always)]
    pub fn assemble_timed<M, S: RegionSet + ?Sized>(
        mut input: OpenInput<'_>,
        clocked: Clocked<'_, H, M>,
        entropy: <L as LinksEntropy>::Source,
        policy: SessionPolicy,
        key_ids: OpenKeyIds,
        storage: OpenStorage<S>,
    ) -> Result<EngineHold<Self>, OpenError>
    where
        M: MakeLinks<SessionClock<H>, Links = L>,
        M::Parts: LinksOf<L>,
    {
        let Clocked {
            time_base,
            clock,
            parts,
        } = clocked;
        give_word(&mut input, time_base);
        Self::assemble_at(
            TimedParts::<SessionClock<H>, M> {
                parts,
                maker: PhantomData,
            },
            clock,
            entropy,
            input,
            policy,
            key_ids,
            storage,
        )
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

    // SAFETY: the clock is read within `links` alone, and nothing is answered.
    unsafe impl<C: ClockSource> MakeLinks<C> for Window<'_> {
        type Parts = Self;
        type Links = ();
        type Refused = &'static str;

        fn parts(self, _clock: &C) -> Result<Self, &'static str> {
            if self.refuse {
                return Err("refused");
            }
            Ok(self)
        }

        fn links(parts: Self, clock: &C, _place: &mut MaybeUninit<()>) {
            parts.read.set(Some(clock.now_us()));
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
        // SAFETY: `now_ns` outlives every hold of the time base, whose storage is never taken
        // back.
        let time_base = unsafe {
            wz_node_time::time_base::over_calls(
                Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
                context,
                now,
                None,
            )
        }
        .expect("a storage of its own");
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
