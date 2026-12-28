// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program runs once the answer to a query is over: the nodes that wait ([`AfterAnswer`]),
//! each in its caller's memory, and the queries they wait for ([`AnswerWaits`]). A node may wait
//! instead for the room to go on with an answer its links had none for ([`Awaited`]).
//!
//! Several nodes may wait for one query, as every queryable it reaches answers it, and one node for
//! several, as a queryable answers one query while the Final of another waits for its link's room. So
//! a node carries a bit for each query it waits for, and nothing is allocated for either: a session
//! holds the queries in a table of its own, and a caller lends one node however many answers it is
//! in.

use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::NonNull;

use crate::bounded::{BoundedVec, SeqsGrow, Static};
use crate::wire_id::RequestId;

/// What a node waits for of a query, the number a C caller writes in its node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Awaited {
    /// The end of its answer: its callbacks returned, nothing keeps it, and its Final left.
    Over = 0,
    /// Room to go on with its answer after a reply was refused for want of it: the session looked
    /// again at the query's link and sent what it owed it before, or the answer is over.
    Room = 1,
    /// The end of its answer, which is left short: no Final of it leaves, so its requester waits
    /// out its get rather than take what it was sent for the whole.
    OverShort = 2,
}

impl Awaited {
    /// The one `number` names.
    pub const fn from_number(number: u32) -> Option<Self> {
        match number {
            0 => Some(Self::Over),
            1 => Some(Self::Room),
            2 => Some(Self::OverShort),
            _ => None,
        }
    }
}

/// A function of a C program and its context, run once for each answer the node waits for, with the
/// link that keeps it in a session's list meanwhile. Laid out for C, whose caller lends one.
#[repr(C)]
pub struct AfterAnswer {
    run: unsafe extern "C" fn(context: *mut c_void),
    context: *mut c_void,
    /// The next node of the list, null for none. Read and written under the list's lock.
    next: Cell<*const AfterAnswer>,
    /// The queries it waits for, a bit for each place of the table; in the list while any is set.
    waits: Cell<u32>,
    /// What it waits for ([`Awaited`]), the same of every query it is kept for.
    awaited: u32,
}

impl AfterAnswer {
    /// A node that waits for nothing yet and runs `run(context)`.
    pub const fn new(
        run: unsafe extern "C" fn(context: *mut c_void),
        context: *mut c_void,
    ) -> Self {
        Self::awaiting(run, context, Awaited::Over)
    }

    /// [`Self::new`], for a node that waits for `awaited` of each query.
    pub const fn awaiting(
        run: unsafe extern "C" fn(context: *mut c_void),
        context: *mut c_void,
        awaited: Awaited,
    ) -> Self {
        Self {
            run,
            context,
            next: Cell::new(core::ptr::null()),
            waits: Cell::new(0),
            awaited: awaited as u32,
        }
    }

    /// What it waits for; the end of an answer for a number that names nothing.
    pub const fn awaited(&self) -> Awaited {
        match Awaited::from_number(self.awaited) {
            Some(awaited) => awaited,
            None => Awaited::Over,
        }
    }
}

/// A run of a node taken from the list ([`AnswerWaits::take_over`]).
pub struct AfterRun {
    run: unsafe extern "C" fn(context: *mut c_void),
    context: *mut c_void,
}

impl AfterRun {
    /// Call the node's function with its context, which may free the node.
    pub fn run(self) {
        // SAFETY: `AnswerWaits::keep`'s contract: one call for each answer kept, and this is the
        // one this value was made for, which it takes.
        unsafe { (self.run)(self.context) }
    }
}

/// Why a node does not wait for an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterRefused {
    /// The query is answered no more, or its session is closed.
    Over,
    /// The node waits for that query already.
    Waits,
    /// [`MOST_QUERIES`] other queries are waited for.
    Full,
}

/// The most queries of a session waited for at once: a node's bits.
pub const MOST_QUERIES: usize = u32::BITS as usize;

/// A query a node waits for, a row of the table's ([`AnswerWaits::over`]): packed, so a row is the
/// twelve bytes of its words.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C, packed(4))]
pub struct WaitedQuery {
    generation: u64,
    rid: RequestId,
}

/// The rows of the queries a table of the policy `P` keeps.
pub type WaitedQueries<P> = BoundedVec<WaitedQuery, MOST_QUERIES, P>;

