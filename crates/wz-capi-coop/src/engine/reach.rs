// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The control block of a session's engine, one row of the process's table of engines, and a reach
//! of the engine through it that keeps nothing of it standing ([`ReachEngine`]): what a holder that
//! must not keep the session open holds (a key expression the program keeps, a query kept past its
//! callback, a cancellation token, the engine's own reach), as a weak count of a heap's would.
//!
//! An open claims a row before it reserves anything, puts its engine in it once the engine is made,
//! and its close takes the engine out and moves the row's generation on. A reach names the row and
//! the generation the row was at when the engine was put in it, so a reach kept past the close finds
//! another generation, or the row vacant, and reaches nothing, whatever the row holds since.
//! Reaching takes a count of the engine under the rows' lock, the lock the close takes the engine
//! out under, so an engine is never reached past its close nor once its last holder has let go.
//! Whether the session is still open is read from the row's mark alone, with no lock and no count
//! ([`ReachEngine::is_current`]): a reply asks it of every answer.
//!
//! The table is in a build with a reader of it (`engine-rows`, which the requesting end, the
//! answering end and the connectivity plane turn on, and an ABI whose pools count the sessions)
//! and in the crate's tests. A build with none claims no row at an open and bounds the sessions
//! open at once by nothing but its memory.
//!
//! Where the rows come from is the build's storage policy, one decision for the whole table
//! ([`RowSource`] of `wz_session_core::bounded::Profile`). On the fixed policy the rows lie in
//! static memory, the build's `ENGINE_ROWS` of them, and that count is the one bound of the sessions
//! open at once. On the heap policy no row lies in static memory: an open takes a row of the heap
//! when the table holds no vacant one, and the table keeps it, generation and all, for the next
//! open, so the sessions open at once have no bound but the heap's, as zenoh-pico allocates each
//! session it opens. On a host whose rows come from its pages (`host-pages`) the table's first rows
//! ([`HOST_ROWS`]) lie in static memory, on a page the process writes anyway, and the rows the table
//! grows by past them are carved from the system's fresh pages, a page holding the rows of many opens,
//! and none is a block of the allocator: a row is never given back, so one of the allocator's would be
//! held by the program once its last session closed, where zenoh-pico's program holds nothing of
//! its heap. Where a session lays its own tables (lent from its arena at the open, or in a
//! region the build laid out) is another axis and decides nothing here. No row is ever given back
//! on either policy, so a reach names its row by where it lies, and the row stands for as long as
//! the process. So the table and its lock are the process's, not in the block of a library's
//! context a release gives back: a reach a program keeps outlives every session.
//!
//! The sessions a program states through an ABI's doors that reserve its pools are a count of
//! this table's ([`RowClaim::hold_to`]): an open's claim counts the rows of the sessions open and
//! is refused past the count, until the count is let go of with the pools. A session closed while a
//! call of it runs still has its engine in its row and is not counted, so a program that closes its
//! session in a callback opens the next there. The count is no second table: a session takes its
//! row and nothing else.
//!
//! The table is this engine's: a reach is of the type the engine was put in as, and reaching it is
//! a count of that type's `Shared` taken where it lies, so no table of operations stands between a
//! reach and its engine. What takes the rows' lock and is asked of more than one place (a claim, a
//! claim let go of unfilled, a close) is one body out of line, so the lock is laid out once for it.

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, Ordering};

use wz_capi_port::cancellation::EngineAt;
#[cfg(feature = "query")]
use wz_capi_port::cancellation::{Canceller, FanCanceller, FanEnd};
use wz_platform::sync::Lock;
use wz_runtime_coop::kept::Shared;
use wz_session_core::bounded::{Heap, Profile, Static};
use wz_session_core::caps;

/// The bit of a row's mark that says an open has taken the row for the engine it is making.
const CLAIMED: u32 = 1;

/// The bit of a row's mark that says the session of the engine it holds ended on its own, its
/// engine still in the row: reached as before, but no longer current ([`ReachEngine::end`]).
const ENDED: u32 = 2;

/// The bit of a row's mark that says the session of the engine it holds closed while a call of it
/// may run still ([`ReachEngine::leave`]): the row is not taken until its engine is taken out, and is
/// none of the sessions a count holds the table to ([`Row::counts`]).
const LEFT: u32 = 4;

/// What a row's mark moves on by at a close: one generation, in the bits above [`CLAIMED`],
/// [`ENDED`] and [`LEFT`].
const GENERATION_STEP: u32 = 8;

/// The generation a row's mark is at.
const fn generation(mark: u32) -> u32 {
    mark & !(CLAIMED | ENDED | LEFT)
}

/// The last generation of a row: a close that moves the row to it retires the row, which no open
/// takes again ([`Row::is_vacant`]), so the generation never wraps to name a later engine of the
/// row by a reach kept past an earlier one's close.
const RETIRED: u32 = generation(u32::MAX);

/// What the rows' lock lends while it is held, and nothing else makes: the one way to a word that
/// is read and written only under that lock ([`UnderLock`]).
struct Locked;

/// The one lock of every row and every table of rows: what each takes it for (a claim, a fill, a
/// clear, a reach) is a few words read and written, so one lock costs no wait a lock for each row
/// would spare, and the rows hold no lock of their own.
static ROWS_LOCK: Lock<Locked> = Lock::new(Locked);

/// A word read and written only with the rows' lock held, through what the lock lends.
struct UnderLock<T>(UnsafeCell<T>);

// SAFETY: the word is reached only through `get` and `set`, which take what the rows' one lock
// lends while it is held, so no two threads reach it at once; the words kept so are the place of an
// engine that is `Send + Sync` (`RowClaim::fill`), rows the table grew by, which are `Sync`, a count,
// and where the run of pages the rows are carved from goes on.
unsafe impl<T: Copy> Sync for UnderLock<T> {}

impl<T: Copy> UnderLock<T> {
    const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    /// The word, read with the rows' lock held.
    fn get(&self, _locked: &Locked) -> T {
        // SAFETY: the rows' lock is held, as only it lends a `Locked`, so nothing writes the word
        // meanwhile.
        unsafe { *self.0.get() }
    }

    /// Write the word, with the rows' lock held.
    fn set(&self, _locked: &Locked, value: T) {
        // SAFETY: as `get`: nothing else reads or writes the word while the lock is held.
        unsafe { *self.0.get() = value }
    }
}

/// One row: the control block of one session's engine. Its mark (the generation it is at, whether
/// an open claimed it, whether its session ended, whether it closed with a call running) is one
/// word a reach reads with no lock; where the engine it holds lies is a word under the rows' lock.
struct Row {
    /// Written only under the rows' lock, each change one store; read under it, and without it by
    /// [`ReachEngine::is_current`].
    mark: AtomicU32,
    engine: UnderLock<Option<NonNull<()>>>,
    /// The generation the next session opened in the row numbers its entities from
    /// (`SessionTables::seed_generations`): past those of every session the row held, so an
    /// entity's word kept past its session's close names no entity of a later one.
    floor: UnderLock<u32>,
}

impl Row {
    /// A row marked `mark` that holds no engine.
    const fn marked(mark: u32) -> Self {
        Self {
            mark: AtomicU32::new(mark),
            engine: UnderLock::new(None),
            floor: UnderLock::new(0),
        }
    }

    /// The row's mark, read under the rows' lock.
    fn mark(&self) -> u32 {
        self.mark.load(Ordering::Relaxed)
    }

    /// Set the row's mark, under the rows' lock: published to a lock-free reader of it with what
    /// was written before.
    fn set_mark(&self, value: u32) {
        self.mark.store(value, Ordering::Release);
    }

    /// Whether an open may take the row: it holds no engine, no open has claimed it and it is not
    /// retired ([`RETIRED`]).
    fn is_vacant(&self, locked: &Locked) -> bool {
        let mark = self.mark();
        self.engine.get(locked).is_none() && mark & CLAIMED == 0 && generation(mark) != RETIRED
    }

    /// Whether a session holds the row: its engine is in it, or an open claimed it for the engine
    /// it is making.
    fn is_open(&self, locked: &Locked) -> bool {
        self.engine.get(locked).is_some() || self.mark() & CLAIMED != 0
    }

    /// Whether the row is one of the sessions open at once a count holds the table to: a session
    /// holds it and has not closed ([`LEFT`]).
    fn counts(&self, locked: &Locked) -> bool {
        self.is_open(locked) && self.mark() & LEFT == 0
    }

    /// Where the row lies: what a reach names it by.
    fn at(&self) -> *const () {
        core::ptr::from_ref(self).cast()
    }
}

/// A row the heap policy grew the table by, and the row the table grew by before it. Never given
/// back, so a reach of it is a reach of a row for as long as the process.
struct GrownRow {
    row: Row,
    next: UnderLock<Option<&'static GrownRow>>,
}

