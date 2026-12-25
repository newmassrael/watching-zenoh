// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The seats the router's faces are held in, by which a route names them.
//!
//! What a face is at run time ([`FaceRuntime`]) is no version of the tables: every version that
//! holds the face reads and writes the one. It lies in a seat, which every version shares and which
//! never moves, and a face's row of a version and a route kept from one name the seat by where it
//! is ([`FaceSeat`]). Reading it is a load: nothing is counted and nothing is
//! compared, because of when a seat is given on (`docs/design/node-on-first-client.md`, section 5):
//!
//! - the write that lets a face go takes its row out of the tables and its seat out of every route
//!   they keep, so no read that begins after it finds the seat;
//! - whoever made the write gives the seat back ([`LeftSeat::give_back`]) once no read that began
//!   before it is held ([`TablesHold::synchronize`](crate::tables_hold::TablesHold::synchronize)),
//!   and not before: until then the face lies in it, and no other is put there.
//!
//! The first seats are made with the router and the others as faces come up, in runs each twice as
//! long as the one before. A run is made once
//! and let go with [`FaceSeats`] itself, which every version of the tables and every seat not given
//! back yet hold: where a seat was is memory of a seat for as long as anything reads the tables, and
//! no name of one outlives it but a route kept for an alias, which is served only by the memo it
//! was read from ([`AliasRoutes`](super::held_route::AliasRoutes)).

use std::cell::UnsafeCell;
use std::ptr::NonNull;
use std::sync::{Arc, OnceLock};

use super::face_runtime::FaceRuntime;
use crate::face_io::FaceIo;
use crate::face_marks::{FaceMark, MarkRun};
use crate::router_engine::RouterEngine;

/// The seats of the first run, a power of two.
pub(super) const FIRST_RUN: usize = 8;

/// The runs there may be: 33 million seats, past what a process has links for.
const RUNS: usize = 22;

/// Where a seat is. It names the face a version of the tables says it does, to a reader of that
/// version, and nothing to anyone else. The seat's own type is left out of it, so that what keeps a
/// route needs not know what a face is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct FaceSeat(NonNull<()>);

// SAFETY: a seat's place is only a name. What lies there is reached by the unsafe
// `FaceSeats::at` alone, of a router whose cells may be shared.
unsafe impl Send for FaceSeat {}
// SAFETY: as above.
unsafe impl Sync for FaceSeat {}

/// The run the seat made as number `made` lies in, and where in it.
fn place_of(made: u32) -> (usize, usize) {
    let at = made as usize + FIRST_RUN;
    let run = at.ilog2() - FIRST_RUN.ilog2();
    (run as usize, at - (FIRST_RUN << run))
}

enum Row<F: FaceIo, L: RouterEngine> {
    Held(FaceRuntime<F, L>),
    /// Free, and the seat freed before it. Read and written under the lock of [`FreeSeats`] alone.
    Free(Option<FreeSeat<L::Wake>>),
}

/// A seat a face left, and the marks of the next face put in it.
type FreeSeat<W> = (FaceSeat, FaceMark<W>);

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
struct FreeSeats<W> {
    /// The seat freed last.
    last: Option<FreeSeat<W>>,
    /// The seats a face was ever put in.
    made: u32,
}

/// Every seat of a router.
pub(super) struct FaceSeats<F: FaceIo, L: RouterEngine> {
    /// Each made once and never taken out: a seat's address is good until these are dropped.
    runs: [OnceLock<Run<F, L>>; RUNS],
    free: L::Lock<FreeSeats<L::Wake>>,
}

impl<F: FaceIo, L: RouterEngine> FaceSeats<F, L> {
    pub(super) fn new() -> Self {
        let runs = [const { OnceLock::new() }; RUNS];
        let _ = runs[0].set(Self::run_of(FIRST_RUN));
        Self {
            runs,
            free: L::mutex(FreeSeats {
                last: None,
                made: 0,
            }),
        }
    }

