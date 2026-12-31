// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The subscribers' rows of the session's tables as a read finds them with nothing of the session
//! held (`repeats`), where a read team's threads read the session's links at
//! once (`wz_pushes_apart`): the tables tell each subscriber's row as it is written and before it
//! goes, and whether their key gate asks anything of a peer's message (`RowsPublished`), and this
//! keeps what they told in two lists, one read while the other is written (left-right). A list is
//! the places of its rows in the one table of entities, a bit each (`PlaceSet`), as wide as the
//! table: a row lies where its place says (`RowsGround`), so its address is kept nowhere, and a list
//! has room for every row the table does.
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
//! places has no count to pay with. A yield is no call of the port's (`wz_platform::os`),
//! whose lock and condition every image has, so the writer sleeps on those.

use crate::atomic::{AtomicBool, AtomicUsize, Ordering};
use core::cell::UnsafeCell;
use core::ptr::addr_of_mut;
use core::ptr::NonNull;

use wz_platform::os;
use wz_session_core::match_set::PlaceSet;
use wz_session_core::session_tables::{RowsPublished, SUBSCRIBER_ROWS};
use wz_session_core::slot_map::RowsGround;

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
    first: Side,
    second: Side,
    /// Where the rows the lists name by their places lie, settled before the first is told.
    ground: RowsGround<Row>,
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

/// One of the two lists, and the count of the readers that hold it.
struct Side {
    readers: AtomicUsize,
    list: UnsafeCell<RowList>,
}

/// The rows told and not withdrawn, named by their places.
struct RowList {
    /// The places of the rows named, as many as the one table of entities has at the build's bound
    /// of it, which the region its rows lie in lays out.
    places: PlaceSet<{ SUBSCRIBER_ROWS.div_ceil(64) }>,
    /// How many changes were written here: `PublishedRows::moves` once none is under way.
    moves: usize,
    /// How many rows are named, so a walk ends at the last of them and reads no place past it.
    named: u16,
    /// Whether the key gate admits a peer's message without asking anything of it.
    gate_open: bool,
}

// SAFETY: a list is written only by the tables' holder, one at a time, and only while no reader
// holds it (the module's left-right); where the rows lie is written before the lists are shared,
// and never after; the rows a list names are read shared alone, where they lie
// apart from every `&mut` of the tables, through their atomic latches, as the pins with the tables
// held read them on other threads already.
unsafe impl<Row> Sync for PublishedRows<Row> {}
// SAFETY: as `Sync`: what it holds of a row is its address, which any thread reads the same.
unsafe impl<Row> Send for PublishedRows<Row> {}