impl GrownRow {
    /// `count` rows at their first generation, marked `mark`, each linked before the next and the
    /// last before `next`: the first of them, or `None`, nothing taken, when there is no room for
    /// them all ([`GrownPlaces::take`]). Never given back, as no row of the table is.
    fn linked(
        locked: &Locked,
        count: usize,
        mark: u32,
        next: Option<&'static GrownRow>,
    ) -> Option<&'static Self> {
        let mut first = next;
        for place in GrownPlaces::take(locked, count)? {
            // SAFETY: a place `GrownPlaces` lends is aligned for a `GrownRow`, lent once and never
            // given back; it is written once here, so the row it lends stands for as long as the
            // process.
            let row = unsafe {
                place.as_ptr().write(Self {
                    row: Row::marked(mark),
                    next: UnderLock::new(first),
                });
                place.as_ref()
            };
            first = Some(row);
        }
        first
    }
}

/// The places of the rows a table grows by, lent once each: one run of them, or two where a run of
/// fresh pages starts past what was left of the last one.
struct GrownPlaces {
    runs: [(NonNull<GrownRow>, usize); 2],
}

impl Iterator for GrownPlaces {
    type Item = NonNull<GrownRow>;

    fn next(&mut self) -> Option<NonNull<GrownRow>> {
        let (at, left) = self.runs.iter_mut().find(|(_, left)| *left > 0)?;
        let place = *at;
        // SAFETY: the run holds `left` places from `place` on, so one past it is inside the run or
        // its end.
        *at = unsafe { place.add(1) };
        *left = left.checked_sub(1)?;
        Some(place)
    }
}

/// The heap: the rows of a claim or a count in one block of the global allocator.
#[cfg(not(feature = "host-pages"))]
impl GrownPlaces {
    /// `count` places in one block of the heap; `None`, nothing taken, for none, or when the heap
    /// has no room for the block.
    fn take(_locked: &Locked, count: usize) -> Option<Self> {
        let layout = core::alloc::Layout::array::<GrownRow>(count).ok()?;
        // A layout of no bytes takes no block.
        let take = || wz_heap::take_block(layout, false);
        // The process keeps the rows for the opens of every thread, and which open grows the table is
        // decided by those that run beside it: a test that counts its own thread's heap counts none.
        // Beside the host's pages it would be a fault, which the tests of those are to count.
        #[cfg(all(test, feature = "std", not(feature = "host-pages")))]
        let take = || crate::tests::redial_heap::uncounted(take);
        Some(Self {
            runs: [
                (take()?.cast::<GrownRow>(), count),
                (NonNull::dangling(), 0),
            ],
        })
    }
}

/// What is left of the last run of the host's pages the rows were carved from: where its next place
/// lies and how many places it has. One for the process, carved under the rows' lock by every table.
#[cfg(feature = "host-pages")]
#[derive(Clone, Copy)]
struct PagesLeft {
    /// `None` before the first run is mapped, so the process starts with words of zero, which
    /// the image keeps no bytes of.
    at: Option<NonNull<GrownRow>>,
    places: usize,
}

/// No run mapped yet.
#[cfg(feature = "host-pages")]
const NO_PAGES_LEFT: PagesLeft = PagesLeft {
    at: None,
    places: 0,
};

#[cfg(feature = "host-pages")]
static PAGES_LEFT: UnderLock<PagesLeft> = UnderLock::new(NO_PAGES_LEFT);

// A run of pages starts on a page, so each place carved from it is aligned for a row.
#[cfg(feature = "host-pages")]
const _: () = assert!(core::mem::align_of::<GrownRow>() <= wz_host_sync::pages::ALIGN);

/// The host's fresh pages: a row is never given back, so one of the allocator's would be a block
/// the program still holds once its last session closed. The places are carved from what is left
/// of the last run, and a run of fresh pages is mapped for those it lacks.
#[cfg(feature = "host-pages")]
impl GrownPlaces {
    /// `count` places, what is left of the last run first; `None`, nothing taken and nothing
    /// carved, when the system maps no pages for those it lacks.
    fn take(locked: &Locked, count: usize) -> Option<Self> {
        let left = PAGES_LEFT.get(locked);
        // Before the first run there is no place left, and none is carved from where it lies.
        let from = left.at.unwrap_or(NonNull::dangling());
        let carved = left.places.min(count);
        let lacking = count.checked_sub(carved)?;
        // SAFETY: `carved` is at most the places the run has left from `from`.
        let mut rest = PagesLeft {
            at: Some(unsafe { from.add(carved) }),
            places: left.places.checked_sub(carved)?,
        };
        let mut fresh = (NonNull::dangling(), 0);
        if lacking > 0 {
            let row = core::mem::size_of::<GrownRow>();
            // The run's last bytes are the host's, which gives a run back as a library's image goes.
            let bytes = lacking
                .checked_mul(row)?
                .checked_add(wz_host_sync::pages::KEPT_NOTE)?
                .checked_next_multiple_of(wz_host_sync::pages::ALIGN)?;
            let past = bytes
                .checked_sub(wz_host_sync::pages::KEPT_NOTE)?
                .checked_div(row)?
                .checked_sub(lacking)?;
            let base = wz_host_sync::pages::reserve_kept(bytes)?.cast::<GrownRow>();
            fresh = (base, lacking);
            rest = PagesLeft {
                // SAFETY: the run holds `lacking` places and `past` more.
                at: Some(unsafe { base.add(lacking) }),
                places: past,
            };
        }
        PAGES_LEFT.set(locked, rest);
        Some(Self {
            runs: [(from, carved), fresh],
        })
    }
}

/// A table of rows of the storage policy its parameters name: `FIXED` rows in static memory, and
/// where `GROWS` holds the rows it took from the heap, newest first, each kept for the next open
/// once its session closed. The two policies are two instances of it ([`RowSource`]); how a row
/// is claimed, filled, cleared and reached is written once.
struct EngineRows<const FIXED: usize, const GROWS: bool> {
    fixed: [Row; FIXED],
    grown: UnderLock<Option<&'static GrownRow>>,
    /// One more than the count of sessions the table is held to ([`RowClaim::hold_to`]), and zero
    /// while it is held to none, so the image keeps no initialised bytes of the table.
    held: UnderLock<usize>,
}

impl<const FIXED: usize, const GROWS: bool> EngineRows<FIXED, GROWS> {
    /// A table that holds no engine and is held to no count.
    const fn new() -> Self {
        Self {
            fixed: [const { Row::marked(0) }; FIXED],
            grown: UnderLock::new(None),
            held: UnderLock::new(0),
        }
    }

    /// Every row of the table: its static rows, then those it took of the heap, newest first.
    fn rows<'a>(&'static self, locked: &'a Locked) -> impl Iterator<Item = &'static Row> + 'a {
        let first = if GROWS { self.grown.get(locked) } else { None };
        let grown = core::iter::successors(first, move |kept| kept.next.get(locked));
        self.fixed.iter().chain(grown.map(|kept| &kept.row))
    }

    /// Take a vacant row for an engine an open is about to make: of the rows of the table that hold
    /// no engine and that no open took, the one at the lowest generation, so the opens wear the rows
    /// evenly toward their retirement, and past them on the heap policy one more row of the heap,
    /// kept by the table from then on. `None` when every row of a fixed table is held or taken, when
    /// as many sessions are open as the count the table is held to, or when the heap has no room for
    /// one more row. The one body every open calls, out of line.
    #[inline(never)]
    fn claim(&'static self) -> Option<RowClaim> {
        ROWS_LOCK.with(|locked| {
            let locked: &Locked = locked;
            let mut vacant: Option<&Row> = None;
            let mut open: usize = 0;
            // One look in the loop's own body: an adapter's fold writes it once for the rows in
            // static memory and once for those the table grew by.
            for row in self.rows(locked) {
                if row.is_vacant(locked)
                    && vacant.is_none_or(|least| generation(row.mark()) < generation(least.mark()))
                {
                    vacant = Some(row);
                }
                open = open.saturating_add(usize::from(row.counts(locked)));
            }
            // One more than the count: past it with as many open, held to none at zero.
            if self
                .held
                .get(locked)
                .checked_sub(1)
                .is_some_and(|most| open >= most)
            {
                return None;
            }
            if let Some(row) = vacant {
                row.set_mark(row.mark() | CLAIMED);
                return Some(RowClaim { row });
            }
            if !GROWS {
                return None;
            }
            // Grown with the lock held: neither the allocator nor the system's pages take a lock of
            // the rows, and a claim is one taking of the lock, whichever row it finds.
            let grown = GrownRow::linked(locked, 1, CLAIMED, self.grown.get(locked))?;
            self.grown.set(locked, Some(grown));
            Some(RowClaim { row: &grown.row })
        })
    }

    /// Hold the table to `sessions` sessions open at once ([`RowClaim::hold_to`]): on the heap
    /// policy the table grows by the rows it lacks now, at once. Refused while a session holds a
    /// row, and when there is no room for the rows it lacks; either way the table is as it was.
    fn hold_to(&'static self, sessions: usize) -> Result<(), RowsRefused> {
        ROWS_LOCK.with(|locked| {
            let locked: &Locked = locked;
            if self.rows(locked).any(|row| row.is_open(locked)) {
                return Err(RowsRefused::Open);
            }
            if GROWS {
                let rows = self.rows(locked).count();
                if let Some(lacking) = sessions.checked_sub(rows).filter(|&lacking| lacking > 0) {
                    let first = GrownRow::linked(locked, lacking, 0, self.grown.get(locked))
                        .ok_or(RowsRefused::NoMemory)?;
                    self.grown.set(locked, Some(first));
                }
            }
            self.held.set(locked, sessions.saturating_add(1));
            Ok(())
        })
    }

    /// Whether `ask` answers `true` of an engine in the table, each asked under a count of it taken
    /// for the ask, with no lock held. The rows are walked by their place, the lock taken anew for
    /// each: a table that grows meanwhile puts its new rows before those walked, so the walk may ask
    /// an engine twice and misses none that was in the table as it began.
    ///
    /// # Safety
    /// Every engine put in the table is an `E`.
    #[cfg(any(
        all(any(feature = "query", feature = "send-wait"), feature = "threads"),
        all(test, feature = "std", feature = "query")
    ))]
    unsafe fn any<E>(&'static self, ask: impl Fn(&E) -> bool) -> bool {
        let mut from: usize = 0;
        loop {
            let found = ROWS_LOCK.with(|locked| {
                let locked: &Locked = locked;
                self.rows(locked)
                    .enumerate()
                    .skip(from)
                    .find_map(|(at, row)| {
                        let engine = row.engine.get(locked)?;
                        // SAFETY: the row holds an engine a fill put there, an `E` by the caller's
                        // contract, whose place stands while the row holds it
                        // (`RowClaim::fill`); the count is taken under the lock the clear takes
                        // it out under.
                        let held = unsafe { Shared::retain_live(engine.cast::<E>()) }?;
                        Some((at, held))
                    })
            });
            let Some((at, held)) = found else {
                return false;
            };
            // The count is let go of with the lock free: the last holder's drop takes it.
            if ask(&held) {
                return true;
            }
            from = at.saturating_add(1);
        }
    }

    /// Let go of the count the table is held to: the opens are bound by the table's rows alone
    /// again. `false`, the count kept, while a session holds a row, one closed with a call of it
    /// running among them.
    fn let_go_of_count(&'static self) -> bool {
        ROWS_LOCK.with(|locked| {
            let locked: &Locked = locked;
            if self.rows(locked).any(|row| row.is_open(locked)) {
                return false;
            }
            self.held.set(locked, 0);
            true
        })
    }
}

