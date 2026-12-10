// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The listener rows a session holds for an extension: a program's callbacks an extension declares
//! on one of its entities (the advanced subscriber's sample-miss listeners), each a row keyed by its
//! owner, which the table holds and walks without reading the event it hands them.
//!
//! How a row's calls stand beside its retraction is a build switch, `ext-listeners-reentrant`. With
//! it, the calls of a row are counted under the table's lock, and a row's callback is written only
//! while no call reads it, so a call reads it unlocked and a listener may retract itself from inside
//! its own call. A row retracted while a call runs it is let go of by the last such call; the
//! retraction waits for that unless the thread delivers for the session whose rows they are
//! ([`ExtListenerRows::retract_for`]), where the call it would wait for may be its own.
//!
//! A table of a build with the switch is told at its making which of the two it holds
//! ([`ExtListenerRows::write_in`]): a session's `advanced-miss-self-retract` policy, off as
//! zenoh-pico's, makes it hold its rows as a build without the switch does.
//!
//! Without it the rows are held as zenoh-pico holds its miss handlers: a walk calls them with the
//! table's lock held, as zenoh-pico calls them with its subscriber's lock held
//! (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
//! `static inline void __unsafe_ze_advanced_subscriber_trigger_miss_handler_callbacks(`), and a
//! retraction takes that lock, so one made on another thread returns once the walk is done, and no
//! call is counted. A retraction or a declaration made from inside a call of the same table waits
//! for the lock its own walk holds, as zenoh-pico's undeclare does (its lock is not recursive);
//! a program that asks for that names the switch.
//!
//! A table lent with an engine's place holds a fixed number of rows ([`EXT_LISTENER_ROWS`]) and
//! refuses one past them; a table of an engine whose entities are bounded on its heap only by what
//! it is asked for grows by blocks of rows, each added under the lock and never moved or freed while
//! the table stands, since a call reads its row by its address.

use alloc::boxed::Box;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::ManuallyDrop;
use core::ptr::{addr_of_mut, NonNull};

use crate::bounded::PlacedRows;
use crate::callbacks::EngineDeliveries;
use crate::caps::MAX_SAMPLE_MISS_LISTENERS;
use crate::row_callback::CDrop;
#[cfg(feature = "ext-listeners-reentrant")]
use wz_platform::os::{condvar_in, Condvar};
use wz_platform::os::{mutex_in, Mutex, MutexGuard};

/// The rows a table holds in its own place: as many as the session's advanced subscribers may each
/// hold sample-miss listeners.
pub const EXT_LISTENER_ROWS: usize = ListenerRows::ROWS;

/// The storage of a table's own rows ([`EXT_LISTENER_ROWS`] of them).
type ListenerRows = PlacedRows<
    Row,
    {
        let subscribers = crate::caps::MAX_ADVANCED_SUBSCRIBERS;
        subscribers.saturating_mul(MAX_SAMPLE_MISS_LISTENERS)
    },
>;

/// The rows of each block a growing table adds: one subscriber's listeners.
const BLOCK: usize = if MAX_SAMPLE_MISS_LISTENERS == 0 {
    1
} else {
    MAX_SAMPLE_MISS_LISTENERS
};

/// The function a row's callback is: the event, which the table does not read, and the context.
pub type ExtCallFn = unsafe extern "C" fn(event: *const c_void, context: *mut c_void);

/// A program's callback as the program hands it to the table: let go of when it is dropped, so one
/// the table refuses goes with its caller's drop. A row keeps it as a [`HeldListener`].
pub struct ExtListener(HeldListener);

impl ExtListener {
    /// The callback of `call` over `context`, let go of by `drop(context)`.
    ///
    /// # Safety
    /// `call` may be called with `context` from any thread, and from several at once, until
    /// `drop(context)` runs, once, on any thread, after the last call.
    pub unsafe fn raw(call: ExtCallFn, context: *mut c_void, drop: Option<CDrop>) -> Self {
        Self(HeldListener {
            call,
            context,
            drop,
        })
    }

