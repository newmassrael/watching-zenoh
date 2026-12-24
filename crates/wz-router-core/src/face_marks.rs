// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the holders of a face outside the router's tables read and write of it.
//!
//! A chain of fragments sent off the router's threads, the waker a link was handed and an engine
//! that waits at a face's gate each outlive the guard of the tables they were made under, and may
//! outlive the face, whose seat another face then takes. So none of them holds the seat. Each
//! holds a [`FaceMark`]: the row of the seat's marks, which stands while anything holds it, and the
//! count of the faces the seat had held. The count and the marks are one word, and a mark is made
//! or taken away by one compare and exchange of that word, which does nothing once the seat was
//! given to another face.

use alloc::sync::Arc;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, Ordering};

/// How many lanes a destination sends in, each with a chain of its own.
pub const LANES: usize = 2;

/// The bit of the first lane's chain; the next lane's is the next.
const CHAIN: u32 = 1;
/// The face's link told of room.
const ROOM: u32 = CHAIN << LANES;
/// One face more in the count, which is every bit above the marks. It comes round after 2^29 faces
/// of one seat, and a mark that is off by exactly that many is of a chain that waited as long.
const FACE: u32 = ROOM << 1;
const MARKS: u32 = FACE - 1;

/// The marks of one seat, for the engine's wake `W`.
struct MarkRow<W> {
    /// Which chains are being sent to the seat's face, as a DESTINATION, off the router's threads,
    /// whether its link told of room, and how many faces the seat held before it. While a chain
    /// goes, what is routed to the face in its lane is held behind it, so that it keeps its place
    /// in the order.
    word: AtomicU32,
    /// What the face, as a SOURCE, waits on while it is gated
    /// ([`RouterInbound::read_gate`](crate::router_inbound::RouterInbound::read_gate)): the pass
    /// that takes its last gate away wakes it, once, with a stored permit, and no other face's
    /// release or link's room does. The seat's and not the face's: a permit left by the face before
    /// costs the next one a look at its gate.
    gate: W,
}

/// The marks of a run of seats, in one block.
pub struct MarkRun<W>(Arc<[MarkRow<W>]>);

impl<W> MarkRun<W> {
    /// The marks of `seats` seats no face has held, each with a wake of its own.
    pub fn new(seats: usize, wake: impl Fn() -> W) -> Self {
        Self(
            (0..seats)
                .map(|_| MarkRow {
                    word: AtomicU32::new(0),
                    gate: wake(),
                })
                .collect(),
        )
    }

    /// The marks of the face that seat `at` of the run holds now.
    pub fn of(&self, at: usize) -> FaceMark<W> {
        let row = &self.0[at];
        FaceMark {
            count: row.word.load(Ordering::SeqCst) & !MARKS,
            row: NonNull::from(row),
            _run: Arc::clone(&self.0),
        }
    }
}

/// The marks of one face, held beside its seat or away from it.
pub struct FaceMark<W> {
    /// The seat's row, in `_run`: every message to every destination reads it, so it is found once.
    row: NonNull<MarkRow<W>>,
    _run: Arc<[MarkRow<W>]>,
    /// The faces the seat held before this one, in the bits of the word that say so.
    count: u32,
}

// SAFETY: `row` is read by shared reference alone and lies in the run the `Arc` beside it holds,
// so this may go and be shared where that `Arc` may.
unsafe impl<W> Send for FaceMark<W> where Arc<[MarkRow<W>]>: Send {}
// SAFETY: as above.
unsafe impl<W> Sync for FaceMark<W> where Arc<[MarkRow<W>]>: Sync {}

// Written out: a derive would ask `W: Clone`, and the wake is shared.
impl<W> Clone for FaceMark<W> {
    fn clone(&self) -> Self {
        Self {
            row: self.row,
            _run: Arc::clone(&self._run),
            count: self.count,
        }
    }
}

impl<W> FaceMark<W> {
    fn row(&self) -> &MarkRow<W> {
        // SAFETY: the row lies in the run this holds a share of, and rows are never written but
        // through their atomics.
        unsafe { self.row.as_ref() }
    }

