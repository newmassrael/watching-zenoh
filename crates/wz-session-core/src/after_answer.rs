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
//!
//! A node may say its run puts what its program held back for the answer ([`AfterAnswer::putting`]).
//! Such a run stops at a put a link had no room for and comes again for it, so what it holds leaves
//! in its order: one such node of a session has its turn at a time ([`AnswerWaits::end_run`]). It
//! stops at its [`MOST_PUTS`] too, as its program may be given more to put faster than it puts it.

use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::NonNull;
use core::sync::atomic::Ordering;

mod link;
pub use link::{AfterLink, LeftPut, LinkAsk, LinkOf, LinkRun, MOST_PUTS};

// The core's or portable-atomic's, whatever a model run checks: a C caller lays the word out.
#[cfg(target_has_atomic = "32")]
use core::sync::atomic::AtomicU32;
#[cfg(not(target_has_atomic = "32"))]
use portable_atomic::AtomicU32;

use crate::bounded::{BoundedVec, SeqsGrow, Static};
#[cfg(feature = "alloc")]
use crate::handed::FaceSlots;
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
    /// The end of its answer, which is left short: its requester is told an error before the Final,
    /// so it does not take what it was sent for the whole.
    OverShort = 2,
    /// Nothing of it: its run puts ([`PUTS`]) and waits for the room of what it puts and for its turn
    /// alone, so it is no query the table counts.
    Turn = Self::Room as u32 | PUTS,
}

/// What [`AnswerWaits::take_over`] asks its caller of a query a node waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverAsk {
    /// Whether it has room ([`Awaited::Room`]).
    Room,
    /// Whether its answer is over.
    End,
    /// Whether the caller takes a node of it still: its answer was said over before, by a caller that may
    /// have been the only one to know.
    Ended,
}

/// Added to the number of an answer's end by a node whose run puts what waited for it
/// ([`AfterAnswer::putting`]).
pub const PUTS: u32 = 4;

/// Set in the number of a node that waited for an answer's end as its run is taken where no Final
/// left behind the whole answer, and cleared where one did: the answer was cut, or its link went
/// or its session closed before the Final left ([`AnswerWaits::went_whole`]). Read by the run of a
/// node that puts, no other run of which is taken meanwhile.
pub const CUT: u32 = 8;

/// Added to the number of an answer's end with [`PUTS`] by a node that stands for the link its query
/// came by: while it stands, the puts of its publisher that are left to it ([`LEFT`]) pass that link
/// over, and those of its run go there alone.
pub const LINK: u32 = 16;

/// Set in the number of a node with [`LINK`] once its run is told that the answer ended.
pub const ENDED: u32 = 32;

/// The number of a node that waits for nothing: what names it makes one put of its publisher that
/// passes over the links nodes stand for (`WriteAsks::left_to_nodes`).
pub const LEFT: u32 = 64;

/// The number of a struct that waits for nothing: the call that names it asks for one more run of the
/// node it names ([`AnswerWaits::run_again`]). The node says nothing of the asking: whoever lets go of
/// it writes it meanwhile, and its program may have it stand for another query by then.
pub const AGAIN: u32 = 128;

/// The number of a struct that waits for nothing: the call that names it exchanges what a kept query
/// holds for its keeper. No node is made with it, and [`AnswerWaits`] is not asked.
pub const LINE: u32 = 512;

/// Set by the library in the number of a node that is kept past the queries the table holds
/// ([`AnswerWaits::keep_past`]), and cleared as its run for that is taken.
const PAST: u32 = 256;

/// Set in the number of a node with [`LINK`] as it is taken and never cleared by the library, so a call
/// that names the node by itself knows the long struct it lies in, whatever its caller cleared.
pub const HELD: u32 = 1 << 31;

/// The number of a node that waits for room, kept past the table.
const PAST_ROOM: u32 = Awaited::Room as u32 | PAST;
/// The number of a node that waits for its turn, and of one kept for it.
const TURN: u32 = Awaited::Turn as u32;
const PAST_TURN: u32 = TURN | PAST;

impl Awaited {
    /// The one `number` names, an end with [`PUTS`] and the [`CUT`] of its last run added or not: a
    /// run that goes on with its answer puts nothing the answer held back, and is told no end. One that
    /// stands for a link ([`LINK`]) puts, and has the bits its library wrote.
    pub const fn from_number(number: u32) -> Option<Self> {
        if matches!(number, TURN | PAST_TURN) {
            return Some(Self::Turn);
        }
        let of_link = LINK | PUTS;
        let number = if number & of_link == of_link || number & HELD != 0 {
            number & !(LINK | ENDED | HELD)
        } else {
            number
        };
        match (number, number & !(PUTS | CUT)) {
            (1, _) | (PAST_ROOM, _) => Some(Self::Room),
            (_, 0) => Some(Self::Over),
            (_, 2) => Some(Self::OverShort),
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
    /// What it waits for ([`Awaited`]), the same of every query it is kept for, and [`CUT`]: written
    /// under the list's lock, and read by who keeps the node again beside it.
    awaited: AtomicU32,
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
            awaited: AtomicU32::new(awaited as u32),
        }
    }

    /// This node, its run putting what waited for the answer: a put the run makes waits for no
    /// room and is not dropped for want of it, and where a link had none the same run comes again.
    pub fn putting(mut self) -> Self {
        *self.awaited.get_mut() |= PUTS;
        self
    }

    /// Whether its run puts what waited for the answer ([`Self::putting`]).
    pub fn puts(&self) -> bool {
        self.number() & PUTS != 0
    }

    /// Whether its last run was of an answer no Final left behind the whole of ([`CUT`]).
    pub fn was_cut(&self) -> bool {
        self.number() & CUT != 0
    }

    fn number(&self) -> u32 {
        self.awaited.load(Ordering::Relaxed)
    }

    /// Whether it is kept past the queries the table holds.
    fn is_past(&self) -> bool {
        self.number() & PAST != 0
    }

    /// Set `bits` in its number and clear `cleared`, whatever its program clears there meanwhile.
    fn mark(&self, bits: u32, cleared: u32) {
        self.awaited.fetch_and(!cleared, Ordering::Relaxed);
        self.awaited.fetch_or(bits, Ordering::Relaxed);
    }

    /// One run of it.
    fn taken(&self) -> AfterRun {
        AfterRun {
            run: self.run,
            context: self.context,
            puts: if self.puts() { self } else { core::ptr::null() },
            goes_on: (core::ptr::null(), 0),
        }
    }

    /// What it waits for; the end of an answer for a number that names nothing.
    pub fn awaited(&self) -> Awaited {
        Awaited::from_number(self.number()).unwrap_or(Awaited::Over)
    }
}

/// A run of a node taken from the list ([`AnswerWaits::take_over`]).
pub struct AfterRun {
    run: unsafe extern "C" fn(context: *mut c_void),
    context: *mut c_void,
    /// The node where its run puts, null for one that does not.
    puts: *const AfterAnswer,
    /// The node where its run goes on with an answer its link has room for, null for one that does not,
    /// and the link of that answer, 0 where the node does not say which ([`AnswerWaits::take_past`]).
    goes_on: (*const AfterAnswer, u64),
}

/// A run that goes on with an answer, under way: from the hold that takes it ([`AnswerWaits::begin_room`])
/// until it returned ([`AnswerWaits::end_room`]) the answer waits for no room any more and is not sent on
/// yet. It lies in its caller's memory, and its node may be gone meanwhile.
pub struct RoomRun {
    node: *const AfterAnswer,
    /// The link of the answer, 0 for any: written under the table's lock.
    generation: Cell<u64>,
    /// The next run of the list. Read and written under the table's lock.
    next: Cell<*const RoomRun>,
}

/// A node whose run puts, which has its turn until its session says how the run ended
/// ([`AnswerWaits::end_run`]). The node may be gone once the run returned.
#[derive(Clone, Copy)]
pub struct PutsRun(*const AfterAnswer);

impl AfterRun {
    /// The turn this run has where its node puts.
    pub fn puts(&self) -> Option<PutsRun> {
        (!self.puts.is_null()).then_some(PutsRun(self.puts))
    }

