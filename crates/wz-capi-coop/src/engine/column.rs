// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The subscribers whose callbacks share one machine, held as a column of the subscriber's row
//! (`SessionEngine::attach_column`): an advanced subscriber's ordering of its sources. Every entry
//! of the machine is walked under the session's lock: a sample of the row where the dispatch
//! reaches it, every other entry where it is handed to the subscriber (`SessionEngine::walk_column`).
//! What a walk hands on is held in the round as calls of the row, so it keeps one order with the
//! round's samples, and handed with no lock held by the column itself. What the round has no room
//! for is kept by the machine, the round told it is owed, and walked again before a link is read
//! (`Owing::Columns`). A build without the round has what the machine keeps of a walk handed by
//! the walk's caller as it lets go of the lock, one thread at a time where calls run on several.

use core::cell::UnsafeCell;
use core::ptr::NonNull;

// The engine's holds of a column's place are let go of after the session's lock (a row's drop, a
// job's let-go), so the last release cannot rely on the lock: the hold word is an atomic
// read-modify-write of a word, which a target without one cannot build columns on.
#[cfg(not(target_has_atomic = "ptr"))]
compile_error!(
    "the cooperative engine's columns (feature `advanced`) let their holds go after the \
     session's lock, which needs an atomic read-modify-write of a word"
);
#[cfg(feature = "threads")]
use core::sync::atomic::Ordering;

#[cfg(feature = "threads")]
use portable_atomic::AtomicUsize;
#[cfg(feature = "threads")]
use wz_platform::os;

use wz_capi_port::column::{Ask, Column, ColumnHold, Finisher, JobOut, Staged};
use wz_capi_port::DeferredLetGo;
use wz_session_core::sample::EntityGlobalId;

use super::{Deliveries, SubscriberRow};

/// What a subscriber's callback is shown beside what it is handed: whether it sees each sample's
/// timestamp, the subscriber's machine where its callbacks share one, and the engine's hold of a
/// column's place where the row is the column's or a side row tied to it, let go of as the row is
/// dropped, after its last call.
pub(crate) struct SubscriberShown {
    expose: bool,
    column: UnsafeCell<Option<Column>>,
    /// Written once, under the session's lock, as the column is attached or the row is tied.
    hold: UnsafeCell<Option<ColumnHold>>,
    /// The word of the thread that hands on what the column's walks kept, or 0: where calls run
    /// on several threads and no round orders them, the column's outs are handed by one thread at a
    /// time, each walk's in its turn.
    #[cfg(feature = "threads")]
    handing: AtomicUsize,
}

// SAFETY: the column and the hold are written once, under the session's lock, before any record of
// the column is staged (`SubscriberRow::attach`, `SubscriberRow::tie`); they are read under that
// lock, or by the hand-out of a record staged after the write, which the round's seal and its
// delivery order after it; the hold is let go of by the row's drop alone.
unsafe impl Sync for SubscriberShown {}

/// How the engine lets a column's place go once its last hold is let go of: through the session's
/// deliveries, at once when none is in flight, or where the last one in flight returns.
pub(super) fn finisher(deliveries: &Deliveries) -> Finisher {
    /// Defer the let-go through the deliveries at `word`.
    unsafe fn defer(word: *const (), let_go: NonNull<DeferredLetGo>) {
        // SAFETY: `Finisher::new`'s: the word is the session's deliveries, which outlive every
        // row and job of the session that holds the place; the node stands until it runs.
        unsafe { (*word.cast::<Deliveries>()).defer(let_go) };
    }
    // SAFETY: the deliveries stand while the session's rows and jobs do, the last of which let the
    // place go, and `defer` runs the let-go once, at once or once no delivery is in flight.
    unsafe { Finisher::new(defer, core::ptr::from_ref(deliveries).cast()) }
}

impl SubscriberShown {
    /// A subscriber's, shown each sample's timestamp when `expose`, with no column yet.
    pub(crate) fn new(expose: bool) -> Self {
        Self {
            expose,
            column: UnsafeCell::new(None),
            hold: UnsafeCell::new(None),
            #[cfg(feature = "threads")]
            handing: AtomicUsize::new(0),
        }
    }

    /// Hand on the column's outs alone: wait while another thread hands them, and take nothing
    /// where this thread hands them already, its walk made from inside one of its own hand-outs,
    /// whose outs then follow in the order they were kept.
    #[cfg(feature = "threads")]
    pub(crate) fn handing(&self) -> Option<Handing<'_>> {
        let me = os::current_word();
        if self.handing.load(Ordering::Acquire) == me {
            return None;
        }
        while self
            .handing
            .compare_exchange(0, me, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            os::sleep_ms(1);
        }
        Some(Handing(&self.handing))
    }

    /// Whether the callback sees each sample's timestamp.
    pub(crate) fn exposes(&self) -> bool {
        self.expose
    }
}

impl SubscriberRow {
    /// The machine the row holds as its column; none for a plain subscriber.
    pub(crate) fn column(&self) -> Option<Column> {
        // SAFETY: as `SubscriberShown`'s `Sync`.
        unsafe { *self.shown.column.get() }
    }

    /// Hold `column` as the row's machine, with the engine's first hold of its place.
    ///
    /// # Safety
    /// Under the session's lock, before any record of the column is staged, the row holding no
    /// column and tied to none.
    pub(super) unsafe fn attach(&self, column: Column, hold: ColumnHold) {
        // SAFETY: the caller's: no call reads the column yet, and the lock is held.
        unsafe {
            *self.shown.column.get() = Some(column);
            *self.shown.hold.get() = Some(hold);
        }
    }

    /// One more hold of the place of the column the row holds, for a reach the engine makes of it
    /// (a side row that carries it, a get or a job it owns); none for a row holding no column.
    #[cfg(any(feature = "ticker", feature = "query"))]
    pub(super) fn another_hold(&self) -> Option<ColumnHold> {
        self.column()?;
        // SAFETY: as `SubscriberShown`'s `Sync`: read under the session's lock.
        unsafe { (*self.shown.hold.get()).as_ref() }.map(ColumnHold::another)
    }

    /// [`Self::another_hold`] where the row's column lies at `owner`, the owner of a get or a job;
    /// none for any other row.
    #[cfg(any(feature = "ticker", feature = "query"))]
    pub(super) fn hold_owned_by(&self, owner: *const core::ffi::c_void) -> Option<ColumnHold> {
        if self.column()?.at() != owner {
            return None;
        }
        self.another_hold()
    }
}

/// A thread's turn at handing on a column's outs ([`SubscriberShown::handing`]), ended as it drops.
#[cfg(feature = "threads")]
pub(crate) struct Handing<'a>(&'a AtomicUsize);

#[cfg(feature = "threads")]
impl Drop for Handing<'_> {
    fn drop(&mut self) {
        self.0.store(0, Ordering::Release);
    }
}

/// What a walk stages where the build keeps no round: all of it left to the machine, which the
/// walk's caller has hand on, on the walk's one thread, as it lets go of the lock. A build of
/// rounds stages so a side row's change its dispatch walks: the column's own row stages it again.
pub(super) struct KeepStaged;

impl Staged for KeepStaged {
    fn hand_entry(&mut self) -> bool {
        false
    }

    fn hand_held(&mut self, _at: usize) -> bool {
        false
    }

    fn tell_miss(&mut self, _source: EntityGlobalId, _nb: u32) -> bool {
        false
    }

    fn ask(&mut self, _ask: Ask) -> bool {
        false
    }

    fn job(&mut self, _job: JobOut) -> bool {
        false
    }
}
