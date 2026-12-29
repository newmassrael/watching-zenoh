// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The subscribers' rows of the session's tables as a read finds them with nothing of the session
//! held (`repeats`), where a read team's threads read the session's links at
//! once (`wz_pushes_apart`): the tables tell each subscriber's row as it is written and before it
//! goes, and whether their key gate asks anything of a peer's message (`RowsPublished`), and this
//! keeps what they told in two lists, one read while the other is written (left-right).
//!
//! A reader counts itself on the list the readers are turned to and begins a call on each row its
//! fan reaches there, so the row's latch keeps the row once the reader left the list. A writer
//! holds the tables, so there is one at a time: it writes the list no reader reads, turns the
//! readers to it, waits until no reader is left on the other, and writes that one the same. A row
//! is told gone before its slot is touched, and the telling returns once no reader holds a list
//! that names it, so a row a list names stands while a reader holds that list. A row is read
//! shared alone, where it lies apart from every `&mut` of the tables
//! (`SessionTables::publish_rows_to` asserts it), and only through its latch, which is atomic.
//!
//! A reader holds a list for one walk of its rows, no lock taken and no call made inside it, so
//! the writer spins for a while that grows with the rows a walk reads (`SPINS_A_ROW`). A reader
//! still there past it has been taken off its core, and the writer, which holds the session's
//! lock, sleeps on the lists' gate until the last reader of the side leaves and wakes it, instead
//! of spinning for as long as that reader's thread waits for a core. Left-right's writer
//! (`left-right` 0.11.5, `src/write.rs` @ `if iter != 20 {`) spins 20 rounds and then yields
//! its core for every round after, the epochs' lock held, and wakes no one; crossbeam's backoff
//! (`crossbeam-utils` 0.8.23, `src/backoff.rs` @ `pub fn snooze(&self) {`) yields past 2^6
//! spins and advises a block past 2^10. Arc-swap's writer does not wait for its readers at all:
//! it pays each reader's debt on the old value with a count of its own
//! (`arc-swap` 1.9.5, `src/debt/mod.rs` @ `pub(crate) fn pay_all<T, R>(`), which a list of
//! addresses has no count to pay with. A yield is no call of the port's (`wz_platform::os`),
//! whose lock and condition every image has, so the writer sleeps on those.

use crate::atomic::{AtomicBool, AtomicUsize, Ordering};
use core::cell::UnsafeCell;
use core::ptr::addr_of_mut;
use core::ptr::NonNull;

use wz_platform::os;
use wz_session_core::caps;
use wz_session_core::session_tables::RowsPublished;

use crate::engine::table_rows::{EngineTable, UnmadeRows};

/// The spins a writer waits for a reader of the side it turned the readers from, for each row a
/// reader's walk reads there and once more for a walk of none, before it sleeps on the gate: a
/// walk reads a row's key and begins a call on its latch, a few loads and one atomic change, so a
/// reader on its core leaves well inside these spins.
const SPINS_A_ROW: usize = 64;

/// The subscribers' rows the session's tables told, kept for readers that do not hold the tables.
/// Made in place ([`Self::init_at`]): an empty list on each side, readers turned to the first,
/// and a key gate that asks something of every peer's message until the tables tell theirs.
pub(crate) struct PublishedRows<Row> {
    /// The side readers are turned to: `0` the first, `1` the second.
    active: AtomicUsize,
    first: Side<Row>,
    second: Side<Row>,
    /// Whether the writer sleeps on `gate` until the readers of the side it turned them from
    /// leave: the last of them to leave reads it and wakes it.
    asleep: AtomicBool,
    /// What the writer sleeps under and is woken by ([`Self::wait_off`]).
    gate: os::Mutex<()>,
    woken: os::Condvar,
    /// How many changes were begun, counted before a list is written: a run of Pushes stands on
    /// it (`repeats`), and calls no row past the telling that it goes.
    moves: AtomicUsize,
    /// The events a run of Pushes ends at before its next Push: each change begun, and what the
    /// session tells besides ([`Self::cut`]).
    cuts: AtomicUsize,
    /// The spins writers waited for readers, and the times one slept on the gate.
    #[cfg(test)]
    spins: AtomicUsize,
    #[cfg(test)]
    sleeps: AtomicUsize,
}