    /// Give the marks as `change` makes them of what they are, while the seat holds this face.
    /// What they were; `None`, with nothing changed, once it does not.
    fn change(&self, change: impl Fn(u32) -> u32) -> Option<u32> {
        self.row()
            .word
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |word| {
                (word & !MARKS == self.count).then(|| change(word))
            })
            .ok()
    }

    /// The seat holds this face no more: whoever holds a mark of it marks nothing from here on.
    /// Answers the marks of the seat's next face, which start with none made.
    pub fn leave(&self) -> Self {
        let count = self.count.wrapping_add(FACE);
        let left = self.change(|_| count);
        debug_assert!(left.is_some(), "a face leaves its seat once");
        Self {
            count,
            ..self.clone()
        }
    }

    /// What a gated face waits on.
    pub fn gate(&self) -> &W {
        &self.row().gate
    }

    /// Whether a chain is being sent to the face in `lane`. Asked of a face the asker reads in the
    /// tables, so of the seat's own.
    pub fn chain_goes(&self, lane: usize) -> bool {
        self.row().word.load(Ordering::SeqCst) & (CHAIN << lane) != 0
    }

    /// Mark that a chain is being sent to the face in `lane`, or that it has gone.
    pub fn set_chain(&self, lane: usize, goes: bool) {
        let chain = CHAIN << lane;
        let _ = self.change(|word| if goes { word | chain } else { word & !chain });
    }

    /// The link told of room.
    pub fn tell_room(&self) {
        let _ = self.change(|word| word | ROOM);
    }

    /// Whether the link told of room since this was last asked.
    pub fn take_room(&self) -> bool {
        self.row().word.load(Ordering::SeqCst) & ROOM != 0
            && self
                .change(|word| word & !ROOM)
                .is_some_and(|word| word & ROOM != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain marked in one lane is no chain of the other, and its end takes its own mark away.
    /// Turned red by `set_chain` or `chain_goes` reading another lane's bit.
    #[test]
    fn a_chain_is_marked_in_its_own_lane() {
        let mark = MarkRun::new(1, || ()).of(0);
        for lane in 0..LANES {
            mark.set_chain(lane, true);
            assert!(mark.chain_goes(lane), "lane {lane}");
            assert!(!mark.chain_goes(1 - lane), "the lane beside {lane}");
            assert!(!mark.take_room(), "a chain is no room");
            mark.set_chain(lane, false);
            assert!(!mark.chain_goes(lane), "lane {lane} once it has gone");
        }
    }

    /// Room told is taken once. Turned red by `take_room` leaving the mark raised.
    #[test]
    fn room_told_is_taken_once() {
        let mark = MarkRun::new(1, || ()).of(0);
        assert!(!mark.take_room(), "none was told");
        mark.tell_room();
        assert!(mark.take_room());
        assert!(!mark.take_room());
    }

    /// Once a seat is another face's, what was marked for the face before is gone, and a chain, a
    /// link's room or an end of a chain of the face before changes nothing of the new one's, on
    /// that seat or the next. Turned red by a mark changed without a look at the count, and by a
    /// seat given on with its marks.
    #[test]
    fn a_mark_of_the_face_before_changes_nothing_of_the_next() {
        let run = MarkRun::new(2, || ());
        let (before, beside) = (run.of(0), run.of(1));
        before.set_chain(0, true);
        before.tell_room();
        beside.set_chain(1, true);
        let next = before.leave();
        assert_eq!(next.count, run.of(0).count);
        assert!(!next.chain_goes(0), "it starts with no chain");
        assert!(!next.take_room(), "and no room told");
        next.set_chain(1, true);
        before.set_chain(0, true);
        before.set_chain(1, false);
        before.tell_room();
        assert!(!next.chain_goes(0), "no chain of the face before");
        assert!(next.chain_goes(1), "the end of one of its own only");
        assert!(!next.take_room(), "no room of the link before");
        assert!(beside.chain_goes(1), "the seat beside is as it was");
    }
}
