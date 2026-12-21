// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's time, made once for every C ABI over this engine: the clock every timer of the
//! session reads, the program's word that it moved (`time-base`), and the links made over that
//! clock, which go to the one engine the open assembles of them ([`Session::assemble_timed`]).
//!
//! A clock on the program's time base reads it through a reference that holds nothing
//! ([`crate::time_base::TimeBaseClock`]): the session's hold of the time base is the room its word
//! is watched from, which its engine lets go of after every other part of its state. So the clock
//! and every copy of it must go where the word goes, and nowhere else: the clock is made here, kept
//! here, handed to the links that [`MakeLinks`] makes and to the engine with the word, and read back
//! by nothing outside the engine, whose scouting starts on it (`scout::scouted::start_on_session_clock`).

use crate::arena::{OpenStorage, RegionSet};
use crate::open_source::OpenInput;
use crate::{ClockMovesWord, ClockSource, CoopLinks, EngineHold, OpenError, OpenKeyIds, Session};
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

/// The program's time base a session's open is handed ([`ClockedLinks::of`]).
#[cfg(feature = "time-base")]
pub type TimeBaseHold = wz_node_time::time_base::TimeBaseHold;
/// What [`ClockedLinks::of`] is handed in a build without `time-base`: no program supplies a time
/// base, so the type has no value and an open hands `None`, the same text in either build.
#[cfg(not(feature = "time-base"))]
pub enum TimeBaseHold {}

/// What makes the links of a session over the clock its timers read: each ABI's own links.
///
/// # Safety
///
/// [`Self::make`] keeps the clock it is handed, and every copy of it, in the links it answers alone:
/// those go to the engine that holds the session's word, and a copy kept anywhere else could read
/// a time base whose last hold is gone.
pub unsafe trait MakeLinks<C> {
    /// The links made.
    type Links;
    /// Why they could not be made, which refuses the open.
    type Refused;

    /// The links of the session, their timers reading `clock`.
    fn make(self, clock: &C) -> Result<Self::Links, Self::Refused>;
}

/// Why a session's time was not made, which refuses its open.
#[derive(Debug)]
pub enum TimeRefused<E> {
    /// The heap refused the room the open sets aside in the time base for the program's word.
    Room,
    /// The links were refused, for the reason their maker gives.
    Links(E),
}

/// A session's links, the clock they and the session read, and the program's word that it moved,
/// made of one time base, for the engine [`Session::assemble_timed`] opens with them. The fields
/// drop in their order, the word last: the links' copies of the clock go before the hold their
/// time base is read through.
pub struct ClockedLinks<L, H> {
    links: L,
    clock: SessionClock<H>,
    moves: Option<ClockMovesWord>,
}

impl<L, H> ClockedLinks<L, H> {
    /// The time of a session on `time_base`, or on `host` when its open hands none, and its links
    /// as `make` makes them over its clock. The word's room is set aside first: a heap that
    /// refuses it refuses the open before a link is made.
    pub fn of<M>(
        time_base: Option<&TimeBaseHold>,
        host: H,
        make: M,
    ) -> Result<Self, TimeRefused<M::Refused>>
    where
        M: MakeLinks<SessionClock<H>, Links = L>,
    {
        #[cfg(feature = "time-base")]
        let moves = crate::time_base::clock_moves(time_base).map_err(|_| TimeRefused::Room)?;
        #[cfg(not(feature = "time-base"))]
        let moves = time_base.map(|none| match *none {});
        // SAFETY: the clock is kept in this value, handed to the links `make` makes, which keep it
        // there alone (`MakeLinks`), and with them to the engine `assemble_timed` opens with the word
        // of the same time base, which keeps the contract (`TimeBaseClock::of`).
        #[cfg(feature = "time-base")]
        let clock = unsafe { crate::time_base::TimeBaseClock::of(time_base, host) };
        #[cfg(not(feature = "time-base"))]
        let clock = host;
        let links = make.make(&clock).map_err(TimeRefused::Links)?;
        Ok(Self {
            links,
            clock,
            moves,
        })
    }
}