/// The rows of one list: each a row it names, and that row's place.
pub(in crate::engine) type NamedRows<Row> =
    UnmadeRows<(usize, *const Row), { caps::MAX_SUBSCRIPTIONS }>;
/// The rows of the two lists, which the engine's open hands their maker.
pub(in crate::engine) type ListRows<Row> = [NamedRows<Row>; 2];

/// One of the two lists, and the count of the readers that hold it.
struct Side<Row> {
    readers: AtomicUsize,
    list: UnsafeCell<RowList<Row>>,
}

/// The rows told and not withdrawn, by place, in the order of their places.
struct RowList<Row> {
    /// The rows named, at most the build's bound of subscribers, to which the tables hold their
    /// subscribers' rows. A row told past it leaves the lists short of a row for good, and a
    /// reader then pins under the session's hold instead (`Reading::rows`).
    rows: EngineTable<(usize, *const Row), { caps::MAX_SUBSCRIPTIONS }>,
    /// A row was told that the list had no room for: it names fewer than the tables hold.
    short: bool,
    /// Whether the key gate admits a peer's message without asking anything of it.
    gate_open: bool,
    /// How many changes were written here: `PublishedRows::moves` once none is under way.
    moves: usize,
}

// SAFETY: a list is written only by the tables' holder, one at a time, and only while no reader
// holds it (the module's left-right); the rows it names are read shared alone, where they lie
// apart from every `&mut` of the tables, through their atomic latches, as the pins with the tables
// held read them on other threads already.
unsafe impl<Row> Sync for PublishedRows<Row> {}
// SAFETY: as `Sync`: what it holds of a row is its address, which any thread reads the same.
unsafe impl<Row> Send for PublishedRows<Row> {}

