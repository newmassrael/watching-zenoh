// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sample-miss listeners of one advanced subscriber: a table of its part, as zenoh-pico keeps
//! its miss handlers in its subscriber's state (`vendor/zenoh-pico/include/zenoh-pico/api/advanced_subscriber.h` @
//! `_ze_closure_miss_intmap_t _miss_handlers;`), of [`MAX_SAMPLE_MISS_LISTENERS`] rows.
//!
//! The table is read and written in the column's turn alone, which the engine gives one thread
//! at a time and gives again to that thread from inside one of its own calls: a declaration and a
//! retraction are walked to the column as a walk is ([`wz_capi_port::column::Entry::Turn`]), so
//! the table keeps no lock. A walk tells the listeners with no reference into the table held
//! across a call, so a call may declare or retract a listener of its own subscriber, itself
//! included, and may tell the listeners again from inside a walk it makes: a row retracted while
//! it is called is let go of as its outermost call returns.

use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::{ManuallyDrop, MaybeUninit};

use wz_session_core::bounded::{room, rows_of, rows_of_mut, ZeroEmpty};
use wz_session_core::caps::MAX_SAMPLE_MISS_LISTENERS;
use wz_session_core::row_callback::CDrop;

/// The function a listener's callback is: the event of a hole, which the table does not read, and
/// the context.
pub type MissCallFn = unsafe extern "C" fn(event: *const c_void, context: *mut c_void);

/// A program's miss callback as a listener holds it: its function, its context and the context's
/// drop, run once, as the listener lets the callback go. A row that keeps none keeps
/// `Self::NONE`, which is zeroed memory.
pub struct MissCallback {
    call: Option<MissCallFn>,
    context: *mut c_void,
    drop: Option<CDrop>,
}

// SAFETY: made only by `MissCallback::raw`, whose caller states that the function may be called
// with the context, and the drop run, from any thread.
unsafe impl Send for MissCallback {}
// SAFETY: as `Send`: a shared callback hands out nothing but through the table's calls.
unsafe impl Sync for MissCallback {}

impl MissCallback {
    /// No callback: nothing to call or to let go of.
    pub(crate) const NONE: Self = Self {
        call: None,
        context: core::ptr::null_mut(),
        drop: None,
    };

    /// The callback of `call` over `context`, let go of by `drop(context)`.
    ///
    /// # Safety
    /// `call` may be called with `context` from any thread, and from inside one of its own calls
    /// on that call's thread, until `drop(context)` runs, once, on any thread, after the last call.
    pub unsafe fn raw(call: MissCallFn, context: *mut c_void, drop: Option<CDrop>) -> Self {
        Self {
            call: Some(call),
            context,
            drop,
        }
    }

    /// The callback kept here, taken out: none is kept after.
    fn take(&mut self) -> Self {
        core::mem::replace(self, Self::NONE)
    }
}

impl core::fmt::Debug for MissCallback {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MissCallback").finish_non_exhaustive()
    }
}

impl Drop for MissCallback {
    fn drop(&mut self) {
        if let Some(drop) = self.drop {
            // SAFETY: `Self::raw`'s contract: this is the one drop, after the last call, as a
            // row lets its callback go only once no call of it runs.
            unsafe { drop(self.context) };
        }
    }
}

/// The low bits of a listener's name, which say which row it holds: half a word.
const INDEX_BITS: u32 = usize::BITS / 2;

/// A listener's name, one word on every target, so a handle of an ABI holds it in one of its
/// words: its row in the low half, and in the high half how many times the row was taken, so a
/// name of a listener let go of names nothing after it while the row is taken again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListenerName(usize);

impl ListenerName {
    /// The name [`Self::word`] read, as a handle kept it.
    pub fn from_word(word: usize) -> Self {
        Self(word)
    }

    /// The name as one word.
    pub fn word(self) -> usize {
        self.0
    }

    /// The row the name names.
    fn index(self) -> usize {
        self.0 & (usize::MAX >> INDEX_BITS)
    }