/// Where the process's table of engines takes its rows from, by a storage policy of the session
/// core (`wz_session_core::bounded`): the build's policy (`Profile`) names the table the process
/// opens its sessions in ([`ENGINES`]).
trait RowSource {
    /// The table of rows of the policy.
    type Rows: Sync + 'static;
}

/// The rows a heap table keeps in static memory: on a host whose rows come from its pages, those of
/// a process of two sessions, so that no page is mapped for a row of 24 bytes; and none elsewhere,
/// where a row in static memory is RAM a build that opens no session would hold.
const HOST_ROWS: usize = if cfg!(feature = "host-pages") { 2 } else { 0 };

/// The heap policy: a row of the heap for an open that finds none vacant past the build's first
/// ([`HOST_ROWS`]), kept for the next open, and no bound but the heap's.
impl RowSource for Heap {
    type Rows = EngineRows<HOST_ROWS, true>;
}

/// The fixed policy: the build's `ENGINE_ROWS` rows in static memory, the one bound of the
/// sessions open at once, and nothing of the heap.
impl RowSource for Static {
    type Rows = EngineRows<{ caps::ENGINE_ROWS }, false>;
}

/// The process's table of engines, of the build's storage policy.
static ENGINES: <Profile as RowSource>::Rows = EngineRows::new();

/// Whether `ask` answers `true` of a session's engine the process has open ([`EngineRows::any`]).
///
/// # Safety
/// Every session the process opens is an `E`.
// Out of line: asked where a wait is about to be made, and nowhere else.
#[cfg(all(any(feature = "query", feature = "send-wait"), feature = "threads"))]
#[inline(never)]
pub(super) unsafe fn any_open<E>(ask: impl Fn(&E) -> bool) -> bool {
    // SAFETY: the caller's.
    unsafe { ENGINES.any(ask) }
}

/// A reach of an engine of type `E` through its row: where the row lies and the generation it was
/// at, copied freely, keeping nothing of the engine standing.
pub(crate) struct ReachEngine<E> {
    at: EngineAt,
    engine: PhantomData<fn() -> E>,
}

impl<E> Clone for ReachEngine<E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E> Copy for ReachEngine<E> {}

impl<E> PartialEq for ReachEngine<E> {
    fn eq(&self, other: &Self) -> bool {
        self.at == other.at
    }
}

impl<E> ReachEngine<E> {
    /// A reach of no engine: it reaches nothing and clears nothing, as a reach kept past its
    /// engine's close does. What a holder made with no session holds.
    pub(crate) const fn vacant() -> Self {
        Self::named(EngineAt {
            row: core::ptr::null(),
            generation: 0,
        })
    }

    pub(super) const fn named(at: EngineAt) -> Self {
        Self {
            at,
            engine: PhantomData,
        }
    }

    /// The row the reach names and the generation it names it at.
    #[cfg(feature = "link-accessors")]
    pub(super) const fn at(&self) -> EngineAt {
        self.at
    }

    /// The row the reach names; `None` for a vacant reach.
    fn row(&self) -> Option<&'static Row> {
        // SAFETY: a reach names no row (null) or where a row lies that `RowClaim::fill` put an
        // engine in: a row of a table in a static, or a row of the heap that no table gives back,
        // either of which stands for as long as the process.
        unsafe { self.at.row.cast::<Row>().as_ref() }
    }

    /// Take the engine out of its row, at its session's close: no reach of it reaches it from
    /// then on, and the row is vacant for the next open, which numbers its entities from
    /// `next_floor` (`SessionTables::next_generation_floor`); with none, the session spent the
    /// generations, and the row is retired. A count taken before is kept until it is given back.
    /// A reach whose row moved on already takes nothing out.
    pub(crate) fn close(&self, next_floor: Option<u32>) {
        end_row(self.row(), self.at.generation, next_floor, false);
    }

    /// [`Self::close`] of a session a call of which may run still: every reach ends as there, and the
    /// engine stays in its row, asked whether a thread is inside a call of it ([`any_open`]), until it
    /// is taken out ([`Self::vacate`]), the row vacant from then on.
    #[cfg(all(any(feature = "query", feature = "send-wait"), feature = "threads"))]
    pub(super) fn leave(&self, next_floor: Option<u32>) {
        end_row(self.row(), self.at.generation, next_floor, true);
    }

    /// Take `engine` out of the row of this reach where its close left it there ([`Self::leave`]):
    /// nothing where its row holds none, or a later session's.
    #[cfg(all(any(feature = "query", feature = "send-wait"), feature = "threads"))]
    pub(super) fn vacate(&self, engine: NonNull<E>) {
        vacate_row(self.row(), engine.cast());
    }

    /// [`Self::close`] of a session whose entities' generations do not matter to the test.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn clear(&self) {
        self.close(Some(0));
    }

    /// Mark the engine's session as ended on its own, its engine kept in its row: what a session
    /// a step ended says (its dial role's link lost, with no redial), so that a reach of it is no
    /// longer current ([`Self::is_current`]) though it still reaches the engine. A reach whose row
    /// moved on marks nothing; the close that follows clears the mark with the row.
    pub(crate) fn end(&self) {
        let Some(row) = self.row() else {
            return;
        };
        ROWS_LOCK.with(|locked| {
            let mark = row.mark();
            if generation(mark) == self.at.generation && row.engine.get(locked).is_some() {
                row.set_mark(mark | ENDED);
            }
        });
    }

    /// Whether the engine is in its row and its session has not ended: what a reply asks before
    /// anything else, answered by one load of the row's mark, with no lock and no count of the
    /// engine. A close moves the generation on, and a step that ends the session marks it before
    /// it says the session closed, so a reach that is not current reaches a closed session or
    /// none. A vacant reach is never current.
    pub(crate) fn is_current(&self) -> bool {
        self.row()
            .is_some_and(|row| row.mark.load(Ordering::Acquire) == self.at.generation)
    }

    /// A holder of the engine, with a count of it taken for as long as the answer is held; `None`
    /// once its session closed, or its last holder let go.
    // Out of line: each upgrade of a handle inlined the row's lock and the count's take.
    #[inline(never)]
    pub(crate) fn reach(&self) -> Option<Shared<E>> {
        let row = self.row()?;
        ROWS_LOCK.with(|locked| {
            if generation(row.mark()) != self.at.generation {
                return None;
            }
            let engine = row.engine.get(locked)?;
            // SAFETY: the row holds, at the generation this reach names, the engine the fill that
            // made the reach put there, an `E` that is the value of a `Shared<E>` whose place
            // stands while the row holds it (`RowClaim::fill`); the count is taken under the lock
            // the clear takes it out under.
            unsafe { Shared::retain_live(engine.cast::<E>()) }
        })
    }
}

