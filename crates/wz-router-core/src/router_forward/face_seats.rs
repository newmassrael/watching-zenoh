// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The seats the router's faces are held in, by which a route names them.
//!
//! What a face is at run time ([`FaceRuntime`]) is no version of the tables: every version that
//! holds the face reads and writes the one. It lies in a seat, which every version shares and which
//! never moves, and a face's row of a version and a route kept from one name the seat by its number
//! ([`FaceSeat`]). Reading it is an address made of the number: nothing is counted and nothing is
//! compared, because of when a seat is given on (`docs/design/node-on-first-client.md`, section 5):
//!
//! - the write that lets a face go takes its row out of the tables and its seat out of every route
//!   they keep, so no read that begins after it finds the number;
//! - whoever made the write gives the seat back ([`LeftSeat::give_back`]) once no read that began
//!   before it is held ([`TablesHold::synchronize`](crate::tables_hold::TablesHold::synchronize)),
//!   and not before: until then the face lies in it, and no other is put there.
//!
//! Seats are made as faces come up, in runs each twice as long as the one before.

use std::cell::UnsafeCell;
use std::sync::{Arc, OnceLock};

use super::face_runtime::FaceRuntime;
use crate::face_io::FaceIo;
use crate::face_marks::{FaceMark, MarkRun};
use crate::router_engine::RouterEngine;

/// The seats of the first run, a power of two.
const FIRST_RUN: usize = 8;

/// The runs there may be: 33 million seats, past what a process has links for.
const RUNS: usize = 22;

/// The number of a seat. It names the face a version of the tables says it does, to a reader of
/// that version, and nothing to anyone else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct FaceSeat(u32);

impl FaceSeat {
    /// The run the seat lies in, and where in it.
    fn place(self) -> (usize, usize) {
        let at = self.0 as usize + FIRST_RUN;
        let run = at.ilog2() - FIRST_RUN.ilog2();
        (run as usize, at - (FIRST_RUN << run))
    }
}

enum Row<F: FaceIo, L: RouterEngine> {
    Held(FaceRuntime<F, L>),
    /// Free, and the seat freed before it. Read and written under the lock of [`FreeSeats`] alone.
    Free(Option<FaceSeat>),
}

struct Cell<F: FaceIo, L: RouterEngine>(UnsafeCell<Row<F, L>>);

// SAFETY: a cell is written by the one thread that has it: `FaceSeats::take`, which took it off
// the free list, before its number is anywhere, and `FaceSeats::give_back`, whose caller says no
// reader is left. In between it is read by shared reference, which asks that what lies in it may
// be shared; and it is dropped by whichever thread has it last, which asks that it may be sent.
unsafe impl<F: FaceIo, L: RouterEngine> Sync for Cell<F, L> where FaceRuntime<F, L>: Send + Sync {}

struct Run<F: FaceIo, L: RouterEngine> {
    cells: Box<[Cell<F, L>]>,
    marks: MarkRun<L::Wake>,
}

/// Which seats hold no face.
struct FreeSeats {
    /// The seat freed last.
    last: Option<FaceSeat>,
    /// The seats a face was ever put in.
    made: u32,
}

/// Every seat of a router.
pub(super) struct FaceSeats<F: FaceIo, L: RouterEngine> {
    runs: [OnceLock<Run<F, L>>; RUNS],
    free: L::Lock<FreeSeats>,
}

impl<F: FaceIo, L: RouterEngine> FaceSeats<F, L> {
    pub(super) fn new() -> Self {
        Self {
            runs: [const { OnceLock::new() }; RUNS],
            free: L::mutex(FreeSeats {
                last: None,
                made: 0,
            }),
        }
    }

    fn cell(&self, seat: FaceSeat) -> &Cell<F, L> {
        let (run, at) = seat.place();
        let run = self.runs[run].get();
        &run.expect("the run of a seat a face was put in").cells[at]
    }