    /// The name of row `index` taken for the `taken`th time.
    fn of(index: usize, taken: usize) -> Self {
        Self((taken << INDEX_BITS) | (index & (usize::MAX >> INDEX_BITS)))
    }
}

/// One row: free while its order is `0`.
struct Row {
    /// The order of the declaration that holds the row, which grows, so a walk tells the
    /// listeners in the order they were declared; `0` while the row is free.
    seq: u64,
    /// How many times the row was taken, which the listener's name carries.
    taken: usize,
    /// How many calls of the row are under way, one inside another on the turn's thread.
    calling: u32,
    /// Retracted while called: its call lets its callback go as it returns.
    leaving: bool,
    callback: MissCallback,
}

/// The place of the callbacks a retraction of every listener takes out of the table
/// ([`MissListeners::retract_all`]), kept where its caller lets go of them once it left the
/// column's turn.
pub(crate) struct Taken(MaybeUninit<[MissCallback; MAX_SAMPLE_MISS_LISTENERS]>);

impl Taken {
    /// Room for every listener's callback, for [`Self::none`] to make.
    pub(crate) const fn room() -> Self {
        Self(MaybeUninit::uninit())
    }

    /// The rows, each of no callback.
    pub(crate) fn none(&mut self) -> TakenRows<'_> {
        let first = self.0.as_mut_ptr().cast::<MissCallback>();
        // SAFETY: the room's rows, as many as the slice is given, written here before it is made; a
        // callback of zeroes is none (`MissListeners`' `ZeroEmpty`).
        unsafe {
            first.write_bytes(0, room::<MAX_SAMPLE_MISS_LISTENERS>());
            TakenRows(core::slice::from_raw_parts_mut(
                first,
                room::<MAX_SAMPLE_MISS_LISTENERS>(),
            ))
        }
    }
}

/// The callbacks of a [`Taken`], let go of as this is dropped.
pub(crate) struct TakenRows<'t>(&'t mut [MissCallback]);

impl Drop for TakenRows<'_> {
    fn drop(&mut self) {
        // SAFETY: each row holds a callback, and the room drops none of them after this.
        unsafe { core::ptr::drop_in_place(&raw mut *self.0) };
    }
}

/// The listeners of one subscriber; see the module doc.
pub(crate) struct MissListeners {
    /// The order the last declaration took; zero before the first.
    last: UnsafeCell<u64>,
    /// Let go of by this table's own drop, as rows of a length read as data ([`room`]), where the
    /// array's would be laid out once for each row.
    rows: ManuallyDrop<[UnsafeCell<Row>; MAX_SAMPLE_MISS_LISTENERS]>,
}

impl Drop for MissListeners {
    fn drop(&mut self) {
        let rows: &mut [UnsafeCell<Row>; MAX_SAMPLE_MISS_LISTENERS] = &mut self.rows;
        // SAFETY: each row is whole, and nothing reads one after this.
        unsafe { core::ptr::drop_in_place(&raw mut *rows_of_mut(rows)) };
    }
}

// SAFETY: zeroes are no declaration made and rows of order zero, free, each callback of no function
// (an `Option` of a function pointer is none when null) and no context.
unsafe impl ZeroEmpty for MissListeners {}

impl MissListeners {
    /// The rows.
    fn rows(&self) -> &[UnsafeCell<Row>] {
        let rows: &[UnsafeCell<Row>; MAX_SAMPLE_MISS_LISTENERS] = &self.rows;
        rows_of(rows)
    }