    /// This run as one under way where it goes on with an answer.
    pub fn goes_on(&self) -> Option<RoomRun> {
        let (node, generation) = self.goes_on;
        (!node.is_null()).then_some(RoomRun {
            node,
            generation: Cell::new(generation),
            next: Cell::new(core::ptr::null()),
        })
    }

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
    /// No link brought the query, so a node cannot stand for its link ([`LINK`]).
    NoLink,
    /// Another thread runs the node that is to be let go of.
    Runs,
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
    /// The places whose query's Final left behind the whole of its answer ([`Self::went_whole`]).
    whole: u32,
    /// The places whose query was over with a node of it left where it was, for another's turn or to a
    /// caller that runs it ([`Self::end_told`]): that is over for good, whatever a later caller of
    /// [`Self::take_over`] knows of the query.
    ended: u32,
    /// The query of each place given one yet ([`Self::place_for`]), waited for while `used` holds
    /// its place: the places are given from the first on, so one past them all is the next row.
    queries: WaitedQueries<P>,
    /// The node whose run puts that has the turn while no run of it is under way: it comes again
    /// once the links that lacked room for its put were looked at. Null for none.
    comes_again: *const AfterAnswer,
    /// A node whose run puts has the turn, its run under way or to come again, so no other's comes.
    putting: bool,
    /// The session closed: a node kept from here would wait for good.
    closed: bool,
    /// The runs under way that go on with an answer ([`Self::begin_room`]), null for none.
    going_on: *const RoomRun,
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
            whole: 0,
            ended: 0,
            queries,
            comes_again: core::ptr::null(),
            putting: false,
            closed: false,
            going_on: core::ptr::null(),
        }
    }

    /// Whether no node waits, nor a query whose nodes all ran is still to be let go of, nor a run goes on
    /// with an answer.
    pub const fn is_empty(&self) -> bool {
        self.used == 0
            && self.comes_again.is_null()
            && self.last.is_null()
            && self.going_on.is_null()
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
        let of_its_kind = if room { self.rooms } else { !self.rooms };
        let mut left = self.used & of_its_kind;
        while left != 0 {
            let mask = 1_u32.rotate_left(left.trailing_zeros());
            left &= !mask;
            if self.query(mask) == Some(query) {
                return Some(mask);
            }
        }
        let free = self.used.trailing_ones();
        if free == u32::BITS {
            return None;
        }
        let mask = 1_u32.rotate_left(free);
        match self.queries.get_mut(mask.trailing_zeros() as usize) {
            Some(place) => *place = query,
            None => self.queries.push(query).ok()?,
        }
        self.rooms = if room {
            self.rooms | mask
        } else {
            self.rooms & !mask
        };
        self.whole &= !mask;
        self.ended &= !mask;
        Some(mask)
    }

    /// The Final of each query `names` answers for left behind the whole of its answer, told before
    /// the query's row goes: the runs of the nodes that wait for its end are told so ([`CUT`]). An
    /// answer a node gave up ([`Awaited::OverShort`]) is not whole whatever left.
    pub fn went_whole(&mut self, names: &dyn Fn(u64, RequestId) -> bool) {
        let mut left = self.ends_waited(names);
        while left != 0 {
            let mask = 1_u32.rotate_left(left.trailing_zeros());
            left &= !mask;
            if !self.is_given_up(mask) {
                self.whole |= mask;
            }
        }
        self.links_went_whole(names);
    }

    /// The answer to each query `names` answers for is over, told by a caller that runs none of its
    /// nodes and may be the only one to know: they are left to a later caller of [`Self::take_over`],
    /// as one passed over for another's turn is ([`OverAsk::Ended`]).
    pub fn end_told(&mut self, names: &dyn Fn(u64, RequestId) -> bool) {
        self.ended |= self.ends_waited(names);
    }

    /// The places of the queries `names` answers for that are waited for to be over.
    fn ends_waited(&self, names: &dyn Fn(u64, RequestId) -> bool) -> u32 {
        let (mut left, mut named) = (self.used & !self.rooms, 0);
        while left != 0 {
            let mask = 1_u32.rotate_left(left.trailing_zeros());
            left &= !mask;
            let query = self.query(mask);
            if query.is_some_and(|WaitedQuery { generation, rid }| names(generation, rid)) {
                named |= mask;
            }
        }
        named
    }

    /// The answer to `query` is given up: no node that waits for its end is told it is whole.
    fn give_up(&mut self, query: WaitedQuery) {
        self.whole &=
            !self.ends_waited(&|generation, rid| WaitedQuery { generation, rid } == query);
        self.links_fell_short(query);
    }

    /// Whether a node that gave its answer up waits for the end of the query of the place `mask`.
    fn is_given_up(&self, mask: u32) -> bool {
        let query = self.query(mask);
        if query.is_some_and(|query| self.link_gave_up(query)) {
            return true;
        }
        let mut at = self.last;
        // SAFETY: a node in the list stands until it has run for each query it waits for
        // (`Self::keep`), and it waits for one while it is there.
        while let Some(node) = unsafe { at.as_ref() } {
            if node.waits.get() & mask != 0 && node.awaited() == Awaited::OverShort {
                return true;
            }
            at = node.next.get();
        }
        false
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
        // The bit is this table's: a number its program gave with it names nothing.
        if kept.is_past() && !self.nodes().any(|node| core::ptr::eq(node, kept)) {
            return Err(AfterRefused::Waits);
        }
        let query = WaitedQuery { generation, rid };
        let awaited = kept.awaited();
        let room = awaited == Awaited::Room;
        let mask = self.place_for(query, room).ok_or(AfterRefused::Full)?;
        let waits = kept.waits.get();
        if waits & mask != 0 {
            return Err(AfterRefused::Waits);
        }
        self.list(kept);
        kept.waits.set(waits | mask);
        self.used |= mask;
        if awaited == Awaited::OverShort {
            self.give_up(query);
        }
        Ok(())
    }

    /// Put `node` in the list where it is not: with none it waits for, and not kept past the table.
    fn list(&mut self, node: &AfterAnswer) {
        if node.waits.get() == 0 && !node.is_past() {
            node.next.set(self.last);
            self.last = core::ptr::from_ref(node);
        }
    }

    /// Have `node` run once: as it has its turn, where it waits for that ([`Awaited::Turn`]), and where it
    /// waits for the room of a query the table had no place for ([`AfterRefused::Full`]) as that room
    /// may have come: it says so of one of those it
    /// waits for and not of which, so its program asks again of each. The node is the place it takes,
    /// one however often it was refused: kept so already, it is refused ([`AfterRefused::Waits`]).
    ///
    /// # Safety
    /// [`Self::keep`]'s.
    pub unsafe fn keep_past(&mut self, node: NonNull<AfterAnswer>) -> Result<(), AfterRefused> {
        if self.closed {
            return Err(AfterRefused::Over);
        }
        // SAFETY: the caller's.
        let kept = unsafe { node.as_ref() };
        if kept.is_past() {
            return Err(AfterRefused::Waits);
        }
        self.list(kept);
        kept.mark(PAST, 0);
        Ok(())
    }

    /// Every node of the list.
    fn nodes(&self) -> impl Iterator<Item = &AfterAnswer> {
        // SAFETY: a node in the list stands until it has run for each query it waits for and as one kept
        // past the table (`Self::keep`, `Self::keep_past`), one that stands for a link until it leaves
        // the list.
        let node = |at: *const AfterAnswer| unsafe { at.as_ref() };
        core::iter::successors(node(self.last), move |of| node(of.next.get()))
    }

    /// How many nodes that wait for room are kept past the table, each to run ([`Self::take_past`]) once
    /// a link was looked at that may be the one it waits for.
    pub fn count_past(&self) -> u32 {
        let of_room = |node: &&AfterAnswer| node.is_past() && !node.puts();
        u32::try_from(self.nodes().filter(of_room).count()).unwrap_or(u32::MAX)
    }

    /// The run of the node that waits for room and was kept past the table longest, which is kept so no
    /// more ([`Self::keep_past`]): the last of them to come by again, should it be kept anew.
    pub fn take_past(&mut self) -> Option<AfterRun> {
        self.take_kept_past(false)
    }

    /// The run of the node kept past the table longest of those that put, or of the others.
    fn take_kept_past(&mut self, puts: bool) -> Option<AfterRun> {
        let of = |node: &&AfterAnswer| node.is_past() && node.puts() == puts;
        let node = self.nodes().filter(of).last()?;
        // SAFETY: the node stands until its run, which this makes.
        let node = unsafe { &*core::ptr::from_ref(node) };
        self.unlink(node);
        node.mark(0, PAST);
        if node.waits.get() != 0 {
            node.next.set(self.last);
            self.last = node;
        }
        let mut run = node.taken();
        if !puts {
            run.goes_on = (node, 0);
        }
        Some(run)
    }

    /// Take one run of a node that waits for a query `over` answers for, asked with what the node waits
    /// for of it, in no order a caller may count on, `None` once no more is to run. The caller runs it with the table let go of, and asks again; a run that puts it
    /// ends first ([`Self::end_run`]). The node that has the turn runs again where `again` says the
    /// links its put lacked were looked at, and until it is through no other that puts is taken. So one
    /// that puts is left, by whoever finds the turn taken, to the caller that has it: that one takes it
    /// whatever `quiet` says, which is whether a node whose run puts nothing is taken. One that waits for
    /// its turn alone ([`Awaited::Turn`]) is taken as the turn is free. The query of one so left is over
    /// from here on, and `over` is told so as it is asked of it again ([`OverAsk::Ended`]).
    pub fn take_over(
        &mut self,
        over: &dyn Fn(OverAsk, u64, RequestId) -> bool,
        again: &dyn Fn() -> bool,
        quiet: bool,
    ) -> Option<AfterRun> {
        let comes_again = if self.link_runs() {
            core::ptr::null()
        } else {
            self.comes_again
        };
        // SAFETY: the node stands until its last run, which this is not known to be
        // (`Self::end_run`).
        if let Some(node) = unsafe { comes_again.as_ref() } {
            if self.closed || again() {
                self.comes_again = core::ptr::null();
                return Some(node.taken());
            }
        }
        if !self.putting && !self.link_runs() {
            let of_a_turn = self.take_kept_past(true);
            self.putting = of_a_turn.is_some();
            if of_a_turn.is_some() {
                return of_a_turn;
            }
        }
        let mut left = self.used;
        while left != 0 {
            let mask = 1_u32.rotate_left(left.trailing_zeros());
            left &= !mask;
            let Some(WaitedQuery { generation, rid }) = self.query(mask) else {
                continue;
            };
            let room = self.rooms & mask != 0;
            let asks = if room {
                OverAsk::Room
            } else if self.ended & mask != 0 {
                OverAsk::Ended
            } else {
                OverAsk::End
            };
            // One that waits for room puts nothing.
            if (room && !quiet) || (!self.closed && !over(asks, generation, rid)) {
                continue;
            }
            if let Some(run) = self.take_of(mask, quiet) {
                return Some(run);
            }
            if !room {
                self.ended |= mask;
            }
        }
        None
    }

    /// How many runs the nodes that wait have before them: one of each for every query it waits for.
    pub fn runs_kept(&self) -> u32 {
        let mut runs = 0_u32;
        let mut at = self.last;
        // SAFETY: a node in the list stands until it has run for each query it waits for
        // (`Self::keep`), and it waits for one while it is there.
        while let Some(node) = unsafe { at.as_ref() } {
            runs = runs.saturating_add(node.waits.get().count_ones());
            at = node.next.get();
        }
        runs
    }

    /// The run of a node that puts ended: with `again` a put of it found a link with no room, so
    /// the node stands and keeps the turn, and otherwise the turn is free and the node may be gone.
    pub fn end_run(&mut self, run: PutsRun, again: bool) {
        self.putting = again;
        self.comes_again = if again { run.0 } else { core::ptr::null() };
    }

    /// Whether a node waits for the room of the query `rid` of the link of `generation`
    /// ([`Awaited::Room`]), or of any of that link for none: kept for it and not run since. One kept
    /// past the table ([`Self::keep_past`]) is not among them.
    pub fn awaits_room(&self, generation: u64, rid: Option<RequestId>) -> bool {
        // A place is free once no node waits for its query (`Self::take_of`).
        let mut left = self.used & self.rooms;
        while left != 0 {
            let mask = 1_u32.rotate_left(left.trailing_zeros());
            left &= !mask;
            let of = |query: WaitedQuery| {
                query.generation == generation && rid.is_none_or(|rid| query.rid == rid)
            };
            if self.query(mask).is_some_and(of) {
                return true;
            }
        }
        false
    }

    /// Whether an answer over the link of `generation` is not gone on with yet though its program will: a
    /// node waits for its room ([`Self::awaits_room`]), or the run that room brought is under way. What is
    /// answered over that link meanwhile goes before the rest of it.
    pub fn goes_on(&self, generation: u64) -> bool {
        self.awaits_room(generation, None)
            || self
                .runs_on()
                .any(|run| matches!(run.generation.get(), 0) || run.generation.get() == generation)
    }

    /// Whether a run that goes on with an answer is under way, over any link.
    pub fn is_going_on(&self) -> bool {
        !self.going_on.is_null()
    }

    /// Every run under way that goes on with an answer.
    fn runs_on(&self) -> impl Iterator<Item = &RoomRun> {
        // SAFETY: a run in the list stands until it is told to have ended (`Self::begin_room`).
        let run = |at: *const RoomRun| unsafe { at.as_ref() };
        core::iter::successors(run(self.going_on), move |of| run(of.next.get()))
    }

    /// Have `run`, taken under this hold ([`AfterRun::goes_on`]), be under way.
    ///
    /// # Safety
    /// `run` is not moved, nor dropped, until [`Self::end_room`] is told of it.
    pub unsafe fn begin_room(&mut self, run: &RoomRun) {
        run.next.set(self.going_on);
        self.going_on = run;
    }

    /// The run returned. It may have left its answer to another run of its node under way
    /// ([`RoomTurn`]), which from here on may go on with one over any link.
    pub fn end_room(&mut self, run: &RoomRun) {
        let before = self
            .runs_on()
            .find(|before| core::ptr::eq(before.next.get(), run));
        match before {
            Some(before) => before.next.set(run.next.get()),
            None => self.going_on = run.next.get(),
        }
        if let Some(other) = self
            .runs_on()
            .find(|other| core::ptr::eq(other.node, run.node))
        {
            other.generation.set(0);
        }
    }

    /// Take one run of any node, as [`Self::take_over`], which from here on takes each whatever it is
    /// asked, and keep none from here on. A node passed over for another's turn is left to who ends
    /// that turn.
    pub fn close(&mut self) -> Option<AfterRun> {
        self.closed = true;
        self.take_over(&|_, _, _| false, &|| false, true)
            .or_else(|| self.take_past())
    }

    /// Take a node's run for the query of the place `mask`: the node leaves the list with the last
    /// query it waits for, and the place is free with the query's last node. One that puts is passed
    /// over while another has the turn, and one that puts nothing unless `quiet`.
    fn take_of(&mut self, mask: u32, quiet: bool) -> Option<AfterRun> {
        let turnless = self.putting || self.link_runs();
        let mut before: Option<&AfterAnswer> = None;
        let mut at = self.last;
        // SAFETY: a node in the list stands until it has run for each query it waits for
        // (`Self::keep`), and it waits for one while it is there.
        while let Some(node) = unsafe { at.as_ref() } {
            let waits = node.waits.get();
            let left = if node.puts() { turnless } else { !quiet };
            if left || waits & mask == 0 {
                before = Some(node);
                at = node.next.get();
                continue;
            }
            node.waits.set(waits & !mask);
            if node.waits.get() == 0 && !node.is_past() {
                match before {
                    Some(before) => before.next.set(node.next.get()),
                    None => self.last = node.next.get(),
                }
            }
            self.putting |= node.puts();
            if self.rooms & mask == 0 {
                let cut = if self.whole & mask == 0 { CUT } else { 0 };
                node.awaited
                    .store(node.number() & !CUT | cut, Ordering::Relaxed);
            }
            let mut run = node.taken();
            if self.rooms & mask != 0 {
                let generation = self.query(mask).map_or(0, |query| query.generation);
                run.goes_on = (node, generation);
            }
            if !self.is_waited_for(mask) {
                self.used &= !mask;
            }
            return Some(run);
        }
        None
    }

    /// Whether a node waits for the query of the place `mask`.
    fn is_waited_for(&self, mask: u32) -> bool {
        let mut at = self.last;
        // SAFETY: a node in the list stands until it has run for each query it waits for
        // (`Self::keep`), and it waits for one while it is there.
        while let Some(node) = unsafe { at.as_ref() } {
            if node.waits.get() & mask != 0 {
                return true;
            }
            at = node.next.get();
        }
        false
    }
}