/// The nodes of a session that wait, and the queries they wait for, in the table itself or in rows
/// lent to it by the policy `P`. Its owner keeps it under one lock, and runs what it takes with
/// that lock let go of.
pub struct AnswerWaits<P: SeqsGrow = Static> {
    /// The node kept last, null for none.
    last: *const AfterAnswer,
    /// The places of the table a query is waited for in.
    used: u32,
    /// The places whose query is waited for to have room ([`Awaited::Room`]), the others' to be over.
    rooms: u32,
    /// The query of each place given one yet ([`Self::place_for`]), waited for while `used` holds
    /// its place: the places are given from the first on, so one past them all is the next row.
    queries: WaitedQueries<P>,
    /// The session closed: a node kept from here would wait for good.
    closed: bool,
}

// SAFETY: the nodes are reached through the table alone, and each may be run on any thread
// (`AnswerWaits::keep`).
unsafe impl<P: SeqsGrow> Send for AnswerWaits<P> {}

impl<P: SeqsGrow> AnswerWaits<P> {
    /// A table no node waits in, over `queries`, rows that hold none: each is written as a query
    /// takes it, and none here.
    pub fn over(queries: WaitedQueries<P>) -> Self {
        Self {
            last: core::ptr::null(),
            used: 0,
            rooms: 0,
            queries,
            closed: false,
        }
    }

    /// Whether a node waits, or a query whose nodes all ran is still to be let go of.
    pub const fn is_empty(&self) -> bool {
        self.used == 0
    }

    /// The query of the place `mask` names, where one is waited for there.
    fn query(&self, mask: u32) -> Option<WaitedQuery> {
        if self.used & mask == 0 {
            return None;
        }
        self.queries.get(mask.trailing_zeros() as usize).copied()
    }

    /// The place of `query` waited for its `room` or its end: the one it is waited for in already,
    /// else the first free, which is one given before or the next row.
    fn place_for(&mut self, query: WaitedQuery, room: bool) -> Option<u32> {
        let places = || (0..u32::BITS).map(|at| 1_u32.rotate_left(at));
        let waited =
            |&mask: &u32| self.query(mask) == Some(query) && (self.rooms & mask != 0) == room;
        if let Some(mask) = places().find(waited) {
            return Some(mask);
        }
        let mask = places().find(|mask| self.used & mask == 0)?;
        match self.queries.get_mut(mask.trailing_zeros() as usize) {
            Some(place) => *place = query,
            None => self.queries.push(query).ok()?,
        }
        self.rooms = if room {
            self.rooms | mask
        } else {
            self.rooms & !mask
        };
        Some(mask)
    }

    /// Have `node` run once what it waits for of `query` has come ([`AfterAnswer::awaited`]). The
    /// caller has read that it has not, after it told whoever brings it to look here.
    ///
    /// # Safety
    /// `node` is laid out as an [`AfterAnswer`], its function and context set and the rest zero
    /// before it is first kept, and stands, unmoved and written by no one else, until it has run for
    /// each answer it was kept for; it is kept in one table. Its function may be called with its
    /// context once for each, on any thread.
    pub unsafe fn keep(
        &mut self,
        node: NonNull<AfterAnswer>,
        (generation, rid): (u64, RequestId),
    ) -> Result<(), AfterRefused> {
        if self.closed {
            return Err(AfterRefused::Over);
        }
        // SAFETY: the caller's.
        let kept = unsafe { node.as_ref() };
        let query = WaitedQuery { generation, rid };
        let room = kept.awaited() == Awaited::Room;
        let mask = self.place_for(query, room).ok_or(AfterRefused::Full)?;
        let waits = kept.waits.get();
        if waits & mask != 0 {
            return Err(AfterRefused::Waits);
        }
        if waits == 0 {
            kept.next.set(self.last);
            self.last = node.as_ptr();
        }
        kept.waits.set(waits | mask);
        self.used |= mask;
        Ok(())
    }

    /// Take one run of a node that waits for a query `over` answers for, asked with whether the node
    /// waits for its room and not for its end, in no order a caller may count on, `None` once no more
    /// is to run. The caller runs it with the table let go of, and asks again.
    pub fn take_over(&mut self, over: &dyn Fn(bool, u64, RequestId) -> bool) -> Option<AfterRun> {
        let mut left = self.used;
        while left != 0 {
            let mask = 1_u32.rotate_left(left.trailing_zeros());
            left &= !mask;
            let Some(WaitedQuery { generation, rid }) = self.query(mask) else {
                continue;
            };
            if !over(self.rooms & mask != 0, generation, rid) {
                continue;
            }
            if let Some(run) = self.take_of(mask) {
                return Some(run);
            }
            self.used &= !mask;
        }
        None
    }

    /// Take one run of any node, as [`Self::take_over`], and keep none from here on.
    pub fn close(&mut self) -> Option<AfterRun> {
        self.closed = true;
        self.take_over(&|_, _, _| true)
    }