    /// A table with every row free.
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        // SAFETY: `ZeroEmpty`'s: a table of zeroes is valid, with every row free.
        unsafe { core::mem::MaybeUninit::zeroed().assume_init() }
    }

    /// Declare `callback` in a free row: its name, or the callback handed back when every row is
    /// held, for the caller to let go of once it left the turn.
    ///
    /// # Safety
    /// In the column's turn; no reference into the table is held.
    pub(crate) unsafe fn insert(
        &self,
        callback: MissCallback,
    ) -> Result<ListenerName, MissCallback> {
        // SAFETY: the caller's: the turn's thread alone reaches the table, and no reference of it
        // stands across this.
        unsafe {
            let Some((index, row)) = self
                .rows()
                .iter()
                .enumerate()
                .find(|(_, row)| (*row.get()).seq == 0)
            else {
                return Err(callback);
            };
            let row = &mut *row.get();
            let seq = (*self.last.get()).wrapping_add(1).max(1);
            *self.last.get() = seq;
            row.taken = row.taken.wrapping_add(1);
            row.seq = seq;
            row.callback = callback;
            Ok(ListenerName::of(index, row.taken))
        }
    }

    /// Retract the listener `name` names, if it still does: its callback, for the caller to let
    /// go of once it left the turn, or [`MissCallback::NONE`] when a walk calls it now, whose call
    /// lets it go as it returns.
    ///
    /// # Safety
    /// As [`Self::insert`]'s.
    pub(crate) unsafe fn retract(&self, name: ListenerName) -> MissCallback {
        let Some(row) = self.rows().get(name.index()) else {
            return MissCallback::NONE;
        };
        // SAFETY: the caller's.
        unsafe {
            let row = &mut *row.get();
            if row.seq == 0 || row.leaving || ListenerName::of(name.index(), row.taken) != name {
                return MissCallback::NONE;
            }
            Self::leave(row)
        }
    }

    /// Retract every listener, as the subscriber goes: the callbacks of the rows no walk calls are
    /// written in `taken`, for the caller to let go of once it left the turn; a row called now lets
    /// its callback go as its call returns.
    ///
    /// # Safety
    /// As [`Self::insert`]'s.
    pub(crate) unsafe fn retract_all(&self, taken: &mut TakenRows<'_>) {
        for (row, out) in self.rows().iter().zip(taken.0.iter_mut()) {
            // SAFETY: the caller's.
            unsafe {
                let row = &mut *row.get();
                if row.seq != 0 && !row.leaving {
                    *out = Self::leave(row);
                }
            }
        }
    }

    /// The row held, retracted: freed with its callback handed back, or marked leaving when a walk
    /// calls it now.
    // Out of line: a walk that retracts several had it laid out once for each.
    #[inline(never)]
    fn leave(row: &mut Row) -> MissCallback {
        if row.calling != 0 {
            row.leaving = true;
            return MissCallback::NONE;
        }
        row.seq = 0;
        row.callback.take()
    }

    /// Call every listener with `event`, in the order they were declared: one declared during
    /// the walk is not called by it, nor is one retracted before the walk reaches it. A call may
    /// tell the listeners again, from a walk it makes inside it. Whether any was called.
    ///
    /// # Safety
    /// In the column's turn, from a walk of the column; `event` is what each listener's function
    /// reads for its call alone.
    pub(crate) unsafe fn tell(&self, event: *const c_void) -> bool {
        // SAFETY: the caller's.
        let last = unsafe { *self.last.get() };
        let mut from = 1u64;
        let mut told = false;
        loop {
            // The next row by order, read with no reference kept: a call may write any row.
            let mut next: Option<(u64, usize)> = None;
            for (index, row) in self.rows().iter().enumerate() {
                // SAFETY: the caller's.
                let (seq, leaving) = unsafe { ((*row.get()).seq, (*row.get()).leaving) };
                let due = seq >= from && seq <= last && !leaving;
                if due && next.is_none_or(|(at, _)| seq < at) {
                    next = Some((seq, index));
                }
            }
            let Some((seq, index)) = next else {
                return told;
            };
            let Some(row) = self.rows.get(index) else {
                return told;
            };
            told = true;
            // SAFETY: the caller's; the row is counted called, so a retraction during the call
            // leaves its callback where it is, and the function and context are read out before.
            let called = unsafe {
                let row = &mut *row.get();
                row.calling += 1;
                (row.callback.call, row.callback.context)
            };
            if let (Some(call), context) = called {
                // SAFETY: `MissCallback::raw`'s contract: the walks of the column are one at a
                // time, save one made from inside a call on its thread.
                unsafe { call(event, context) };
            }
            // SAFETY: the caller's; no reference of the row stood across the call.
            let gone = unsafe {
                let row = &mut *row.get();
                row.calling -= 1;
                if row.calling == 0 && row.leaving {
                    row.leaving = false;
                    row.seq = 0;
                    row.callback.take()
                } else {
                    MissCallback::NONE
                }
            };
            drop(gone);
            from = seq.wrapping_add(1);
        }
    }
}