/// The most rounds one run of a node that waits for room makes ([`RoomTurn::rounds`]): the one it came
/// for, and one for the runs that came during it.
pub const MOST_ROUNDS: u32 = 2;

/// Whose turn it is to go on with the answers one node waits for the room of ([`Awaited::Room`]).
///
/// A run says that room came for one of those answers and not for which, so it goes through them all in
/// a round, one thread at a time. A run that comes while another is under way, from inside it or on
/// another thread, leaves its round to that one, which makes no more than [`MOST_ROUNDS`]: its thread has
/// a link of its own to read, and the others bring runs for as long as their peers ask.
pub struct RoomTurn(crate::atomic::AtomicU32);

impl Default for RoomTurn {
    /// A turn that is free, a word of zero.
    fn default() -> Self {
        Self(crate::atomic::AtomicU32::new(0))
    }
}

impl RoomTurn {
    /// Take the turn for a run that came, where it is free, and make its rounds, each a call of `round`.
    ///
    /// Whether the caller is to hand on what is left: runs came during the last round. The turn is free
    /// by then, so a run that comes from here on makes its own, and the caller asks for the room of each
    /// answer left again, whose look brings one: none of those that came is lost between the two.
    #[must_use]
    pub fn rounds(&self, mut round: impl FnMut()) -> bool {
        if self.0.fetch_add(1, Ordering::AcqRel) != 0 {
            return false;
        }
        for _ in 0..MOST_ROUNDS {
            let seen = self.0.load(Ordering::Acquire);
            round();
            let over = self
                .0
                .compare_exchange(seen, 0, Ordering::AcqRel, Ordering::Relaxed);
            if over.is_ok() {
                return false;
            }
        }
        // Read as well as written: what came with those runs is seen by the caller.
        self.0.swap(0, Ordering::AcqRel);
        true
    }
}