    /// Take a node's run for the query of the place `mask`: the node leaves the list with the last
    /// query it waits for.
    fn take_of(&mut self, mask: u32) -> Option<AfterRun> {
        let mut before: Option<&AfterAnswer> = None;
        let mut at = self.last;
        // SAFETY: a node in the list stands until it has run for each query it waits for
        // (`Self::keep`), and it waits for one while it is there.
        while let Some(node) = unsafe { at.as_ref() } {
            let waits = node.waits.get();
            if waits & mask == 0 {
                before = Some(node);
                at = node.next.get();
                continue;
            }
            node.waits.set(waits & !mask);
            if node.waits.get() == 0 {
                match before {
                    Some(before) => before.next.set(node.next.get()),
                    None => self.last = node.next.get(),
                }
            }
            return Some(AfterRun {
                run: node.run,
                context: node.context,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::Lent;
    use core::mem::MaybeUninit;

    /// A table over rows of its own.
    fn table() -> AnswerWaits {
        AnswerWaits::over(BoundedVec::new_static())
    }

    unsafe extern "C" fn count(context: *mut c_void) {
        // SAFETY: a counter of the test, which outlives its node.
        let ran = unsafe { &*context.cast::<Cell<u32>>() };
        ran.set(ran.get() + 1);
    }

    fn node(ran: &Cell<u32>) -> AfterAnswer {
        AfterAnswer::new(count, core::ptr::from_ref(ran).cast_mut().cast())
    }

    fn keep<P: SeqsGrow>(
        waits: &mut AnswerWaits<P>,
        node: &AfterAnswer,
        query: (u64, RequestId),
    ) -> Result<(), AfterRefused> {
        // SAFETY: every node of these tests outlives its table.
        unsafe { waits.keep(NonNull::from(node), query) }
    }

    fn run_over<P: SeqsGrow>(waits: &mut AnswerWaits<P>, over: &dyn Fn(u64, RequestId) -> bool) {
        while let Some(run) = waits.take_over(&|_, generation, rid| over(generation, rid)) {
            run.run();
        }
    }

    /// A table made over rows of other bytes writes none of them, reads none as a query, and writes
    /// the one row it gives a query, which the next query takes once the first's nodes ran. Turned
    /// red by a query read from a row never given one, by a making that writes the rows, or by a
    /// place freed whose row is not given again.
    #[test]
    fn a_table_made_over_other_bytes_writes_no_querys_place() {
        const OTHER: u8 = 0xa5;
        let ran = Cell::new(0);
        let node = node(&ran);
        let mut rows = [MaybeUninit::<WaitedQuery>::uninit(); MOST_QUERIES];
        let places = NonNull::from(&mut rows);
        // SAFETY: the rows are valid for writes of their size.
        unsafe { places.as_ptr().write_bytes(OTHER, 1) };
        let rids = || {
            // SAFETY: every byte of the rows was written above, and no borrow of one is held.
            let rows = unsafe { places.cast::<[WaitedQuery; MOST_QUERIES]>().read() };
            rows.map(|row| row.rid)
        };
        // SAFETY: the rows hold no query and outlive the table, which alone writes them.
        let queries = unsafe { WaitedQueries::<Lent>::placed_over(places, MOST_QUERIES) };
        let mut waits = AnswerWaits::over(queries);
        let mut given = [RequestId::from_ne_bytes([OTHER; 4]); MOST_QUERIES];
        assert!(waits.is_empty());
        assert_eq!(rids(), given, "the making wrote one");
        assert!(waits.take_over(&|_, _, _| true).is_none());
        for (ran_before, rid) in [(0, 7), (1, 8)] {
            assert_eq!(ran.get(), ran_before);
            assert_eq!(keep(&mut waits, &node, (1, rid)), Ok(()));
            given[0] = rid;
            assert_eq!(rids(), given, "the first row alone");
            run_over(&mut waits, &|generation, at| (generation, at) == (1, rid));
            assert!(waits.is_empty());
        }
        assert_eq!(ran.get(), 2);
    }

    /// Every node that waits for one query runs once it is over, and one node that waits for two runs
    /// once for each, whichever ends first. The CONTROL is the query still answered, whose nodes wait.
    /// Turned red by a table that keeps one node a query, or a node one query, or that lets a node
    /// leave the list with a query it waits for.
    #[test]
    fn nodes_and_queries_wait_many_to_many() {
        let ran: [Cell<u32>; 3] = Default::default();
        let nodes = [node(&ran[0]), node(&ran[1]), node(&ran[2])];
        let mut waits = table();
        for node in &nodes {
            assert_eq!(keep(&mut waits, node, (1, 7)), Ok(()));
        }
        assert_eq!(keep(&mut waits, &nodes[1], (2, 7)), Ok(()));
        run_over(&mut waits, &|generation, _| generation == 1);
        assert_eq!(ran.each_ref().map(Cell::get), [1, 1, 1]);
        assert!(
            !waits.is_empty(),
            "CONTROL: the other query is answered yet"
        );
        run_over(&mut waits, &|_, _| true);
        assert_eq!(ran.each_ref().map(Cell::get), [1, 2, 1]);
        assert!(waits.is_empty());
        assert_eq!(keep(&mut waits, &nodes[0], (1, 7)), Ok(()), "kept again");
        run_over(&mut waits, &|_, _| true);
        assert_eq!(ran[0].get(), 2);
    }

    /// One query is waited for its room and for its end by two nodes at once, each run by what it waits
    /// for alone, and the place of the one that ran is given to a wait of the other kind. Turned red
    /// by a table that names a query's place by the query alone, or that keeps the kind of the wait a
    /// place held before.
    #[test]
    fn a_wait_for_room_and_one_for_the_end_are_apart() {
        let ran: [Cell<u32>; 2] = Default::default();
        let end = node(&ran[0]);
        let context = core::ptr::from_ref(&ran[1]).cast_mut().cast();
        let room = AfterAnswer::awaiting(count, context, Awaited::Room);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &room, (1, 7)), Ok(()));
        assert_eq!(keep(&mut waits, &end, (1, 7)), Ok(()));
        let run = |waits: &mut AnswerWaits, room: bool| {
            while let Some(run) = waits.take_over(&|for_room, _, _| for_room == room) {
                run.run();
            }
        };
        run(&mut waits, true);
        assert_eq!(ran.each_ref().map(Cell::get), [0, 1], "the room alone");
        assert_eq!(keep(&mut waits, &room, (1, 7)), Ok(()), "waits again");
        run(&mut waits, false);
        assert_eq!(ran.each_ref().map(Cell::get), [1, 1], "the end alone");
        run(&mut waits, true);
        assert!(waits.is_empty());
        assert_eq!(keep(&mut waits, &end, (1, 8)), Ok(()), "a place of a room");
        run(&mut waits, true);
        assert_eq!(ran.each_ref().map(Cell::get), [1, 2]);
        run(&mut waits, false);
        assert_eq!(ran.each_ref().map(Cell::get), [2, 2]);
    }

    /// Each number a C caller writes names what it waits for, and no other does. Turned red by two
    /// that share a number.
    #[test]
    fn each_number_names_one_wait() {
        for awaited in [Awaited::Over, Awaited::Room, Awaited::OverShort] {
            assert_eq!(Awaited::from_number(awaited as u32), Some(awaited));
        }
        assert_eq!(Awaited::from_number(3), None);
    }

    /// A node is refused where it waits for the query already, and where as many other queries are
    /// waited for as there are places; one of those queries still takes another node. Turned red by a
    /// refusal that keeps the node, or a full table that gives a query's place to another.
    #[test]
    fn a_refused_node_never_runs() {
        let ran: [Cell<u32>; 2] = Default::default();
        let (many, one) = (node(&ran[0]), node(&ran[1]));
        let mut waits = table();
        for rid in 0..MOST_QUERIES as RequestId {
            assert_eq!(keep(&mut waits, &many, (1, rid)), Ok(()));
        }
        assert_eq!(keep(&mut waits, &many, (1, 0)), Err(AfterRefused::Waits));
        assert_eq!(keep(&mut waits, &one, (2, 0)), Err(AfterRefused::Full));
        assert_eq!(
            keep(&mut waits, &one, (1, 3)),
            Ok(()),
            "CONTROL: waited for"
        );
        run_over(&mut waits, &|_, _| true);
        assert_eq!(ran[0].get(), MOST_QUERIES as u32);
        assert_eq!(ran[1].get(), 1);
        assert_eq!(keep(&mut waits, &one, (2, 0)), Ok(()), "room again");
        run_over(&mut waits, &|_, _| true);
    }

    /// The close runs what waits, over or not, and keeps nothing after. Turned red by a close that
    /// leaves a node, which nothing would run, or by a node kept after it.
    #[test]
    fn a_close_runs_every_node_and_keeps_none() {
        let ran = Cell::new(0);
        let node = node(&ran);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &node, (1, 7)), Ok(()));
        assert_eq!(keep(&mut waits, &node, (1, 8)), Ok(()));
        while let Some(run) = waits.close() {
            run.run();
        }
        assert_eq!(ran.get(), 2);
        assert_eq!(keep(&mut waits, &node, (1, 9)), Err(AfterRefused::Over));
        assert!(waits.is_empty());
    }
}
