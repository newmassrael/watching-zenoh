// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A subscriber whose callbacks share one machine (an advanced subscriber's ordering of its
//! sources), held by the engine as a column of the subscriber's row ([`Column`]): every way into
//! the machine ([`Entry`]: a sample of its subscription or of a side subscription, a liveliness
//! token, a reply or the end of one of its gets, a run of one of its jobs) is walked by the engine
//! under the lock its deliveries to the row are serialized by (the session's lock on the
//! cooperative engine, the row's own elsewhere), so the machine keeps no lock of its own. What the
//! walk hands the program, the holes it reports and the gets it asks are staged ([`Staged`]), and
//! the engine makes them after that lock in the order staged, so a callback that calls its own
//! session runs with no lock of it held and the samples keep their order across every entry.

use core::ffi::c_void;
use core::ptr::NonNull;

#[cfg(feature = "liveliness")]
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::reply_sink::ReplyView;
use wz_session_core::sample::EntityGlobalId;
use wz_session_core::sink::SampleRef;

/// A side subscription of a subscriber whose samples its machine reads, apart from its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The publishers' heartbeats.
    Heartbeat,
    /// The publishers' liveliness, which detects a late one.
    LatePublishers,
}

/// A periodic job of a subscriber's machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    /// The periodic ask of each source for what followed its last sample.
    Periodic,
    /// The sweep of the sources nobody heard from.
    Retention,
}

/// One way into a subscriber's machine, which the engine walks the column with.
pub enum Entry<'a> {
    /// A sample of the subscriber's own subscription, lent where it lies.
    Sample(&'a SampleRef<'a>),
    /// A sample of one of its side subscriptions.
    Side(Side, &'a SampleRef<'a>),
    /// A liveliness token of the publishers it detects, told as it comes or goes.
    #[cfg(feature = "liveliness")]
    Token(&'a LivelinessSample<'a>),
    /// A reply of one of its gets, the get named by the tag it was asked with.
    Reply {
        /// The get's tag ([`Ask::tag`]).
        tag: u64,
        /// The reply, lent where it lies.
        reply: &'a dyn ReplyView,
    },
    /// The end of one of its gets, the get named by its tag.
    GetEnd {
        /// The get's tag ([`Ask::tag`]).
        tag: u64,
    },
    /// A run of one of its jobs.
    Tick(Job),
    /// What the machine kept of earlier walks, staged again: the engine walks it so when its round
    /// has room again, before a link is read.
    Owed,
}

// What a walk asks and where, shared with the round that holds it for a later hand-out.
pub use wz_session_core::column_out::{Ask, AskOn, ColumnOut};

/// What a walk stages for the engine to hand on after its lock, in the order staged. Each call
/// answers whether the engine took it now: `false` leaves it to the machine, which keeps it in the
/// order staged and stages it again when the engine walks it with [`Entry::Owed`] (its bound is the
/// machine's: what its span and its sources can owe). Only a walk of [`Entry::Sample`] hands its
/// entry, which is lent for that walk alone: a recovered sample is held, then handed as held. An
/// engine that refuses the entry has the machine copy it into its span and hand it as held.
pub trait Staged {
    /// Hand the program the sample of the entry walked, as it lies.
    fn hand_entry(&mut self) -> bool;
    /// Hand the program the record the machine holds at `at` of its span: the machine keeps it
    /// until it is handed ([`Column::hand_out`]).
    fn hand_held(&mut self, at: usize) -> bool;
    /// Tell the miss listeners that `nb` samples of `source` were lost.
    fn tell_miss(&mut self, source: EntityGlobalId, nb: u32) -> bool;
    /// Ask a get.
    fn ask(&mut self, ask: Ask) -> bool;
}

/// What a column hands on after the engine's lock: the entry a walk handed, or what it staged.
pub enum Handed<'a> {
    /// The sample of the entry walked, as the round or the walk's caller holds it.
    Entry(&'a SampleRef<'a>),
    /// What the walk staged.
    Out(&'a ColumnOut),
    /// Everything the machine kept of the walk just made, in the order staged, the entry handed
    /// where the walk staged it: what an engine with no round of deliveries hands on as the walk's
    /// caller lets go of its lock, on the one thread its walks run on.
    Kept(Option<&'a SampleRef<'a>>),
}

