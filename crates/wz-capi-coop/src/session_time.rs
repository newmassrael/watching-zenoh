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
use crate::{
    ClockSource, CoopLinks, EngineHold, LinksAt, OpenError, OpenKeyIds, Prepared, Session,
};
use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::session_drive::LinksShape;
use wz_runtime_coop::session_runtime::LinksEntropy;
use wz_session_core::placed::{ValuePlace, ValueWritten};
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
pub type TimeBaseHold = core::convert::Infallible;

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

    /// Every part of the links that may be refused, made over `clock` and written whole at
    /// `place`, where the caller keeps them until the links are made of them: `Ok` once they lie
    /// there, and `Err` with nothing written.
    fn parts(self, clock: &C, place: &mut MaybeUninit<Self::Parts>) -> Result<(), Self::Refused>;

    /// Write the links of `parts` at `place`, their timers reading `clock`. The parts are read
    /// where they lie, so what goes from them to the links goes there in one copy, and the ones no
    /// link takes are let go of here.
    fn links(parts: ValueWritten<'_, Self::Parts>, clock: &C, place: &mut MaybeUninit<Self::Links>);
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

/// The parts of a session's links where the caller keeps them (`TimedLinks::clocked`), owned by
/// this value, which the engine's assembly makes the links of where it keeps them ([`LinksAt`])
/// with the maker `M`: handed on as a reference, so no frame holds a copy of them, and let go of
/// where they lie if no links are made of them.
struct PartsAt<'p, C, M: MakeLinks<C>> {
    at: ValueWritten<'p, M::Parts>,
    maker: PhantomData<fn(&C) -> M>,
}

impl<C, M: MakeLinks<C>> PartsAt<'_, C, M> {
    /// The links of the parts, written at `place` over `clock`: the parts go to them and are let
    /// go of by nothing here.
    #[inline(always)]
    fn into_links(self, clock: &C, place: &mut MaybeUninit<M::Links>) {
        M::links(self.at, clock, place);
    }
}

// SAFETY: the maker writes the links whole at their place (`MakeLinks::links`), and the parts
// answer the shape of the links they make (`LinksOf`).
unsafe impl<C, M: MakeLinks<C>> LinksAt<M::Links, C> for PartsAt<'_, C, M>
where
    M::Parts: LinksOf<M::Links>,
{
    fn shape(&self) -> LinksShape {
        self.at.shape()
    }

    // Inlined into the lend, its one caller, so the links are written at their place.
    #[inline(always)]
    fn make_at(self, clock: &C, place: &mut MaybeUninit<M::Links>) {
        self.into_links(clock, place);
    }
}

/// The parts of a session's links and the time base their clock reads, whose word the engine's
/// assembly asks of them ([`LinksAt::word`]) where it makes the session's watch.
#[cfg(feature = "time-base")]
struct TimedParts<'p, 't, C, M: MakeLinks<C>> {
    parts: PartsAt<'p, C, M>,
    word: Option<&'t TimeBaseHold>,
}