// SAFETY: the rows are read and written in the column's turn alone, by one thread at a time; a
// callback is called and let go of from any thread (`MissCallback`'s contract), and from inside
// one of its own calls on that call's thread.
unsafe impl Sync for MissListeners {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    /// What a test's callback counts: its calls, its drops, the table and the name it retracts
    /// from inside its call, when set, and the table it tells again from inside its call, when
    /// set, before it retracts.
    #[derive(Default)]
    struct Seen {
        calls: AtomicUsize,
        drops: AtomicUsize,
        retract: core::cell::Cell<Option<(*const MissListeners, ListenerName)>>,
        tell_again: core::cell::Cell<Option<*const MissListeners>>,
        /// The drops counted as the inner walk of `tell_again` returned.
        drops_inside: core::cell::Cell<Option<usize>>,
    }

    unsafe extern "C" fn seen_call(_event: *const c_void, context: *mut c_void) {
        // SAFETY: the context is a test's `Seen`, which outlives the table.
        let seen = unsafe { &*context.cast::<Seen>() };
        seen.calls.fetch_add(1, SeqCst);
        if let Some(table) = seen.tell_again.take() {
            // SAFETY: inside the walk's turn, as a walk made from inside a call is.
            unsafe { (*table).tell(core::ptr::null()) };
            seen.drops_inside.set(Some(seen.drops.load(SeqCst)));
        }
        if let Some((table, name)) = seen.retract.take() {
            // SAFETY: inside the walk's turn, as a call is; no reference into the table stands.
            drop(unsafe { (*table).retract(name) });
        }
    }

    unsafe extern "C" fn seen_drop(context: *mut c_void) {
        // SAFETY: as `seen_call`'s.
        unsafe { &*context.cast::<Seen>() }
            .drops
            .fetch_add(1, SeqCst);
    }

    fn callback(seen: &Seen) -> MissCallback {
        // SAFETY: the test's thread alone calls and drops it, while `seen` stands.
        unsafe {
            MissCallback::raw(
                seen_call,
                core::ptr::from_ref(seen).cast_mut().cast(),
                Some(seen_drop),
            )
        }
    }

    /// A table that goes lets go of every callback it holds, its last row's among them, once.
    /// Turned red by a drop that leaves the rows as they are, or that walks fewer.
    #[test]
    fn a_table_that_goes_lets_go_of_every_listener_once() {
        let seen: Vec<Seen> = (0..MAX_SAMPLE_MISS_LISTENERS)
            .map(|_| Seen::default())
            .collect();
        let table = MissListeners::new();
        for seen in &seen {
            // SAFETY: the test's thread is the turn's.
            let _ = unsafe { table.insert(callback(seen)) }.expect("a row is free");
        }
        drop(table);
        assert!(seen.iter().all(|seen| seen.drops.load(SeqCst) == 1));
    }

