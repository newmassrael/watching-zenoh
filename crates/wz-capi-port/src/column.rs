// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A subscriber whose callbacks share one machine (an advanced subscriber's ordering of its
//! sources), held by the engine as a column of the subscriber's row ([`Column`]): every way into
//! the machine ([`Entry`]: a sample of its subscription or of a side subscription, a liveliness
//! token, a reply or the end of one of its gets, a run of one of its jobs) is walked by the engine
//! in the column's turn, one thread at a time, with no lock of the session held, so the machine
//! keeps no lock of its own. A walk hands the program its samples, tells the holes and asks the
//! gets as it goes, in one pass, so a callback that calls its own session runs with no lock of it
//! held and the samples keep their order across every entry.

use core::ffi::c_void;
use core::ptr::NonNull;

#[cfg(feature = "liveliness")]
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::reply_sink::ReplyRef;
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
    /// The periodic ask of one source, named by its tag ([`JobOut::Start`]).
    Source(u64),
    /// The sweep of the sources nobody heard from.
    Retention,
}

/// One way into a subscriber's machine, which the engine walks the column with.
pub enum Entry<'a> {
    /// A sample of the subscriber's own subscription, lent where it lies.
    Sample(&'a SampleRef<'a>),
    /// A sample of one of its side subscriptions.
    Side(Side, &'a SampleRef<'a>),
    /// A liveliness token of the publishers it detects, told as it comes or goes, and whether it is
    /// told for the asking: it stood before the machine's detection was declared, or before a link of
    /// it came up.
    #[cfg(feature = "liveliness")]
    Token(&'a LivelinessSample<'a>, bool),
    /// A token of a publisher it detects that the engine has no row for: it is told of here alone,
    /// and never told gone.
    #[cfg(feature = "liveliness")]
    TokenMissed(&'a LivelinessSample<'a>),
    /// A reply of one of its gets, the get named by the tag it was asked with.
    Reply {
        /// The get's tag ([`Ask::tag`]).
        tag: u64,
        /// The reply, lent where it lies.
        reply: &'a ReplyRef<'a>,
    },
    /// The end of one of its gets, the get named by its tag.
    GetEnd {
        /// The get's tag ([`Ask::tag`]).
        tag: u64,
        /// How it ended.
        end: crate::GetOutcome,
        /// The legs it ended with.
        left: crate::LegsLeft<'a>,
    },
    /// Word of a row for a get, after the engine refused the machine one for want of it
    /// ([`crate::Refusal::TableFull`]), from an engine that tells of it
    /// ([`crate::SessionApi::tells_get_room`]), or of a node to ask, after the machine was answered
    /// there was none ([`crate::SessionApi::awaits_node`]). Every machine of the engine is told,
    /// whichever was refused.
    GetRoom {
        /// No get left the table by the deadline the refused get would have had: the machine waits
        /// for a row no longer.
        last: bool,
    },
    /// A run of one of its jobs.
    Tick(Job),
    /// A call of the machine's owner on a part of it that its walks also reach (a listener of it
    /// declared or retracted), handed where the machine lies: made in the column's turn, one at a
    /// time with its walks and from inside one on its own thread, and not at all once the row is
    /// gone. A machine runs it at once, whatever walk it is inside: the part it reaches is not the
    /// one a walk holds.
    Turn(OwnerTurn<'a>),
}

wz_session_core::thin_fn_mut! {
    /// The call an [`Entry::Turn`] hands the machine, with the place the machine lies at: a thin
    /// callback, so each owner's call is one body in the image and not a second copy behind a
    /// vtable's `call_once`.
    pub struct OwnerTurn: FnMut(at: *mut c_void);
}

// What a walk asks of its engine: a get, a source's job to start or stop.
pub use wz_session_core::column_out::{Ask, AskOn, JobOut, SnRange};

