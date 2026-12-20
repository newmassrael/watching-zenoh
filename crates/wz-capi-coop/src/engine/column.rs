// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The subscribers whose callbacks share one machine, held as a column of the subscriber's row
//! (`wz_capi_port::SessionApi::attach_column`): an advanced subscriber's ordering of its sources. Every entry
//! of the machine is walked in the column's turn, with no lock of the session held: a sample of the
//! row where the dispatch reaches it, every other entry where it is handed to the subscriber
//! (`wz_capi_port::SessionApi::walk_column`). One thread at a time takes the turn where calls run
//! on several, so each walk hands on what it lets go before the next begins.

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
use crate::atomic::portable::AtomicUsize;
#[cfg(feature = "threads")]
use wz_platform::os;

use wz_capi_port::column::{Column, ColumnHold, Finisher};
use wz_capi_port::DeferredLetGo;

use super::{Deliveries, RowRecord};

/// What a subscriber's callback is shown beside what it is handed: whether it sees each sample's
/// timestamp, the subscriber's machine where its callbacks share one, and the engine's hold of a
/// column's place where the row is the column's, let go of as the row is dropped, after its last
/// call.
pub(crate) struct SubscriberShown {
    #[cfg(wz_hands_samples)]
    expose: bool,
    column: UnsafeCell<Option<Column>>,
    /// Written once, under the session's lock, as the column is attached.
    hold: UnsafeCell<Option<ColumnHold>>,
    /// The word of the thread whose turn it is to walk the column, or 0: where calls run on
    /// several threads, one thread at a time walks it.
    #[cfg(feature = "threads")]
    turn: AtomicUsize,
}

// SAFETY: the column and the hold are written once, under the session's lock, before the column is
// walked (`SubscriberRow::attach`); they are read under that lock, or by a walk that found the row
// under it after the write; the hold is let go of by the row's drop alone.
unsafe impl Sync for SubscriberShown {}

impl super::RowShown for SubscriberShown {}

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
        #[cfg(not(wz_hands_samples))]
        let _ = expose;
        Self {
            #[cfg(wz_hands_samples)]
            expose,
            column: UnsafeCell::new(None),
            hold: UnsafeCell::new(None),
            #[cfg(feature = "threads")]
            turn: AtomicUsize::new(0),
        }
    }

    /// Take the column's turn to walk it: wait while another thread holds it, and take nothing
    /// where this thread holds it already, its walk made from inside one of its own, which the
    /// machine takes up once the walk around it lets go of its state.
    #[cfg(feature = "threads")]
    pub(crate) fn turn(&self) -> Option<Turn<'_>> {
        let me = os::current_word();
        if self.turn.load(Ordering::Acquire) == me {
            return None;
        }
        while self
            .turn
            .compare_exchange(0, me, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            os::sleep_ms(1);
        }
        Some(Turn(&self.turn))
    }

    /// Whether the callback sees each sample's timestamp.
    #[cfg(wz_hands_samples)]
    pub(crate) fn exposes(&self) -> bool {
        self.expose
    }
}

impl<S> RowRecord<S, SubscriberShown> {
    /// The machine the row holds as its column; none for a plain subscriber.
    pub(crate) fn column(&self) -> Option<Column> {
        // SAFETY: as `SubscriberShown`'s `Sync`.
        unsafe { *self.shown.column.get() }
    }

    /// Hold `column` as the row's machine, with the engine's first hold of its place.
    ///
    /// # Safety
    /// Under the session's lock, before the column is walked, the row holding no column.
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

/// A thread's turn at walking a column ([`SubscriberShown::turn`]), ended as it drops.
#[cfg(feature = "threads")]
pub(crate) struct Turn<'a>(&'a AtomicUsize);

#[cfg(feature = "threads")]
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.store(0, Ordering::Release);
    }
}