/// End every reach that names the generation `named` of `row`, unless the row moved on from it or
/// holds no engine, and leave the row the floor `next_floor`, or retire it with none; its engine is
/// taken out unless it `stays`, which the row's mark says ([`LEFT`]). [`ReachEngine::close`] and
/// [`ReachEngine::leave`], of no engine's type, so the session's close and its engine's last drop call
/// one body.
#[inline(never)]
fn end_row(row: Option<&'static Row>, named: u32, next_floor: Option<u32>, stays: bool) {
    let Some(row) = row else {
        return;
    };
    ROWS_LOCK.with(|locked| {
        let mark = row.mark();
        if generation(mark) == named && row.engine.get(locked).is_some() {
            let left = if stays {
                LEFT
            } else {
                row.engine.set(locked, None);
                0
            };
            let Some(floor) = next_floor else {
                row.set_mark(RETIRED | left);
                return;
            };
            row.floor.set(locked, floor);
            row.set_mark(generation(mark).wrapping_add(GENERATION_STEP) | left);
        }
    });
}

/// [`ReachEngine::vacate`], of no engine's type.
#[cfg(all(any(feature = "query", feature = "send-wait"), feature = "threads"))]
#[inline(never)]
fn vacate_row(row: Option<&'static Row>, engine: NonNull<()>) {
    let Some(row) = row else {
        return;
    };
    ROWS_LOCK.with(|locked| {
        if row.engine.get(locked) == Some(engine) {
            row.engine.set(locked, None);
            row.set_mark(row.mark() & !LEFT);
        }
    });
}

#[cfg(feature = "query")]
impl<E: FanCanceller> ReachEngine<E> {
    /// What ends a get this engine issued, named by the get's token link, reached through the
    /// engine's row: nothing of the engine is kept standing, and a link that ends past the
    /// session's close reaches nothing.
    pub(crate) fn canceller(self) -> Canceller {
        Canceller {
            at: self.at,
            ends: Self::fan_ended,
        }
    }

    /// Tell the engine `at` names `end` while it can be reached, under a count of it taken for
    /// the call: what [`Self::canceller`] names, of the reach's own type.
    fn fan_ended(at: EngineAt, end: FanEnd) {
        if let Some(engine) = Self::named(at).reach() {
            end.tell(&*engine);
        }
    }
}

/// Why the process's table of engines was not held to a count of sessions
/// ([`RowClaim::hold_to`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowsRefused {
    /// A session holds a row of the table, or an open has claimed one: the count would leave it
    /// out while it is open.
    Open,
    /// There was no room for the rows the count asks: the heap's, or on a host whose rows come
    /// from its pages (`host-pages`), the system's.
    NoMemory,
}

/// A row taken for an engine an open is making ([`Self::take`]): no other open takes it, and no
/// reach reaches anything through it, until it is filled; let go of unfilled, it is vacant again.
pub struct RowClaim {
    row: &'static Row,
}

impl RowClaim {
    /// Take a row of the process's table for an engine an open is about to make, before it
    /// reserves anything for it, where the build's storage policy says: a vacant row of the
    /// table, or on the heap policy one more row of the heap. `None` when a fixed table has every
    /// row held or taken, when the table is held to a count of sessions all open
    /// ([`Self::hold_to`]), or when the heap has no room for a row, which refuses the open of one
    /// more session.
    pub fn take() -> Option<Self> {
        ENGINES.claim()
    }

    /// The generation the session opened in the row numbers its entities from: where the last
    /// session the row held left it ([`ReachEngine::close`]).
    pub(crate) fn floor(&self) -> u32 {
        ROWS_LOCK.with(|locked| self.row.floor.get(locked))
    }

    /// Hold the process's table to `sessions` sessions open at once: the count a program states
    /// through the doors that reserve an ABI's pools. An open past them is refused by its claim
    /// ([`Self::take`]) until the count is let go of ([`Self::let_go_of_count`]). A session closed
    /// while a call of it runs is not counted from its close on. On the heap policy the table takes
    /// the rows it lacks of the heap now, and one more only for an open that finds each of them
    /// retired or its last session's call running still; on the fixed policy a count past the
    /// table's rows is held to them. Refused while a session holds a row
    /// or an open has claimed one ([`RowsRefused::Open`]), and when the heap has no room for the
    /// rows ([`RowsRefused::NoMemory`]): either way the table, and the heap, are as they were.
    pub fn hold_to(sessions: usize) -> Result<(), RowsRefused> {
        ENGINES.hold_to(sessions)
    }

    /// Let go of the count of sessions the process's table is held to ([`Self::hold_to`]), so the
    /// opens take rows as the storage policy says again: what the doors that give an ABI's pools
    /// up ask. `false`, and the count kept, while a session holds a row, one closed with a call of
    /// it running among them, or an open has claimed one;
    /// `true` too when the table is held to no count.
    pub fn let_go_of_count() -> bool {
        ENGINES.let_go_of_count()
    }

    /// The reach of the engine the row is filled with ([`Self::fill`]), which reaches nothing until
    /// then: no other open moves the row's generation while it is claimed.
    pub(crate) fn reach<E>(&self) -> ReachEngine<E> {
        ReachEngine::named(EngineAt {
            row: self.row.at(),
            generation: generation(self.row.mark()),
        })
    }

    /// Put `engine` in the row and answer the reach of it there.
    ///
    /// # Safety
    /// `engine` is what `Shared::as_ptr` answers of a holder of a `Shared<E>`, and its place
    /// stands until [`ReachEngine::clear`] is called on the reach answered.
    pub(crate) unsafe fn fill<E: Send + Sync>(self, engine: NonNull<E>) -> ReachEngine<E> {
        let (row, reach) = (self.row, self.reach());
        core::mem::forget(self);
        ROWS_LOCK.with(|locked| {
            row.set_mark(row.mark() & !CLAIMED);
            row.engine.set(locked, Some(engine.cast::<()>()));
        });
        reach
    }
}

impl Drop for RowClaim {
    fn drop(&mut self) {
        let_go_unfilled(self.row);
    }
}