/// What a put of a run that puts is answered by ([`PutStands::settles`]).
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutSettles {
    /// What its sends came to.
    AsSent,
    /// Sent: a link took it in a run before, though its sends failed in this one.
    TakenBefore,
    /// Not sent now: a link had no room for it, and it comes back.
    ComesBack,
}

/// What the put of a run that puts stands on ([`AfterAnswer::putting`]): the faces whose links had no
/// room for it, which it comes back for, across the runs it takes. A session has one, as one such
/// node has its turn at a time.
#[cfg(feature = "alloc")]
#[derive(Clone, Copy)]
pub struct PutStands<const WORDS: usize> {
    faces: FaceSlots<WORDS>,
    /// A link had no room in this run, which makes no other put.
    lacked: bool,
    /// A link had none in the run before: the next put is that one made again, to `faces` alone, and
    /// each may keep a chain of it cut at a fragment.
    resumes: bool,
    /// A link or a group beside them took it.
    took: bool,
    /// The run's puts lose what they waited for: one of them was sent and nothing took it, or was held
    /// back by its filter with a link it stood on gone, and nothing took one since.
    lost: bool,
    /// The put was sent and nothing took it.
    untaken: bool,
    /// A link the put would go to was passed over for the node that stands for it ([`LINK`]), so it is
    /// sent there by that one's run and is not lost where nothing else took it.
    passed: bool,
    /// The run stopped for its count and not for a link's room: `faces` are those it comes again
    /// behind a look at, and no put stands on them.
    paused: bool,
    /// The puts the run began.
    begun: u32,
}

#[cfg(feature = "alloc")]
impl<const WORDS: usize> PutStands<WORDS> {
    /// No put of a run waits.
    pub const NONE: Self = Self {
        faces: FaceSlots::none(0),
        lacked: false,
        resumes: false,
        took: false,
        lost: false,
        untaken: false,
        passed: false,
        paused: false,
        begun: 0,
    };

    /// The faces the put waits for.
    pub const fn faces(&self) -> &FaceSlots<WORDS> {
        &self.faces
    }

    /// Whether the run's last put found a link with no room, or the run stopped for its count, so none
    /// is made behind it.
    pub const fn lacked(&self) -> bool {
        self.lacked
    }

    /// Whether the run began its [`MOST_PUTS`] and goes on still: its next put is made where there is no
    /// link to come again behind a look at ([`Self::pauses`]), and counts anew.
    pub const fn counted_out(&self) -> bool {
        self.begun >= MOST_PUTS && !self.lacked
    }

    /// The run makes no other put for its count, and comes again behind a look at `faces`, whose links
    /// may have room all along.
    pub const fn pauses(&mut self, faces: &FaceSlots<WORDS>) {
        self.faces = *faces;
        self.lacked = true;
        self.paused = true;
    }

    /// Whether the run stopped for its count ([`Self::pauses`]).
    pub const fn paused(&self) -> bool {
        self.paused
    }

    /// Begin a put of the run: `false` where it is sent nowhere now ([`Self::lacked`]).
    pub const fn begins(&mut self) -> bool {
        if self.lacked {
            return false;
        }
        self.begun = if self.begun >= MOST_PUTS {
            1
        } else {
            self.begun.saturating_add(1)
        };
        true
    }

    /// The put found no room on `faces`, and a link or a group took it where `took`.
    pub fn lacks(&mut self, faces: &FaceSlots<WORDS>, took: bool) {
        self.took |= took;
        if !self.lacked {
            self.lacked = true;
            self.faces = *faces;
            return;
        }
        let mut from = 0;
        while let Some(at) = faces.next_from(from) {
            self.faces.insert(at);
            from = at.saturating_add(1);
        }
    }

    /// What the put is answered whose sends came to a count (`sent`) or failed: that it comes back where
    /// a link had no room, and as sent where a link took it in a run before, whatever became of the
    /// others.
    pub const fn settles(&self, sent: bool) -> PutSettles {
        if self.lacked {
            PutSettles::ComesBack
        } else if self.took && !sent {
            PutSettles::TakenBefore
        } else {
            PutSettles::AsSent
        }
    }

    /// The put's links took none of it, though none refused it.
    pub const fn untaken(&mut self) {
        self.untaken = true;
    }

    /// The put passes a link over for the node that stands for it.
    pub const fn passes_over(&mut self) {
        self.passed = true;
    }

    /// Whether the put, which came to no failure and to no subscriber of the session, went nowhere: no
    /// link took it, or none is up (`up`), and none took it in a run before.
    pub const fn went_nowhere(&mut self, up: bool) -> bool {
        if self.passed {
            return false;
        }
        let nowhere = self.untaken || !up;
        self.lost |= nowhere;
        nowhere && !self.took
    }

    /// Whether the put its filter held back is lost and not unwanted: one before it was, or `gone`
    /// says that a link of those it stood on went, whose peer declares nothing any more.
    pub fn lost(&mut self, gone: impl FnOnce(&FaceSlots<WORDS>) -> bool) -> bool {
        self.lost = self.lost || (self.resumes && gone(&self.faces));
        self.lost && !self.took
    }

    /// The put ended with its sends come to a count (`sent`) or failed, answered as [`Self::settles`]
    /// says: one that no link lacked room for stands on nothing more.
    pub fn end_put(&mut self, sent: bool) -> PutSettles {
        let settles = self.settles(sent);
        if !self.lacked {
            *self = self.after_a_put(sent && !self.took);
        }
        settles
    }

    /// What the run's next put stands on once one ended, `taken` where a link took it as it did.
    const fn after_a_put(&self, taken: bool) -> Self {
        Self {
            lost: self.lost && !taken,
            begun: self.begun,
            ..Self::NONE
        }
    }

    /// The put was held back by its filter: the faces whose links may keep a chain of it.
    pub fn drop_put(&mut self) -> Option<FaceSlots<WORDS>> {
        let left = self.stood_on();
        *self = self.after_a_put(false);
        left
    }

    /// The run ended: the faces its put stands on, and whether it comes again for them, or for a look at
    /// them where it stopped for its count, its next put then one like any. One that came again and did
    /// not make its put comes for them no more. `None` where no put stands on any.
    pub fn end_run(&mut self) -> Option<(FaceSlots<WORDS>, bool)> {
        if self.lacked {
            self.lacked = false;
            self.resumes = !core::mem::take(&mut self.paused);
            self.begun = 0;
            return Some((self.faces, true));
        }
        let left = self.resumes.then_some((self.faces, false));
        *self = Self::NONE;
        left
    }