impl<Row> PublishedRows<Row> {
    /// Make the lists at `at`, where they stay, over `rows`: the gate's lock and condition are made
    /// in place, as a kernel's objects are not moved once made.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The lists are not moved from `at` until they are dropped there.
    pub(in crate::engine) unsafe fn init_at(at: NonNull<Self>, rows: ListRows<Row>) {
        let at = at.as_ptr();
        let [first, second] = rows;
        // SAFETY: the caller's. Each field is written once where it stays, by its address, as no
        // `Self` is there to borrow yet; the rows of the two lists are left unwritten, which is a
        // value of theirs.
        unsafe {
            addr_of_mut!((*at).active).write(AtomicUsize::new(0));
            Side::init_at(addr_of_mut!((*at).first), first);
            Side::init_at(addr_of_mut!((*at).second), second);
            addr_of_mut!((*at).asleep).write(AtomicBool::new(false));
            addr_of_mut!((*at).moves).write(AtomicUsize::new(0));
            addr_of_mut!((*at).cuts).write(AtomicUsize::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).spins).write(AtomicUsize::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).sleeps).write(AtomicUsize::new(0));
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).gate)), |gate| {
                gate.write(())
            });
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).woken)));
        }
    }

    /// The handle the tables tell these lists through, which names them where they stay.
    pub(in crate::engine) fn told(&self) -> PublishedTo<Row> {
        PublishedTo(Some(NonNull::from(self)))
    }

    /// How many changes were begun by now, read with no list held: a row reached in a list of as
    /// many ([`Reading::moves`]) was told nothing of since.
    #[inline]
    pub(in crate::engine) fn moves(&self) -> usize {
        self.moves.load(Ordering::SeqCst)
    }

    /// How many events a run of Pushes ends at were told by now ([`Self::cut`]).
    #[inline]
    pub(in crate::engine) fn cuts(&self) -> usize {
        self.cuts.load(Ordering::SeqCst)
    }

    /// Tell a run of Pushes to end before its next Push, told after what it ends for is written.
    pub(in crate::engine) fn cut(&self) {
        self.cuts.fetch_add(1, Ordering::SeqCst);
    }

    /// Hold the list the readers are turned to, until the reading drops.
    pub(in crate::engine) fn read(&self) -> Reading<'_, Row> {
        loop {
            let at = self.active.load(Ordering::SeqCst);
            let side = self.side(at);
            side.readers.fetch_add(1, Ordering::SeqCst);
            // A writer that turned the readers away from this side before the count was taken
            // may be writing it: counted, the reader looks again, and leaves it.
            if self.active.load(Ordering::SeqCst) == at {
                return Reading { lists: self, side };
            }
            self.leave(side);
        }
    }

    /// Count a reader off `side`. The last to leave wakes a writer asleep for it: the count and
    /// the flag are read in the one order of every `SeqCst` access, after the writer set the flag
    /// and before it reads the count, so either the writer reads no reader left or this reads it
    /// asleep, and wakes it under the gate it went to sleep under.
    fn leave(&self, side: &Side<Row>) {
        if side.readers.fetch_sub(1, Ordering::SeqCst) == 1 && self.asleep.load(Ordering::SeqCst) {
            let _gate = self.gate.lock();
            self.woken.notify_all();
        }
    }

    /// Return once no reader is counted on `side`: spun for `SPINS_A_ROW` a row of the `rows`
    /// a reader's walk reads, then asleep on the gate until the last reader leaves
    /// ([`Self::leave`]).
    fn wait_off(&self, side: &Side<Row>, rows: usize) {
        let spins = SPINS_A_ROW.saturating_mul(rows.saturating_add(1));
        for _ in 0..spins {
            if side.readers.load(Ordering::SeqCst) == 0 {
                return;
            }
            #[cfg(test)]
            self.spins.fetch_add(1, Ordering::Relaxed);
            wz_host_sync::spin_loop();
        }
        let mut gate = self.gate.lock();
        self.asleep.store(true, Ordering::SeqCst);
        while side.readers.load(Ordering::SeqCst) != 0 {
            #[cfg(test)]
            self.sleeps.fetch_add(1, Ordering::Relaxed);
            gate = self.woken.wait(gate);
        }
        self.asleep.store(false, Ordering::SeqCst);
        drop(gate);
    }

    fn side(&self, at: usize) -> &Side<Row> {
        if at == 0 {
            &self.first
        } else {
            &self.second
        }
    }

    /// Write `change` into both lists, the one no reader holds first, readers turned to it and
    /// waited off the other before that one is written. Called by the tables' holder alone.
    fn change(&self, mut change: impl FnMut(&mut RowList<Row>)) {
        self.moves.fetch_add(1, Ordering::SeqCst);
        self.cut();
        let mut change = |list: &mut RowList<Row>| {
            change(list);
            list.moves = list.moves.wrapping_add(1);
        };
        // Written by the writer alone, which this is.
        let at = self.active.load(Ordering::Relaxed);
        let other = at ^ 1;
        // SAFETY: no reader holds the list the readers are not turned to: the last change waited
        // until none was left on it, and a reader that counted itself on it since finds the
        // readers turned away and leaves it unread.
        let written = unsafe { &mut *self.side(other).list.get() };
        change(written);
        let rows = written.rows.len();
        self.active.store(other, Ordering::SeqCst);
        let old = self.side(at);
        self.wait_off(old, rows);
        // SAFETY: the readers are turned to the other side and none is left on this one, so no
        // reader holds it until the next change turns them back.
        change(unsafe { &mut *old.list.get() });
    }
}

