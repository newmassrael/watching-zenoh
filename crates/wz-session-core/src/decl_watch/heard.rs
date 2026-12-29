// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The events a dispatch hears for a session's declaration watches, held until the delivery after it
//! hands them out ([`HeardRoom`]).
//!
//! The room lies outside the lock of the watches' table, so a call reads its event where the room
//! holds it with no lock held. Which of its places hold an event is said by the table
//! ([`HeardOwed`]), whose lock is held for every write of the room. The one place a call reads
//! takes no event until the call ended.

use core::cell::UnsafeCell;

use crate::bounded::ZeroEmpty;

/// The places of `EVENTS` events, each an event the engine copies (`Told`) and the rows of a table
/// of `ROWS` it reached as it was heard. They are filled one after the other, the first after the last.
/// A room of zero bytes holds none ([`ZeroEmpty`]), and is made by no one.
pub struct HeardRoom<Told, const EVENTS: usize, const ROWS: usize> {
    places: [HeardPlace<Told, ROWS>; EVENTS],
}

struct HeardPlace<Told, const ROWS: usize> {
    /// The rows the event is still to be handed to: read and written with the table's lock held.
    reached: UnsafeCell<[bool; ROWS]>,
    /// Written with the table's lock held while no call reads it, and read by the call that has it
    /// out with no lock held.
    told: UnsafeCell<Told>,
}

// SAFETY: as its fields' documentation says, neither is written while it is read, which the callers
// of the room's methods hold to; an event is reached from the thread that heard it and from the one
// that hands it out.
unsafe impl<Told: Send + Sync, const ROWS: usize> Sync for HeardPlace<Told, ROWS> {}

/// Which places of a room hold an event still to be handed out, in the order they were held. Kept
/// under the lock the room is written under.
#[derive(Debug, Default)]
pub struct HeardOwed {
    /// The place of the event handed out now.
    first: usize,
    len: usize,
}

impl HeardOwed {
    /// The room holds nothing to hand out.
    pub const NONE: Self = Self { first: 0, len: 0 };

    /// Whether the room holds nothing to hand out.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// What the room holds is handed to no one.
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

/// An event of the room to hand to one row, as [`HeardRoom::next`] answers it.
#[derive(Debug)]
pub struct HeardNext<'r, Told, Row> {
    /// The place that holds it, which takes no event while its caller reads it.
    pub place: usize,
    /// The row, by its place in the table.
    pub at: usize,
    /// What the walk of the rows answered of it.
    pub row: Row,
    /// The event.
    pub told: &'r Told,
}

// SAFETY: a place is its two cells alone, each of zero bytes a valid value: no row reached, and the
// event an empty one.
unsafe impl<Told: ZeroEmpty, const ROWS: usize> ZeroEmpty for HeardPlace<Told, ROWS> {}

// SAFETY: a room is its places alone. Which of them hold an event is said by [`HeardOwed`], so a
// room of zero bytes is one no event is owed from.
unsafe impl<Told: ZeroEmpty, const EVENTS: usize, const ROWS: usize> ZeroEmpty
    for HeardRoom<Told, EVENTS, ROWS>
{
}

impl<Told, const EVENTS: usize, const ROWS: usize> HeardRoom<Told, EVENTS, ROWS> {
    /// The place `by` places after `at`.
    #[inline]
    fn after(at: usize, by: usize) -> usize {
        let at = at.wrapping_add(by);
        at.checked_sub(EVENTS).unwrap_or(at)
    }

    /// What the room holds is handed to the row at `row` no more: its watch went, and another may take
    /// it.
    ///
    /// # Safety
    /// The lock the room lies under is held.
    pub unsafe fn leave_row(&self, row: usize) {
        for place in &self.places {
            // SAFETY: the caller's contract, under which alone the rows of a place are reached.
            if let Some(reached) = unsafe { &mut *place.reached.get() }.get_mut(row) {
                *reached = false;
            }
        }
    }