    /// The faces the put made again goes to, of those `up` says hold a link: `None` for a put made the
    /// first time, and for one whose every link went before any took it, which goes wherever a put
    /// does.
    pub fn left(&mut self, up: impl Fn(usize) -> bool) -> Option<FaceSlots<WORDS>> {
        if !self.resumes {
            return None;
        }
        let mut left = self.faces;
        left.narrow(false, up);
        if left.is_empty() && !self.took {
            self.resumes = false;
            return None;
        }
        Some(left)
    }

    /// The faces whose links may keep a chain of the put: `None` for one made the first time.
    pub fn stood_on(&self) -> Option<FaceSlots<WORDS>> {
        self.resumes.then_some(self.faces)
    }

    /// Whether the put is made again and something took it before.
    pub const fn took_before(&self) -> bool {
        self.resumes && self.took
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::Lent;
    use core::mem::MaybeUninit;
    #[cfg(feature = "alloc")]
    use std::{vec, vec::Vec};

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
        while let Some(run) =
            waits.take_over(&|_, generation, rid| over(generation, rid), &|| false, true)
        {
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
        assert!(waits.take_over(&|_, _, _| true, &|| true, true).is_none());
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

    /// A query is waited for its room while a node kept for that has not run, and not by a node that
    /// waits for its end, nor for another query; a link is while one of its queries is. Turned red by a
    /// query still said waited for once its node ran, by a wait for the end of an answer read as one for
    /// its room, or by a link's read off another's.
    #[test]
    fn a_query_awaits_its_room_until_its_node_ran() {
        let ran = Cell::new(0);
        let context = core::ptr::from_ref(&ran).cast_mut().cast();
        let room = AfterAnswer::awaiting(count, context, Awaited::Room);
        let end = node(&ran);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &end, (1, 7)), Ok(()));
        assert!(!waits.awaits_room(1, Some(7)), "its end alone");
        assert!(!waits.awaits_room(1, None), "its end alone, of any query");
        assert_eq!(keep(&mut waits, &room, (1, 7)), Ok(()));
        assert_eq!(keep(&mut waits, &room, (1, 8)), Ok(()));
        assert!(waits.awaits_room(1, Some(7)) && waits.awaits_room(1, Some(8)));
        assert!(!waits.awaits_room(2, Some(7)));
        assert!(waits.awaits_room(1, None) && !waits.awaits_room(2, None));
        run_over(&mut waits, &|_, rid| rid == 7);
        assert_eq!(ran.get(), 2);
        assert!(!waits.awaits_room(1, Some(7)) && waits.awaits_room(1, Some(8)));
        assert!(waits.awaits_room(1, None), "the other query's still");
        run_over(&mut waits, &|_, _| true);
        assert!(!waits.awaits_room(1, Some(8)) && !waits.awaits_room(1, None));
    }