    /// The function to call, with [`Self::context`].
    pub fn function(&self) -> ExtCallFn {
        self.0.call
    }

    /// The context the function is called with.
    pub fn context(&self) -> *mut c_void {
        self.0.context
    }

    /// The callback as a row keeps it, which the row lets go of from then on.
    fn into_held(self) -> HeldListener {
        let kept = ManuallyDrop::new(self);
        kept.0
    }
}

impl Drop for ExtListener {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// A program's callback as a row keeps it: its function, its context and the context's drop, as
/// plain data. A row holds nothing the language drops for it, so the table lets each callback go
/// where it chooses, once: at the row's retraction, or with the table.
#[derive(Clone, Copy)]
pub struct HeldListener {
    call: ExtCallFn,
    context: *mut c_void,
    drop: Option<CDrop>,
}

// SAFETY: made only by `ExtListener::raw`, whose caller states that the function may be called with
// the context, and the drop run, from any thread.
unsafe impl Send for HeldListener {}
// SAFETY: as `Send`: a shared callback hands out its function and its context, which any thread
// may call with.
unsafe impl Sync for HeldListener {}

impl HeldListener {
    /// The function to call, with [`Self::context`].
    pub fn function(&self) -> ExtCallFn {
        self.call
    }

    /// The context the function is called with.
    pub fn context(&self) -> *mut c_void {
        self.context
    }

    /// Run the callback's drop. A callback is released by one holder, once: the
    /// [`ExtListener`] the table never took, or the table that took it out of its row.
    fn release(self) {
        if let Some(drop) = self.drop {
            // SAFETY: `ExtListener::raw`'s contract: this is the one drop, after the last call, as
            // a call borrows the callback and the row lets it go only once no call is counted.
            unsafe { drop(self.context) };
        }
    }
}

/// The low bits of a row's name, which say where the row lies: half a word, so a table names
/// 2^16 rows on a 32-bit target and 2^32 on a 64-bit one.
const INDEX_BITS: u32 = usize::BITS.wrapping_div(2);

/// The bits of a name [`INDEX_BITS`] counts.
const INDEX_MASK: usize = usize::MAX.wrapping_shr(INDEX_BITS);

/// A row's name, one word on every target, so a handle of the ABI holds it in one of its words:
/// where the row lies in the low half, and in the high half how many times the row was taken, so
/// a name of a row let go of names nothing after until that row has been taken as many times again
/// as the high half counts (2^16 on a 32-bit target), where a declaration id beside the index
/// would take a second word there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtRow(usize);

impl ExtRow {
    /// The name [`Self::word`] read, as a handle kept it.
    pub fn from_word(word: usize) -> Self {
        Self(word)
    }

    /// The name as one word.
    pub fn word(self) -> usize {
        self.0
    }

    /// Where the row lies.
    pub fn index(self) -> usize {
        self.0 & INDEX_MASK
    }

    /// The name of the row at `index` taken for the `taken`th time.
    fn of(index: usize, taken: usize) -> Self {
        Self(taken.wrapping_shl(INDEX_BITS) | (index & INDEX_MASK))
    }
}

/// What the table's lock keeps of a row.
#[derive(Clone, Copy)]
struct RowState {
    /// The order of the declaration that holds the row, `0` while it is free; it grows, so a walk
    /// reaches an owner's rows in the order they were declared.
    seq: u64,
    /// How many times the row was taken, which its name carries; kept while the row is free.
    taken: usize,
    owner: usize,
    /// The calls reading the row's callback now.
    #[cfg(feature = "ext-listeners-reentrant")]
    calls: usize,
    /// Retracted: no call starts on it, and the last one running lets its callback go.
    #[cfg(feature = "ext-listeners-reentrant")]
    leaving: bool,
}

impl RowState {
    /// The row free, having been taken `taken` times.
    const fn vacant(taken: usize) -> Self {
        Self {
            seq: 0,
            taken,
            owner: 0,
            #[cfg(feature = "ext-listeners-reentrant")]
            calls: 0,
            #[cfg(feature = "ext-listeners-reentrant")]
            leaving: false,
        }
    }