    /// A table holds its bound of listeners and hands one past it back; a retraction frees a row
    /// whose name the next declaration does not share, and an old name retracts nothing. Turned
    /// red by a name that leaves out how many times its row was taken, or a full table that keeps
    /// the callback.
    #[test]
    fn a_full_table_refuses_and_an_old_name_retracts_nothing() {
        // Made before the table, so it outlives the callbacks the table lets go of as it drops.
        let seen: Vec<Seen> = (0..=MAX_SAMPLE_MISS_LISTENERS)
            .map(|_| Seen::default())
            .collect();
        let table = MissListeners::new();
        let mut names = Vec::new();
        for seen in seen.iter().take(MAX_SAMPLE_MISS_LISTENERS) {
            // SAFETY: the test's thread is the turn's.
            names.push(unsafe { table.insert(callback(seen)) }.expect("a row is free"));
        }
        let Some(last) = seen.last() else {
            return;
        };
        // SAFETY: as above.
        let refused = unsafe { table.insert(callback(last)) };
        assert!(refused.is_err(), "past the bound");
        drop(refused);
        assert_eq!(
            last.drops.load(SeqCst),
            1,
            "handed back, let go of by its caller"
        );
        let first = names[0];
        // SAFETY: as above.
        drop(unsafe { table.retract(first) });
        assert_eq!(seen[0].drops.load(SeqCst), 1);
        // SAFETY: as above.
        let again = unsafe { table.insert(callback(last)) }.expect("its row is free");
        assert_ne!(again, first, "the row taken again names another listener");
        // SAFETY: as above.
        assert!(
            unsafe { table.retract(first) }.call.is_none(),
            "the old name retracts nothing"
        );
        // SAFETY: as above.
        unsafe { table.tell(core::ptr::null()) };
        assert_eq!(last.calls.load(SeqCst), 1, "the new listener is told");
    }

    /// A listener retracted from inside its own call is let go of as the call returns, and told
    /// nothing after; the others are told in the order declared. Turned red by a retraction that
    /// frees the row under its call (`row.calling` not read in `leave`), or a call that leaves
    /// a retracted row held.
    #[test]
    fn a_listener_retracted_in_its_own_call_goes_as_the_call_returns() {
        let (first, second) = (Seen::default(), Seen::default());
        let table = MissListeners::new();
        // SAFETY: the test's thread is the turn's.
        let name = unsafe { table.insert(callback(&first)) }.expect("a row is free");
        // SAFETY: as above.
        let _ = unsafe { table.insert(callback(&second)) }.expect("a row is free");
        first.retract.set(Some((core::ptr::from_ref(&table), name)));
        // SAFETY: as above.
        unsafe { table.tell(core::ptr::null()) };
        assert_eq!(first.calls.load(SeqCst), 1);
        assert_eq!(
            first.drops.load(SeqCst),
            1,
            "let go of as its call returned"
        );
        assert_eq!(second.calls.load(SeqCst), 1);
        // SAFETY: as above.
        unsafe { table.tell(core::ptr::null()) };
        assert_eq!(first.calls.load(SeqCst), 1, "told nothing after");
        assert_eq!(second.calls.load(SeqCst), 2);
        let mut room = Taken::room();
        let mut taken = room.none();
        // SAFETY: as above.
        unsafe { table.retract_all(&mut taken) };
        drop(taken);
        assert_eq!(
            second.drops.load(SeqCst),
            1,
            "the subscriber's going takes the rest"
        );
    }

    /// A listener that tells the listeners again from inside its own call, as a walk made inside
    /// it does, and then retracts itself, is let go of only as its outer call returns: the inner
    /// call's return leaves it held. Turned red by a count of calls kept as one flag, which the
    /// inner call clears (`row.calling -= 1` made `row.calling = 0`).
    #[test]
    fn a_listener_told_again_inside_its_own_call_goes_as_the_outer_call_returns() {
        let seen = Seen::default();
        let table = MissListeners::new();
        // SAFETY: the test's thread is the turn's.
        let name = unsafe { table.insert(callback(&seen)) }.expect("a row is free");
        seen.tell_again.set(Some(core::ptr::from_ref(&table)));
        seen.retract.set(Some((core::ptr::from_ref(&table), name)));
        // SAFETY: as above.
        unsafe { table.tell(core::ptr::null()) };
        assert_eq!(
            seen.calls.load(SeqCst),
            2,
            "the outer call and the inner one"
        );
        assert_eq!(
            seen.drops_inside.get(),
            Some(0),
            "held while the outer call runs"
        );
        assert_eq!(seen.drops.load(SeqCst), 1, "let go of once, after both");
        // SAFETY: as above.
        unsafe { table.tell(core::ptr::null()) };
        assert_eq!(seen.calls.load(SeqCst), 2, "told nothing after");
    }
}