impl<Row> PublishedRows<Row> {
    /// Make the lists at `at`, where they stay, of rows that lie as `ground` says: the gate's lock
    /// and condition are made in place, as a kernel's objects are not moved once made.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The lists are not moved from `at` until they are dropped there.
    /// `ground` is that of the table whose rows the lists are told, which stands until the last
    /// reading of them is let go of.
    pub(in crate::engine) unsafe fn init_at(at: NonNull<Self>, ground: RowsGround<Row>) {
        let at = at.as_ptr();
        // SAFETY: the caller's. Each field is written once where it stays, by its address, as no
        // `Self` is there to borrow yet.
        unsafe {
            addr_of_mut!((*at).active).write(AtomicUsize::new(0));
            addr_of_mut!((*at).first).write(Side::empty());
            addr_of_mut!((*at).second).write(Side::empty());
            addr_of_mut!((*at).ground).write(ground);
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
    fn leave(&self, side: &Side) {
        if side.readers.fetch_sub(1, Ordering::SeqCst) == 1 && self.asleep.load(Ordering::SeqCst) {
            let _gate = self.gate.lock();
            self.woken.notify_all();
        }
    }

    /// Return once no reader is counted on `side`: spun for `SPINS_A_ROW` a row of the `rows`
    /// a reader's walk reads, then asleep on the gate until the last reader leaves
    /// ([`Self::leave`]).
    fn wait_off(&self, side: &Side, rows: usize) {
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

    fn side(&self, at: usize) -> &Side {
        if at == 0 {
            &self.first
        } else {
            &self.second
        }
    }

    /// Write `change` into both lists, the one no reader holds first, readers turned to it and
    /// waited off the other before that one is written. Called by the tables' holder alone.
    fn change(&self, mut change: impl FnMut(&mut RowList)) {
        self.moves.fetch_add(1, Ordering::SeqCst);
        self.cut();
        let mut change = |list: &mut RowList| {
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
        let rows = usize::from(written.named);
        self.active.store(other, Ordering::SeqCst);
        let old = self.side(at);
        self.wait_off(old, rows);
        // SAFETY: the readers are turned to the other side and none is left on this one, so no
        // reader holds it until the next change turns them back.
        change(unsafe { &mut *old.list.get() });
    }
}

impl Side {
    /// A side no reader is counted on, its list naming no row, with a key gate that asks something
    /// of every message.
    fn empty() -> Self {
        Self {
            readers: AtomicUsize::new(0),
            list: UnsafeCell::new(RowList {
                places: PlaceSet::EMPTY,
                moves: 0,
                named: 0,
                gate_open: false,
            }),
        }
    }
}

impl RowList {
    /// Name the row at `place`.
    fn write(&mut self, place: usize) {
        if self.places.contains(place) {
            return;
        }
        let named = self.places.insert(place);
        debug_assert!(named, "the lists are as wide as the table of entities");
        self.named = self.named.wrapping_add(u16::from(named));
    }

    /// Name no row at `place`.
    fn withdraw(&mut self, place: usize) {
        if self.places.contains(place) {
            self.places.remove(place);
            self.named = self.named.wrapping_sub(1);
        }
    }
}

/// A hold of the list the readers were turned to as it was taken: the rows it names stand while
/// it is held.
pub(in crate::engine) struct Reading<'a, Row> {
    lists: &'a PublishedRows<Row>,
    side: &'a Side,
}

impl<Row> Reading<'_, Row> {
    fn list(&self) -> &RowList {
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
        let named = self.list().places.contains(place);
        // SAFETY: as `Self::rows`'s.
        named.then(|| unsafe { self.lists.ground.row(place) })
    }

    /// The rows the list names, every subscriber's the tables hold, with their places, in the order
    /// of their places. A walk that stops at a full room reads them again for the
    /// fence of its later pins (`PinnedFanOut::pin_published`), so they are read again as cheaply.
    pub(in crate::engine) fn rows(&self) -> impl Iterator<Item = (usize, &Row)> + Clone + '_ {
        let list = self.list();
        let ground = self.lists.ground;
        let places = list.places.places().take(usize::from(list.named));
        places.map(move |place| {
            // SAFETY: a row the list names was told written at its place of the table whose rows lie
            // as `ground` says (`PublishedRows::init_at`) and not withdrawn, and a withdrawal
            // returns only once no reading holds a list that names it, before the row is retired
            // or leaves its slot; the row is read shared alone (the module's doc).
            (place, unsafe { ground.row(place) })
        })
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
            debug_assert!(
                // SAFETY: the row was written at the place just now, by the holder of the tables,
                // which this call borrows.
                core::ptr::eq(unsafe { lists.ground.row(place) }, row.as_ptr()),
                "a row lies where its place says"
            );
            lists.change(|list| list.write(place));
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

    /// The rows of a table of entities of the build's width, each its place and a hundred.
    static ROWS: [Option<u32>; SUBSCRIBER_ROWS] = {
        let mut rows = [None; SUBSCRIBER_ROWS];
        let mut place = 0;
        while place < SUBSCRIBER_ROWS {
            rows[place] = Some(place as u32 + 100);
            place += 1;
        }
        rows
    };

    /// Where [`ROWS`] lie.
    fn ground() -> RowsGround<u32> {
        RowsGround::new(
            NonNull::from(&ROWS).cast(),
            core::mem::size_of::<Option<u32>>() as i32,
        )
    }

    /// The row of [`ROWS`] at `place`, as the tables tell it.
    fn row(place: usize) -> NonNull<u32> {
        NonNull::from(ROWS[place].as_ref().expect("every place holds a row"))
    }

    /// Lists made in place, as the engine makes them.
    fn lists() -> std::boxed::Box<PublishedRows<u32>> {
        let mut place = std::boxed::Box::<PublishedRows<u32>>::new_uninit();
        // SAFETY: the box's place is valid for writes of the lists and aligned for them, and the
        // rows are the program's own.
        unsafe { PublishedRows::<u32>::init_at(NonNull::from(&mut *place).cast(), ground()) };
        // SAFETY: written whole just above.
        unsafe { place.assume_init() }
    }

    /// Lists made over a place that holds other bytes read none of them: each word is written, and
    /// no row the tables did not tell is named, before the first telling or after any. Turned red
    /// by a word `init_at` leaves as it was.
    #[test]
    fn lists_made_over_other_bytes_read_none_of_them() {
        let mut place = std::boxed::Box::<PublishedRows<u32>>::new_uninit();
        // SAFETY: the box's place is valid for writes of its size.
        unsafe { place.as_mut_ptr().write_bytes(0xa5, 1) };
        // SAFETY: the box's place is valid for writes of the lists and aligned for them, and the
        // rows are the program's own.
        unsafe { PublishedRows::<u32>::init_at(NonNull::from(&mut *place).cast(), ground()) };
        // SAFETY: made just above: every field written.
        let lists = unsafe { place.assume_init() };
        assert_eq!(lists.active.load(Ordering::SeqCst), 0);
        assert!(!lists.asleep.load(Ordering::SeqCst));
        for side in [&lists.first, &lists.second] {
            assert_eq!(side.readers.load(Ordering::SeqCst), 0);
            // SAFETY: no writer is at work.
            let list = unsafe { &*side.list.get() };
            assert!(list.places.is_empty());
            assert_eq!((list.named, list.gate_open, list.moves), (0, false, 0));
        }
        assert_eq!((lists.moves(), lists.cuts()), (0, 0));
        let mut to = lists.told();
        assert!(found(&lists).is_empty());
        for place in [2, 1, 0] {
            to.written(place, row(place));
        }
        assert_eq!(found(&lists), [0, 1, 2]);
        to.withdrawn(0);
        to.withdrawn(2);
        assert_eq!(found(&lists), [1]);
        to.withdrawn(1);
        assert!(found(&lists).is_empty());
    }

    /// The places a reading finds, each its own row, found again by its place.
    fn found(lists: &PublishedRows<u32>) -> std::vec::Vec<usize> {
        let reading = lists.read();
        let found: std::vec::Vec<usize> = reading
            .rows()
            .map(|(place, found)| {
                assert_eq!(NonNull::from(found), row(place), "the row at {place}");
                place
            })
            .collect();
        for place in 0..=SUBSCRIBER_ROWS {
            let named = found.contains(&place).then(|| row(place));
            assert_eq!(
                reading.row_of(place).map(NonNull::from),
                named,
                "at {place}"
            );
        }
        found
    }

    /// A list names each row told and not withdrawn, in the order of its places, whichever side the
    /// readers are turned to, and the gate last told; a row told again at its place is named once;
    /// and it has room for every row the table of entities does. Red on a change written
    /// to one side alone, on a list that keeps the order of the tellings, or on one narrower than
    /// the table, whose readers then miss a row.
    #[test]
    fn the_lists_name_the_rows_told_in_the_order_of_their_places() {
        let lists = lists();
        let mut to = lists.told();
        assert!(found(&lists).is_empty());
        assert!(
            !lists.read().gate_open(),
            "a gate open before the tables told it"
        );
        to.gated(true);
        assert!(lists.read().gate_open());
        for place in [3, 1, 2] {
            to.written(place, row(place));
        }
        assert_eq!(found(&lists), [1, 2, 3]);
        to.withdrawn(2);
        to.withdrawn(7);
        assert_eq!(found(&lists), [1, 3]);
        to.written(1, row(1));
        assert_eq!(found(&lists), [1, 3]);
        // Each change wrote both sides: turned back and forth, the readers find the same.
        to.gated(false);
        assert_eq!(found(&lists), [1, 3]);
        assert!(!lists.read().gate_open());

        for place in 0..SUBSCRIBER_ROWS {
            to.written(place, row(place));
        }
        assert!(found(&lists).into_iter().eq(0..SUBSCRIBER_ROWS));
        for place in 1..SUBSCRIBER_ROWS {
            to.withdrawn(place - 1);
        }
        assert_eq!(found(&lists), [SUBSCRIBER_ROWS - 1], "the last place alone");
    }

    /// A list is a bit for each place of the table of entities and three words beside: it keeps no
    /// address of a row, whose place says it. Red on a list that keeps a word for each row.
    #[test]
    fn a_list_is_a_bit_for_each_place_of_the_table() {
        use core::mem::size_of;
        let places = SUBSCRIBER_ROWS.div_ceil(64) * size_of::<u64>();
        let list = size_of::<RowList>();
        std::println!("published: a list {list} B, {places} B of them its places");
        assert!(list <= places + 3 * size_of::<usize>());
    }

    /// A change is counted before any list is written and once in each list, so a reading taken
    /// before one names fewer than were begun by the time the row it tells of goes, and one taken
    /// after names as many, whichever side the readers are turned to. Turned red by a count moved
    /// once the lists are written, or by one written to one side alone.
    #[test]
    fn a_change_is_counted_before_a_list_is_written_and_once_in_each() {
        let lists = lists();
        assert_eq!((lists.moves(), lists.read().moves()), (0, 0));
        for told in 1..=3 {
            lists.told().written(4, row(4));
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
            assert_eq!(reading.rows().count(), 1);
            drop(reading);
        });
        assert_eq!((lists.moves(), lists.read().moves()), (4, 4));
    }

    /// A handle of no lists tells no one, and all of its zero bytes are that handle.
    #[test]
    fn a_handle_of_no_lists_tells_no_one() {
        let mut none = PublishedTo::<u32>::default();
        assert!(none.lists().is_none());
        none.written(0, row(0));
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
        to.written(4, row(4));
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
            assert_eq!(reading.rows().count(), 1);
            drop(reading);
        });
        assert!(withdrawn.load(Ordering::SeqCst));
        assert!(found(&lists).is_empty());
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
        lists.told().written(4, row(4));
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
                lists.told().written(6, row(6));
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
        assert_eq!(found(&lists), [4, 6]);
    }
}