    /// Put the face `make` answers in a free seat, and say which. `make` is handed the marks of the
    /// seat.
    pub(super) fn take(
        &self,
        make: impl FnOnce(FaceMark<L::Wake>) -> FaceRuntime<F, L>,
    ) -> FaceSeat {
        let seat = L::with(&self.free, |free| {
            let Some(seat) = free.last else {
                let seat = FaceSeat(free.made);
                let (run, _) = seat.place();
                self.runs[run].get_or_init(|| Self::run_of(FIRST_RUN << run));
                free.made += 1;
                return seat;
            };
            // SAFETY: a seat on the free list holds no face, so no version names it and no reader
            // is at it; and what it says of the list is read and written under the list's lock.
            let row = unsafe { &*self.cell(seat).0.get() };
            let Row::Free(before) = row else {
                unreachable!("a seat on the free list holds no face");
            };
            free.last = *before;
            seat
        });
        let (run, at) = seat.place();
        let marks = &self.runs[run].get().expect("made above").marks;
        let face = make(marks.of(at));
        // SAFETY: the seat is off the free list and its number is nowhere yet, so this thread
        // alone has it.
        unsafe { *self.cell(seat).0.get() = Row::Held(face) };
        seat
    }

    fn run_of(seats: usize) -> Run<F, L> {
        Run {
            cells: (0..seats)
                .map(|_| Cell(UnsafeCell::new(Row::Free(None))))
                .collect(),
            marks: MarkRun::new(seats, L::wake_new),
        }
    }

    /// The face in `seat`.
    ///
    /// # Safety
    ///
    /// The caller holds a version of the tables for as long as it holds what this answers, and read
    /// `seat` in that version: a row of a face, or a route the version keeps.
    #[inline]
    pub(super) unsafe fn at(&self, seat: FaceSeat) -> &FaceRuntime<F, L> {
        // SAFETY: a version that names the seat was held before the seat was given back, which
        // waits for it to be let go, so nothing writes the cell while the caller holds it.
        match unsafe { &*self.cell(seat).0.get() } {
            Row::Held(face) => face,
            Row::Free(_) => unreachable!("a seat a version names holds its face"),
        }
    }

    /// Take the face out of `seat` and leave the seat for another.
    ///
    /// # Safety
    ///
    /// No version of the tables that anyone reads, now or later, names the seat, and the seat is
    /// given back once.
    unsafe fn give_back(&self, seat: FaceSeat) {
        let (run, at) = seat.place();
        // SAFETY: the caller says that nobody is at the seat and nobody comes to it.
        let left = unsafe { std::mem::replace(&mut *self.cell(seat).0.get(), Row::Free(None)) };
        let run = self.runs[run].get().expect("the run of a seat held");
        run.marks.next_face(at);
        L::with(&self.free, |free| {
            // SAFETY: as above, until the seat is on the list, which this lock guards.
            unsafe { *self.cell(seat).0.get() = Row::Free(free.last) };
            free.last = Some(seat);
        });
        // The session behind the face may be let go of here, with nothing of the router's held.
        drop(left);
    }
}

/// The seat of a face a write took out of the tables, with the face in it still. Dropped and not
/// given back, it is never given to another face.
#[must_use = "the seat is no other face's until it is given back"]
pub(super) struct LeftSeat<F: FaceIo, L: RouterEngine> {
    seats: Arc<FaceSeats<F, L>>,
    seat: FaceSeat,
}

impl<F: FaceIo, L: RouterEngine> LeftSeat<F, L> {
    pub(super) fn new(seats: &Arc<FaceSeats<F, L>>, seat: FaceSeat) -> Self {
        Self {
            seats: Arc::clone(seats),
            seat,
        }
    }

    /// The face that left, which stays in the seat while this is held.
    pub(super) fn face(&self) -> &FaceRuntime<F, L> {
        // SAFETY: the seat is given back by `give_back` alone, which takes this by value, so the
        // face lies in it for as long as this is borrowed.
        unsafe { self.seats.at(self.seat) }
    }

    /// Let the face go and give its seat to the next that comes up.
    ///
    /// # Safety
    ///
    /// The write that took the face out of the tables was published, and no read that began before
    /// it is held.
    pub(super) unsafe fn give_back(self) {
        // SAFETY: the write took the seat out of the tables and of every route they keep, so with
        // the reads before it gone no version anyone reads names it; and this is had once.
        unsafe { self.seats.give_back(self.seat) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every seat has a place of its own, one after the other through runs each twice as long.
    /// Turned red by a run that starts in the one before, or that leaves places of it out.
    #[test]
    fn seats_lie_one_after_the_other() {
        let mut expected = (0, 0);
        for number in 0..5_000 {
            assert_eq!(FaceSeat(number).place(), expected, "seat {number}");
            expected.1 += 1;
            if expected.1 == FIRST_RUN << expected.0 {
                expected = (expected.0 + 1, 0);
            }
        }
    }
}