impl<L, H, Abi> Session<L, SessionClock<H>, Abi>
where
    L: CoopLinks + 'static,
    SessionClock<H>: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// [`Self::assemble`] of the links and the clock of `time`, the session's config given the word
    /// of the time base they read: the one way a session on a time base is assembled.
    #[inline]
    pub fn assemble_timed<S: RegionSet + ?Sized>(
        time: ClockedLinks<L, H>,
        entropy: <L as LinksEntropy>::Source,
        mut input: OpenInput<'_>,
        policy: SessionPolicy,
        key_ids: OpenKeyIds,
        storage: OpenStorage<S>,
    ) -> Result<EngineHold<Self>, OpenError> {
        let ClockedLinks {
            links,
            clock,
            moves,
        } = time;
        input.config.clock_moves = moves;
        Self::assemble(links, clock, entropy, input, policy, key_ids, storage)
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use core::cell::Cell;
    use std::rc::Rc;

    /// A host clock that reads one time, so a read of it is told from a read of the program's.
    #[derive(Clone, Copy)]
    struct Host(u64);

    impl ClockSource for Host {
        fn now_us(&self) -> u64 {
            self.0
        }
    }

    /// Links that keep a copy of the clock they are made over and read it as they drop, into
    /// `dropped`; refused with `refuse` where it is set.
    struct Kept<C: ClockSource> {
        clock: C,
        dropped: Rc<Cell<Option<u64>>>,
    }

    impl<C: ClockSource> Drop for Kept<C> {
        fn drop(&mut self) {
            self.dropped.set(Some(self.clock.now_us()));
        }
    }

    struct Make {
        dropped: Rc<Cell<Option<u64>>>,
        refuse: bool,
    }

    // SAFETY: the clock's copy is kept in the links answered alone.
    unsafe impl<C: ClockSource + Clone> MakeLinks<C> for Make {
        type Links = Kept<C>;
        type Refused = &'static str;

        fn make(self, clock: &C) -> Result<Kept<C>, &'static str> {
            if self.refuse {
                return Err("refused");
            }
            Ok(Kept {
                clock: clock.clone(),
                dropped: self.dropped,
            })
        }
    }

    fn make(refuse: bool) -> (Make, Rc<Cell<Option<u64>>>) {
        let dropped = Rc::new(Cell::new(None));
        (
            Make {
                dropped: Rc::clone(&dropped),
                refuse,
            },
            dropped,
        )
    }

    /// A session given no time base runs on the host's clock, its links made over it, and waits
    /// for no word; links that are refused refuse the time with their reason. Turned red by a
    /// clock other than the host's handed the links, or a word made for a session on the host's
    /// clock.
    #[test]
    fn a_session_given_no_time_base_runs_its_links_on_the_hosts_clock() {
        let (links, dropped) = make(false);
        let time = ClockedLinks::of(None, Host(5), links).expect("the links are made");
        assert_eq!(
            time.links.clock.now_us(),
            5,
            "the links read the host's clock"
        );
        assert_eq!(time.clock.now_us(), 5);
        assert!(time.moves.is_none(), "the host's clock moves by itself");
        drop(time);
        assert_eq!(dropped.get(), Some(5));
        let (refused, _) = make(true);
        assert!(matches!(
            ClockedLinks::<Kept<SessionClock<Host>>, Host>::of(None, Host(5), refused,),
            Err(TimeRefused::Links("refused"))
        ));
    }

    /// A session on a time base runs its links on the program's time and holds the program's
    /// word, whose room is the last hold of the time base: the links read the program's time as
    /// they drop, after the program's own hold went. Turned red by links handed the host's clock,
    /// a time with no word, or a word that drops before the links' copies of the clock.
    #[cfg(feature = "time-base")]
    #[test]
    fn a_session_on_a_time_base_drops_its_links_before_its_word() {
        use core::ffi::c_void;
        use std::sync::atomic::{AtomicU64, Ordering};

        unsafe extern "C" fn read(context: *mut c_void) -> u64 {
            // SAFETY: the test's own time, alive for the test.
            unsafe { (*(context as *const AtomicU64)).load(Ordering::SeqCst) }
        }
        let now_ns = AtomicU64::new(4_000_000);
        let context = &now_ns as *const AtomicU64 as *mut c_void;
        // SAFETY: `now_ns` outlives every hold of the time base.
        let time_base = unsafe { wz_node_time::time_base::over_calls(context, read, None) };
        let (links, dropped) = make(false);
        let time = ClockedLinks::of(Some(&time_base), Host(5), links).expect("the links are made");
        assert_eq!(
            time.links.clock.now_us(),
            4_000,
            "the links read the program's time"
        );
        assert!(
            time.moves.is_some(),
            "a session on a time base waits for its word"
        );
        drop(time_base);
        drop(time);
        assert_eq!(
            dropped.get(),
            Some(4_000),
            "the links read the time base while the word still held it"
        );
    }
}