impl<Row> Side<Row> {
    /// Make a side no reader is counted on at `at`, its list naming no row, with a key gate that
    /// asks something of every message: a few words written and none of the rows.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and nothing borrows it.
    unsafe fn init_at(at: *mut Self, rows: NamedRows<Row>) {
        // SAFETY: the caller's; an `UnsafeCell` lies as what it holds does.
        unsafe {
            addr_of_mut!((*at).readers).write(AtomicUsize::new(0));
            let list = addr_of_mut!((*at).list).cast::<RowList<Row>>();
            addr_of_mut!((*list).rows).write(rows.table());
            addr_of_mut!((*list).short).write(false);
            addr_of_mut!((*list).gate_open).write(false);
            addr_of_mut!((*list).moves).write(0);
        }
    }
}

impl<Row> RowList<Row> {
    /// Name `row` at `place`, in the order of places.
    fn write(&mut self, place: usize, row: *const Row) {
        let at = match self.rows.binary_search_by_key(&place, |(at, _)| *at) {
            Ok(found) => found,
            Err(at) => {
                let len = self.rows.len();
                if self.rows.push((place, row)).is_err() {
                    self.short = true;
                    return;
                }
                self.rows.copy_within(at..len, at.saturating_add(1));
                at
            }
        };
        if let Some(entry) = self.rows.get_mut(at) {
            *entry = (place, row);
        }
    }

    /// Name no row at `place`.
    fn withdraw(&mut self, place: usize) {
        if let Ok(found) = self.rows.binary_search_by_key(&place, |(at, _)| *at) {
            self.rows.take(found);
        }
    }
}

/// A hold of the list the readers were turned to as it was taken: the rows it names stand while
/// it is held.
pub(in crate::engine) struct Reading<'a, Row> {
    lists: &'a PublishedRows<Row>,
    side: &'a Side<Row>,
}

impl<Row> Reading<'_, Row> {
    fn list(&self) -> &RowList<Row> {
        // SAFETY: this reading is counted on the side, and no writer writes a side a reader is
        // counted on (`PublishedRows::change`).
        unsafe { &*self.side.list.get() }
    }

    /// Whether the key gate admits a peer's message without asking anything of it.
    pub(in crate::engine) fn gate_open(&self) -> bool {
        self.list().gate_open
    }

    /// How many changes the list holds.
    pub(in crate::engine) fn moves(&self) -> usize {
        self.list().moves
    }

    /// The row the list names at `place`, the one a walk of [`Self::rows`] found there while the list
    /// stands at the same count of changes ([`Self::moves`]).
    #[inline]
    pub(in crate::engine) fn row_of(&self, place: usize) -> Option<&Row> {
        let rows = &self.list().rows;
        let at = rows.binary_search_by_key(&place, |(at, _)| *at).ok()?;
        // SAFETY: as `Self::rows`'s.
        rows.get(at).map(|&(_, row)| unsafe { &*row })
    }

    /// The rows the list names, with their places, in the order of their places; `None` for a list
    /// short of a row the tables hold. A walk that stops at a full room reads them again for the
    /// fence of its later pins (`PinnedFanOut::pin_published`), so they are read again as cheaply.
    pub(in crate::engine) fn rows(
        &self,
    ) -> Option<impl Iterator<Item = (usize, &Row)> + Clone + '_> {
        let list = self.list();
        if list.short {
            return None;
        }
        Some(list.rows.iter().map(|&(place, row)| {
            // SAFETY: a row the list names was told written and not withdrawn, and a withdrawal
            // returns only once no reading holds a list that names it, before the row is retired
            // or leaves its slot; the row is read shared alone (the module's doc).
            (place, unsafe { &*row })
        }))
    }
}

impl<Row> Drop for Reading<'_, Row> {
    fn drop(&mut self) {
        self.lists.leave(self.side);
    }
}