/// A subscriber's machine as its row holds it: where it lies and how it is walked, type-erased so
/// the engine stores one column whatever the machine.
#[derive(Clone, Copy)]
pub struct Column {
    at: NonNull<c_void>,
    walk: unsafe fn(at: *mut c_void, entry: Entry<'_>, now_ms: u64),
}

// SAFETY: made only by `Column::new`, whose caller promises the machine may be walked and handed
// from any thread as its contract says.
unsafe impl Send for Column {}
// SAFETY: as `Send`.
unsafe impl Sync for Column {}

impl Column {
    /// The machine at `at`, walked by `walk`.
    ///
    /// # Safety
    /// `at` stands while the column is attached to a row. `walk(at, ..)` may be called on any
    /// thread with no lock of the engine held, by one thread at a time, and from inside one of its
    /// own calls on that thread, as a callback it calls walks the column again.
    pub const unsafe fn new(
        at: NonNull<c_void>,
        walk: unsafe fn(at: *mut c_void, entry: Entry<'_>, now_ms: u64),
    ) -> Self {
        Self { at, walk }
    }

    /// Where the machine lies: what an engine finds a column of an owner by.
    pub fn at(&self) -> *const c_void {
        self.at.as_ptr().cast_const()
    }

    /// Walk the machine with `entry` at the engine's time `now_ms`: it hands on what the entry
    /// lets go on as it goes, the entry's sample lent for the walk alone, and asks its gets once it
    /// let go of its own state, all before this returns.
    ///
    /// # Safety
    /// In the column's turn, with no lock of the engine held and the column attached, as a
    /// delivery of the engine: the walks are made one at a time, save one made from inside a walk
    /// on its own thread.
    pub unsafe fn walk(&self, entry: Entry<'_>, now_ms: u64) {
        // SAFETY: the caller's, and `Self::new`'s.
        unsafe { (self.walk)(self.at.as_ptr(), entry, now_ms) }
    }
}

/// How an engine lets a column's place go once the last of its holds on it is gone
/// ([`ColumnLife`]): `finish` is called once with `word` and the place's let-go, which it runs
/// at once or defers until no delivery of the engine can reach the place.
#[derive(Clone, Copy)]
pub struct Finisher {
    finish: unsafe fn(word: *const (), let_go: NonNull<crate::DeferredLetGo>),
    word: *const (),
}

impl Finisher {
    /// `finish(word, let_go)`, called once.
    ///
    /// # Safety
    /// `finish` may be called with `word` once, on any thread, with no lock of the engine held,
    /// and runs the let-go it is handed once, then or later.
    pub const unsafe fn new(
        finish: unsafe fn(word: *const (), let_go: NonNull<crate::DeferredLetGo>),
        word: *const (),
    ) -> Self {
        Self { finish, word }
    }

    /// The finisher of an engine that keeps no list: the let-go runs at once.
    pub const fn at_once() -> Self {
        /// Run the let-go now.
        unsafe fn run_now(_word: *const (), let_go: NonNull<crate::DeferredLetGo>) {
            // SAFETY: `ColumnLife`'s: the let-go stands until it runs, and runs once, here.
            unsafe { crate::DeferredLetGo::run(let_go) };
        }
        Self {
            finish: run_now,
            word: core::ptr::null(),
        }
    }
}

/// The life of a column's place, which lies in the place itself: the let-go its maker gave, and
/// how many of the engine's own reaches of the place stand ([`ColumnHold`]): the subscriber's row,
/// each side row that carries the column (`SubscriberSink::Column`), each get and each job the
/// column owns. The engine is the one owner of the place: only it takes a hold, at the site where
/// it makes a reach, and each hold is let go of by its own drop, where the engine lets that reach
/// go, so every take has one release. The last release runs the engine's finisher once, which
/// runs the let-go, at once or once no delivery of the engine can reach the place.
///
/// Laid out as its fields read: the count of holds, the nodes the column's last get was asked of, the
/// finisher the engine writes as it takes the first hold, and the let-go. The count only falls to zero once, as no hold is taken but from one that
/// stands.
#[repr(C)]
pub struct ColumnLife {
    holds: core::sync::atomic::AtomicUsize,
    /// [`Self::nodes_asked`].
    nodes: core::sync::atomic::AtomicU32,
    /// Written once, by the first hold, before any other hold is taken; read by the last release.
    finisher: core::cell::UnsafeCell<Option<Finisher>>,
    let_go: crate::DeferredLetGo,
}

// SAFETY: the finisher is written once, before the place is reached from more than one thread
// (`ColumnLife::first_hold`), and read once, by the release that makes the count zero, which
// orders after every other release; the count is atomic, and the let-go is `Send + Sync`.
unsafe impl Send for ColumnLife {}
// SAFETY: as `Send`.
unsafe impl Sync for ColumnLife {}

impl ColumnLife {
    /// A place's life with no hold yet, let go of by `run(at)` ([`crate::DeferredLetGo::new`]).
    ///
    /// # Safety
    /// As [`crate::DeferredLetGo::new`]'s.
    pub const unsafe fn new(run: unsafe fn(at: *mut c_void), at: *mut c_void) -> Self {
        Self {
            holds: core::sync::atomic::AtomicUsize::new(0),
            nodes: core::sync::atomic::AtomicU32::new(0),
            finisher: core::cell::UnsafeCell::new(None),
            // SAFETY: the caller's.
            let_go: unsafe { crate::DeferredLetGo::new(run, at) },
        }
    }