// SAFETY: the parts' own, whose links these are.
#[cfg(feature = "time-base")]
unsafe impl<C, M: MakeLinks<C>> LinksAt<M::Links, C> for TimedParts<'_, '_, C, M>
where
    M::Parts: LinksOf<M::Links>,
{
    fn shape(&self) -> LinksShape {
        self.parts.shape()
    }

    #[inline(always)]
    fn make_at(self, clock: &C, place: &mut MaybeUninit<M::Links>) {
        self.parts.make_at(clock, place);
    }

    fn word(&self) -> Option<crate::ClockMovesWord> {
        crate::time_base::clock_moves(self.word)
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

/// A session's clock and the parts of its links made over it, where the caller keeps them, which
/// the engine's assembly is handed ([`Session::assemble_timed`]). It borrows the time base, which
/// holds the clock until then.
pub struct Clocked<'p, 't, H, M: MakeLinks<SessionClock<H>>> {
    time_base: Option<&'t TimeBaseHold>,
    clock: SessionClock<H>,
    parts: PartsAt<'p, SessionClock<H>, M>,
}

impl<'p, 't, H, M: MakeLinks<SessionClock<H>>> Clocked<'p, 't, H, M>
where
    M::Parts: LinksOf<M::Links>,
{
    /// What the engine makes the links of, and their clock. The word goes with the links, whose
    /// clock reads it, rather than into the input's config: setting a field of the input here would
    /// move it into a frame of its own. A build without `time-base` has none to give.
    #[inline(always)]
    fn handed(
        self,
    ) -> (
        impl LinksAt<M::Links, SessionClock<H>> + use<'p, 't, H, M>,
        SessionClock<H>,
    ) {
        let Clocked {
            time_base,
            clock,
            parts,
        } = self;
        #[cfg(feature = "time-base")]
        let parts = TimedParts {
            parts,
            word: time_base,
        };
        #[cfg(not(feature = "time-base"))]
        let _ = time_base;
        (parts, clock)
    }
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
    /// The session's clock and the parts of its links made over it, written at `parts`, where the
    /// caller keeps them until the assembly makes the links of them; `Err` where the maker refused
    /// a part.
    // Inlined into each caller, as each of its steps is: a body of its own would hand its values
    // on through its answer.
    #[inline(always)]
    pub fn clocked<'p>(
        self,
        parts: &'p mut MaybeUninit<M::Parts>,
    ) -> Result<Clocked<'p, 't, H, M>, M::Refused> {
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
        links.parts(&clock, parts)?;
        Ok(Clocked {
            time_base,
            clock,
            parts: PartsAt {
                // SAFETY: `MakeLinks::parts` answered `Ok`, so the parts lie whole at their place.
                at: unsafe { ValuePlace::new(parts).write_with(|_| {}) },
                maker: PhantomData,
            },
        })
    }

    /// Run the maker over the session's clock within this call, as a scout's window runs: no word
    /// is set aside, as the borrow of the time base holds it for the call.
    #[inline(always)]
    pub fn within_call(self) -> Result<(), M::Refused>
    where
        M: MakeLinks<SessionClock<H>, Links = ()>,
    {
        let mut place = MaybeUninit::uninit();
        let Clocked { clock, parts, .. } = self.clocked(&mut place)?;
        parts.into_links(&clock, &mut MaybeUninit::uninit());
        Ok(())
    }
}

impl<L, H, Abi> Session<L, SessionClock<H>, Abi>
where
    L: CoopLinks + 'static,
    SessionClock<H>: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// [`Self::assemble_at`] on the session's `clocked` time: the links made of their parts where
    /// the engine keeps them, and the time base's word handed beside the input, which the open's
    /// frames hand on where it lies. The answer is the engine's own.
    // Inlined into its one caller per ABI, as `Self::prepare_timed` is: a body of its own would only
    // hand its arguments on.
    #[inline(always)]
    pub fn assemble_timed<M, S: RegionSet + ?Sized>(
        clocked: Clocked<'_, '_, H, M>,
        entropy: <L as LinksEntropy>::Source,
        input: ValueWritten<'_, OpenInput<'_>>,
        policy: &SessionPolicy,
        key_ids: OpenKeyIds,
        storage: OpenStorage<S>,
    ) -> Result<EngineHold<Self>, OpenError>
    where
        M: MakeLinks<SessionClock<H>, Links = L>,
        M::Parts: LinksOf<L>,
    {
        let (parts, clock) = clocked.handed();
        Self::assemble_at(parts, clock, entropy, input, policy, key_ids, storage)
    }

    /// [`Self::prepare_at`] on the session's `clocked` time, for an ABI that keeps the session it
    /// prepared where the program holds it, and builds it there.
    #[inline(always)]
    pub fn prepare_timed<M, S: RegionSet + ?Sized>(
        clocked: Clocked<'_, '_, H, M>,
        entropy: <L as LinksEntropy>::Source,
        input: ValueWritten<'_, OpenInput<'_>>,
        policy: &SessionPolicy,
        key_ids: OpenKeyIds,
        storage: OpenStorage<S>,
    ) -> Result<Prepared<L, SessionClock<H>, Abi>, OpenError>
    where
        M: MakeLinks<SessionClock<H>, Links = L>,
        M::Parts: LinksOf<L>,
    {
        let (parts, clock) = clocked.handed();
        Self::prepare_at(parts, clock, entropy, input, policy, key_ids, storage)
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

        fn parts(self, _clock: &C, place: &mut MaybeUninit<Self>) -> Result<(), &'static str> {
            if self.refuse {
                return Err("refused");
            }
            place.write(self);
            Ok(())
        }

        fn links(parts: ValueWritten<'_, Self>, clock: &C, _place: &mut MaybeUninit<()>) {
            parts.read.set(Some(clock.now_us()));
        }
    }

    /// Parts that count their drops in `dropped`, which their links take whole: made into links,
    /// they are let go of by nothing of the assembly's.
    struct Counted<'a> {
        dropped: &'a Cell<u32>,
    }

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.dropped.set(self.dropped.get() + 1);
        }
    }

    // SAFETY: the clock is read by nothing, and nothing is answered.
    unsafe impl<C: ClockSource> MakeLinks<C> for Counted<'_> {
        type Parts = Self;
        type Links = ();
        type Refused = &'static str;

        fn parts(self, _clock: &C, place: &mut MaybeUninit<Self>) -> Result<(), &'static str> {
            place.write(self);
            Ok(())
        }

        fn links(parts: ValueWritten<'_, Self>, _clock: &C, _place: &mut MaybeUninit<()>) {
            parts.keep();
        }
    }

    // The test's parts make no links whose shape a plan reads.
    impl LinksOf<()> for Counted<'_> {
        fn shape(&self) -> LinksShape {
            unreachable!("no plan reads the test's parts")
        }
    }

    /// The parts a timed assembly hands the engine answer the word of the time base their clock
    /// reads, a hold of its own, and parts on the host's clock none: the engine makes the
    /// session's watch of it (`Session::prepare_over`), as the config the ABI built holds
    /// none. Turned red by `TimedParts::word` answering none, or by the parts handed no word.
    #[cfg(feature = "time-base")]
    #[test]
    fn timed_parts_answer_the_word_of_their_time_base() {
        unsafe extern "C" fn now(_context: *mut core::ffi::c_void) -> u64 {
            7
        }
        // SAFETY: the time base reads no context, and its storage is never taken back.
        let time_base = unsafe {
            wz_node_time::time_base::over_calls(
                Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
                core::ptr::null_mut(),
                now,
                None,
            )
        }
        .expect("a storage of its own");
        let dropped = Cell::new(0);
        let mut place = MaybeUninit::uninit();
        let Clocked {
            time_base: on,
            parts,
            ..
        } = TimedLinks {
            time_base: Some(&time_base),
            host: Host(5),
            links: Counted { dropped: &dropped },
        }
        .clocked(&mut place)
        .expect("parts that are never refused");
        let timed = TimedParts { parts, word: on };
        assert!(
            LinksAt::<(), _>::word(&timed).is_some(),
            "the parts answer their time base's word"
        );
        drop(timed);
        let mut place = MaybeUninit::uninit();
        let Clocked {
            time_base: on,
            parts,
            ..
        } = TimedLinks {
            time_base: None,
            host: Host(5),
            links: Counted { dropped: &dropped },
        }
        .clocked(&mut place)
        .expect("parts that are never refused");
        assert!(on.is_none(), "CONTROL: a session on the host's clock");
        let timed = TimedParts { parts, word: on };
        assert!(
            LinksAt::<(), _>::word(&timed).is_none(),
            "parts on the host's clock answer no word"
        );
    }

    /// Parts made where the caller keeps them are let go of there once when no links are made of
    /// them, and not at all by the assembly when links are, which take them. Turned red by parts
    /// left whole when their holder goes, or dropped beside the links made of them.
    #[test]
    fn parts_are_let_go_of_where_they_lie_unless_links_take_them() {
        let dropped = Cell::new(0);
        let mut place = MaybeUninit::uninit();
        let clocked = TimedLinks {
            time_base: None,
            host: Host(5),
            links: Counted { dropped: &dropped },
        }
        .clocked(&mut place)
        .expect("parts that are never refused");
        assert_eq!(
            dropped.get(),
            0,
            "CONTROL: the parts lie whole at their place"
        );
        drop(clocked);
        assert_eq!(dropped.get(), 1, "let go of where they lie, once");
        let made = TimedLinks {
            time_base: None,
            host: Host(5),
            links: Counted { dropped: &dropped },
        };
        assert_eq!(made.within_call(), Ok(()));
        assert_eq!(dropped.get(), 1, "the links took the parts whole");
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