/// Where the session's tables tell their subscribers' rows ([`PublishedRows`]): `None`, which
/// tells no one, until the engine names its lists.
pub(crate) struct PublishedTo<Row>(Option<NonNull<PublishedRows<Row>>>);

impl<Row> Default for PublishedTo<Row> {
    fn default() -> Self {
        Self(None)
    }
}

// SAFETY: it names lists that are `Sync`, a field of the engine that outlives the tables told.
unsafe impl<Row> Send for PublishedTo<Row> {}
// SAFETY: as `Send`; a shared handle tells nothing, as telling takes it mutably.
unsafe impl<Row> Sync for PublishedTo<Row> {}

impl<Row> PublishedTo<Row> {
    /// The lists this tells, where it tells any.
    fn lists(&self) -> Option<&PublishedRows<Row>> {
        // SAFETY: the lists are a field of the engine whose tables hold this handle, declared after
        // the engine's state so they outlive the tables (`Session::published`).
        self.0.map(|lists| unsafe { lists.as_ref() })
    }
}

// SAFETY: all zero bytes and `Default` are `None`, which tells no one.
unsafe impl<Row> RowsPublished<Row> for PublishedTo<Row> {
    const TOLD: bool = true;

    fn written(&mut self, place: usize, row: NonNull<Row>) {
        if let Some(lists) = self.lists() {
            lists.change(|list| list.write(place, row.as_ptr().cast_const()));
        }
    }

    fn withdrawn(&mut self, place: usize) {
        if let Some(lists) = self.lists() {
            lists.change(|list| list.withdraw(place));
        }
    }