    /// The engine's first hold of the place, which its last release lets go by `finisher`.
    ///
    /// # Safety
    /// `this` stands, unmoved, until its let-go has run; no hold of it was taken before, and none
    /// is taken on another thread until this returns.
    pub unsafe fn first_hold(this: NonNull<Self>, finisher: Finisher) -> ColumnHold {
        // SAFETY: the caller's: nothing else reaches the place yet.
        unsafe {
            *(*this.as_ptr()).finisher.get() = Some(finisher);
            (*this.as_ptr())
                .holds
                .store(1, core::sync::atomic::Ordering::Release);
        }
        ColumnHold(this)
    }

    /// How many nodes the session had come to reach ([`crate::SessionApi::nodes_came`]) as it chose the
    /// links of the column's last get, noted under the one hold it chose them under: a get of every
    /// node asked each of those, and none that comes after. The machine reads it once that get was
    /// issued, in the column's turn, in which no other get of the column is.
    pub fn nodes_asked(&self) -> u32 {
        self.nodes.load(core::sync::atomic::Ordering::Relaxed)
    }

    /// Note `nodes` for [`Self::nodes_asked`]: the engine's, as a get chooses its links, and the
    /// machine's before it asks one the engine may refuse unread.
    pub fn note_nodes_asked(&self, nodes: u32) {
        self.nodes
            .store(nodes, core::sync::atomic::Ordering::Relaxed);
    }

    /// The let-go's node, for an engine that hands it to a list of its own.
    fn let_go(this: NonNull<Self>) -> NonNull<crate::DeferredLetGo> {
        // SAFETY: the field lies in the place, which stands while a hold does.
        unsafe { NonNull::new_unchecked(core::ptr::addr_of_mut!((*this.as_ptr()).let_go)) }
    }
}

/// One of the engine's holds of a column's place ([`ColumnLife`]): let go of by its drop, the last
/// of them running the engine's finisher once.
pub struct ColumnHold(NonNull<ColumnLife>);

// SAFETY: a hold reaches its place's count, which is atomic, and runs the finisher, which may run
// on any thread (`Finisher::new`).
unsafe impl Send for ColumnHold {}
// SAFETY: as `Send`: a shared hold reads nothing.
unsafe impl Sync for ColumnHold {}

impl ColumnHold {
    /// One more hold of the place this one holds, for another reach the engine makes of it.
    pub fn another(&self) -> Self {
        // SAFETY: this hold keeps the place and its count standing. Relaxed, as a new count of an
        // `Arc` is: it is made from one held.
        unsafe { self.0.as_ref() }
            .holds
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        Self(self.0)
    }

    /// [`ColumnLife::note_nodes_asked`] of the place this holds.
    pub fn note_nodes_asked(&self, nodes: u32) {
        // SAFETY: this hold keeps the place standing.
        unsafe { self.0.as_ref() }.note_nodes_asked(nodes);
    }