    /// Whether the row is retracted and waits for its last call; never without the count, where a
    /// retraction frees the row at once.
    fn is_leaving(&self) -> bool {
        #[cfg(feature = "ext-listeners-reentrant")]
        {
            self.leaving
        }
        #[cfg(not(feature = "ext-listeners-reentrant"))]
        {
            false
        }
    }
}

/// One row: its state, read and written under the table's lock, and its callback, read by the calls
/// the state counts and written only while none does, or, without the count, read and written under
/// the lock alone.
struct Row {
    state: UnsafeCell<RowState>,
    listener: UnsafeCell<Option<HeldListener>>,
}

// A row is plain data, so no table of rows carries a drop for them: its callbacks are let go of by
// `release_rows`.
const _: () = assert!(!core::mem::needs_drop::<Row>());

/// Let go of the callbacks `rows` still hold, each once, and leave the rows without them.
fn release_rows(rows: &mut [Row]) {
    for row in rows {
        if let Some(held) = row.listener.get_mut().take() {
            held.release();
        }
    }
}

impl Row {
    fn vacant() -> Self {
        Self {
            state: UnsafeCell::new(RowState::vacant(0)),
            listener: UnsafeCell::new(None),
        }
    }
}

/// What the table's lock holds besides the rows' states.
struct Book {
    /// The order the next declaration takes.
    next_seq: u64,
    /// The rows of each block a growing table adds, kept as a value so the code that finds a row
    /// past the table's own reads no constant of the build's.
    block: usize,
    /// Whether a declaration that finds no free row adds a block of rows.
    grows: bool,
    /// The rows added past the table's own, `block` to each block: each block a slice of the heap of
    /// its own, so a walk that reads a row by its address keeps reading it while blocks are added,
    /// the last added first and each holding the one added before it, so adding one moves none and
    /// grows no list.
    blocks: Blocks,
    /// How many blocks were added.
    added: usize,
    /// The retractions waiting for a running call, which a test reads to know one is held there.
    #[cfg(all(test, feature = "ext-listeners-reentrant"))]
    waiting: usize,
}

/// The blocks a growing table added, the last added first, each holding the one added before it.
struct Blocks(Option<Box<Block>>);

impl Drop for Blocks {
    // Out of line: every end of a table reaches this one body. The blocks go one at a time, so a
    // long chain takes no frame each, and each lets go of the callbacks its rows still hold.
    #[inline(never)]
    fn drop(&mut self) {
        let mut next = self.0.take();
        while let Some(mut block) = next {
            release_rows(&mut block.rows);
            next = block.older.0.take();
        }
    }
}

/// A block of rows past the table's own, and the blocks added before it.
struct Block {
    rows: Box<[Row]>,
    older: Blocks,
}

impl Block {
    /// A block of `count` free rows, added before `older`: one allocation of exactly its rows.
    fn vacant(count: usize, older: Blocks) -> Box<Self> {
        let mut rows = Box::<[Row]>::new_uninit_slice(count);
        for row in rows.iter_mut() {
            row.write(Row::vacant());
        }
        // SAFETY: every row of the slice was written just above.
        let rows = unsafe { rows.assume_init() };
        Box::new(Self { rows, older })
    }
}

/// The listener rows of one session; see the module doc.
pub struct ExtListenerRows {
    book: Mutex<Book>,
    /// Whether a walk calls its rows with the lock released and counts their calls; fixed when the
    /// table is made.
    #[cfg(feature = "ext-listeners-reentrant")]
    reentrant: bool,
    #[cfg(feature = "ext-listeners-reentrant")]
    vacated: Condvar,
    /// The table's own rows, every one of its storage made where it lies: their count is read from
    /// where they lie, so a walk of them is one body whatever the build's count is.
    rows: ListenerRows,
}

// SAFETY: a row's state is read and written under the book's lock alone; its callback is read only
// by calls the state counts and written only while none does, under the lock, or without the count
// read and written under the lock alone; a callback is called and let go of from any thread
// (`ExtListener`'s `Sync`).
unsafe impl Sync for ExtListenerRows {}

impl ExtListenerRows {
    /// A table with every row free, made in `place`, where it stays: its lock and its condition
    /// variable are made there. One that `grows` adds a block of rows when none is free; one that
    /// does not refuses the declaration and allocates nothing. A `reentrant` one calls its rows
    /// with the lock released, so a listener may be retracted from inside a call; one that is not
    /// calls them with the lock held, as zenoh-pico calls its miss handlers. A build without
    /// `ext-listeners-reentrant` holds the lock whatever `reentrant` says.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self`, aligned for it and holds none; the table is not
    /// moved from it until it is dropped there.
    pub unsafe fn write_in(place: NonNull<Self>, grows: bool, reentrant: bool) {
        #[cfg(not(feature = "ext-listeners-reentrant"))]
        let _ = reentrant;
        let at = place.as_ptr();
        // SAFETY: the caller's: each field is made once through a pointer to it, not null as it is
        // inside the place; the rows are made where they lie, with no frame of their size.
        unsafe {
            mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).book)), |book| {
                book.write(Book {
                    next_seq: 1,
                    block: BLOCK,
                    grows,
                    blocks: Blocks(None),
                    added: 0,
                    #[cfg(all(test, feature = "ext-listeners-reentrant"))]
                    waiting: 0,
                })
            });
            #[cfg(feature = "ext-listeners-reentrant")]
            addr_of_mut!((*at).reentrant).write(reentrant);
            #[cfg(feature = "ext-listeners-reentrant")]
            condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).vacated)));
            PlacedRows::write_in(
                NonNull::new_unchecked(addr_of_mut!((*at).rows)),
                usize::MAX,
                |_| Row::vacant(),
            );
        }
    }

    /// A table made in a box of its own, where it stays until the box drops it: the form of an
    /// engine that holds its session's parts on the heap.
    pub fn boxed(grows: bool, reentrant: bool) -> Box<Self> {
        let mut place = Box::<Self>::new_uninit();
        // SAFETY: the box's place is valid for one table and holds none; the box does not move it,
        // and the table is whole once `write_in` returns.
        unsafe {
            Self::write_in(NonNull::from(&mut *place).cast::<Self>(), grows, reentrant);
            place.assume_init()
        }
    }

    /// Every row the table holds now, each with where it lies: its own rows first, then each
    /// block's, the last added first, so a scan hands back the row it stops at and looks up none.
    fn walk<'t>(&'t self, book: &'t Book) -> impl Iterator<Item = (usize, &'t Row)> + 't {
        let first_past = self.rows.len();
        let block = book.block;
        let blocks = core::iter::successors(book.blocks.0.as_deref(), |chained| {
            chained.older.0.as_deref()
        })
        .zip((0..book.added).rev())
        .flat_map(move |(chained, number)| {
            let start = first_past.saturating_add(number.saturating_mul(block));
            chained
                .rows
                .iter()
                .enumerate()
                .map(move |(offset, row)| (start.saturating_add(offset), row))
        });
        self.rows.iter().enumerate().chain(blocks)
    }

    /// The row at `index`, which stays where it is while the table stands.
    fn row_at(&self, book: &Book, index: usize) -> Option<*const Row> {
        if let Some(row) = self.rows.get(index) {
            return Some(core::ptr::from_ref(row));
        }
        let past = index.checked_sub(self.rows.len())?;
        // The block's place counted from the last added, which the chain starts at.
        let back = book
            .added
            .checked_sub(past.checked_div(book.block)?)?
            .checked_sub(1)?;
        let mut block = book.blocks.0.as_deref()?;
        for _ in 0..back {
            block = block.older.0.as_deref()?;
        }
        block
            .rows
            .get(past.checked_rem(book.block)?)
            .map(core::ptr::from_ref)
    }

    /// How many rows the table holds now.
    fn len(&self, book: &Book) -> usize {
        self.rows
            .len()
            .saturating_add(book.added.saturating_mul(book.block))
    }

    /// Declare `listener` on `owner` in a free row: its name, or the callback handed back, for the
    /// caller to let go of unlocked, when `owner` holds `bound` rows already, or no row is free in a
    /// table that does not grow or past which a name could say where a row lies.
    pub fn insert(
        &self,
        owner: usize,
        listener: ExtListener,
        bound: usize,
    ) -> Result<ExtRow, ExtListener> {
        let mut book = self.book.lock();
        let mut held = 0usize;
        let mut free: Option<(usize, *const Row)> = None;
        for (index, row) in self.walk(&book) {
            // SAFETY: the state is read under the lock.
            let state = unsafe { *row.state.get() };
            if state.seq == 0 {
                // The walk reaches the blocks the last added first: the free row taken is the one
                // that lies first, so a name's index stays as small as the table lets it.
                if free.is_none_or(|(at, _)| index < at) {
                    free = Some((index, core::ptr::from_ref(row)));
                }
            } else if state.owner == owner {
                held = held.saturating_add(1);
            }
        }
        if held >= bound {
            return Err(listener);
        }
        let (index, row) = match free {
            Some(found) => found,
            None if book.grows => {
                let index = self.len(&book);
                let older = Blocks(book.blocks.0.take());
                let chained = Block::vacant(book.block, older);
                // The table's next index lies in the block added, at its first row, which stays
                // where it is as the block's box moves into the chain.
                let first = chained.rows.first().map(core::ptr::from_ref);
                book.blocks.0 = Some(chained);
                book.added = book.added.saturating_add(1);
                let Some(row) = first else {
                    return Err(listener);
                };
                (index, row)
            }
            None => return Err(listener),
        };
        if index > INDEX_MASK {
            return Err(listener);
        }
        let seq = book.next_seq;
        book.next_seq = book.next_seq.wrapping_add(1).max(1);
        // SAFETY: a free row's callback is read by no call, and both parts are written under the
        // lock.
        let taken = unsafe {
            let taken = (*(*row).state.get()).taken.wrapping_add(1);
            *(*row).listener.get() = Some(listener.into_held());
            *(*row).state.get() = RowState {
                seq,
                taken,
                owner,
                #[cfg(feature = "ext-listeners-reentrant")]
                calls: 0,
                #[cfg(feature = "ext-listeners-reentrant")]
                leaving: false,
            };
            taken
        };
        Ok(ExtRow::of(index, taken))
    }

    /// The row `row` names, if it still does, read with the lock `book` is held under.
    fn named(&self, book: &Book, row: ExtRow) -> Option<*const Row> {
        let at = self.row_at(book, row.index())?;
        // SAFETY: the row stays while the table does; its state is read under the lock.
        let state = unsafe { *(*at).state.get() };
        (state.seq != 0 && ExtRow::of(row.index(), state.taken) == row).then_some(at)
    }

    /// Retract the row `row` names, if it still does. With the count its callback goes now when no
    /// call runs it, else with the last call, which this waits for when `wait` is set (the caller is
    /// not inside a callback); without it the callback goes now, the lock taken once no walk holds
    /// it.
    // Out of line: a C ABI's undeclare and its drop of a listener both reach this one body.
    #[inline(never)]
    pub fn retract(&self, row: ExtRow, #[cfg(feature = "ext-listeners-reentrant")] wait: bool) {
        let book = self.book.lock();
        let Some(at) = self.named(&book, row) else {
            return;
        };
        #[cfg(feature = "ext-listeners-reentrant")]
        self.leave(book, at, wait);
        #[cfg(not(feature = "ext-listeners-reentrant"))]
        self.leave(book, at);
    }

    /// Retract every row of `owner`, and with the count, when `wait` is set, wait for each call
    /// still running one of them, a row already leaving included: the owner goes, and no row of it
    /// outlives it.
    pub fn retract_owner(
        &self,
        owner: usize,
        #[cfg(feature = "ext-listeners-reentrant")] wait: bool,
    ) {
        // Each pass takes the lock, finds a row of the owner and leaves it, which lets the lock go;
        // a row left is free after it, or leaving, which a pass that does not wait passes over, so
        // the walk ends once no row of the owner is held.
        loop {
            let book = self.book.lock();
            let found = self.walk(&book).find_map(|(_, row)| {
                // SAFETY: the state is read under the lock.
                let state = unsafe { *row.state.get() };
                #[cfg(feature = "ext-listeners-reentrant")]
                let passed = !wait && state.is_leaving();
                #[cfg(not(feature = "ext-listeners-reentrant"))]
                let passed = state.is_leaving();
                (state.seq != 0 && state.owner == owner && !passed)
                    .then_some(core::ptr::from_ref(row))
            });
            let Some(at) = found else {
                return;
            };
            #[cfg(feature = "ext-listeners-reentrant")]
            self.leave(book, at, wait);
            #[cfg(not(feature = "ext-listeners-reentrant"))]
            self.leave(book, at);
        }
    }

    /// Mark the row at `at`, held, leaving, its callback let go of now when no call reads it, else
    /// waited for when `wait` is set, until the row is free or another declaration's.
    // Out of line: a row's retraction and its owner's walk both leave through this one body.
    #[cfg(feature = "ext-listeners-reentrant")]
    #[inline(never)]
    fn leave(&self, mut book: MutexGuard<'_, Book>, at: *const Row, wait: bool) {
        // SAFETY: the row stays while the table does; its state is written under the lock held.
        let state = unsafe { &mut *(*at).state.get() };
        let seq = state.seq;
        state.leaving = true;
        if state.calls == 0 {
            // SAFETY: the row is leaving and no call reads it, so none will.
            let listener = unsafe { (*(*at).listener.get()).take() };
            drop(book);
            // The callback's drop runs unlocked, as it may reach the session.
            if let Some(held) = listener {
                held.release();
            }
            self.vacate(at, seq);
            return;
        }
        if !wait {
            return;
        }
        #[cfg(test)]
        {
            book.waiting = book.waiting.saturating_add(1);
        }
        // SAFETY: as above, read under the lock each time the wait wakes.
        while unsafe { (*(*at).state.get()).seq } == seq {
            book = self.vacated.wait(book);
        }
        #[cfg(test)]
        {
            book.waiting = book.waiting.saturating_sub(1);
        }
    }

    /// Free the row at `at`, held, and let go of its callback once the lock `book` is released.
    // Out of line: a row's retraction and its owner's walk both leave through this one body.
    #[cfg(not(feature = "ext-listeners-reentrant"))]
    #[inline(never)]
    fn leave(&self, book: MutexGuard<'_, Book>, at: *const Row) {
        // SAFETY: the row stays while the table does; a walk reads its callback only with the lock
        // held, which this holds, and both parts are written under it.
        let listener = unsafe {
            let state = &mut *(*at).state.get();
            *state = RowState::vacant(state.taken);
            (*(*at).listener.get()).take()
        };
        drop(book);
        // The callback's drop runs unlocked, as it may reach the session.
        if let Some(held) = listener {
            held.release();
        }
    }

    /// Call `call` with each row of `owner`, in the order they were declared: with the lock released
    /// during each call in a reentrant table (`each_unlocked`), else with it held across the walk
    /// (`each_locked`).
    pub fn each(&self, owner: usize, call: &mut dyn FnMut(&HeldListener)) {
        #[cfg(feature = "ext-listeners-reentrant")]
        if self.reentrant {
            self.each_unlocked(owner, call);
            return;
        }
        self.each_locked(owner, call);
    }

    /// Call `call` with each row of `owner` as the walk reaches it, in the order they were declared,
    /// the lock not held during a call: a row retracted during the walk and not reached yet is not
    /// called, and one declared during it is not either.
    #[cfg(feature = "ext-listeners-reentrant")]
    // Out of line: each event an owner's listeners are told of inlined the walk of its rows.
    #[inline(never)]
    fn each_unlocked(&self, owner: usize, call: &mut dyn FnMut(&HeldListener)) {
        let end = self.book.lock().next_seq;
        let mut from = 1u64;
        loop {
            let book = self.book.lock();
            let mut next: Option<(u64, *const Row)> = None;
            for (_, row) in self.walk(&book) {
                // SAFETY: the state is read under the lock.
                let state = unsafe { *row.state.get() };
                let due = state.seq >= from && state.seq < end && state.owner == owner;
                if due && !state.leaving && next.is_none_or(|(seq, _)| state.seq < seq) {
                    next = Some((state.seq, core::ptr::from_ref(row)));
                }
            }
            let Some((seq, row)) = next else {
                return;
            };
            // SAFETY: as above; the call is counted under the lock, so the callback is not written
            // until it leaves.
            unsafe {
                let state = &mut *(*row).state.get();
                state.calls = state.calls.saturating_add(1);
            }
            drop(book);
            // SAFETY: this call is counted in the row, so its callback stands, unwritten, until the
            // call leaves.
            if let Some(listener) = unsafe { (*(*row).listener.get()).as_ref() } {
                call(listener);
            }
            self.leave_call(row);
            from = seq.saturating_add(1);
        }
    }

    /// Call `call` with each row of `owner`, in the order they were declared, the lock held across
    /// the walk and its calls, so no row is retracted or declared while it runs. No call is
    /// counted, so a retraction frees its row at once.
    // Out of line, as the walk that lets go of the lock between calls is.
    #[inline(never)]
    fn each_locked(&self, owner: usize, call: &mut dyn FnMut(&HeldListener)) {
        let book = self.book.lock();
        let mut from = 1u64;
        loop {
            let mut next: Option<(u64, *const Row)> = None;
            for (_, row) in self.walk(&book) {
                // SAFETY: the state is read under the lock.
                let state = unsafe { *row.state.get() };
                let due = state.seq >= from && state.owner == owner;
                if due && next.is_none_or(|(seq, _)| state.seq < seq) {
                    next = Some((state.seq, core::ptr::from_ref(row)));
                }
            }
            let Some((seq, row)) = next else {
                return;
            };
            // SAFETY: the lock is held across the call, so no retraction writes the callback while
            // it reads it.
            if let Some(listener) = unsafe { (*(*row).listener.get()).as_ref() } {
                call(listener);
            }
            from = seq.saturating_add(1);
        }
    }

    /// A call of the row at `at` returned: the last call of a retracted row lets its callback go and
    /// frees the row.
    #[cfg(feature = "ext-listeners-reentrant")]
    fn leave_call(&self, at: *const Row) {
        let book = self.book.lock();
        // SAFETY: the row stays while the table does; its state is written under the lock.
        let state = unsafe { &mut *(*at).state.get() };
        state.calls = state.calls.saturating_sub(1);
        if !(state.leaving && state.calls == 0) {
            return;
        }
        let seq = state.seq;
        // SAFETY: the row is leaving and this was the last call reading it.
        let listener = unsafe { (*(*at).listener.get()).take() };
        drop(book);
        if let Some(held) = listener {
            held.release();
        }
        self.vacate(at, seq);
    }

    /// The declaration of `seq` in the row at `at` is gone, its callback let go of: the row is
    /// free, and a retraction waiting for it returns. The lock is let go of before, so a second
    /// retraction of the leaving row may have freed it and a declaration taken it since: that one
    /// stays.
    #[cfg(feature = "ext-listeners-reentrant")]
    fn vacate(&self, at: *const Row, seq: u64) {
        {
            let _book = self.book.lock();
            // SAFETY: the row stays while the table does; its state is written under the lock.
            unsafe {
                let state = &mut *(*at).state.get();
                if state.seq == seq {
                    *state = RowState::vacant(state.taken);
                }
            }
        }
        self.vacated.notify_all();
    }

    /// The retractions waiting now for a call of a row they retracted.
    #[cfg(all(test, feature = "ext-listeners-reentrant"))]
    fn waiting(&self) -> usize {
        self.book.lock().waiting
    }

    /// [`Self::retract`] in every build: `wait` is read where the build counts calls
    /// (`ext-listeners-reentrant`), and a build that holds its walk's lock across calls has none to
    /// wait for. For a caller whose own build names neither.
    pub fn retract_waiting(&self, row: ExtRow, wait: bool) {
        #[cfg(feature = "ext-listeners-reentrant")]
        self.retract(row, wait);
        #[cfg(not(feature = "ext-listeners-reentrant"))]
        {
            let _ = wait;
            self.retract(row);
        }
    }

    /// [`Self::retract_owner`] in every build, as [`Self::retract_waiting`] is.
    pub fn retract_owner_waiting(&self, owner: usize, wait: bool) {
        #[cfg(feature = "ext-listeners-reentrant")]
        self.retract_owner(owner, wait);
        #[cfg(not(feature = "ext-listeners-reentrant"))]
        {
            let _ = wait;
            self.retract_owner(owner);
        }
    }

    /// [`Self::retract_waiting`] made for the session whose rows these are, `session` that
    /// session's deliveries: the retraction waits for a call that runs the row unless this thread
    /// delivers for `session` now, where the call may be below on its own stack. A callback of
    /// another session is no delivery of this one, so a retraction made inside it waits.
    pub fn retract_for(&self, row: ExtRow, session: &(impl EngineDeliveries + ?Sized)) {
        self.retract_waiting(row, !session.delivers_here());
    }

    /// [`Self::retract_owner_waiting`] made for the session whose rows these are, as
    /// [`Self::retract_for`] is.
    pub fn retract_owner_for(&self, owner: usize, session: &(impl EngineDeliveries + ?Sized)) {
        self.retract_owner_waiting(owner, !session.delivers_here());
    }

    /// Whether this build counts the calls of a row, so a table of it may be made reentrant.
    pub const BUILT_REENTRANT: bool = cfg!(feature = "ext-listeners-reentrant");

    /// Whether a walk calls the rows with the lock released, as the table was made
    /// ([`Self::write_in`]); never in a build without `ext-listeners-reentrant`.
    pub fn is_reentrant(&self) -> bool {
        #[cfg(feature = "ext-listeners-reentrant")]
        {
            self.reentrant
        }
        #[cfg(not(feature = "ext-listeners-reentrant"))]
        {
            false
        }
    }

    /// The rows of `owner` declared and not retracted.
    pub fn declared(&self, owner: usize) -> usize {
        let book = self.book.lock();
        self.walk(&book)
            // SAFETY: the states are read under the lock.
            .map(|(_, row)| unsafe { *row.state.get() })
            .filter(|state| state.seq != 0 && state.owner == owner && !state.is_leaving())
            .count()
    }
}

impl Drop for ExtListenerRows {
    // Out of line, as `Blocks`' drop is: a session's end reaches the table's one body. Nothing else
    // holds the table now, so its rows are read with no lock; the blocks go first, then its own rows.
    #[inline(never)]
    fn drop(&mut self) {
        drop(Blocks(self.book.get_mut().blocks.0.take()));
        release_rows(&mut self.rows);
    }
}

#[cfg(test)]
mod tests;