    /// The place the next event is held in: none while the room is full, or while a call reads that
    /// place (`read`, as [`Self::hold`] is handed it).
    #[inline]
    fn next_place(owed: &HeardOwed, read: Option<usize>) -> Option<usize> {
        let at = Self::after(owed.first, owed.len);
        (owed.len != EVENTS && read != Some(at)).then_some(at)
    }

    /// Whether [`Self::hold`] has a place for one more event, `owed` and `read` as it is handed them.
    #[inline]
    pub fn has_place(&self, owed: &HeardOwed, read: Option<usize>) -> bool {
        Self::next_place(owed, read).is_some()
    }

    /// Hold an event for the rows `reached`, written by `set`, after what the room holds: whether it
    /// took it, which it does not when full, when a call reads its next place (`read`, the place of
    /// the call that is out), or when `set` answers that the event did not fit.
    ///
    /// # Safety
    /// `owed` is this room's, the lock it lies under is held, and the call that is out, if one is,
    /// reads the place `read` names.
    pub unsafe fn hold(
        &self,
        owed: &mut HeardOwed,
        read: Option<usize>,
        reached: [bool; ROWS],
        set: impl FnOnce(&mut Told) -> bool,
    ) -> bool {
        let Some(at) = Self::next_place(owed, read) else {
            return false;
        };
        let Some(place) = self.places.get(at) else {
            return false;
        };
        // SAFETY: the caller's contract: the lock is held and no call reads the place, which holds
        // no event still to be handed out.
        let took = unsafe {
            *place.reached.get() = reached;
            set(&mut *place.told.get())
        };
        if took {
            owed.len = owed.len.saturating_add(1);
        }
        took
    }