    /// The place's life this holds.
    pub fn life(&self) -> NonNull<ColumnLife> {
        self.0
    }
}

impl Drop for ColumnHold {
    // Out of line: a hold is let go of at each end of the session's entities and turns, and each
    // carried the count's release and the finisher's call.
    #[inline(never)]
    fn drop(&mut self) {
        release(self.0);
    }
}

/// Let go of one hold of the place `at`, running the engine's finisher once if it was the last.
// Out of line: every reach the engine lets go of (a row, a side row, a get, a job, a walk) drops
// its hold through this one body.
#[inline(never)]
fn release(at: NonNull<ColumnLife>) {
    // SAFETY: the hold being let go of keeps the place standing until the count falls to zero
    // below.
    let life = unsafe { at.as_ref() };
    if life
        .holds
        .fetch_sub(1, core::sync::atomic::Ordering::Release)
        != 1
    {
        return;
    }
    core::sync::atomic::fence(core::sync::atomic::Ordering::Acquire);
    // SAFETY: the last hold: the finisher was written by the first (`ColumnLife::first_hold`)
    // and is read once, here, after every other release.
    let finisher = unsafe { *life.finisher.get() };
    let node = ColumnLife::let_go(at);
    if let Some(finisher) = finisher {
        // SAFETY: `Finisher::new`'s: called once, with no lock held, the node standing.
        unsafe { (finisher.finish)(finisher.word, node) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// A machine that records each entry it is walked with, and the time it was walked at.
    unsafe fn walk_counting(at: *mut c_void, entry: Entry<'_>, now_ms: u64) {
        // SAFETY: the column's place is the test's machine.
        let machine = unsafe { &mut *at.cast::<Counting>() };
        machine.walked.push((
            match entry {
                Entry::Tick(_) => "tick",
                Entry::GetEnd { .. } => "end",
                _ => "other",
            },
            now_ms,
        ));
    }

    /// The test's machine: the entries it was walked with, in order.
    #[derive(Default)]
    struct Counting {
        walked: Vec<(&'static str, u64)>,
    }

    /// A column walks the machine it was made over, at its place, with each entry and the time it
    /// is handed, once each, in the order walked. Turned red by a walk that reaches another place,
    /// drops or reorders an entry, or hands the machine another time.
    #[test]
    fn a_column_walks_its_machine_with_each_entry_in_order() {
        let mut machine = Counting::default();
        // SAFETY: the machine stands for the test, and the walks are made one at a time.
        let column =
            unsafe { Column::new(NonNull::from(&mut machine).cast::<c_void>(), walk_counting) };
        // SAFETY: one walk at a time, on this thread.
        unsafe {
            column.walk(Entry::Tick(Job::Periodic), 5);
            column.walk(
                Entry::GetEnd {
                    tag: 7,
                    end: crate::GetOutcome::Answered,
                    left: crate::LegsLeft::none(),
                },
                9,
            );
        }
        assert_eq!(column.at(), core::ptr::from_ref(&machine).cast::<c_void>());
        assert_eq!(machine.walked, [("tick", 5), ("end", 9)]);
    }

    /// What the test's finisher counts: its runs, and the let-go's.
    static FINISHED: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    unsafe fn count_finish(_word: *const (), let_go: NonNull<crate::DeferredLetGo>) {
        FINISHED.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        // SAFETY: the node stands until it runs, once, here.
        unsafe { crate::DeferredLetGo::run(let_go) };
    }

    unsafe fn count_let_go(at: *mut c_void) {
        // SAFETY: the place's counter, which the test leaked.
        unsafe { &*at.cast::<core::sync::atomic::AtomicUsize>() }
            .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// The finisher runs once, by the last of the holds however they are let go of, and not
    /// before: every hold taken from one that stands is let go of by its own drop. Turned red by a
    /// release that runs the finisher at another count than the last (`ColumnHold`'s drop), or a
    /// hold that takes no count (`ColumnHold::another`).
    #[test]
    fn the_finisher_runs_once_with_the_last_hold() {
        let runs: &'static core::sync::atomic::AtomicUsize = alloc::boxed::Box::leak(
            alloc::boxed::Box::new(core::sync::atomic::AtomicUsize::new(0)),
        );
        // SAFETY: the counter is leaked, and the let-go admits any thread.
        let life = alloc::boxed::Box::leak(alloc::boxed::Box::new(unsafe {
            ColumnLife::new(
                count_let_go,
                core::ptr::from_ref(runs).cast_mut().cast::<c_void>(),
            )
        }));
        // SAFETY: the life is leaked, no hold of it was taken, and the finisher runs its let-go.
        let first = unsafe {
            ColumnLife::first_hold(
                NonNull::from(life),
                Finisher::new(count_finish, core::ptr::null()),
            )
        };
        let holds: Vec<ColumnHold> = (0..7).map(|_| first.another()).collect();
        drop(first);
        assert_eq!(
            runs.load(core::sync::atomic::Ordering::SeqCst),
            0,
            "seven holds stand"
        );
        for hold in holds {
            assert_eq!(runs.load(core::sync::atomic::Ordering::SeqCst), 0);
            drop(hold);
        }
        assert_eq!(
            runs.load(core::sync::atomic::Ordering::SeqCst),
            1,
            "the last one let it go"
        );
        assert_eq!(
            FINISHED.load(core::sync::atomic::Ordering::SeqCst),
            1,
            "by the finisher, once"
        );
    }
}