/// A subscriber's machine as its row holds it: where it lies, how it is walked under the engine's
/// lock and how what it staged is handed on after it, type-erased so the engine stores one column
/// whatever the machine.
#[derive(Clone, Copy)]
pub struct Column {
    at: NonNull<c_void>,
    walk: unsafe fn(at: *mut c_void, entry: Entry<'_>, now_ms: u64, staged: &mut dyn Staged),
    hand: unsafe fn(at: *mut c_void, handed: Handed<'_>),
}

// SAFETY: made only by `Column::new`, whose caller promises the machine may be walked and handed
// from any thread as its contract says.
unsafe impl Send for Column {}
// SAFETY: as `Send`.
unsafe impl Sync for Column {}

impl Column {
    /// The machine at `at`, walked by `walk` and handed on by `hand`.
    ///
    /// # Safety
    /// `at` stands while the column is attached to a row. `walk(at, ..)` may be called on any
    /// thread, never by two at once; `hand(at, ..)` on any thread with no lock of the engine held,
    /// beside a walk, and reads only what the machine keeps for it until it is handed.
    pub const unsafe fn new(
        at: NonNull<c_void>,
        walk: unsafe fn(at: *mut c_void, entry: Entry<'_>, now_ms: u64, staged: &mut dyn Staged),
        hand: unsafe fn(at: *mut c_void, handed: Handed<'_>),
    ) -> Self {
        Self { at, walk, hand }
    }

    /// Where the machine lies: what an engine finds a column of an owner by.
    pub fn at(&self) -> *const c_void {
        self.at.as_ptr().cast_const()
    }

    /// Walk the machine with `entry` at the engine's time `now_ms`, read under the lock the walk
    /// is made under, what it hands on staged into `staged`.
    ///
    /// # Safety
    /// Under the lock the engine serializes this column's walks by, with the column attached.
    pub unsafe fn walk(&self, entry: Entry<'_>, now_ms: u64, staged: &mut dyn Staged) {
        // SAFETY: the caller's, and `Self::new`'s.
        unsafe { (self.walk)(self.at.as_ptr(), entry, now_ms, staged) }
    }

    /// Hand on what a walk handed or staged, once, in the order staged.
    ///
    /// # Safety
    /// With no lock of the engine held, the column attached, and `handed` one the engine took
    /// from a walk of this column and has not handed yet.
    pub unsafe fn hand_out(&self, handed: Handed<'_>) {
        // SAFETY: the caller's, and `Self::new`'s.
        unsafe { (self.hand)(self.at.as_ptr(), handed) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// What a walk staged, in order.
    #[derive(Default)]
    struct Recorded(Vec<&'static str>);

    impl Staged for Recorded {
        fn hand_entry(&mut self) -> bool {
            self.0.push("entry");
            true
        }
        fn hand_held(&mut self, _at: usize) -> bool {
            self.0.push("held");
            true
        }
        fn tell_miss(&mut self, _source: EntityGlobalId, _nb: u32) -> bool {
            self.0.push("miss");
            true
        }
        fn ask(&mut self, _ask: Ask) -> bool {
            self.0.push("ask");
            true
        }
    }

    /// A machine that counts its walks and stages by its entry: a job's run asks, a get's end
    /// hands a held record and then its own entry.
    unsafe fn walk_counting(
        at: *mut c_void,
        entry: Entry<'_>,
        _now_ms: u64,
        staged: &mut dyn Staged,
    ) {
        // SAFETY: the column's place is the test's counter.
        unsafe { *at.cast::<u32>() += 1 };
        match entry {
            Entry::Tick(_) => {
                staged.ask(Ask {
                    tag: 7,
                    on: AskOn::History,
                    range: None,
                });
            }
            Entry::GetEnd { .. } => {
                staged.hand_held(3);
                staged.hand_entry();
            }
            _ => {}
        }
    }

    /// The hand of the test's column: what it is handed is counted at its place.
    unsafe fn hand_counting(at: *mut c_void, handed: Handed<'_>) {
        if let Handed::Out(ColumnOut::Held(_)) = handed {
            // SAFETY: the column's place is the test's counter.
            unsafe { *at.cast::<u32>() += 10 };
        }
    }

    /// A column walks the machine it was made over, at its place, and what the walk stages is
    /// staged in the walk's own order. Turned red by a walk that reaches another place or reorders
    /// what it was handed.
    #[test]
    fn a_column_walks_its_machine_and_stages_in_the_walks_order() {
        let mut walks = 0u32;
        // SAFETY: the counter stands for the test, and the walks are made one at a time.
        let column = unsafe {
            Column::new(
                NonNull::from(&mut walks).cast::<c_void>(),
                walk_counting,
                hand_counting,
            )
        };
        let mut staged = Recorded::default();
        // SAFETY: one walk at a time, on this thread.
        unsafe {
            column.walk(Entry::Tick(Job::Periodic), 0, &mut staged);
            column.walk(Entry::GetEnd { tag: 7 }, 0, &mut staged);
        }
        assert_eq!(staged.0, ["ask", "held", "entry"]);
        assert_eq!(column.at(), core::ptr::from_ref(&walks).cast::<c_void>());
        // SAFETY: no lock is held, and the record was staged by a walk of this column.
        unsafe { column.hand_out(Handed::Out(&ColumnOut::Held(3))) };
        assert_eq!(walks, 12, "two walks and one hand");
    }
}
