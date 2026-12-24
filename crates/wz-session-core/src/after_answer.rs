// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program runs once the answer to a query is over: the nodes that wait ([`AfterAnswer`]),
//! each in its caller's memory, and the queries they wait for ([`AnswerWaits`]).
//!
//! Several nodes may wait for one query, as every queryable it reaches answers it, and one node for
//! several, as a queryable answers one query while the Final of another waits for its link's room. So
//! a node carries a bit for each query it waits for, and nothing is allocated for either: a session
//! holds the queries in a table of its own, and a caller lends one node however many answers it is
//! in.

use core::cell::Cell;
use core::ffi::c_void;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};

use crate::wire_id::RequestId;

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
    /// Zero: the word a 64-bit layout pads with, named so that a caller zeroes it.
    _reserved: u32,
}

impl AfterAnswer {
    /// A node that waits for nothing yet and runs `run(context)`.
    pub const fn new(
        run: unsafe extern "C" fn(context: *mut c_void),
        context: *mut c_void,
    ) -> Self {
        Self {
            run,
            context,
            next: Cell::new(core::ptr::null()),
            waits: Cell::new(0),
            _reserved: 0,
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

/// The nodes of a session that wait, and the queries they wait for. Its owner keeps it under one
/// lock, and runs what it takes with that lock let go of.
pub struct AnswerWaits {
    /// The node kept last, null for none.
    last: *const AfterAnswer,
    /// The places of the table a query is waited for in.
    used: u32,
    /// The query of each place, written as the place is given one ([`Self::place_for`]) and read
    /// while `used` holds it, so a table no node waited in writes none.
    generations: [MaybeUninit<u64>; MOST_QUERIES],
    rids: [MaybeUninit<RequestId>; MOST_QUERIES],
    /// The session closed: a node kept from here would wait for good.
    closed: bool,
}

// SAFETY: the nodes are reached through the table alone, and each may be run on any thread
// (`AnswerWaits::keep`).
unsafe impl Send for AnswerWaits {}

impl Default for AnswerWaits {
    fn default() -> Self {
        Self::new()
    }
}

impl AnswerWaits {
    /// No node waits.
    pub fn new() -> Self {
        let mut place = MaybeUninit::uninit();
        Self::init(&mut place);
        // SAFETY: made just above.
        unsafe { place.assume_init() }
    }

    /// Make a table no node waits in at `place`: its own words are written and no query's place
    /// is, so the memory a session keeps the table in is written no further.
    pub fn init(place: &mut MaybeUninit<Self>) -> &mut Self {
        let at = place.as_mut_ptr();
        // SAFETY: `place` is valid for writes of a table. Each field is written once but the
        // queries, which are left unwritten, a value of theirs.
        unsafe {
            addr_of_mut!((*at).last).write(core::ptr::null());
            addr_of_mut!((*at).used).write(0);
            addr_of_mut!((*at).closed).write(false);
            place.assume_init_mut()
        }
    }

    /// Whether a node waits, or a query whose nodes all ran is still to be let go of.
    pub const fn is_empty(&self) -> bool {
        self.used == 0
    }

    /// The query of the place `mask` names, where one is waited for there.
    fn query(&self, mask: u32) -> Option<(u64, RequestId)> {
        let at = mask.trailing_zeros() as usize;
        if self.used & mask == 0 {
            return None;
        }
        let (generation, rid) = (self.generations.get(at)?, self.rids.get(at)?);
        // SAFETY: `used` holds the place, which `Self::keep` marks there once `Self::place_for`
        // wrote both.
        Some(unsafe { (generation.assume_init(), rid.assume_init()) })
    }

    /// The place of `query`: the one it is waited for in already, else the first free.
    fn place_for(&mut self, query: (u64, RequestId)) -> Option<u32> {
        let places = || (0..u32::BITS).map(|at| 1_u32.rotate_left(at));
        if let Some(mask) = places().find(|&mask| self.query(mask) == Some(query)) {
            return Some(mask);
        }
        let mask = places().find(|mask| self.used & mask == 0)?;
        let at = mask.trailing_zeros() as usize;
        self.generations.get_mut(at)?.write(query.0);
        self.rids.get_mut(at)?.write(query.1);
        Some(mask)
    }

    /// Have `node` run once the answer to `query` is over. The caller has read that it is not, after
    /// it told whoever ends an answer to look here.
    ///
    /// # Safety
    /// `node` is laid out as an [`AfterAnswer`], its function and context set and the rest zero
    /// before it is first kept, and stands, unmoved and written by no one else, until it has run for
    /// each answer it was kept for; it is kept in one table. Its function may be called with its
    /// context once for each, on any thread.
    pub unsafe fn keep(
        &mut self,
        node: NonNull<AfterAnswer>,
        query: (u64, RequestId),
    ) -> Result<(), AfterRefused> {
        if self.closed {
            return Err(AfterRefused::Over);
        }
        let mask = self.place_for(query).ok_or(AfterRefused::Full)?;
        // SAFETY: the caller's.
        let kept = unsafe { node.as_ref() };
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

    /// Take one run of a node that waits for a query `over` answers for, in no order a caller may
    /// count on, `None` once no more is to run. The caller runs it with the table let go of, and asks again.
    pub fn take_over(&mut self, over: &dyn Fn(u64, RequestId) -> bool) -> Option<AfterRun> {
        let mut left = self.used;
        while left != 0 {
            let mask = 1_u32.rotate_left(left.trailing_zeros());
            left &= !mask;
            let Some((generation, rid)) = self.query(mask) else {
                continue;
            };
            if !over(generation, rid) {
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
        self.take_over(&|_, _| true)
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

    unsafe extern "C" fn count(context: *mut c_void) {
        // SAFETY: a counter of the test, which outlives its node.
        let ran = unsafe { &*context.cast::<Cell<u32>>() };
        ran.set(ran.get() + 1);
    }

    fn node(ran: &Cell<u32>) -> AfterAnswer {
        AfterAnswer::new(count, core::ptr::from_ref(ran).cast_mut().cast())
    }

    fn keep(
        waits: &mut AnswerWaits,
        node: &AfterAnswer,
        query: (u64, RequestId),
    ) -> Result<(), AfterRefused> {
        // SAFETY: every node of these tests outlives its table.
        unsafe { waits.keep(NonNull::from(node), query) }
    }

    fn run_over(waits: &mut AnswerWaits, over: &dyn Fn(u64, RequestId) -> bool) {
        while let Some(run) = waits.take_over(over) {
            run.run();
        }
    }

    /// A table made over other bytes writes its own words and no query's place, reads none of those
    /// bytes as a query, and writes the one place it gives a query. Turned red by a word `init`
    /// leaves as it was, by a query read from a place never given one, or by a making that writes
    /// the places.
    #[test]
    fn a_table_made_over_other_bytes_writes_no_querys_place() {
        const OTHER: u8 = 0xa5;
        let ran = Cell::new(0);
        let node = node(&ran);
        let mut place = MaybeUninit::<AnswerWaits>::uninit();
        // SAFETY: the place is valid for writes of its size.
        unsafe { place.as_mut_ptr().write_bytes(OTHER, 1) };
        let waits = AnswerWaits::init(&mut place);
        // SAFETY: every byte of the places was written above.
        let rids = |waits: &AnswerWaits| waits.rids.map(|rid| unsafe { rid.assume_init() });
        let other = RequestId::from_ne_bytes([OTHER; 4]);
        assert!(waits.is_empty() && waits.last.is_null() && !waits.closed);
        assert_eq!(rids(waits), [other; MOST_QUERIES], "the making wrote one");
        assert!(waits.take_over(&|_, _| true).is_none());
        assert_eq!(keep(waits, &node, (1, 7)), Ok(()));
        let mut one_given = [other; MOST_QUERIES];
        one_given[0] = 7;
        assert_eq!(rids(waits), one_given);
        run_over(waits, &|generation, rid| (generation, rid) == (1, 7));
        assert_eq!(ran.get(), 1);
        assert!(waits.is_empty());
    }

    /// Every node that waits for one query runs once it is over, and one node that waits for two runs
    /// once for each, whichever ends first. The CONTROL is the query still answered, whose nodes wait.
    /// Turned red by a table that keeps one node a query, or a node one query, or that lets a node
    /// leave the list with a query it waits for.
    #[test]
    fn nodes_and_queries_wait_many_to_many() {
        let ran: [Cell<u32>; 3] = Default::default();
        let nodes = [node(&ran[0]), node(&ran[1]), node(&ran[2])];
        let mut waits = AnswerWaits::new();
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

    /// A node is refused where it waits for the query already, and where as many other queries are
    /// waited for as there are places; one of those queries still takes another node. Turned red by a
    /// refusal that keeps the node, or a full table that gives a query's place to another.
    #[test]
    fn a_refused_node_never_runs() {
        let ran: [Cell<u32>; 2] = Default::default();
        let (many, one) = (node(&ran[0]), node(&ran[1]));
        let mut waits = AnswerWaits::new();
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
        let mut waits = AnswerWaits::new();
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