/// Let go of `row`, claimed and never filled, so the next open may take it: the drop of a
/// [`RowClaim`], one body for every way an open fails after its claim.
#[inline(never)]
fn let_go_unfilled(row: &'static Row) {
    ROWS_LOCK.with(|_| row.set_mark(row.mark() & !CLAIMED));
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    /// An engine counted by its holders, as the cooperative engine is.
    fn engine() -> Shared<u32> {
        Shared::try_boxed(0).expect("the heap has room for the engine")
    }

    /// The engine `held` put in a row `table` lends, as an open puts its engine.
    fn put<const FIXED: usize, const GROWS: bool>(
        table: &'static EngineRows<FIXED, GROWS>,
        held: &Shared<u32>,
    ) -> Option<ReachEngine<u32>> {
        let claim = table.claim()?;
        // SAFETY: every test clears what it put before its engine goes.
        Some(unsafe { claim.fill(Shared::as_ptr(held)) })
    }

    /// How many rows `table` took of the heap.
    fn grown<const FIXED: usize, const GROWS: bool>(
        table: &'static EngineRows<FIXED, GROWS>,
    ) -> usize {
        ROWS_LOCK.with(|locked| {
            let locked: &Locked = locked;
            core::iter::successors(table.grown.get(locked), |kept| kept.next.get(locked)).count()
        })
    }

    /// An open engine is reached with a count taken for the length of the use, given back when the
    /// reach is let go. Turned red by a reach that takes no count, or one never given back.
    #[test]
    fn an_open_engine_is_reached_with_a_count_for_the_use() {
        static TABLE: EngineRows<0, true> = EngineRows::new();
        let held = engine();
        let reach = put(&TABLE, &held).expect("a row of the heap");
        let reached = reach.reach().expect("the engine is open");
        assert!(Shared::ptr_eq(&reached, &held), "the engine put in the row");
        assert_eq!(Shared::holders(&held), 2, "the reach holds a count");
        drop(reached);
        assert_eq!(Shared::holders(&held), 1, "given back with the reach");
        reach.clear();
    }

    /// The reach a claim answers is the one its row is filled with: it reaches nothing until the row
    /// is filled, and the engine put there from then on. Turned red by a claim that names another
    /// generation than the row takes.
    #[test]
    fn a_claims_reach_is_the_engine_its_row_is_filled_with() {
        static TABLE: EngineRows<1, false> = EngineRows::new();
        let held = engine();
        let claim = TABLE.claim().expect("the one row");
        let ahead: ReachEngine<u32> = claim.reach();
        assert!(ahead.reach().is_none(), "nothing in the row yet");
        // SAFETY: cleared below, before its engine goes.
        let filled = unsafe { claim.fill(Shared::as_ptr(&held)) };
        let reached = ahead.reach().expect("the engine put in the row");
        assert!(Shared::ptr_eq(&reached, &held));
        drop(reached);
        filled.clear();
        assert!(ahead.reach().is_none(), "and gone with it");
    }

    /// On the fixed policy the table's rows are the one bound: with every row holding an open
    /// session, the claim of one more open is refused and nothing is taken of the heap; the close of
    /// one vacates its row, which the next open takes at the next generation, and the table is full
    /// again. Turned red by a fixed table that grows past its rows (`if !GROWS` in `claim`), or a
    /// close that leaves the row held or its generation where it was.
    #[test]
    fn a_fixed_table_refuses_the_open_past_its_rows_until_a_close_vacates_one() {
        static TABLE: EngineRows<3, false> = EngineRows::new();
        let engines: Vec<Shared<u32>> = (0..3).map(|_| engine()).collect();
        let reaches: Vec<ReachEngine<u32>> = engines
            .iter()
            .map(|held| put(&TABLE, held).expect("a vacant row"))
            .collect();
        assert!(TABLE.claim().is_none(), "the fourth open is refused");
        assert_eq!(grown(&TABLE), 0, "a fixed table takes nothing of the heap");

        let closed = reaches[1];
        closed.clear();
        let next = engine();
        let reopened = put(&TABLE, &next).expect("the row the close vacated");
        assert_eq!(
            reopened.at.row, closed.at.row,
            "the vacated row is the one taken"
        );
        assert_eq!(
            reopened.at.generation,
            closed.at.generation.wrapping_add(GENERATION_STEP),
            "its generation moved on"
        );
        assert!(TABLE.claim().is_none(), "the table is full again");
        for reach in reaches.iter().chain([&reopened]) {
            reach.clear();
        }
    }

    /// On the heap policy the sessions open at once have no bound of the table: eleven open at
    /// once, each on a row of the heap; the close of one leaves its row to the table, and the next
    /// open takes that row at the next generation and takes nothing more of the heap. Turned red by
    /// a heap table that refuses past a count, takes a row of the heap while one it kept is vacant
    /// (`first` in `claim`), or reuses a row at its old generation.
    #[test]
    fn a_heap_table_opens_eleven_at_once_and_lends_a_closed_ones_row_to_the_next_open() {
        static TABLE: EngineRows<0, true> = EngineRows::new();
        let engines: Vec<Shared<u32>> = (0..11).map(|_| engine()).collect();
        let reaches: Vec<ReachEngine<u32>> = engines
            .iter()
            .map(|held| put(&TABLE, held).expect("a row of the heap"))
            .collect();
        assert_eq!(
            grown(&TABLE),
            11,
            "a row of the heap for each session open at once"
        );
        assert!(
            reaches.iter().all(|reach| reach.reach().is_some()),
            "every open session is reached"
        );

        let closed = reaches[4];
        closed.clear();
        let next = engine();
        let reopened = put(&TABLE, &next).expect("the row the close vacated");
        assert_eq!(
            reopened.at.row, closed.at.row,
            "the table kept the row for the next open"
        );
        assert_eq!(
            reopened.at.generation,
            closed.at.generation.wrapping_add(GENERATION_STEP),
            "its generation moved on"
        );
        assert_eq!(grown(&TABLE), 11, "nothing more is taken of the heap");
        for reach in reaches.iter().chain([&reopened]) {
            reach.clear();
        }
        assert!(
            engines.iter().all(|held| Shared::holders(held) == 1),
            "the table holds no count of an engine"
        );
    }

    /// A reach kept past the close reaches nothing and is not current, even once its row holds
    /// the engine of the next open; that engine's reach reaches it, and the old reach's clear and
    /// end touch nothing of it. The same on either policy, the table holding one row so the next
    /// open takes the closed one's. Turned red by a close that leaves the generation where it
    /// was, a reach that reads the engine before the generation, or a clear that empties a row
    /// another engine holds.
    fn a_reach_kept_past_its_close_reaches_nothing_in<const FIXED: usize, const GROWS: bool>(
        table: &'static EngineRows<FIXED, GROWS>,
    ) {
        let first = engine();
        let old = put(table, &first).expect("a vacant row");
        old.clear();
        assert!(old.reach().is_none(), "closed, it is not reached");
        assert!(!old.is_current(), "closed, it is not current");
        let second = engine();
        let new = put(table, &second).expect("the vacated row");
        assert_eq!(new.at.row, old.at.row, "the next open is in the same row");
        assert!(
            old.reach().is_none(),
            "the row's new engine is not the old reach's"
        );
        assert!(!old.is_current(), "nor is the old reach current");
        old.clear();
        old.end();
        assert!(new.reach().is_some(), "an old clear takes nothing out");
        assert!(new.is_current(), "an old end ends nothing");
        assert_eq!(
            Shared::holders(&first),
            1,
            "nothing was taken of the closed engine"
        );
        new.clear();
    }

    #[test]
    fn a_reach_kept_past_its_close_reaches_nothing_on_the_fixed_policy() {
        static TABLE: EngineRows<1, false> = EngineRows::new();
        a_reach_kept_past_its_close_reaches_nothing_in(&TABLE);
    }

    #[test]
    fn a_reach_kept_past_its_close_reaches_nothing_on_the_heap_policy() {
        static TABLE: EngineRows<0, true> = EngineRows::new();
        a_reach_kept_past_its_close_reaches_nothing_in(&TABLE);
        assert_eq!(grown(&TABLE), 1, "the second open took the first one's row");
    }

    /// A reach of no engine reaches nothing, and its clear takes no engine out of any row.
    /// Turned red by a vacant reach that names a row.
    #[test]
    fn a_vacant_reach_reaches_nothing() {
        static TABLE: EngineRows<1, false> = EngineRows::new();
        let held = engine();
        let reach = put(&TABLE, &held).expect("a vacant row");
        let vacant = ReachEngine::<u32>::vacant();
        assert!(vacant.reach().is_none());
        assert!(!vacant.is_current());
        vacant.clear();
        assert!(reach.reach().is_some(), "the vacant clear took nothing out");
        assert_eq!(Shared::holders(&held), 1);
        reach.clear();
    }

    /// A claim let go of unfilled leaves its row vacant for the next open, on either policy, and a
    /// heap table takes no other row for it. Turned red by a claim whose drop leaves the row taken.
    #[test]
    fn a_claim_let_go_of_unfilled_leaves_its_row_vacant() {
        static FIXED: EngineRows<1, false> = EngineRows::new();
        static GROWN: EngineRows<0, true> = EngineRows::new();
        drop(FIXED.claim().expect("a vacant row"));
        assert!(FIXED.claim().is_some(), "the row let go of is vacant again");
        drop(GROWN.claim().expect("a row of the heap"));
        drop(GROWN.claim().expect("the row let go of"));
        assert_eq!(grown(&GROWN), 1, "the row let go of was taken again");
    }

    /// A row is the place of its engine and two words of 32 bits beside it, its mark and the
    /// generation its next session numbers from, under no lock of its own;
    /// a reach is where the row lies and its generation. The heap policy's table holds in static
    /// memory the word that keeps its rows of the heap, the count it is held to and the build's first
    /// rows ([`HOST_ROWS`]), none but on a host whose rows are its pages', and the fixed policy's
    /// holds the build's rows beside the same; the process's table is the
    /// build's policy's. Turned red by a row that holds a lock or a table of operations, or a
    /// policy that names the other's table.
    #[test]
    fn a_policy_names_its_table_and_a_row_is_its_engine_and_its_mark() {
        let word = core::mem::size_of::<usize>();
        assert!(core::mem::size_of::<Row>() <= word + 2 * core::mem::size_of::<u32>());
        assert_eq!(
            core::mem::size_of::<ReachEngine<u32>>(),
            core::mem::size_of::<EngineAt>()
        );
        let heap = core::mem::size_of::<<Heap as RowSource>::Rows>();
        let rows = HOST_ROWS * core::mem::size_of::<Row>();
        assert_eq!(rows == 0, cfg!(not(feature = "host-pages")));
        assert!(heap - rows <= 2 * word, "the heap policy's word and count");
        let fixed = core::mem::size_of::<<Static as RowSource>::Rows>();
        assert_eq!(
            fixed,
            caps::ENGINE_ROWS * core::mem::size_of::<Row>() + heap - rows
        );
        let built = if wz_session_core::bounded::ENFORCES_CAPACITY {
            fixed
        } else {
            heap
        };
        assert_eq!(core::mem::size_of_val(&ENGINES), built);
    }

    /// Whether the next open of `table` is refused, the claim it took, if any, let go of at once.
    fn refuses<const FIXED: usize, const GROWS: bool>(
        table: &'static EngineRows<FIXED, GROWS>,
    ) -> bool {
        table.claim().is_none()
    }

    /// A fixed table held to two of its three rows lets two sessions open and refuses the third,
    /// keeps the count while a session holds a row, and once the count is let go of every row is
    /// taken again; a reach kept past its close reaches nothing throughout. Turned red by a claim
    /// that asks no count (`held` in `claim`), or a count let go of while a session is open
    /// (`is_open` in `let_go_of_count`).
    #[test]
    fn a_fixed_table_held_to_a_count_refuses_the_open_past_it_until_the_count_is_let_go_of() {
        static TABLE: EngineRows<3, false> = EngineRows::new();
        assert_eq!(TABLE.hold_to(2), Ok(()));
        let engines: Vec<Shared<u32>> = (0..3).map(|_| engine()).collect();
        let first = put(&TABLE, &engines[0]).expect("a row within the count");
        let second = put(&TABLE, &engines[1]).expect("a row within the count");
        assert!(refuses(&TABLE), "the open past the count is refused");
        assert!(!TABLE.let_go_of_count(), "kept while a session holds a row");
        assert!(refuses(&TABLE), "and still held to it");
        first.clear();
        let third = put(&TABLE, &engines[2]).expect("the row the close vacated");
        assert!(refuses(&TABLE), "the count is two sessions open at once");
        second.clear();
        third.clear();
        assert!(TABLE.let_go_of_count(), "let go of with no session open");
        let reaches: Vec<ReachEngine<u32>> = engines
            .iter()
            .map(|held| put(&TABLE, held).expect("every row is taken again"))
            .collect();
        assert!(refuses(&TABLE), "the table's own rows still bound it");
        assert!(first.reach().is_none() && !first.is_current());
        for reach in &reaches {
            reach.clear();
        }
    }

    /// A heap table held to a count takes the rows it lacks of the heap at once, lets that many
    /// sessions open, refuses the next without taking a row of the heap for it, and once the count
    /// is let go of takes rows of the heap for the opens again. Turned red by a claim that grows the
    /// table past the count (`self.held` in `claim`), or a count that takes no row of the heap.
    #[test]
    fn a_heap_table_held_to_a_count_takes_its_rows_at_once_and_none_past_them() {
        static TABLE: EngineRows<0, true> = EngineRows::new();
        assert_eq!(TABLE.hold_to(2), Ok(()));
        assert_eq!(grown(&TABLE), 2, "the count's rows, taken before any open");
        let engines: Vec<Shared<u32>> = (0..3).map(|_| engine()).collect();
        let reaches: Vec<ReachEngine<u32>> = engines[..2]
            .iter()
            .map(|held| put(&TABLE, held).expect("a row of the count"))
            .collect();
        assert!(refuses(&TABLE), "the open past the count is refused");
        assert_eq!(grown(&TABLE), 2, "and took no row of the heap");
        assert!(!TABLE.let_go_of_count(), "kept while a session holds a row");
        for reach in &reaches {
            reach.clear();
        }
        assert!(TABLE.let_go_of_count());
        let more: Vec<ReachEngine<u32>> = engines
            .iter()
            .map(|held| put(&TABLE, held).expect("the heap gives a row again"))
            .collect();
        assert_eq!(grown(&TABLE), 3, "one more row of the heap for the third");
        for reach in &more {
            reach.clear();
        }
    }

    /// A heap table that kept more rows from earlier opens than the count it is held to is held to
    /// the count all the same: one session opens, the second is refused though a kept row is vacant.
    /// Turned red by a claim that takes a vacant row before it asks the count.
    #[test]
    fn a_count_withholds_the_kept_rows_past_it() {
        static TABLE: EngineRows<0, true> = EngineRows::new();
        let engines: Vec<Shared<u32>> = (0..3).map(|_| engine()).collect();
        let earlier: Vec<ReachEngine<u32>> = engines
            .iter()
            .map(|held| put(&TABLE, held).expect("a row of the heap"))
            .collect();
        for reach in &earlier {
            reach.clear();
        }
        assert_eq!(TABLE.hold_to(1), Ok(()));
        assert_eq!(grown(&TABLE), 3, "no row is given back");
        let open = put(&TABLE, &engines[0]).expect("the one row of the count");
        assert!(refuses(&TABLE), "a kept row past the count is not taken");
        assert!(
            earlier.iter().all(|reach| reach.reach().is_none()),
            "a reach kept past its close reaches nothing"
        );
        open.clear();
        assert!(TABLE.let_go_of_count());
    }

    /// A session closed while a call of it runs, its engine in its row still, is not one of the
    /// sessions a count holds a table to: the next opens beside it, on a row of its own, and the one
    /// past that is refused, then and once the row is vacated. The count is kept until then. The
    /// CONTROL is the open refused before the close. Turned red by a claim that counts the row a
    /// close left its engine in (`Row::counts`), or one that counts none.
    #[cfg(all(feature = "query", feature = "threads"))]
    #[test]
    fn a_session_closed_in_a_call_of_it_is_not_counted() {
        fn holds_to_one<const FIXED: usize, const GROWS: bool>(
            table: &'static EngineRows<FIXED, GROWS>,
        ) {
            let (first, second) = (engine(), engine());
            assert_eq!(table.hold_to(1), Ok(()));
            let left = put(table, &first).expect("the count's one session");
            assert!(refuses(table), "CONTROL: open, it is the count");
            left.leave(Some(7));
            let next = put(table, &second).expect("closed, it is not counted");
            assert_ne!(next.at.row, left.at.row, "its row is not taken");
            assert!(refuses(table), "the next one is the count");
            next.clear();
            assert!(!table.let_go_of_count(), "kept while its call runs");
            left.vacate(Shared::as_ptr(&first));
            let again = put(table, &second).expect("the count's one session");
            assert!(refuses(table), "the row it vacated adds none");
            again.clear();
            assert!(table.let_go_of_count());
        }
        static GROWN: EngineRows<0, true> = EngineRows::new();
        static HOST: EngineRows<2, true> = EngineRows::new();
        static FIXED: EngineRows<2, false> = EngineRows::new();
        holds_to_one(&GROWN);
        holds_to_one(&HOST);
        holds_to_one(&FIXED);
    }

    /// A heap table held to a count still opens that many sessions once a row of it is retired: it
    /// takes one more row for it. Turned red by a held table that takes no row past those the count
    /// took.
    #[test]
    fn a_retired_row_takes_nothing_from_a_count() {
        static TABLE: EngineRows<0, true> = EngineRows::new();
        let held = engine();
        assert_eq!(TABLE.hold_to(1), Ok(()));
        put(&TABLE, &held)
            .expect("the count's one session")
            .close(None);
        let next = put(&TABLE, &held).expect("a row past the retired one");
        assert!(refuses(&TABLE), "the count is one session still");
        next.clear();
        assert!(TABLE.let_go_of_count());
    }

    /// A row left with its engine by a session that spent the generations is retired all the same:
    /// no open takes it while the engine is there nor once it is vacated. Turned red by a vacate that
    /// gives the row another generation than the close did.
    #[cfg(all(feature = "query", feature = "threads"))]
    #[test]
    fn a_row_left_by_a_session_that_spent_the_generations_is_retired() {
        static TABLE: EngineRows<1, false> = EngineRows::new();
        let held = engine();
        let left = put(&TABLE, &held).expect("the one row");
        left.leave(None);
        assert!(refuses(&TABLE), "its engine is there");
        left.vacate(Shared::as_ptr(&held));
        assert!(refuses(&TABLE), "and it is retired");
    }

    /// A count the heap cannot give rows for is refused and leaves the table as it was: held to no
    /// count, it takes a row of the heap for the next open. Turned red by a refused count that
    /// holds the table all the same (`held` set before the block is taken).
    #[test]
    fn a_count_the_heap_cannot_give_rows_for_is_refused_and_holds_nothing() {
        static TABLE: EngineRows<0, true> = EngineRows::new();
        assert_eq!(TABLE.hold_to(usize::MAX), Err(RowsRefused::NoMemory));
        assert_eq!(grown(&TABLE), 0, "nothing was taken of the heap");
        assert!(!refuses(&TABLE), "the table is held to no count");
    }

    /// The rows a heap table grows by are counted to no thread, whether an open that found none vacant
    /// or a count of the sessions took them: they are the process's, and what else runs beside a test
    /// decides whether its open grows the table. The CONTROL is a value boxed under the same count.
    /// Turned red by a row counted to the thread whose open took it (`GrownPlaces::take`): a session
    /// is then said to have kept 24 bytes past its end.
    #[cfg(not(feature = "host-pages"))]
    #[test]
    fn a_row_the_table_grows_by_is_counted_to_no_thread() {
        use crate::tests::redial_heap::counted;
        static TABLE: EngineRows<0, true> = EngineRows::new();
        static HELD: EngineRows<0, true> = EngineRows::new();
        let mut claims = [None, None];
        let mut held = Err(RowsRefused::Open);
        let allocations = counted(|| {
            claims = [TABLE.claim(), TABLE.claim()];
            held = HELD.hold_to(3);
        });
        assert_eq!(allocations, 0, "none of the thread's own");
        assert!(claims.iter().all(Option::is_some), "every open took a row");
        assert_eq!(held, Ok(()));
        assert_eq!((grown(&TABLE), grown(&HELD)), (2, 3), "of the heap");
        drop(claims);
        assert!(HELD.let_go_of_count());
        assert_eq!(
            counted(|| drop(std::hint::black_box(Box::new(0_u64)))),
            1,
            "CONTROL: the count sees an allocation"
        );
    }

    /// On a host whose rows come from its pages, a heap table grows with nothing of the allocator:
    /// two hundred opens at once, past what one page holds, each on a row of its own, and a second
    /// table held to as many, its rows carved past them. The CONTROL is a value boxed under the
    /// same count, which the count sees. Turned red by a row taken of the allocator (`GrownPlaces`
    /// of the heap built beside `host-pages`), or a carve that lends a place twice (`rest` left
    /// where it was in `GrownPlaces::take`).
    #[cfg(feature = "host-pages")]
    #[test]
    fn a_heap_table_on_the_hosts_pages_grows_with_nothing_of_the_allocator() {
        use crate::tests::redial_heap::counted;
        static TABLE: EngineRows<0, true> = EngineRows::new();
        static HELD: EngineRows<0, true> = EngineRows::new();
        const OPENS: usize = 200;
        let mut claims: Vec<Option<RowClaim>> = Vec::with_capacity(OPENS);
        let mut held = Err(RowsRefused::Open);
        let allocations = counted(|| {
            for _ in 0..OPENS {
                claims.push(TABLE.claim());
            }
            held = HELD.hold_to(OPENS);
        });
        assert_eq!(
            allocations, 0,
            "the table grew with nothing of the allocator"
        );
        assert!(claims.iter().all(Option::is_some), "every open took a row");
        assert_eq!(held, Ok(()), "the count's rows were carved");
        assert_eq!(grown(&TABLE), OPENS, "a row for each open");
        assert_eq!(grown(&HELD), OPENS, "a row for each session of the count");
        let mut places: Vec<usize> = ROWS_LOCK.with(|locked| {
            let locked: &Locked = locked;
            TABLE
                .rows(locked)
                .chain(HELD.rows(locked))
                .map(|row| row.at().addr())
                .collect()
        });
        assert!(
            places
                .iter()
                .all(|at| at % core::mem::align_of::<GrownRow>() == 0),
            "each row is aligned for one"
        );
        places.sort_unstable();
        places.dedup();
        assert_eq!(
            places.len(),
            2 * OPENS,
            "each row lies in a place of its own"
        );
        drop(claims);
        assert!(HELD.let_go_of_count());
        assert_eq!(
            counted(|| drop(std::hint::black_box(Box::new(0_u64)))),
            1,
            "CONTROL: the count sees an allocation"
        );
    }

    /// A heap table with rows in static memory opens its first sessions in them and grows by a row
    /// past them, and a count over them takes only the rows it lacks. The CONTROL is the third open,
    /// which grows the table. Turned red by a table that grows while a static row is vacant, or a
    /// count that takes a row for each session.
    #[test]
    fn a_heap_tables_static_rows_are_taken_before_it_grows() {
        static TABLE: EngineRows<2, true> = EngineRows::new();
        static HELD: EngineRows<2, true> = EngineRows::new();
        let statics: Vec<*const ()> = TABLE.fixed.iter().map(Row::at).collect();
        let held = engine();
        let reaches: Vec<ReachEngine<u32>> = (0..2)
            .map(|_| put(&TABLE, &held).expect("a static row"))
            .collect();
        assert!(reaches.iter().map(|reach| &reach.at.row).eq(statics.iter()));
        assert_eq!(grown(&TABLE), 0, "no row past the static ones");
        let third = put(&TABLE, &held).expect("a row past them");
        assert_eq!(grown(&TABLE), 1, "CONTROL: the table grew by one");
        for reach in reaches.iter().chain([&third]) {
            reach.clear();
        }
        assert_eq!(HELD.hold_to(3), Ok(()));
        assert_eq!(grown(&HELD), 1, "the count lacked one row");
        assert!(HELD.let_go_of_count());
    }

    /// What is left of the host's pages starts as words of zero, so the image keeps no initialised
    /// bytes of it. Turned red by a start that names a place (`NonNull::dangling` in
    /// `NO_PAGES_LEFT`).
    #[cfg(feature = "host-pages")]
    #[test]
    fn the_pages_left_start_as_words_of_zero() {
        // SAFETY: two words, each a pointer or a count, read as two counts.
        let words = unsafe { core::mem::transmute::<PagesLeft, [usize; 2]>(NO_PAGES_LEFT) };
        assert_eq!(words, [0, 0]);
    }

    /// A count asked while a session holds a row, or while an open has claimed one, is refused,
    /// and nothing is withheld: the next open is taken as before. Turned red by a count that
    /// withholds an open session's row (`is_open` in `hold_to`).
    #[test]
    fn a_count_asked_while_a_session_is_open_is_refused_and_withholds_nothing() {
        static TABLE: EngineRows<2, false> = EngineRows::new();
        let held = engine();
        let claim = TABLE.claim().expect("a vacant row");
        assert_eq!(
            TABLE.hold_to(0),
            Err(RowsRefused::Open),
            "an open claimed a row"
        );
        // SAFETY: the engine is cleared out of its row before it goes, below.
        let reach = unsafe { claim.fill(Shared::as_ptr(&held)) };
        assert_eq!(
            TABLE.hold_to(0),
            Err(RowsRefused::Open),
            "a session holds one"
        );
        let other = engine();
        let next = put(&TABLE, &other).expect("nothing was withheld");
        reach.clear();
        next.clear();
    }

    /// A count past a fixed table's rows is held to them, and a count of none refuses every open
    /// on either policy, the heap taking nothing for it; let go of, the opens are taken again.
    /// Turned red by a fixed table that grows past its rows for a count, or a count of none that
    /// lets an open take a row.
    #[test]
    fn a_count_past_a_fixed_tables_rows_is_held_to_them_and_a_count_of_none_refuses_every_open() {
        static FIXED: EngineRows<2, false> = EngineRows::new();
        static GROWN: EngineRows<0, true> = EngineRows::new();
        assert_eq!(FIXED.hold_to(5), Ok(()));
        let engines: Vec<Shared<u32>> = (0..2).map(|_| engine()).collect();
        let reaches: Vec<ReachEngine<u32>> = engines
            .iter()
            .map(|held| put(&FIXED, held).expect("a row of the table"))
            .collect();
        assert!(
            refuses(&FIXED),
            "the table's two rows bound the count of five"
        );
        assert_eq!(grown(&FIXED), 0);
        for reach in &reaches {
            reach.clear();
        }
        assert!(FIXED.let_go_of_count());

        assert_eq!(FIXED.hold_to(0), Ok(()));
        assert_eq!(GROWN.hold_to(0), Ok(()));
        assert!(refuses(&FIXED) && refuses(&GROWN), "no session opens");
        assert_eq!(grown(&GROWN), 0, "nothing was taken of the heap");
        assert!(FIXED.let_go_of_count() && GROWN.let_go_of_count());
        assert!(
            !refuses(&FIXED) && !refuses(&GROWN),
            "the opens are taken again"
        );
    }

    /// An open engine's reach is current. Once its session ends on its own the reach is no longer
    /// current, though it still reaches the engine; the close clears the end with the row, and an
    /// old reach's end marks nothing of the row after. Turned red by an end that marks nothing, an
    /// ended engine no longer reached, a clear that leaves the end on the row for its next engine,
    /// or an old reach that ends it.
    #[test]
    fn an_ended_session_is_reached_but_not_current_until_its_row_is_cleared() {
        static TABLE: EngineRows<1, false> = EngineRows::new();
        let first = engine();
        let old = put(&TABLE, &first).expect("a vacant row");
        assert!(old.is_current(), "an open engine's reach is current");
        old.end();
        assert!(!old.is_current(), "ended, it is not current");
        drop(old.reach().expect("an ended engine is still reached"));
        old.clear();
        assert!(!old.is_current(), "closed, it is not current");
        let row = old.row().expect("the reach names a row");
        assert_eq!(row.mark() & ENDED, 0, "the end went with the clear");
        let second = engine();
        let new = put(&TABLE, &second).expect("the vacated row");
        old.end();
        assert_eq!(
            row.mark() & ENDED,
            0,
            "an old reach ends nothing of the row's next engine"
        );
        assert!(new.is_current());
        assert_eq!(
            Shared::holders(&first),
            1,
            "nothing was kept of the ended engine"
        );
        new.clear();
    }

    /// An engine that ends the gets its links name.
    #[cfg(feature = "query")]
    #[derive(Default)]
    struct Cancels {
        cancelled: std::sync::atomic::AtomicUsize,
        over: std::sync::atomic::AtomicUsize,
    }

    #[cfg(feature = "query")]
    impl FanCanceller for Cancels {
        fn cancel_fan(&self, _key: wz_capi_port::cancellation::FanKey) {
            self.cancelled.fetch_add(1, Ordering::SeqCst);
        }

        fn fan_over(&self, _key: wz_capi_port::cancellation::FanKey) {
            self.over.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A link naming its engine by the engine's row is cancelled through the engine while the
    /// engine is open, the count taken for the cancel given back after it, and a link dropped
    /// uncancelled is told over the same way; once the engine closed, the cancel reaches nothing.
    /// Turned red by an engine canceller that ends no leg, tells the wrong end, keeps the count it
    /// took, or reaches an engine past its close.
    #[cfg(feature = "query")]
    #[test]
    fn a_link_naming_its_engines_row_is_cancelled_only_while_the_engine_is_open() {
        use wz_capi_port::cancellation::{FanKey, TokenLink};
        static TABLE: EngineRows<0, true> = EngineRows::new();
        let Ok(engine) = Shared::try_boxed(Cancels::default()) else {
            panic!("the heap has room for the engine");
        };
        let claim = TABLE.claim().expect("a row of the heap");
        // SAFETY: the engine is cleared out of its row before it goes, below.
        let reach = unsafe { claim.fill(Shared::as_ptr(&engine)) };
        let open = TokenLink::to(reach.canceller(), FanKey::of_row(1));
        open.cancel();
        assert_eq!(
            engine.cancelled.load(Ordering::SeqCst),
            1,
            "the engine ended its legs"
        );
        assert_eq!(
            Shared::holders(&engine),
            1,
            "the cancel's count was given back"
        );
        let dropped = TokenLink::to(reach.canceller(), FanKey::of_row(2));
        drop(dropped);
        assert_eq!(
            engine.over.load(Ordering::SeqCst),
            1,
            "the dropped link is over"
        );
        let closed = TokenLink::to(reach.canceller(), FanKey::of_row(3));
        reach.clear();
        closed.cancel();
        assert_eq!(
            engine.cancelled.load(Ordering::SeqCst),
            1,
            "a closed engine is not reached"
        );
    }

    /// The table's one question is put to each engine it holds and to none it holds no more: past a
    /// vacant row to the last engine, up to the first that answers yes, each count taken for it given
    /// back. The CONTROL is the table before any engine is in it. Turned red by a walk that ends at a
    /// vacant row, that asks an engine past its close, or that keeps the count it took.
    #[cfg(feature = "query")]
    #[test]
    fn the_table_asks_each_engine_it_holds_and_no_other() {
        static TABLE: EngineRows<1, true> = EngineRows::new();
        let asks = |wanted: u32| {
            let asked = core::cell::RefCell::new(Vec::new());
            // SAFETY: every engine put in this table is a `u32`.
            let found = unsafe {
                TABLE.any(|engine: &u32| {
                    asked.borrow_mut().push(*engine);
                    *engine == wanted
                })
            };
            let mut asked = asked.into_inner();
            asked.sort_unstable();
            (found, asked)
        };
        assert_eq!(asks(1), (false, Vec::new()), "CONTROL: an empty table");
        let engines: Vec<Shared<u32>> = (1..=3)
            .map(|number| Shared::try_boxed(number).expect("the heap has room for the engine"))
            .collect();
        let reaches: Vec<ReachEngine<u32>> = engines
            .iter()
            .map(|held| put(&TABLE, held).expect("a row of the heap"))
            .collect();
        assert_eq!(asks(0), (false, vec![1, 2, 3]));
        for number in 1..=3 {
            assert!(asks(number).0, "engine {number}");
        }
        reaches[1].clear();
        assert_eq!(asks(2), (false, vec![1, 3]), "the closed one is not asked");
        for held in &engines {
            assert_eq!(Shared::holders(held), 1, "each count was given back");
        }
        for reach in &reaches {
            reach.clear();
        }
    }

    /// A close that leaves its engine in the row ends every reach of it, while the table's one
    /// question still finds it and no open takes the row, until it is vacated; a holder of an earlier
    /// session of the row vacates nothing of a later one.
    /// Turned red by a leave that takes the engine out or keeps its reaches, or by a vacate that leaves
    /// it there or takes out another's.
    #[cfg(all(feature = "query", feature = "threads"))]
    #[test]
    fn an_engine_left_in_its_row_is_asked_and_not_reached_until_it_is_vacated() {
        static TABLE: EngineRows<1, false> = EngineRows::new();
        // SAFETY: every engine put in this table is a `u32`.
        let asked = || unsafe { TABLE.any(|_: &u32| true) };
        let (first, second) = (engine(), engine());
        let left = put(&TABLE, &first).expect("the one row");
        left.leave(Some(7));
        assert!(left.reach().is_none(), "no reach of it is left");
        assert!(!left.is_current());
        assert!(asked(), "it is still asked");
        assert!(TABLE.claim().is_none(), "and its row is not taken");
        left.vacate(Shared::as_ptr(&first));
        assert!(!asked(), "vacated, it is asked no more");
        let claim = TABLE.claim().expect("the row it vacated");
        assert_eq!(claim.floor(), 7, "at the floor its close left");
        // SAFETY: cleared below, before its engine goes.
        let later = unsafe { claim.fill(Shared::as_ptr(&second)) };
        left.vacate(Shared::as_ptr(&first));
        assert!(later.reach().is_some(), "the later session keeps its row");
        later.clear();
    }

    /// A row whose close reaches its last generation is retired: no open takes it again, so its
    /// generation never wraps, and a reach kept past the close reaches nothing. The CONTROL is the
    /// open made at the generation before the last. Turned red by a retired row taken again
    /// (`RETIRED` in `Row::is_vacant`).
    #[test]
    fn a_row_closed_at_its_last_generation_is_retired() {
        static TABLE: EngineRows<1, false> = EngineRows::new();
        let last = RETIRED.wrapping_sub(GENERATION_STEP);
        ROWS_LOCK.with(|_| {
            if let Some(row) = TABLE.fixed.first() {
                row.set_mark(last);
            }
        });
        let held = engine();
        let reach = put(&TABLE, &held).expect("CONTROL: the row before its last generation");
        assert_eq!(reach.at.generation, last);
        reach.clear();
        assert!(
            TABLE.claim().is_none(),
            "the retired row is taken by no open"
        );
        assert!(
            reach.reach().is_none(),
            "a reach kept past the close reaches nothing"
        );
    }

    /// On the heap policy a retired row is kept and the table grows by another for the next open.
    /// The CONTROL is the row reopened before its last generation. Turned red by a retired row
    /// taken again, or a table that grows no row past it.
    #[test]
    fn a_heap_table_grows_past_a_retired_row() {
        static TABLE: EngineRows<0, true> = EngineRows::new();
        let held = engine();
        put(&TABLE, &held).expect("a row of the heap").clear();
        ROWS_LOCK.with(|locked| {
            let locked: &Locked = locked;
            if let Some(row) = TABLE.rows(locked).next() {
                row.set_mark(RETIRED.wrapping_sub(GENERATION_STEP));
            }
        });
        put(&TABLE, &held).expect("CONTROL: the row kept").clear();
        assert_eq!(grown(&TABLE), 1, "CONTROL: the kept row was reopened");
        let next = put(&TABLE, &held).expect("a row past the retired one");
        assert_eq!(grown(&TABLE), 2, "the table grew past the retired row");
        next.clear();
    }

    /// An open takes the vacant row at the lowest generation, so the opens wear the rows evenly:
    /// after a close the next open takes the row no session has closed yet. The CONTROL is the
    /// first open, which takes the first row. Turned red by a claim that takes the first vacant
    /// row whatever its generation (`min_by_key` in `EngineRows::claim`).
    #[test]
    fn an_open_takes_the_vacant_row_at_the_lowest_generation() {
        static TABLE: EngineRows<2, false> = EngineRows::new();
        let held = engine();
        let rows: Vec<*const ()> = TABLE.fixed.iter().map(Row::at).collect();
        let first = put(&TABLE, &held).expect("a vacant row");
        assert_eq!(Some(&first.at.row), rows.first(), "CONTROL");
        first.clear();
        let second = put(&TABLE, &held).expect("a vacant row");
        assert_eq!(
            Some(&second.at.row),
            rows.get(1),
            "the row no close moved on"
        );
        second.clear();
        let third = put(&TABLE, &held).expect("a vacant row");
        assert_eq!(
            Some(&third.at.row),
            rows.first(),
            "both at one generation: the first"
        );
        third.clear();
    }

    /// A close leaves the row the floor its session's tables name, which the next open of the row
    /// reads from its claim; a close that names none retires the row. Turned red by a close that
    /// leaves no floor (`row.floor.set` in `clear_row`), or one that names none and leaves the
    /// row to the next open.
    #[test]
    fn a_close_leaves_its_row_the_next_floor_or_retires_it() {
        static TABLE: EngineRows<1, false> = EngineRows::new();
        let held = engine();
        let claim = TABLE.claim().expect("a vacant row");
        assert_eq!(claim.floor(), 0, "CONTROL: a row no session held");
        // SAFETY: the test closes what it put before its engine goes.
        let reach = unsafe { claim.fill(Shared::as_ptr(&held)) };
        reach.close(Some(7));
        let claim = TABLE.claim().expect("the row the close vacated");
        assert_eq!(claim.floor(), 7);
        // SAFETY: as above.
        let reach = unsafe { claim.fill(Shared::as_ptr(&held)) };
        reach.close(None);
        assert!(
            TABLE.claim().is_none(),
            "a row whose session spent the generations"
        );
        assert!(reach.reach().is_none(), "and a reach of it reaches nothing");
    }
}