    /// The first event the room holds and the next row it is handed to: of the `rows` of the table in
    /// the order they lie, the next the event reached as it was heard and `takes` answers for.
    /// A row is answered once for an event, and an event no row is left for makes way for the one
    /// after it. `None` once the room holds none.
    ///
    /// The event is read until the caller's call ends, which it names as the place read
    /// ([`Self::hold`]) for as long.
    ///
    /// # Safety
    /// `owed` is this room's, the lock it lies under is held, and no call is out.
    #[inline]
    pub unsafe fn next<Rows: Iterator>(
        &self,
        owed: &mut HeardOwed,
        rows: impl Fn() -> Rows,
        takes: impl Fn(&Rows::Item) -> bool,
    ) -> Option<HeardNext<'_, Told, Rows::Item>> {
        while owed.len != 0 {
            let place = owed.first;
            let heard = self.places.get(place)?;
            // SAFETY: the caller's contract: the lock is held for as long as it is borrowed.
            let reached = unsafe { &mut *heard.reached.get() };
            let next = (rows().zip(&mut *reached).enumerate()).find_map(|(at, (row, reached))| {
                (core::mem::take(reached) && takes(&row)).then_some((at, row))
            });
            if next.is_none() || !reached.contains(&true) {
                owed.first = Self::after(owed.first, 1);
                owed.len = owed.len.saturating_sub(1);
            }
            if let Some((at, row)) = next {
                return Some(HeardNext {
                    place,
                    at,
                    row,
                    // SAFETY: the caller's contract: the place is written by no one while the
                    // caller's call is out.
                    told: unsafe { &*heard.told.get() },
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Room = HeardRoom<u32, 2, 3>;

    fn room() -> Room {
        // SAFETY: a room of zero bytes is one that holds no event (`ZeroEmpty`).
        unsafe { core::mem::MaybeUninit::<Room>::zeroed().assume_init() }
    }

    fn hold(
        room: &Room,
        owed: &mut HeardOwed,
        read: Option<usize>,
        rows: [bool; 3],
        told: u32,
    ) -> bool {
        // SAFETY: one thread, and `read` is the place the test's call reads.
        unsafe {
            room.hold(owed, read, rows, |at| {
                *at = told;
                true
            })
        }
    }

    /// What is handed out next, to the rows `takes` names: the event, its row and its place.
    fn next(room: &Room, owed: &mut HeardOwed, takes: [bool; 3]) -> Option<(u32, usize, usize)> {
        // SAFETY: one thread, and no call is out as one is asked for.
        let next = unsafe { room.next(owed, || takes.iter(), |takes| **takes) }?;
        Some((*next.told, next.at, next.place))
    }

    const ALL: [bool; 3] = [true; 3];

    /// The events go out in the order they were held, each to the rows it reached in the order they
    /// lie and to a row once, and a row that takes it no more is passed over. Turned red by an event
    /// handed to a row it did not reach, by one that makes way before its last row, or by the rows
    /// of one event read for another's.
    #[test]
    fn each_event_goes_to_the_rows_it_reached_in_the_order_it_was_held() {
        let (room, mut owed) = (room(), HeardOwed::NONE);
        assert!(owed.is_empty());
        assert_eq!(
            next(&room, &mut owed, ALL),
            None,
            "CONTROL: nothing is held"
        );
        assert!(hold(&room, &mut owed, None, [true, false, true], 7));
        assert!(hold(&room, &mut owed, None, ALL, 8));
        assert_eq!(next(&room, &mut owed, ALL), Some((7, 0, 0)));
        assert_eq!(next(&room, &mut owed, ALL), Some((7, 2, 0)));
        assert_eq!(next(&room, &mut owed, [false, true, true]), Some((8, 1, 1)));
        assert_eq!(
            next(&room, &mut owed, [true, true, false]),
            None,
            "the last row went"
        );
        assert!(owed.is_empty());
    }

    /// A full room takes no event, and neither does the place a call reads though what it held is
    /// handed out: it takes one once the call ended. Turned red by a hold that counts what is owed
    /// alone, which writes over the event the call reads.
    #[test]
    fn a_place_a_call_reads_takes_no_event() {
        let (room, mut owed) = (room(), HeardOwed::NONE);
        assert!(hold(&room, &mut owed, None, [true, false, false], 1));
        // SAFETY: one thread, and no call is out as one is asked for.
        let out = unsafe { room.next(&mut owed, || ALL.iter(), |_| true) }.expect("one is owed");
        assert!(owed.is_empty(), "its one row was answered");
        assert!(
            hold(&room, &mut owed, Some(out.place), ALL, 2),
            "beside the call"
        );
        assert!(!room.has_place(&owed, Some(out.place)) && room.has_place(&owed, None));
        assert!(
            !hold(&room, &mut owed, Some(out.place), ALL, 3),
            "the call's own place"
        );
        assert_eq!(*out.told, 1, "the call reads what it was handed");
        assert!(hold(&room, &mut owed, None, ALL, 4), "once the call ended");
        assert!(!room.has_place(&owed, None));
        assert!(!hold(&room, &mut owed, None, ALL, 5), "the room is full");
        assert_eq!(
            next(&room, &mut owed, ALL),
            Some((2, 0, 1)),
            "the order held"
        );
    }

    /// An event that does not fit is owed to no one, and one let go of is handed to no one. Turned
    /// red by a hold that counts what `set` refused, or a clear that leaves the count.
    #[test]
    fn an_event_that_does_not_fit_and_one_let_go_of_are_handed_to_no_one() {
        let (room, mut owed) = (room(), HeardOwed::NONE);
        // SAFETY: one thread, and no call is out.
        assert!(!unsafe { room.hold(&mut owed, None, ALL, |_| false) });
        assert!(owed.is_empty());
        assert!(
            hold(&room, &mut owed, None, ALL, 1),
            "CONTROL: the place is free still"
        );
        owed.clear();
        assert_eq!(next(&room, &mut owed, ALL), None);
    }
}