    /// The cell of `seat`.
    ///
    /// # Safety
    ///
    /// `seat` is one of these: they answered it from [`Self::take`].
    #[inline]
    unsafe fn cell(&self, seat: FaceSeat) -> &Cell<F, L> {
        // SAFETY: the seat's place was made of a cell of these, by the caller's word, and the
        // cells stay where they are until these go.
        unsafe { seat.0.cast::<Cell<F, L>>().as_ref() }
    }

    /// Put the face `make` answers in a free seat, and say which. `make` is handed the marks of the
    /// seat.
    pub(super) fn take(
        &self,
        make: impl FnOnce(FaceMark<L::Wake>) -> FaceRuntime<F, L>,
    ) -> FaceSeat {
        let (seat, marks) = L::with(&self.free, |free| {
            let Some((seat, marks)) = free.last.take() else {
                let (run, at) = place_of(free.made);
                let run = self.runs[run].get_or_init(|| Self::run_of(FIRST_RUN << run));
                free.made += 1;
                let seat = FaceSeat(NonNull::from(&run.cells[at]).cast());
                return (seat, run.marks.of(at));
            };
            // SAFETY: a seat on the free list is one of these and holds no face, so no version
            // names it and no reader is at it; and what it says of the list is read and written
            // under the list's lock.
            let row = unsafe { &mut *self.cell(seat).0.get() };
            let Row::Free(before) = row else {
                unreachable!("a seat on the free list holds no face");
            };
            free.last = before.take();
            (seat, marks)
        });
        let face = make(marks);
        // SAFETY: the seat is one of these, off the free list, and named nowhere yet, so this
        // thread alone has it.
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
        // SAFETY: the seat is one of these, and the caller says that nobody is at it and nobody
        // comes to it.
        let left = unsafe { std::mem::replace(&mut *self.cell(seat).0.get(), Row::Free(None)) };
        let Row::Held(left) = left else {
            unreachable!("a seat given back holds its face");
        };
        let marks = left.marks.leave();
        L::with(&self.free, |free| {
            // SAFETY: as above, until the seat is on the list, which this lock guards.
            unsafe { *self.cell(seat).0.get() = Row::Free(free.last.take()) };
            free.last = Some((seat, marks));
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
    use super::super::table_sharing_pair_tests::{bring, client, declare_sub, zid};
    use super::super::test_session::TestRouter;
    use super::super::*;
    use super::*;

    const KEY: &str = "demo/seat";
    const SUBSCRIBES: FaceId = FaceId(1);
    const PUBLISHES: FaceId = FaceId(2);
    const COMES: FaceId = FaceId(3);
    const STAYS: FaceId = FaceId(4);

    /// A route read before its face left is good for as long as the tables it was read from are
    /// held: the Put sent by it goes to the face that left, whose seat no other face has yet. Once
    /// they are let go the seat is the next face's, and the Put routed then reaches nobody. Turned
    /// red by a seat given on, or a run of seats let go, while a version names it.
    #[test]
    fn a_route_read_before_its_face_left_reaches_it_while_its_tables_are_held() {
        let fwd = TestRouter::new(zid(0x01)).with_table_sharing(RoutingTableSharing::Snapshot);
        let ((leaving, left), (coming, came)) = (client(zid(0xAA)), client(zid(0xAC)));
        fwd.register(SUBSCRIBES, &leaving);
        fwd.register(PUBLISHES, &client(zid(0xAB)).0);
        bring(&fwd, SUBSCRIBES, declare_sub(KEY));
        left.reset();
        let seat = |id| fwd.on_tables().tables.faces.seat_of(&id);

        let on = fwd.on_tables();
        let route = on.client_leg(on.tables.owner_broker(CLIENTS_REGION), KEY, false);
        let before = seat(SUBSCRIBES).expect("the subscriber is held");
        assert_eq!(route[..], [before]);
        let (_, gone) = fwd.on_tables_mut().deregister(SUBSCRIBES);
        let push = wz_session_core::push_build::build_push_literal(KEY, b"x").expect("a push");
        let carrier = SharedCarrier::new(
            wz_session_core::encoded_push::RelayPush::leaf(&push, KEY).expect("a literal key"),
        );
        // SAFETY: `on` holds the tables the route was read from.
        let sent = unsafe {
            let all = |_| Some(&carrier);
            on.fan_out_to_held_faces(CLIENTS_REGION, &route, true, Priority::DEFAULT, false, all)
        };
        assert_eq!((sent, left.frame_count()), (1, 1), "by the route held");
        drop(on);

        fwd.tables.synchronize();
        // SAFETY: the write that took the face out is published and every read before it has ended.
        unsafe { gone.expect("the face had a seat").give_back() };
        fwd.register(COMES, &coming);
        assert_eq!(seat(COMES), Some(before), "CONTROL: the seat is given on");
        came.reset();
        bring(&fwd, PUBLISHES, NetworkMessage::Push(Box::new(push)));
        assert_eq!((left.frame_count(), came.frame_count()), (1, 0));
    }

    /// The route a publisher's face keeps for an alias stands after its subscriber left, naming a
    /// seat that is another face's by then, and is not served: the Put that names the alias reaches
    /// neither, and the subscriber that stays. Turned red by a kept leg served without a look at the
    /// memo it was read from.
    #[test]
    fn a_route_kept_for_an_alias_is_not_followed_to_the_seats_next_face() {
        for sharing in [RoutingTableSharing::Rwlock, RoutingTableSharing::Snapshot] {
            let fwd = TestRouter::new(zid(0x01)).with_table_sharing(sharing);
            let ((leaving, left), (coming, came)) = (client(zid(0xAA)), client(zid(0xAC)));
            fwd.register(SUBSCRIBES, &leaving);
            fwd.register(PUBLISHES, &client(zid(0xAB)).0);
            bring(&fwd, SUBSCRIBES, declare_sub(KEY));
            let (staying, stayed) = client(zid(0xAD));
            fwd.register(STAYS, &staying);
            bring(&fwd, STAYS, declare_sub(KEY));
            let alias = wz_session_core::lent_control::LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::new(5).expect("a keyexpr id"),
                suffix: KEY,
            };
            let alias = alias
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back()
                .expect("an alias");
            bring(&fwd, PUBLISHES, NetworkMessage::Declare(Box::new(alias)));
            let put = || {
                let push = wz_session_core::push_build::build_push_aliased(5, None, b"x");
                bring(
                    &fwd,
                    PUBLISHES,
                    NetworkMessage::Push(Box::new(push.expect("a push"))),
                );
            };
            left.reset();
            stayed.reset();
            put();
            put();
            assert_eq!(left.frame_count(), 2);
            let served = fwd.on_tables().alias_legs().0;
            assert_eq!(served, 1, "CONTROL: the second by the leg kept");

            let seat = |id| fwd.on_tables().tables.faces.seat_of(&id);
            let before = seat(SUBSCRIBES);
            fwd.deregister(SUBSCRIBES);
            fwd.register(COMES, &coming);
            assert_eq!(seat(COMES), before, "CONTROL: the seat is given on");
            came.reset();
            put();
            let given = [&left, &came, &stayed].map(|sink| sink.frame_count());
            assert_eq!(given, [2, 0, 3], "{}", sharing.id());
            assert_eq!(fwd.on_tables().alias_legs().0, served, "{}", sharing.id());
        }
    }

    /// Every seat has a place of its own, one after the other through runs each twice as long.
    /// Turned red by a run that starts in the one before, or that leaves places of it out.
    #[test]
    fn seats_lie_one_after_the_other() {
        let mut expected = (0, 0);
        for number in 0..5_000 {
            assert_eq!(place_of(number), expected, "seat {number}");
            expected.1 += 1;
            if expected.1 == FIRST_RUN << expected.0 {
                expected = (expected.0 + 1, 0);
            }
        }
    }
}