    /// An answer over a link is gone on with from the wait for its room until the run that room brought
    /// returned, and one that run left to another of its node until that one did; a run of a node kept past
    /// the table may be of any link's. The answer of another link is not said to be, nor the wait for an
    /// end. Turned red by a run no longer known of once it was taken, or by one forgotten as another of its
    /// node leaves it an answer.
    #[test]
    fn an_answer_is_gone_on_with_until_its_run_returned() {
        let ran = Cell::new(0);
        let context = core::ptr::from_ref(&ran).cast_mut().cast();
        let room = AfterAnswer::awaiting(count, context, Awaited::Room);
        let end = node(&ran);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &end, (3, 7)), Ok(()));
        assert_eq!(keep(&mut waits, &room, (1, 7)), Ok(()));
        assert_eq!(keep(&mut waits, &room, (2, 7)), Ok(()));
        assert!(waits.goes_on(1) && waits.goes_on(2) && !waits.goes_on(3));
        let take = |waits: &mut AnswerWaits, of: u64| {
            let run = waits.take_over(&|_, generation, _| generation == of, &|| false, true);
            run.expect("a run")
        };
        let first = take(&mut waits, 1).goes_on().expect("of a room");
        // SAFETY: the run stays here until its end is told below, as the next does.
        unsafe { waits.begin_room(&first) };
        assert!(waits.goes_on(1) && waits.goes_on(2), "taken, not returned");
        let second = take(&mut waits, 2).goes_on().expect("of a room");
        // SAFETY: as above.
        unsafe { waits.begin_room(&second) };
        waits.end_room(&second);
        assert!(waits.goes_on(2), "left to the run under way");
        assert!(waits.is_going_on(), "one returned of two");
        waits.end_room(&first);
        assert!(!waits.goes_on(1) && !waits.goes_on(2));
        assert!(!waits.is_going_on(), "both returned");
        assert!(take(&mut waits, 3).goes_on().is_none(), "of an end");
        assert!(waits.is_empty());
        // SAFETY: the node outlives the table.
        assert_eq!(unsafe { waits.keep_past(NonNull::from(&room)) }, Ok(()));
        let past = waits.take_past().and_then(|run| run.goes_on());
        let past = past.expect("of a room");
        // SAFETY: as above.
        unsafe { waits.begin_room(&past) };
        assert!(waits.goes_on(9) && !waits.is_empty(), "of any link");
        waits.end_room(&past);
        assert!(!waits.goes_on(9) && waits.is_empty());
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
            while let Some(run) = waits.take_over(
                &|asks, _, _| (asks == OverAsk::Room) == room,
                &|| false,
                true,
            ) {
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

    /// A caller that runs nothing that puts nothing is given the nodes that put alone, whether what the
    /// others wait for came or not, and is not asked of the room of one, which it would not run for; the
    /// others stay for the caller that runs them. Turned red by one given to it, or by one that puts
    /// passed over.
    #[test]
    fn a_caller_that_is_not_quiet_is_given_what_puts_alone() {
        let ran: [Cell<u32>; 3] = Default::default();
        let context = core::ptr::from_ref(&ran[2]).cast_mut().cast();
        let nodes = [
            node(&ran[0]).putting(),
            node(&ran[1]),
            AfterAnswer::awaiting(count, context, Awaited::Room),
        ];
        let mut waits = table();
        for of in &nodes {
            assert_eq!(keep(&mut waits, of, (1, 7)), Ok(()));
        }
        let mut take = |quiet| {
            let over = |asks: OverAsk, _: u64, _: RequestId| {
                let room = asks == OverAsk::Room;
                assert!(quiet || !room, "asked of a room it runs nothing for");
                true
            };
            while let Some(run) = waits.take_over(&over, &|| false, quiet) {
                let puts = run.puts();
                run.run();
                if let Some(puts) = puts {
                    waits.end_run(puts, false);
                }
            }
            (ran.each_ref().map(Cell::get), waits.is_empty())
        };
        assert_eq!(take(false), ([1, 0, 0], false));
        assert_eq!(take(true), ([1, 1, 1], true));
    }

    /// The runs before the nodes are one for each query each waits for, and fewer by one as each is
    /// taken. Turned red by a query two nodes wait for that counts once.
    #[test]
    fn the_runs_kept_are_one_for_each_query_a_node_waits_for() {
        let ran = Cell::new(0);
        let nodes = [node(&ran), node(&ran)];
        let mut waits = table();
        assert_eq!(waits.runs_kept(), 0);
        for (at, rid) in [(0, 7), (0, 8), (1, 7)] {
            assert_eq!(keep(&mut waits, &nodes[at], (1, rid)), Ok(()));
        }
        for left in (0..3).rev() {
            let run = waits
                .take_over(&|_, _, _| true, &|| false, true)
                .expect("one waits");
            run.run();
            assert_eq!(waits.runs_kept(), left);
        }
        assert_eq!(ran.get(), 3);
    }

    /// A run goes through the answers once more for the runs that came during its round, and no more
    /// than that however many come, the caller told to hand on what is left; the turn is free then. A
    /// run that finds the turn taken makes no round. Turned red by a turn that goes on for as long as
    /// runs come, whose thread reads its own link no more, or by one told of nothing left.
    #[test]
    fn a_turn_ends_while_runs_come() {
        const ENOUGH: u32 = 100;
        let (turn, made) = (RoomTurn::default(), Cell::new(0));
        let rounds = |come: u32| {
            made.set(0);
            let hands = turn.rounds(|| {
                made.set(made.get() + 1);
                if made.get() <= come {
                    assert!(!turn.rounds(|| unreachable!("the turn is taken")));
                }
            });
            (made.get(), hands)
        };
        assert_eq!(rounds(0), (1, false), "CONTROL: none came");
        assert_eq!(rounds(1), (2, false), "one came during the first");
        for _ in 0..2 {
            assert_eq!(rounds(ENOUGH), (MOST_ROUNDS, true), "they never stop");
        }
        assert_eq!(rounds(0), (1, false), "the turn was let go of");
    }

    /// Room that comes while a turn ends is found by one of its rounds, by the asking again behind it or
    /// by a turn of its own, in every order of the threads and every stale read the memory model allows.
    /// The CONTROL is that a search saw a turn that handed on what was left. Turned red by a turn given
    /// back after the asking again and not before it, or by one that ends without a look at what came.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use crate::atomic::AtomicBool;
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;
        use wz_host_sync::model::{check_with, scope, Search, PREEMPTIONS};

        /// The answers one node waits for the room of: whether room came for each, which a round or the
        /// asking again takes.
        struct Answers {
            came: [AtomicBool; 3],
            turn: RoomTurn,
        }

        impl Answers {
            fn take(&self) {
                for came in &self.came {
                    if came.load(Ordering::Relaxed) {
                        came.store(false, Ordering::Relaxed);
                    }
                }
            }

            /// Room came for the answer `at`: a run of the node. Whether it handed on what was left.
            fn room_came(&self, at: usize) -> bool {
                self.came[at].store(true, Ordering::Relaxed);
                let hands = self.turn.rounds(|| self.take());
                if hands {
                    self.take();
                }
                hands
            }
        }

        #[test]
        fn no_room_that_comes_as_a_turn_ends_is_lost() {
            let handed = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&handed);
            let search = Search {
                preemptions: PREEMPTIONS + 1,
                ..Search::default()
            };
            check_with(search, move || {
                let answers = Answers {
                    came: [const { AtomicBool::new(false) }; 3],
                    turn: RoomTurn::default(),
                };
                let hands = scope(|threads| {
                    let other = threads.spawn(|| {
                        let first = answers.room_came(1);
                        first | answers.room_came(2)
                    });
                    let here = answers.room_came(0);
                    here | other.join()
                });
                counted.fetch_add(usize::from(hands), Ordering::Relaxed);
                for (at, came) in answers.came.iter().enumerate() {
                    assert!(!came.load(Ordering::Relaxed), "the room of {at} was lost");
                }
            });
            assert!(
                handed.load(Ordering::Relaxed) > 0,
                "CONTROL: none handed on"
            );
        }
    }

    /// Each number a C caller writes names what it waits for, and no other does. Turned red by two
    /// that share a number.
    #[test]
    fn each_number_names_one_wait() {
        for awaited in [
            Awaited::Over,
            Awaited::Room,
            Awaited::OverShort,
            Awaited::Turn,
        ] {
            assert_eq!(Awaited::from_number(awaited as u32), Some(awaited));
        }
        let turn = AfterAnswer::awaiting(count, core::ptr::null_mut(), Awaited::Turn);
        assert!(turn.puts(), "it puts by its number");
        for awaited in [Awaited::Over, Awaited::OverShort] {
            assert_eq!(Awaited::from_number(awaited as u32 | PUTS), Some(awaited));
            let node = AfterAnswer::awaiting(count, core::ptr::null_mut(), awaited);
            assert_eq!((node.puts(), node.awaited()), (false, awaited));
            let node = node.putting();
            assert_eq!((node.puts(), node.awaited()), (true, awaited));
        }
        for (number, awaited) in [
            (CUT, Awaited::Over),
            (Awaited::OverShort as u32 | PUTS | CUT, Awaited::OverShort),
        ] {
            assert_eq!(Awaited::from_number(number), Some(awaited), "kept again");
        }
        let node = LINK | PUTS;
        for awaited in [Awaited::Over, Awaited::OverShort] {
            assert_eq!(Awaited::from_number(awaited as u32 | node), Some(awaited));
            let told = node | ENDED | CUT;
            assert_eq!(Awaited::from_number(awaited as u32 | told), Some(awaited));
        }
        let room = Awaited::Room as u32;
        for number in [3, 7, room | PUTS | CUT, room | CUT, LINK, room | node, 64] {
            assert_eq!(Awaited::from_number(number), None);
        }
    }

    /// The run of a node that waited for an answer's end is told whether a Final left behind the whole
    /// of it: of the query named alone, not where another node gave that answer up, not at a close, and
    /// anew at each run. Turned red by a query told whole for another's Final, by a place given to a
    /// second query that keeps what the first was told, or by an answer given up that is told whole.
    #[test]
    fn a_run_is_told_whether_its_answer_went_whole() {
        let ran = Cell::new(0);
        let end = node(&ran).putting();
        let context = core::ptr::from_ref(&ran).cast_mut().cast();
        let gives_up = AfterAnswer::awaiting(count, context, Awaited::OverShort);
        let mut waits = table();
        let ends = |waits: &mut AnswerWaits, rid: RequestId, whole: RequestId, given_up: bool| {
            assert_eq!(keep(waits, &end, (1, rid)), Ok(()));
            if given_up {
                // Told whole before it is given up, and again after.
                waits.went_whole(&|_, at| at == whole);
                assert_eq!(keep(waits, &gives_up, (1, rid)), Ok(()));
            }
            waits.went_whole(&|generation, at| (generation, at) == (1, whole));
            while let Some(run) = waits.take_over(&|_, _, _| true, &|| false, true) {
                let puts = run.puts();
                run.run();
                if let Some(puts) = puts {
                    waits.end_run(puts, false);
                }
            }
            end.was_cut()
        };
        assert!(!ends(&mut waits, 7, 7, false), "whole");
        assert!(ends(&mut waits, 8, 7, false), "another's Final");
        assert!(!ends(&mut waits, 9, 9, false), "told anew");
        assert!(ends(&mut waits, 10, 10, true), "given up");
        assert_eq!(keep(&mut waits, &end, (1, 11)), Ok(()));
        while let Some(run) = waits.close() {
            run.run();
        }
        assert!(end.was_cut(), "closed before its Final left");
    }

    /// A node that puts has the turn from its run until the run ended with nothing lacking room:
    /// meanwhile it alone comes again, once the links it lacked were looked at, and another that
    /// puts waits though its answer is over, one that puts nothing running past them. The close runs
    /// both whatever they wait for. Turned red by a second node that puts run beside the first, by
    /// one lost as it is passed over, or by a run that comes before its links were looked at.
    #[test]
    fn one_node_that_puts_has_its_turn_at_a_time() {
        let ran: [Cell<u32>; 3] = Default::default();
        let counts = || ran.each_ref().map(Cell::get);
        let nodes = [
            node(&ran[0]).putting(),
            node(&ran[1]).putting(),
            node(&ran[2]),
        ];
        let mut waits = table();
        assert_eq!(keep(&mut waits, &nodes[0], (1, 7)), Ok(()));
        let take = |waits: &mut AnswerWaits, again: bool| {
            let run = waits.take_over(&|_, _, _| true, &|| again, true)?;
            let puts = run.puts();
            run.run();
            Some(puts)
        };
        let Some(Some(first)) = take(&mut waits, false) else {
            panic!("the first has the turn");
        };
        for at in [1, 2] {
            assert_eq!(keep(&mut waits, &nodes[at], (1, 8)), Ok(()));
        }
        assert!(take(&mut waits, false).is_some_and(|puts| puts.is_none()));
        assert_eq!(counts(), [1, 0, 1], "one that puts nothing alone");
        waits.end_run(first, true);
        assert!(take(&mut waits, false).is_none(), "its links have no room");
        assert!(!waits.is_empty());
        let Some(Some(first)) = take(&mut waits, true) else {
            panic!("the first comes again");
        };
        assert_eq!(counts(), [2, 0, 1]);
        assert!(take(&mut waits, true).is_none(), "its run is under way");
        waits.end_run(first, false);
        let Some(Some(second)) = take(&mut waits, false) else {
            panic!("the turn is free");
        };
        assert_eq!(counts(), [2, 1, 1]);
        waits.end_run(second, true);
        assert_eq!(keep(&mut waits, &nodes[0], (2, 9)), Ok(()));
        while let Some(run) = waits.close() {
            let puts = run.puts();
            run.run();
            if let Some(puts) = puts {
                waits.end_run(puts, false);
            }
        }
        assert_eq!(counts(), [3, 2, 1]);
        assert!(waits.is_empty());
    }

    /// A node that puts, passed over for another's turn as its answer ended, runs once the turn is free,
    /// though who asks then knows nothing of its query, as where a call that ended the session's own
    /// get is the one that knows it over. A caller that takes no more leaves it, the end told or not. The
    /// query that takes its place after is asked of anew. The CONTROL is the same asker before the end was
    /// told. Turned red by an end forgotten with the call that told it, by one that takes the node
    /// unasked, or by one the place keeps for the next query.
    #[test]
    fn a_node_passed_over_as_its_answer_ended_runs_once_the_turn_is_free() {
        let ran: [Cell<u32>; 2] = Default::default();
        let nodes = ran.each_ref().map(|ran| node(ran).putting());
        let mut waits = table();
        let take = |waits: &mut AnswerWaits, over: Option<RequestId>| {
            let knows =
                |asks: OverAsk, _: u64, rid: RequestId| asks == OverAsk::Ended || Some(rid) == over;
            let run = waits.take_over(&knows, &|| false, true)?;
            let puts = run.puts();
            run.run();
            puts
        };
        assert_eq!(keep(&mut waits, &nodes[0], (1, 7)), Ok(()));
        let first = take(&mut waits, Some(7)).expect("the first has the turn");
        assert_eq!(keep(&mut waits, &nodes[1], (0, 8)), Ok(()));
        assert!(take(&mut waits, None).is_none(), "CONTROL: answered yet");
        assert!(take(&mut waits, Some(8)).is_none(), "not its turn");
        waits.end_run(first, false);
        let none = waits.take_over(&|_, _, _| false, &|| false, true);
        assert!(none.is_none(), "left by one that takes no more");
        let second = take(&mut waits, None).expect("over, and its turn");
        waits.end_run(second, false);
        assert_eq!(ran.each_ref().map(Cell::get), [1, 1]);
        assert!(take(&mut waits, None).is_none(), "its place is free");
        assert_eq!(keep(&mut waits, &nodes[1], (0, 9)), Ok(()));
        let given = waits
            .queries
            .iter()
            .map(|query| query.rid)
            .collect::<Vec<_>>();
        assert_eq!(given, [9], "CONTROL: in that place");
        assert!(take(&mut waits, None).is_none(), "another query's end");
        assert_eq!(ran[1].get(), 1);
    }

    /// An end told by a caller that runs none of its nodes is known to the next that takes some, though
    /// that one knows nothing of the query, and what the answer came to with it; another query's node and
    /// one that waits for room stay. The CONTROL is the same asker before the end was told. Turned red by
    /// an end forgotten with the call that told it, or by one told of more than its query.
    #[test]
    fn an_end_told_with_no_run_is_taken_by_the_next_caller() {
        let ran: [Cell<u32>; 3] = Default::default();
        let over = [node(&ran[0]).putting(), node(&ran[1])];
        let room = AfterAnswer::awaiting(
            count,
            core::ptr::from_ref(&ran[2]).cast_mut().cast(),
            Awaited::Room,
        );
        let mut waits = table();
        assert_eq!(keep(&mut waits, &over[0], (0, 7)), Ok(()));
        assert_eq!(keep(&mut waits, &over[1], (0, 8)), Ok(()));
        assert_eq!(keep(&mut waits, &room, (0, 7)), Ok(()));
        let take = |waits: &mut AnswerWaits| {
            waits.take_over(&|asks, _, _| asks == OverAsk::Ended, &|| false, true)
        };
        assert!(take(&mut waits).is_none(), "CONTROL: answered yet");
        let names = |_: u64, rid: RequestId| rid == 7;
        waits.went_whole(&names);
        waits.end_told(&names);
        assert_eq!(
            ran.each_ref().map(Cell::get),
            [0; 3],
            "none runs as it is told"
        );
        let run = take(&mut waits).expect("over");
        let puts = run.puts().expect("the node of the query named");
        run.run();
        assert!(!over[0].was_cut(), "whole");
        waits.end_run(puts, false);
        assert!(take(&mut waits).is_none(), "another's, and one for room");
        assert_eq!(ran.each_ref().map(Cell::get), [1, 0, 0]);
    }

    /// A put stands on the links that had no room for it from the run that made it to the one that ends
    /// it: it is answered as one that comes back, goes to those of them that are up alone, and is sent
    /// once something took it, whatever the last link came to. One whose links all went untaken is made
    /// as a new put is, and one its program does not make again is given up with its links named. Turned
    /// red by a put made again to a link that took it, by one refused though a link has it, or by links
    /// left keeping what no one comes back for.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_put_stands_on_the_links_that_had_no_room_until_each_took_it() {
        type Stands = PutStands<1>;
        let set = |places: &[usize]| {
            let mut set = FaceSlots::<1>::none(0);
            for &at in places {
                set.insert(at);
            }
            set
        };
        let places = |set: &FaceSlots<1>| (0..8).filter(|&at| set.contains(at)).collect::<Vec<_>>();
        let mut stands = Stands::NONE;
        assert_eq!(stands.settles(true), PutSettles::AsSent, "CONTROL");
        assert!(stands.stood_on().is_none(), "made the first time");
        assert_eq!(stands.settles(false), PutSettles::AsSent);
        assert!(stands.end_run().is_none() && stands.left(|_| true).is_none());

        stands.lacks(&set(&[1, 3]), true);
        stands.lacks(&set(&[5]), false);
        assert!(stands.lacked());
        assert_eq!(stands.end_put(true), PutSettles::ComesBack);
        let (faces, again) = stands.end_run().expect("it stands on three");
        assert_eq!((places(&faces), again), (vec![1, 3, 5], true));
        assert!(!stands.lacked() && stands.took_before());
        let left = stands.left(|at| at != 3).expect("made again");
        assert_eq!(places(&left), [1, 5], "one link went");
        let stood = stands.stood_on().map(|faces| places(&faces));
        assert_eq!(stood, Some(vec![1, 3, 5]), "the chain of the one that went");
        stands.lacks(&set(&[5]), false);
        assert_eq!(stands.end_put(true), PutSettles::ComesBack);
        let (faces, again) = stands.end_run().expect("it stands on one");
        assert_eq!((places(&faces), again), (vec![5], true));
        let left = stands.left(|_| false).expect("a link took it");
        assert!(left.is_empty(), "no other link is sent it");
        assert_eq!(stands.end_put(false), PutSettles::TakenBefore);
        assert!(!stands.took_before() && stands.end_run().is_none());

        stands.lacks(&set(&[2]), false);
        assert!(stands.end_run().is_some());
        assert!(stands.left(|_| false).is_none(), "no link has any of it");
        assert_eq!(stands.end_put(false), PutSettles::AsSent);

        stands.lacks(&set(&[2]), false);
        assert!(stands.end_run().is_some());
        let (faces, again) = stands.end_run().expect("given up");
        assert_eq!((places(&faces), again), (vec![2], false));
        assert!(stands.end_run().is_none());
    }

    /// A run makes [`MOST_PUTS`] puts and stops, to come again behind a look at the links it is told of,
    /// where its count is a new one and its put goes wherever a put does; with no link to look at it goes
    /// on. The CONTROL is a run a link stopped before its count, whose put goes there alone. Turned red by
    /// a run with no end, by a put made again to the looked at link alone, or by a count one run leaves
    /// the next.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_run_that_puts_stops_for_its_count_and_comes_again() {
        let mut on = FaceSlots::<1>::none(0);
        on.insert(2);
        let puts = |stands: &mut PutStands<1>| {
            let mut made = 0;
            while !stands.counted_out() && stands.begins() {
                made += 1;
                assert_eq!(stands.end_put(true), PutSettles::AsSent);
            }
            made
        };
        let mut stands = PutStands::<1>::NONE;
        for _ in 0..2 {
            assert_eq!(puts(&mut stands), MOST_PUTS);
            assert!(stands.counted_out() && !stands.paused());
            stands.pauses(&on);
            assert!(stands.paused() && !stands.counted_out() && !stands.begins());
            let (faces, again) = stands.end_run().expect("it comes again");
            assert!(again && faces.contains(2) && stands.faces().contains(2));
            assert!(!stands.paused() && !stands.lacked() && !stands.took_before());
            assert!(stands.left(|_| true).is_none(), "it goes to every link");
        }
        assert_eq!(puts(&mut stands), MOST_PUTS);
        assert!(stands.begins(), "no link is up");
        assert_eq!(stands.end_put(true), PutSettles::AsSent);
        assert_eq!(puts(&mut stands), MOST_PUTS - 1, "counted anew");
        assert!(stands.begins());
        stands.lacks(&on, false);
        assert!(!stands.counted_out() && !stands.paused(), "CONTROL");
        assert!(stands.end_run().is_some_and(|(_, again)| again));
        assert!(stands.left(|_| true).is_some_and(|left| left.contains(2)));
    }

    /// A put of the run that nothing took went nowhere, and one its filter holds back behind it is lost
    /// with it, as is one held back once a link it stood on went, until something takes one or the run
    /// ends. One a link took before is not, nor one no peer wants while the links stand, the CONTROL.
    /// Turned red by a loss the next put forgets, by one that outlives a put a link took, or by one told
    /// of a put that no one wanted.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_put_of_a_run_that_nothing_took_is_lost_with_the_ones_behind_it() {
        type Stands = PutStands<1>;
        let on = |at: usize| {
            let mut set = FaceSlots::<1>::none(0);
            set.insert(at);
            set
        };
        let waits = |took: bool| {
            let mut stands = Stands::NONE;
            stands.lacks(&on(2), took);
            assert_eq!(stands.end_put(true), PutSettles::ComesBack);
            assert!(stands.end_run().is_some());
            stands
        };
        let new = || Stands::NONE;
        assert!(!new().went_nowhere(true), "CONTROL");
        assert!(new().went_nowhere(false), "no link is up");
        assert!(!new().lost(|_| true), "it stood on none");
        assert!(!waits(false).lost(|_| false), "CONTROL: its link stands");

        let mut stands = Stands::NONE;
        stands.untaken();
        assert!(stands.went_nowhere(true));
        assert_eq!(stands.end_put(false), PutSettles::AsSent);
        assert!(stands.lost(|_| false), "the one behind it");
        assert!(stands.drop_put().is_none(), "no link keeps any of that one");
        assert!(stands.lost(|_| false), "and the one after");
        assert!(!stands.went_nowhere(true), "a link took one");
        assert_eq!(stands.end_put(true), PutSettles::AsSent);
        assert!(!stands.lost(|_| true));

        let mut stands = waits(false);
        assert!(stands.lost(|faces| faces.contains(2)));
        let kept = stands.drop_put().expect("its link may keep a part of it");
        assert!(kept.contains(2) && stands.lost(|_| false));
        assert!(stands.end_run().is_none() && !stands.lost(|_| true));

        let mut stands = waits(true);
        assert!(!stands.went_nowhere(false), "a link took it");
        assert_eq!(stands.end_put(false), PutSettles::TakenBefore);
        assert!(stands.lost(|_| false), "none the one behind it");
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

    /// A node that waits for the room of a query a full table has no place for is kept past it, once
    /// however many such queries it waits for, and runs once for all of them, the
    /// node kept longest first; one that waits for a query of the table's besides stands for that one
    /// yet, and one run and kept anew is behind the others. The close runs each once. A number its
    /// program gave with the table's own bit is refused, as nothing would run that node. Turned red by a
    /// node refused for want of a place, by one run more than once, or by one that has its turn before
    /// another that waits longer.
    #[test]
    fn a_node_kept_past_the_table_runs_once_in_its_turn() {
        let ran: [Cell<u32>; 3] = Default::default();
        let many = node(&ran[0]);
        let [first, second] = [1, 2].map(|at: usize| {
            let context = core::ptr::from_ref(&ran[at]).cast_mut().cast();
            AfterAnswer::awaiting(count, context, Awaited::Room)
        });
        let mut waits = table();
        // SAFETY: as `keep`'s.
        let past = |waits: &mut AnswerWaits, node| unsafe { waits.keep_past(NonNull::from(node)) };
        let runs = || [ran[1].get(), ran[2].get()];
        assert_eq!(keep(&mut waits, &first, (2, 0)), Ok(()));
        for rid in 1..MOST_QUERIES as RequestId {
            assert_eq!(keep(&mut waits, &many, (1, rid)), Ok(()));
        }
        for node in [&first, &second] {
            assert_eq!(keep(&mut waits, node, (3, 0)), Err(AfterRefused::Full));
            assert_eq!(past(&mut waits, node), Ok(()));
            assert_eq!(past(&mut waits, node), Err(AfterRefused::Waits));
            assert_eq!(node.awaited(), Awaited::Room);
        }
        assert_eq!(waits.count_past(), 2);
        waits.take_past().expect("the first").run();
        assert_eq!(runs(), [1, 0]);
        assert_eq!(past(&mut waits, &first), Ok(()), "kept anew");
        run_over(&mut waits, &|generation, _| generation == 2);
        assert_eq!(runs(), [2, 0], "for the query of the table's");
        assert_eq!(waits.count_past(), 2);
        waits.take_past().expect("the second").run();
        assert_eq!(runs(), [2, 1]);
        while let Some(run) = waits.close() {
            run.run();
        }
        assert_eq!(runs(), [3, 1]);
        assert!(waits.is_empty() && waits.take_past().is_none());
        assert_eq!(past(&mut waits, &second), Err(AfterRefused::Over));

        let mut waits = table();
        second.mark(PAST, 0);
        assert_eq!(keep(&mut waits, &second, (1, 0)), Err(AfterRefused::Waits));
        assert!(waits.is_empty());
    }

    /// A node that waits for its turn alone is kept beside a full table for no query of it, and is run once
    /// as no other that puts has the turn, which it has then until its run is through. The CONTROL is a
    /// node the table has no place for. Turned red by one that takes a place, by one run beside another's
    /// turn or whose turn another's run comes in, or by one a close leaves.
    #[test]
    fn a_node_that_waits_for_its_turn_runs_beside_a_full_table() {
        let ran: [Cell<u32>; 3] = Default::default();
        let (many, puts) = (node(&ran[0]), node(&ran[1]).putting());
        let context = core::ptr::from_ref(&ran[2]).cast_mut().cast();
        let turn = AfterAnswer::awaiting(count, context, Awaited::Turn);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &puts, (1, 0)), Ok(()));
        for rid in 1..MOST_QUERIES as RequestId {
            assert_eq!(keep(&mut waits, &many, (1, rid)), Ok(()));
        }
        let full = Err(AfterRefused::Full);
        assert_eq!(keep(&mut waits, &many, (2, 0)), full, "CONTROL");
        // SAFETY: as `keep`'s.
        let kept = |waits: &mut AnswerWaits| unsafe { waits.keep_past(NonNull::from(&turn)) };
        let first_over = |_: OverAsk, _: u64, rid: RequestId| rid == 0;
        let take = |waits: &mut AnswerWaits| waits.take_over(&first_over, &|| false, false);

        assert_eq!(kept(&mut waits), Ok(()));
        assert_eq!(kept(&mut waits), Err(AfterRefused::Waits), "once");
        assert_eq!(waits.count_past(), 0, "of no room");
        assert!(waits.take_past().is_none(), "for no look");
        waits.putting = true;
        assert!(take(&mut waits).is_none(), "another has the turn");
        waits.putting = false;
        let run = take(&mut waits).expect("its turn");
        let its = run.puts().expect("it puts");
        run.run();
        assert_eq!((ran[1].get(), ran[2].get()), (0, 1));
        assert_eq!(kept(&mut waits), Ok(()), "kept anew in its run");
        assert!(take(&mut waits).is_none(), "the turn is its own yet");
        waits.end_run(its, false);
        for runs in [(0, 2), (1, 2)] {
            let run = take(&mut waits).expect("a turn");
            let turn = run.puts().expect("it puts");
            run.run();
            assert_eq!((ran[1].get(), ran[2].get()), runs);
            waits.end_run(turn, false);
        }
        assert!(take(&mut waits).is_none(), "each once");

        assert_eq!(kept(&mut waits), Ok(()));
        while let Some(run) = waits.close() {
            let turn = run.puts();
            run.run();
            if let Some(turn) = turn {
                waits.end_run(turn, false);
            }
        }
        let runs = ran.each_ref().map(Cell::get);
        assert_eq!(runs, [MOST_QUERIES as u32 - 1, 1, 3]);
        assert!(waits.is_empty());
        assert_eq!(kept(&mut waits), Err(AfterRefused::Over));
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