    fn gated(&mut self, open: bool) {
        if let Some(lists) = self.lists() {
            lists.change(|list| list.gate_open = open);
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    /// Rows of other bytes for the two lists.
    fn rows() -> ListRows<u32> {
        [UnmadeRows::for_a_test(0xa5), UnmadeRows::for_a_test(0xa5)]
    }

    /// Lists made in place, as the engine makes them.
    fn lists() -> std::boxed::Box<PublishedRows<u32>> {
        let mut place = std::boxed::Box::<PublishedRows<u32>>::new_uninit();
        // SAFETY: the box's place is valid for writes of the lists and aligned for them.
        unsafe { PublishedRows::<u32>::init_at(NonNull::from(&mut *place).cast(), rows()) };
        // SAFETY: written whole just above.
        unsafe { place.assume_init() }
    }

    /// Lists made over a place that holds other bytes read none of them: each word is written, and
    /// no row the tables did not tell is named, before the first telling or after any. Turned red
    /// by a word `init_at` leaves as it was, or by a list that names a row past those written.
    #[test]
    fn lists_made_over_other_bytes_read_none_of_them() {
        let mut place = std::boxed::Box::<PublishedRows<u32>>::new_uninit();
        // SAFETY: the box's place is valid for writes of its size.
        unsafe { place.as_mut_ptr().write_bytes(0xa5, 1) };
        // SAFETY: the box's place is valid for writes of the lists and aligned for them.
        unsafe { PublishedRows::<u32>::init_at(NonNull::from(&mut *place).cast(), rows()) };
        // SAFETY: made just above: every field written, and a row of a list is a value unwritten.
        let lists = unsafe { place.assume_init() };
        assert_eq!(lists.active.load(Ordering::SeqCst), 0);
        assert!(!lists.asleep.load(Ordering::SeqCst));
        for side in [&lists.first, &lists.second] {
            assert_eq!(side.readers.load(Ordering::SeqCst), 0);
            // SAFETY: no writer is at work.
            let list = unsafe { &*side.list.get() };
            assert_eq!(
                (list.rows.len(), list.short, list.gate_open),
                (0, false, false)
            );
            assert_eq!(list.moves, 0);
        }
        assert_eq!((lists.moves(), lists.cuts()), (0, 0));
        let rows = [1u32, 2, 3];
        let mut to = lists.told();
        assert_eq!(found(&lists), Some(std::vec![]));
        for (place, row) in rows.iter().enumerate().rev() {
            to.written(place, NonNull::from(row));
        }
        assert_eq!(found(&lists), Some(std::vec![(0, 1), (1, 2), (2, 3)]));
        to.withdrawn(0);
        to.withdrawn(2);
        assert_eq!(found(&lists), Some(std::vec![(1, 2)]));
        to.withdrawn(1);
        assert_eq!(found(&lists), Some(std::vec![]));
    }

    /// The places and values a reading finds, `None` for a short list.
    fn found(lists: &PublishedRows<u32>) -> Option<std::vec::Vec<(usize, u32)>> {
        let reading = lists.read();
        let rows = reading.rows()?;
        // Each is found again by its place, and none one past it unless a row is named there.
        let mut last = None;
        for (place, row) in rows.clone() {
            assert_eq!(reading.row_of(place), Some(row));
            assert!(last.is_none_or(|last| last + 1 == place || reading.row_of(last + 1).is_none()));
            last = Some(place);
        }
        Some(rows.map(|(place, row)| (place, *row)).collect())
    }

    /// A list names each row told and not withdrawn, in the order of its places, whichever side the
    /// readers are turned to, and the gate last told; a row told again at its place replaces the
    /// first; a list told a row past its room says it is short, for good. Red on a change written
    /// to one side alone, or a list that keeps the order of the tellings.
    #[test]
    fn the_lists_name_the_rows_told_in_the_order_of_their_places() {
        let rows = [10u32, 20, 30, 40];
        let lists = lists();
        let mut to = lists.told();
        assert_eq!(found(&lists), Some(std::vec![]));
        assert!(
            !lists.read().gate_open(),
            "a gate open before the tables told it"
        );
        to.gated(true);
        assert!(lists.read().gate_open());
        for (place, row) in [(3, &rows[2]), (1, &rows[0]), (2, &rows[1])] {
            to.written(place, NonNull::from(row));
        }
        assert_eq!(found(&lists), Some(std::vec![(1, 10), (2, 20), (3, 30)]));
        to.withdrawn(2);
        to.withdrawn(7);
        assert_eq!(found(&lists), Some(std::vec![(1, 10), (3, 30)]));
        to.written(1, NonNull::from(&rows[3]));
        assert_eq!(found(&lists), Some(std::vec![(1, 40), (3, 30)]));
        // Each change wrote both sides: turned back and forth, the readers find the same.
        to.gated(false);
        assert_eq!(found(&lists), Some(std::vec![(1, 40), (3, 30)]));
        assert!(!lists.read().gate_open());

        let row = 0u32;
        for place in 0..=wz_session_core::caps::MAX_SUBSCRIPTIONS {
            to.written(place, NonNull::from(&row));
        }
        assert_eq!(found(&lists), None, "a list short of a row named every row");
        to.withdrawn(0);
        assert_eq!(found(&lists), None, "a short list named every row again");
    }

    /// A change is counted before any list is written and once in each list, so a reading taken
    /// before one names fewer than were begun by the time the row it tells of goes, and one taken
    /// after names as many, whichever side the readers are turned to. Turned red by a count moved
    /// once the lists are written, or by one written to one side alone.
    #[test]
    fn a_change_is_counted_before_a_list_is_written_and_once_in_each() {
        let lists = lists();
        assert_eq!((lists.moves(), lists.read().moves()), (0, 0));
        let row = &5u32;
        for told in 1..=3 {
            lists.told().written(4, NonNull::from(row));
            assert_eq!((lists.moves(), lists.read().moves()), (told, told));
        }
        let reading = lists.read();
        std::thread::scope(|scope| {
            let lists = &*lists;
            scope.spawn(move || lists.told().withdrawn(4));
            while lists.moves() == 3 {
                std::thread::yield_now();
            }
            assert_eq!(
                reading.moves(),
                3,
                "a list a reader holds was written while it was held"
            );
            assert_eq!(reading.rows().map(Iterator::count), Some(1));
            drop(reading);
        });
        assert_eq!((lists.moves(), lists.read().moves()), (4, 4));
    }

    /// A handle of no lists tells no one, and all of its zero bytes are that handle.
    #[test]
    fn a_handle_of_no_lists_tells_no_one() {
        let mut none = PublishedTo::<u32>::default();
        assert!(none.lists().is_none());
        let row = 1u32;
        none.written(0, NonNull::from(&row));
        none.withdrawn(0);
        none.gated(true);
        // SAFETY: `RowsPublished`'s contract: all zero bytes are a handle.
        let zero: PublishedTo<u32> = unsafe { core::mem::zeroed() };
        assert!(zero.lists().is_none());
    }

    /// A reader holding a list keeps a writer from writing it: the withdrawal of a row the reader
    /// finds returns only once the reading is let go of. Red on a change that does not wait for
    /// the readers of the side it writes second.
    #[test]
    fn a_withdrawal_waits_for_the_reading_that_found_the_row() {
        use std::sync::atomic::AtomicBool;
        let lists = lists();
        let mut to = lists.told();
        let row = 5u32;
        to.written(4, NonNull::from(&row));
        let reading = lists.read();
        let withdrawn = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let lists = &*lists;
            let withdrawn = &withdrawn;
            scope.spawn(move || {
                let mut to = lists.told();
                to.withdrawn(4);
                withdrawn.store(true, Ordering::SeqCst);
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(
                !withdrawn.load(Ordering::SeqCst),
                "the row was withdrawn while a reading held it"
            );
            assert_eq!(reading.rows().map(Iterator::count), Some(1));
            drop(reading);
        });
        assert!(withdrawn.load(Ordering::SeqCst));
        assert_eq!(found(&lists), Some(std::vec![]));
    }

    /// A writer that a reading still holds back past its spins sleeps on the gate: it spins
    /// `SPINS_A_ROW` for each row of the list it wrote and once more, no further however long the
    /// reading is held, and goes on once the reading is let go of, whose drop wakes it. The CONTROL
    /// is a change no reading holds back, which neither spins nor sleeps. Red on a writer that spins
    /// for as long as a reading is held, or on a drop that does not wake a writer asleep (the
    /// writer then never returns).
    #[test]
    fn a_writer_held_back_by_a_stalled_reading_sleeps_until_it_is_let_go_of() {
        use std::sync::atomic::AtomicBool;
        use std::time::{Duration, Instant};
        let lists = lists();
        let row = &5u32;
        lists.told().written(4, NonNull::from(row));
        let waited = || {
            (
                lists.spins.load(Ordering::SeqCst),
                lists.sleeps.load(Ordering::SeqCst),
            )
        };
        assert_eq!(
            waited(),
            (0, 0),
            "CONTROL: a change no reading holds back waits for nothing"
        );
        let reading = lists.read();
        let written = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let (lists, written) = (&*lists, &written);
            scope.spawn(move || {
                lists.told().written(6, NonNull::from(row));
                written.store(true, Ordering::SeqCst);
            });
            let stalled = Instant::now() + Duration::from_secs(10);
            while waited().1 == 0 && Instant::now() < stalled {
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(50));
            assert!(
                !written.load(Ordering::SeqCst),
                "the writer went on while a reading held the list it writes second"
            );
            let (spins, sleeps) = waited();
            assert_eq!(
                spins,
                SPINS_A_ROW * 3,
                "the writer spins for the two rows of its list and once more, then stops"
            );
            assert!(sleeps >= 1, "the writer sleeps on the gate");
            drop(reading);
        });
        assert!(written.load(Ordering::SeqCst));
        assert!(!lists.asleep.load(Ordering::SeqCst));
        assert_eq!(found(&lists), Some(std::vec![(4, 5), (6, 5)]));
    }
}
