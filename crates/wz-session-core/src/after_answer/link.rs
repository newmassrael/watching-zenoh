// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The nodes that stand for the link their query came by ([`LINK`]): a link that does not read what
//! it asked for holds up its own puts and no other link's.
//!
//! While such a node stands, the puts of its publisher that its program kept for it pass its link over
//! ([`AnswerWaits::each_link`]), and those of its run go to that link alone, so its program sends the
//! link what it missed at the link's own pace. The node runs once its answer ended, once its link has
//! room again after a put of its run found none, whenever it is told to
//! ([`AnswerWaits::run_again`]), and a last time as its link goes. It says itself when it is through
//! ([`AfterLink::let_go_here`]), under whatever lock its program puts under, so no put is made between
//! the last it sends and the first that goes to the link again by itself.
//!
//! A run is made by a node of its own ([`LinkRun`]), on the stack of who runs it, which has the
//! program's place in the list meanwhile: the program may free its node in the run that let go of it,
//! so nothing reads that node once the run is over but where it stands still. One such run is under
//! way at a time, beside none that puts what was held back for every link
//! ([`AnswerWaits::end_run`]).

use core::cell::Cell;
use core::ffi::c_void;
use core::num::NonZeroU32;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::{
    AfterAnswer, AfterRefused, AfterRun, AnswerWaits, AtomicU32, Awaited, WaitedQuery, CUT, ENDED,
    HELD,
};
use crate::bounded::SeqsGrow;
use crate::wire_id::RequestId;

/// Its run is asked for ([`AnswerWaits::run_again`]), or the room it waited for was looked for.
const AGAIN: u32 = 1;
/// A put of its last run found its link with no room, or was past the run's count: it waits for a look
/// at that link.
const WAITS: u32 = 1 << 1;
/// Its link may keep a chain of that put, cut at a fragment.
const RESUMES: u32 = 1 << 2;
/// The Final of its query left behind the whole answer.
const WHOLE: u32 = 1 << 3;
/// A run was told that its answer ended.
const TOLD: u32 = 1 << 4;
/// This is the node of a run under way ([`LinkRun`]).
const RUNS: u32 = 1 << 5;
/// The run under way is its last: its link went, or its session closed.
const LAST: u32 = 1 << 6;
/// Its number among the nodes that stand lies above the bits before.
const NUMBERED: u32 = 8;

/// How many puts a run makes before one is refused for the others' sake ([`LinkRun::begins`]): its
/// program may be given more to send faster than its link is sent it, and the thread the run is on may
/// be the one that reads what the session's peers ask.
pub const MOST_PUTS: u32 = 16;

/// What a C program lends for one query of a link: a node with [`LINK`](super::LINK) in its number,
/// and the words its library keeps of it, laid out for C. All but the function, the context, the number
/// and the publisher is zero before it is first kept.
#[repr(C)]
pub struct AfterLink {
    after: AfterAnswer,
    /// The publisher whose puts left to the node pass the link over, the program's: its door alone reads
    /// it, and its address tells the puts of one program from another's ([`LeftPut`]).
    publisher: *const c_void,
    /// The generation of the link's session, which the program compares by. Zero for none.
    link: Cell<u64>,
    /// The thread its run is on, zero for none: read with nothing held by who may be that thread. Of
    /// the node of a run, whether the program let go of its own in the run.
    on: AtomicUsize,
    /// The node of its run under way; of the node of a run, the program's.
    peer: Cell<*const AfterLink>,
    /// The write filter of the publisher, whose id no other filter is given after it.
    filter: Cell<u32>,
    /// The link's place among the session's.
    place: Cell<u32>,
    state: Cell<u32>,
    rid: Cell<RequestId>,
    /// The number of the first put that passes the link over ([`LeftPut`]), zero for none. Its program
    /// alone writes it, before the first run of the node.
    passes_from: AtomicU32,
    /// How many of the puts it keeps for the link its program makes no more, said before it lets go of
    /// the node. Of the node of a run, what its own said as it was let go of in the run.
    gives_up: AtomicU32,
}

/// A put its program leaves to the nodes that stand for links of its publisher
/// ([`LEFT`](super::LEFT)). The program numbers its puts and says at each node from which number on it
/// keeps them for that link, both under the one lock it records a put under: so whether a put goes to
/// a link by itself or is kept for it is decided there, once, and not by whether a node stands as the
/// put chooses its links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeftPut {
    /// The address the put and its nodes name their publisher by: programs that share one publisher
    /// each name it by a loan of their own.
    publisher: usize,
    number: NonZeroU32,
}

impl LeftPut {
    /// The put of the number `number` through `publisher`; `None` for zero, a put that passes no link
    /// over.
    pub fn of(publisher: *const c_void, number: u32) -> Option<Self> {
        Some(Self {
            publisher: publisher.addr(),
            number: NonZeroU32::new(number)?,
        })
    }
}

/// The query a node stands for the link of, and whose puts left to the node pass it over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkOf {
    pub generation: u64,
    pub rid: RequestId,
    pub place: u32,
    pub filter: u32,
}

/// What a look for a node to run asks of its session ([`AnswerWaits::take_link`]).
pub struct LinkAsk<'a> {
    /// Whether the answer to a query is over.
    pub over: &'a dyn Fn(u64, RequestId) -> bool,
    /// Whether the link of a generation is at a place still, and is the session's own to send on.
    pub stands: &'a dyn Fn(u32, u64) -> bool,
    /// Whether the link at a place asked for an answer more that did not begin: the end of the one
    /// before is told once it did, so what waits for the last answer of the link finds it.
    pub asks: &'a dyn Fn(u32) -> bool,
    /// So many puts for the link of a generation at a place were given up in the run that let go of their
    /// node ([`LinkRun::lost`]).
    pub lost: &'a dyn Fn(u32, u64, u32),
}

impl AfterLink {
    /// Where each field past the first lies, for the C struct a program lends to hold its members to.
    pub const OFFSETS: [usize; 10] = [
        core::mem::offset_of!(Self, publisher),
        core::mem::offset_of!(Self, link),
        core::mem::offset_of!(Self, on),
        core::mem::offset_of!(Self, peer),
        core::mem::offset_of!(Self, filter),
        core::mem::offset_of!(Self, place),
        core::mem::offset_of!(Self, state),
        core::mem::offset_of!(Self, rid),
        core::mem::offset_of!(Self, passes_from),
        core::mem::offset_of!(Self, gives_up),
    ];

    /// A node that stands for a link and waits for nothing yet, of the numbers `awaited` and a run
    /// that puts.
    pub fn new(
        run: unsafe extern "C" fn(context: *mut c_void),
        context: *mut c_void,
        awaited: Awaited,
    ) -> Self {
        let mut after = AfterAnswer::awaiting(run, context, awaited).putting();
        *after.awaited.get_mut() |= super::LINK;
        Self {
            after,
            publisher: core::ptr::null(),
            link: Cell::new(0),
            filter: Cell::new(0),
            place: Cell::new(0),
            state: Cell::new(0),
            rid: Cell::new(0),
            on: AtomicUsize::new(0),
            peer: Cell::new(core::ptr::null()),
            passes_from: AtomicU32::new(0),
            gives_up: AtomicU32::new(0),
        }
    }

    /// This node, for the puts of `publisher`.
    #[must_use]
    pub fn of_publisher(mut self, publisher: *const c_void) -> Self {
        self.publisher = publisher;
        self
    }

    /// Have the puts of its publisher from the number `number` on pass its link over while it stands,
    /// those before it, and all where it is zero, going there by themselves. Said before its first run.
    pub fn pass_from(&self, number: u32) {
        self.passes_from.store(number, Ordering::Relaxed);
    }

    /// Say that `puts` of those kept for its link are made no more, before the node is let go of: each is
    /// lost on that link.
    pub fn give_up(&self, puts: u32) {
        self.gives_up.store(puts, Ordering::Relaxed);
    }

    /// The place of its link, the generation of its session, and how many puts for it its program gave
    /// up ([`Self::give_up`]), of a node let go of from outside its run.
    pub fn given_up(&self) -> (u32, u64, u32) {
        let puts = self.gives_up.load(Ordering::Relaxed);
        (self.place.get(), self.link.get(), puts)
    }

    /// Whether `put` passes its link over: a number at or past the first, the numbers going round.
    fn keeps(&self, put: LeftPut) -> bool {
        let from = self.passes_from.load(Ordering::Relaxed);
        from != 0
            && self.publisher.addr() == put.publisher
            && put.number.get().wrapping_sub(from) <= u32::MAX / 2
    }

    /// The publisher its program named.
    pub fn publisher(&self) -> *const c_void {
        self.publisher
    }

    /// What it waits for beside its link.
    pub fn awaited(&self) -> Awaited {
        self.after.awaited()
    }

    /// The name of its link, zero for a node that was refused.
    pub fn link(&self) -> u64 {
        self.link.get()
    }

    /// Name no link: the node was refused.
    pub fn names_none(&self) {
        self.link.set(0);
    }

    /// Whether its last run told that its answer ended ([`ENDED`]), and not whole ([`CUT`]).
    pub fn told(&self) -> (bool, bool) {
        let number = self.after.number();
        (number & ENDED != 0, number & CUT != 0)
    }

    fn is(&self, bits: u32) -> bool {
        self.state.get() & bits != 0
    }

    fn set(&self, bits: u32) {
        self.state.set(self.state.get() | bits);
    }

    fn clear(&self, bits: u32) {
        self.state.set(self.state.get() & !bits);
    }

    fn query(&self) -> WaitedQuery {
        WaitedQuery {
            generation: self.link.get(),
            rid: self.rid.get(),
        }
    }

    /// Its number among the nodes that stand, which no other of them has.
    fn number(&self) -> u32 {
        self.state.get() >> NUMBERED
    }

    /// Whether this is the node of a run in which the program let go of its own.
    fn is_released(&self) -> bool {
        self.is(RUNS) && self.on.load(Ordering::Acquire) != 0
    }

    /// Let go of the node from its own run, on the thread `thread` calls from: whether this was that
    /// run. From here on its link is passed over by no put for it, and the library neither reads nor
    /// writes it. Takes nothing, so a program calls it under the lock it puts under. A last run is let
    /// go of by itself, with no put lost by it: its program's to call where what it puts in the rest of the
    /// run is not that link's.
    pub fn let_go_here(&self, thread: usize) -> bool {
        if thread == 0 || self.on.load(Ordering::Relaxed) != thread {
            return false;
        }
        self.on.store(0, Ordering::Relaxed);
        let run = self.peer.replace(core::ptr::null());
        // SAFETY: the word named this thread, so this is inside the run it was written for, whose
        // node stands until the run is over.
        if let Some(run) = unsafe { run.as_ref() } {
            if !run.is(LAST) {
                run.give_up(self.gives_up.load(Ordering::Relaxed));
            }
            run.on.store(1, Ordering::Release);
        }
        true
    }
}

/// One run of a node that stands for a link, whose own node has the program's place in the list while
/// it is under way.
pub struct LinkRun {
    node: AfterLink,
    /// A put of the run found the link with no room, so none is made behind it.
    lacked: Cell<bool>,
    /// The puts begun since the last one refused for their count.
    begun: Cell<u32>,
    /// The last put was refused for the count, which its link did not hold up.
    paused: Cell<bool>,
    /// The put under way found no one there to take it.
    missed: Cell<bool>,
    /// The link may keep a chain of a put the run has not made again.
    resumes: Cell<bool>,
}

impl LinkRun {
    /// The program's function and context, to be called once.
    pub fn call(&self) -> AfterRun {
        AfterRun {
            run: self.node.after.run,
            context: self.node.after.context,
            puts: core::ptr::null(),
            goes_on: (core::ptr::null(), 0),
        }
    }

    /// Whether a put of the write filter `filter` goes to the run's link alone.
    pub fn puts(&self, filter: u32) -> bool {
        self.node.filter.get() == filter && !self.node.is_released()
    }

    /// Whether its link went before the run began, or its session closed.
    pub fn is_last(&self) -> bool {
        self.node.is(LAST)
    }

    /// The place of its link and the generation of its session.
    pub fn at(&self) -> (u32, u64) {
        (self.node.place.get(), self.node.link.get())
    }

    /// The number of its node among those that stand: what its puts are named by at their link.
    pub fn number(&self) -> u32 {
        self.node.number()
    }

    /// Begin a put of the run: `false` where it is sent nowhere now, being behind one the link had no
    /// room for, or past [`MOST_PUTS`]. The count refuses one put and begins anew, so a program that
    /// makes it again in the same run, giving up what does not go in it, is held up by the link alone.
    pub fn begins(&self) -> bool {
        if self.lacked.get() {
            return false;
        }
        let paused = self.begun.get() == MOST_PUTS;
        self.paused.set(paused);
        let begun = self.begun.get().saturating_add(1);
        self.begun.set(if paused { 0 } else { begun });
        !paused
    }

    /// Whether the run comes again for its count, not for the room of its link, which may have some.
    pub fn paused(&self) -> bool {
        self.paused.get() && !self.lacked.get()
    }

    /// Whether a put of the run found the link with no room.
    pub fn lacked(&self) -> bool {
        self.lacked.get()
    }

    /// The put under way found the link with no room.
    pub fn lacks(&self) {
        self.lacked.set(true);
    }

    /// What the run took of the [`MOST_PUTS`] of the call it was made in: the puts it began, all of them
    /// where it made its count, and one where it made none.
    pub fn spent(&self) -> u32 {
        if self.paused.get() {
            MOST_PUTS
        } else {
            self.begun.get().max(1)
        }
    }

    /// The puts its program gave up as it let go of its node in the run: lost on its link. None of a run
    /// that comes again, nor of one whose link went first.
    pub fn lost(&self) -> u32 {
        self.node.gives_up.load(Ordering::Relaxed)
    }

    /// The put under way was refused by nothing, and nothing took it.
    pub fn misses(&self) {
        self.missed.set(true);
    }

    /// A put of the run is over that was not refused: made, it is the one the link kept a chain of,
    /// where it kept one.
    pub fn made(&self) {
        if !self.missed.take() && !self.lacked.get() {
            self.resumes.set(false);
        }
    }

    /// Whether the link may keep a chain of a put that was not made now, which the caller gives up.
    pub fn take_chain(&self) -> bool {
        !self.lacked.get() && self.resumes.replace(false)
    }

    /// Whether the run waits for a look at its link, to be asked for before the run ends
    /// ([`AnswerWaits::end_link`]): for its room, or for its count ([`Self::paused`]).
    pub fn waits(&self) -> bool {
        (self.lacked.get() || self.paused.get()) && !self.node.is_released() && !self.is_last()
    }

    /// Whether the link may keep a chain that no put of the node will go on with.
    pub fn leaves_a_chain(&self) -> bool {
        (self.resumes.get() || self.lacked.get()) && !self.waits() && !self.is_last()
    }
}

impl<P: SeqsGrow> AnswerWaits<P> {
    /// Each node of the list that stands for a link, the one kept last first.
    fn links(&self) -> impl Iterator<Item = &AfterLink> {
        let mut at = self.last;
        core::iter::from_fn(move || {
            // SAFETY: a node in the list stands until it leaves it (`Self::keep`,
            // `Self::keep_link`), and a node of a run until the run ends (`Self::begin_link`).
            while let Some(node) = unsafe { at.as_ref() } {
                let here = core::mem::replace(&mut at, node.next.get());
                if node.number() & HELD != 0 {
                    // SAFETY: the bit is set in the first field of an `AfterLink` alone, which the
                    // list names by the whole of it (`Self::push`).
                    return Some(unsafe { &*here.cast::<AfterLink>() });
                }
            }
            None
        })
    }

    fn push(&mut self, node: &AfterLink) {
        node.after.next.set(self.last);
        self.last = core::ptr::from_ref(node).cast();
    }

    pub(super) fn unlink(&mut self, of: &AfterAnswer) {
        let mut before: Option<&AfterAnswer> = None;
        let mut at = self.last;
        // SAFETY: as `Self::links`.
        while let Some(node) = unsafe { at.as_ref() } {
            if core::ptr::eq(node, of) {
                match before {
                    Some(before) => before.next.set(node.next.get()),
                    None => self.last = node.next.get(),
                }
                return;
            }
            before = Some(node);
            at = node.next.get();
        }
    }

    /// Whether the run of a node that stands for a link is under way.
    pub fn link_runs(&self) -> bool {
        self.links().any(|node| node.is(RUNS))
    }

    /// Whether a run that puts is under way, of either kind.
    pub fn puts_now(&self) -> bool {
        (self.putting && self.comes_again.is_null()) || self.link_runs()
    }

    /// Whether a node stands for a link.
    pub fn stands_for_links(&self) -> bool {
        self.links().next().is_some()
    }

    /// Hand `each` the place and the generation of every link `put` passes over, one as often as nodes
    /// keep it for that link.
    ///
    /// The node of the run under way is read before every other: its program lets go of it with this
    /// table not held, having had another of its link say its number first. So where the one is found let
    /// go of, the number is found too, and a link handed from node to node is passed over all along. No
    /// second handover falls into a walk: a node is let go of so in its run alone ([`Self::begin_link`]),
    /// and the next begins once this one ended ([`Self::end_link`]), each with the table held.
    pub fn each_link(&self, put: LeftPut, each: &mut dyn FnMut(u32, u64)) {
        for runs in [true, false] {
            for node in self.links().filter(|node| node.is(RUNS) == runs) {
                if !node.is_released() && node.keeps(put) {
                    each(node.place.get(), node.link.get());
                }
            }
        }
    }

    /// Whether a node stands for the link of the generation `link` at `place`.
    pub fn stands_for(&self, place: u32, link: u64) -> bool {
        self.links()
            .any(|node| !node.is_released() && (node.place.get(), node.link.get()) == (place, link))
    }

    /// Whether a node that gave its answer up stands for the link of `query`.
    pub(super) fn link_gave_up(&self, query: WaitedQuery) -> bool {
        self.links()
            .any(|node| node.query() == query && node.awaited() == Awaited::OverShort)
    }

    /// As [`Self::went_whole`], of the nodes that stand for a link.
    pub(super) fn links_went_whole(&self, names: &dyn Fn(u64, RequestId) -> bool) {
        for node in self.links() {
            let query = node.query();
            if names(query.generation, query.rid) && !self.is_link_given_up(query) {
                node.set(WHOLE);
            }
        }
    }

    /// Whether any node, of either kind, gave the answer to `query` up.
    fn is_link_given_up(&self, query: WaitedQuery) -> bool {
        self.link_gave_up(query)
            || (0..u32::BITS)
                .map(|at| 1_u32.rotate_left(at))
                .any(|mask| self.query(mask) == Some(query) && self.is_given_up(mask))
    }

    /// The answer to `query` is given up.
    pub(super) fn links_fell_short(&self, query: WaitedQuery) {
        for node in self.links().filter(|node| node.query() == query) {
            node.clear(WHOLE);
        }
    }

    /// Have `node` stand for the link `of` names: from here on the puts of its publisher that its program
    /// keeps for it ([`AfterLink::pass_from`]) pass that link over.
    ///
    /// # Safety
    /// `node` is laid out as an [`AfterLink`], and stands, unmoved and written by no one else but for
    /// the bit [`LINK`](super::LINK) its program clears and the number it passes from, until [`Self::let_go`] or its last run let go
    /// of it, or [`AfterLink::let_go_here`] did; it is kept in one table. Its function may be called with
    /// its context any number of times until then, on any thread, by one at a time.
    pub unsafe fn keep_link(
        &mut self,
        node: NonNull<AfterLink>,
        of: LinkOf,
    ) -> Result<(), AfterRefused> {
        if self.closed {
            return Err(AfterRefused::Over);
        }
        // SAFETY: the caller's.
        let left = unsafe { node.as_ref() }.on.load(Ordering::Relaxed) == 0;
        // The run of a node let go of in its last run is over for that node, whose memory its program
        // has again: it may be kept for another link before that run returned.
        let stands = |kept: &AfterLink| kept.is_of(node) && !(kept.is(LAST) && left);
        if self.links().any(stands) {
            return Err(AfterRefused::Waits);
        }
        let mut number = 0;
        while self.links().any(|kept| kept.number() == number) {
            number = number.wrapping_add(1);
        }
        // SAFETY: the caller's.
        let kept = unsafe { node.as_ref() };
        kept.link.set(of.generation);
        kept.filter.set(of.filter);
        kept.place.set(of.place);
        kept.rid.set(of.rid);
        kept.state.set(number << NUMBERED);
        kept.on.store(0, Ordering::Relaxed);
        kept.peer.set(core::ptr::null());
        kept.after.waits.set(0);
        kept.after.mark(HELD, ENDED | CUT);
        self.push(kept);
        if kept.awaited() == Awaited::OverShort {
            self.give_up(kept.query());
        }
        Ok(())
    }

    /// The links a put found with no room were looked at, where `looked` says so of a place: the nodes
    /// that wait for it are run by the looks that follow, whatever a run before theirs asks there anew.
    pub fn links_looked(&mut self, looked: &dyn Fn(u32) -> bool) {
        for node in self.links().filter(|node| node.is(WAITS)) {
            if looked(node.place.get()) {
                node.clear(WAITS);
                node.set(AGAIN);
            }
        }
    }

    /// The run of a node that stands for a link, the one kept longest of those due: its answer ended,
    /// its link was looked at, it was asked for, or its link went. `None` while another run that puts is
    /// under way. The caller has it stand in the list ([`Self::begin_link`]) before it lets the table go.
    /// With `spent` those whose link went alone, each of which has one run more.
    pub fn take_link(&mut self, ask: &LinkAsk<'_>, spent: bool) -> Option<LinkRun> {
        if self.puts_now() {
            return None;
        }
        let goes =
            |node: &AfterLink| self.closed || !(ask.stands)(node.place.get(), node.link.get());
        let ended = |node: &AfterLink| node.is_ended(ask);
        let due = |node: &&AfterLink| goes(node) || (!spent && node.is_due(ask));
        let node = self.links().filter(due).last()?;
        let (last, ended) = (goes(node), ended(node));
        let cut = last || (ended && !node.is(WHOLE));
        if last || ended {
            // One that is let go of says so by its bit, as when its program lets go of it.
            let cleared = if last { super::LINK } else { 0 };
            node.after
                .mark(if cut { ENDED | CUT } else { ENDED }, cleared);
            node.set(TOLD);
        }
        let carried = node.state.get() & !(AGAIN | WAITS | RESUMES);
        let run = LinkRun {
            node: AfterLink {
                after: AfterAnswer {
                    run: node.after.run,
                    context: node.after.context,
                    next: Cell::new(core::ptr::null()),
                    waits: Cell::new(0),
                    awaited: AtomicU32::new(node.after.number()),
                },
                publisher: node.publisher,
                link: node.link.clone(),
                filter: node.filter.clone(),
                place: node.place.clone(),
                state: Cell::new(carried | RUNS | if last { LAST } else { 0 }),
                rid: node.rid.clone(),
                on: AtomicUsize::new(0),
                peer: Cell::new(core::ptr::from_ref(node)),
                passes_from: AtomicU32::new(node.passes_from.load(Ordering::Relaxed)),
                gives_up: AtomicU32::new(0),
            },
            lacked: Cell::new(false),
            begun: Cell::new(0),
            paused: Cell::new(false),
            missed: Cell::new(false),
            resumes: Cell::new(node.is(RESUMES)),
        };
        // SAFETY: the node stands in the list, which this call has alone.
        let after = unsafe { &*core::ptr::from_ref(&node.after) };
        self.unlink(after);
        Some(run)
    }

    /// Hand `each` the place of every link whose node is due and was not taken ([`Self::take_link`]), its
    /// caller having `spent` what it may: for a look to be asked for there, which brings the run, so none
    /// waits for another's link to be looked at. None while another run is under way, whose caller looks
    /// for them.
    pub fn left_due(&self, ask: &LinkAsk<'_>, each: &mut dyn FnMut(u32)) {
        if self.puts_now() {
            return;
        }
        for node in self.links().filter(|node| node.is_due(ask)) {
            each(node.place.get());
        }
    }

    /// Have `run`, taken under this hold ([`Self::take_link`]), stand in the list for its node, its run
    /// on the thread `thread`.
    ///
    /// # Safety
    /// `run` is not moved, nor dropped, until [`Self::end_link`] is told of it.
    pub unsafe fn begin_link(&mut self, run: &LinkRun, thread: usize) {
        // SAFETY: the program's node stands until its run let go of it (`Self::keep_link`), and the run
        // has not begun.
        let node = unsafe { &*run.node.peer.get() };
        node.on.store(thread, Ordering::Relaxed);
        node.peer.set(core::ptr::from_ref(&run.node));
        self.push(&run.node);
    }

    /// The run ended: its node stands on, waiting for a look at its link where a put of the run found no
    /// room there or was past its count, unless the run let go of it or was its last.
    pub fn end_link(&mut self, run: &LinkRun) {
        self.unlink(&run.node.after);
        if run.node.is_released() || run.is_last() {
            return;
        }
        // SAFETY: nothing let go of the program's node, so it stands (`Self::keep_link`).
        let node = unsafe { &*run.node.peer.get() };
        let state = run.node.state.get() & !RUNS;
        node.state.set(if run.waits() {
            // The run the look brings is the one it was asked for meanwhile.
            let chain = run.lacked() || run.resumes.get();
            state & !AGAIN | WAITS | if chain { RESUMES } else { 0 }
        } else {
            state
        });
        node.on.store(0, Ordering::Relaxed);
        node.peer.set(core::ptr::null());
        self.push(node);
    }

    /// Have the run of `node` come once more, at the next look for one, or once its link has room where
    /// it waits for that. Asked while its run is under way it comes after that one. Refused where the
    /// node stands no more, and where it does not say yet from which put on it keeps them
    /// ([`AfterLink::pass_from`]): its program has nothing to ask of it then, so the asking was for the
    /// node as it stood before, and a run begun now would pass no put over until it ended.
    pub fn run_again(&mut self, node: NonNull<AfterLink>) -> Result<(), AfterRefused> {
        let kept = (self.links().find(|kept| kept.is_of(node))).ok_or(AfterRefused::Over)?;
        if kept.is(LAST) || kept.passes_from.load(Ordering::Relaxed) == 0 {
            return Err(AfterRefused::Over);
        }
        if !kept.is(WAITS) {
            kept.set(AGAIN);
        }
        Ok(())
    }

    /// Let go of `node` from outside its run: from here on its link is passed over by no put for it, and
    /// the library neither reads nor writes it. What its link may keep a chain of its put by, where it
    /// may: its place, the generation of its session and the node's number. Refused as
    /// [`AfterRefused::Runs`] while another thread is in its run, which lets go of it there, and as
    /// [`AfterRefused::Over`] where the node stands no more.
    pub fn let_go(
        &mut self,
        node: NonNull<AfterLink>,
    ) -> Result<Option<(u32, u64, u32)>, AfterRefused> {
        let kept = (self.links().find(|kept| kept.is_of(node))).ok_or(AfterRefused::Over)?;
        if kept.is(RUNS) {
            return Err(AfterRefused::Runs);
        }
        let chain = kept
            .is(RESUMES)
            .then(|| (kept.place.get(), kept.link.get(), kept.number()));
        // SAFETY: the caller's node, which stands in the list.
        let after = unsafe { &node.as_ref().after };
        self.unlink(after);
        Ok(chain)
    }
}

impl AfterLink {
    /// Whether its answer ended, which it was not told yet.
    fn is_ended(&self, ask: &LinkAsk<'_>) -> bool {
        let WaitedQuery { generation, rid } = self.query();
        !self.is(TOLD) && (ask.over)(generation, rid) && !(ask.asks)(self.place.get())
    }

    /// Whether it is to be run while its link stands: asked for, looked at, or its answer ended.
    fn is_due(&self, ask: &LinkAsk<'_>) -> bool {
        self.is(AGAIN) || (!self.is(WAITS) && self.is_ended(ask))
    }

    /// Whether this is `node` in the list, itself or by a run of it that has not let go of it.
    fn is_of(&self, node: NonNull<AfterLink>) -> bool {
        if self.is(RUNS) {
            core::ptr::eq(self.peer.get(), node.as_ptr()) && !self.is_released()
        } else {
            core::ptr::eq(self, node.as_ptr())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "alloc")]
    use crate::after_answer::{PutSettles, PutStands};
    use crate::bounded::BoundedVec;
    use std::{vec, vec::Vec};

    /// The filter whose puts pass the links over.
    const FILTER: u32 = 9;
    /// The threads the runs are said to be on.
    const HERE: usize = 0x10;
    const ELSEWHERE: usize = 0x20;

    fn table() -> AnswerWaits {
        AnswerWaits::over(BoundedVec::new_static())
    }

    unsafe extern "C" fn count(context: *mut c_void) {
        // SAFETY: a counter of the test, which outlives its node.
        let ran = unsafe { &*context.cast::<Cell<u32>>() };
        ran.set(ran.get() + 1);
    }

    /// A publisher by the address of the filter `filter` alone.
    fn publisher(filter: u32) -> *const c_void {
        core::ptr::without_provenance(filter as usize)
    }

    /// A node that passes every put of [`FILTER`]'s publisher that has a number.
    fn node(ran: &Cell<u32>, awaited: Awaited) -> AfterLink {
        let node = AfterLink::new(count, core::ptr::from_ref(ran).cast_mut().cast(), awaited);
        node.pass_from(1);
        node.of_publisher(publisher(FILTER))
    }

    /// The link at `place`, of the generation ten above it, asked by the query `rid`.
    fn of(place: u32, rid: RequestId) -> LinkOf {
        LinkOf {
            generation: u64::from(place) + 10,
            rid,
            place,
            filter: FILTER,
        }
    }

    fn keep(waits: &mut AnswerWaits, node: &AfterLink, of: LinkOf) -> Result<(), AfterRefused> {
        // SAFETY: every node of these tests outlives its table, and is read through its cells alone.
        unsafe { waits.keep_link(NonNull::from(node), of) }
    }

    /// The places the first put of `filter`'s publisher passes over.
    fn passed(waits: &AnswerWaits, filter: u32) -> Vec<u32> {
        passed_by(waits, LeftPut::of(publisher(filter), 1).expect("a number"))
    }

    /// The places `put` passes over.
    fn passed_by(waits: &AnswerWaits, put: LeftPut) -> Vec<u32> {
        let mut places = Vec::new();
        waits.each_link(put, &mut |place, generation| {
            assert_eq!(generation, u64::from(place) + 10);
            places.push(place);
        });
        places.sort_unstable();
        places
    }

    /// Run the next node due where the answers to `over` ended and the links at `gone` went, its run on
    /// [`HERE`] and `inside` made in it: whether one was.
    fn run_one(
        waits: &mut AnswerWaits,
        over: &[RequestId],
        gone: &[u32],
        inside: impl FnOnce(&mut AnswerWaits, &LinkRun),
    ) -> bool {
        run_asked(waits, over, gone, &[], inside)
    }

    /// [`run_one`] where the links at `asks` have a query more that waits.
    fn run_asked(
        waits: &mut AnswerWaits,
        over: &[RequestId],
        gone: &[u32],
        asks: &[u32],
        inside: impl FnOnce(&mut AnswerWaits, &LinkRun),
    ) -> bool {
        let ask = LinkAsk {
            over: &|_, rid| over.contains(&rid),
            stands: &|place, _| !gone.contains(&place),
            asks: &|place| asks.contains(&place),
            lost: &|_, _, _| {},
        };
        let Some(run) = waits.take_link(&ask, false) else {
            return false;
        };
        // SAFETY: the run stays here until it is ended below.
        unsafe { waits.begin_link(&run, HERE) };
        run.call().run();
        inside(waits, &run);
        waits.end_link(&run);
        true
    }

    fn quiet(_: &mut AnswerWaits, _: &LinkRun) {}

    /// The puts of a node's filter pass its link over from the moment it is kept until it is let go of,
    /// those of another filter none, and a link two nodes stand for until both were. A node that stands
    /// is not kept again, and one that was let go of is kept anew and let go of no second time. Turned
    /// red by a link read off the filter alone, or by a node let go of that frees its link for another's.
    #[test]
    fn a_link_is_passed_over_while_a_node_stands_for_it() {
        let ran = Cell::new(0);
        let nodes = [(); 3].map(|()| node(&ran, Awaited::Over));
        let mut waits = table();
        assert!(!waits.stands_for_links());
        for (node, place) in nodes.iter().zip([4, 7, 7]) {
            assert_eq!(keep(&mut waits, node, of(place, 1)), Ok(()));
            assert_eq!(node.link(), u64::from(place) + 10);
        }
        assert_eq!(
            keep(&mut waits, &nodes[0], of(4, 2)),
            Err(AfterRefused::Waits)
        );
        assert!(waits.stands_for_links() && !waits.is_empty());
        assert!(!waits.puts_now(), "none runs");
        assert_eq!(passed(&waits, FILTER), [4, 7, 7]);
        assert!(passed(&waits, FILTER + 1).is_empty(), "another's");
        for (at, left) in [(1, vec![4, 7]), (0, vec![7]), (2, vec![])] {
            let node = NonNull::from(&nodes[at]);
            assert_eq!(waits.let_go(node), Ok(None), "no put of it was sent");
            assert_eq!(waits.let_go(node), Err(AfterRefused::Over));
            assert_eq!(waits.run_again(node), Err(AfterRefused::Over));
            assert_eq!(passed(&waits, FILTER), left);
        }
        assert!(waits.is_empty());
        assert_eq!(ran.get(), 0, "no run was due");
        assert_eq!(keep(&mut waits, &nodes[0], of(5, 3)), Ok(()), "kept anew");
        assert_eq!(passed(&waits, FILTER), [5]);
        assert_eq!(waits.let_go(NonNull::from(&nodes[0])), Ok(None));
    }

    /// A put passes over a link from the number the node of that link says on, the numbers going round,
    /// in a run of it as between its runs; one before it, one of another publisher and one with no number
    /// go there by themselves, and so does every one until the node says a number. Turned red by a put
    /// passed over because a node stands, which its program did not keep, by one kept that goes there as
    /// well, or by a run that forgets the number.
    #[test]
    fn a_put_passes_a_link_over_from_the_number_its_node_says() {
        assert_eq!(LeftPut::of(publisher(FILTER), 0), None, "no number");
        let ran = Cell::new(0);
        for (from, before, on) in [
            (5, [1, 4, u32::MAX], [5, 6, 5 + u32::MAX / 2]),
            (u32::MAX, [1 << 31, u32::MAX - 1, 3 << 30], [u32::MAX, 1, 9]),
        ] {
            let node = node(&ran, Awaited::Over);
            node.pass_from(0);
            let mut waits = table();
            assert_eq!(keep(&mut waits, &node, of(3, 7)), Ok(()));
            let passed = |waits: &AnswerWaits, filter: u32, number: u32| {
                let put = LeftPut::of(publisher(filter), number).expect("a number");
                !passed_by(waits, put).is_empty()
            };
            for number in before.into_iter().chain(on) {
                assert!(!passed(&waits, FILTER, number), "it says none yet");
            }
            node.pass_from(from);
            let judged = |waits: &AnswerWaits| {
                for number in before {
                    assert!(!passed(waits, FILTER, number), "{number} before {from}");
                }
                for number in on {
                    assert!(passed(waits, FILTER, number), "{number} from {from}");
                    assert!(!passed(waits, FILTER + 1, number), "another's");
                }
            };
            judged(&waits);
            assert!(run_one(&mut waits, &[7], &[], |waits, _| judged(waits)));
            judged(&waits);
            assert_eq!(waits.let_go(NonNull::from(&node)), Ok(None));
        }
    }

    /// A link handed from the node of a run to one kept since is passed over by a put whose walk the
    /// handover falls into: the new one says its number, and the run lets go of the old, both between two
    /// nodes the walk reads. The CONTROLs are the walks before and after it. Turned red by a walk that
    /// reads the new node before that of the run, which finds no number at the one and the other let go
    /// of, so the put goes to a link it is kept for.
    #[test]
    fn a_put_passes_over_a_link_that_is_handed_on_as_it_looks() {
        let ran = Cell::new(0);
        let [old, between, new] = [(); 3].map(|()| node(&ran, Awaited::Over));
        new.pass_from(0);
        let mut waits = table();
        let put = LeftPut::of(publisher(FILTER), 5).expect("a number");
        assert_eq!(keep(&mut waits, &old, of(3, 7)), Ok(()));
        assert!(run_one(&mut waits, &[7], &[], |waits, _| {
            assert_eq!(keep(waits, &between, of(4, 8)), Ok(()));
            assert_eq!(keep(waits, &new, of(3, 9)), Ok(()));
            assert_eq!(passed_by(waits, put), [3, 4], "CONTROL: before");
            let mut places = Vec::new();
            waits.each_link(put, &mut |place, _| {
                places.push(place);
                if place == 4 {
                    new.pass_from(5);
                    assert!(old.let_go_here(HERE));
                }
            });
            assert!(places.contains(&3), "{places:?}");
            assert_eq!(passed_by(waits, put), [3, 4], "CONTROL: after");
        }));
        for node in [&between, &new] {
            assert_eq!(waits.let_go(NonNull::from(node)), Ok(None));
        }
    }

    /// Of two handovers in a row no more than one falls into a walk: once the run let go of its node, the
    /// one that has the link is let go of by no call from outside a run, and has none while that run is
    /// under way, so the walk finds it though the third said its number meanwhile. Turned red by a node
    /// let go of on a thread that is in no run of it, or by a run begun beside one that let go of its node.
    #[test]
    fn a_link_is_handed_on_once_at_most_as_a_put_looks() {
        let ran = Cell::new(0);
        let [first, second, between, third] = [(); 4].map(|()| node(&ran, Awaited::Over));
        third.pass_from(0);
        let mut waits = table();
        let put = LeftPut::of(publisher(FILTER), 5).expect("a number");
        assert_eq!(keep(&mut waits, &first, of(3, 7)), Ok(()));
        assert!(run_one(&mut waits, &[7], &[], |waits, _| {
            for (node, of) in [
                (&second, of(3, 8)),
                (&between, of(4, 9)),
                (&third, of(3, 10)),
            ] {
                assert_eq!(keep(waits, node, of), Ok(()));
            }
            assert!(first.let_go_here(HERE));
            assert!(!run_one(waits, &[8, 9, 10], &[], quiet), "one at a time");
            let mut places = Vec::new();
            waits.each_link(put, &mut |place, _| {
                places.push(place);
                if place == 4 {
                    third.pass_from(5);
                    assert!([HERE, ELSEWHERE].iter().all(|&on| !second.let_go_here(on)));
                }
            });
            assert!(places.contains(&3), "{places:?}");
        }));
        assert!(run_one(&mut waits, &[8], &[], |waits, _| {
            assert!(second.let_go_here(HERE), "CONTROL: in its run");
            assert_eq!(passed_by(waits, put), [3, 4]);
        }));
        for node in [&between, &third] {
            assert_eq!(waits.let_go(NonNull::from(node)), Ok(None));
        }
    }

    /// A run asked for before the node says from which put on it keeps them is refused: it was asked of
    /// the node as it stood for another link, and the number said meanwhile holds at once. Turned red by a
    /// run begun with no number, beside which every put goes to the link its program keeps it for.
    #[test]
    fn a_node_that_says_no_number_yet_is_asked_for_no_run() {
        let ran = Cell::new(0);
        let node = node(&ran, Awaited::Over);
        node.pass_from(0);
        let mut waits = table();
        let put = LeftPut::of(publisher(FILTER), 5).expect("a number");
        assert_eq!(keep(&mut waits, &node, of(3, 7)), Ok(()));
        let asked = waits.run_again(NonNull::from(&node));
        let ran_early = run_one(&mut waits, &[], &[], |waits, _| {
            node.pass_from(5);
            assert_eq!(passed_by(waits, put), [3], "kept for the link");
        });
        assert_eq!((asked, ran_early), (Err(AfterRefused::Over), false));
        node.pass_from(5);
        assert_eq!(waits.run_again(NonNull::from(&node)), Ok(()));
        assert!(run_one(&mut waits, &[], &[], |waits, _| {
            assert_eq!(passed_by(waits, put), [3]);
        }));
        assert_eq!(waits.let_go(NonNull::from(&node)), Ok(None));
    }

    /// A node runs once as its answer ends and is told whether it went whole, once for each time it is
    /// asked to, and stands between its runs. The CONTROL is the answer still under way. Turned red by a
    /// node that leaves the list with its first run, one run again for the end it was told, or one told
    /// whole for another query's Final.
    #[test]
    fn a_node_stands_on_after_each_of_its_runs() {
        let ran = Cell::new(0);
        for (whole, cut) in [(7, false), (8, true)] {
            ran.set(0);
            let node = node(&ran, Awaited::Over);
            let mut waits = table();
            assert_eq!(keep(&mut waits, &node, of(3, 7)), Ok(()));
            assert!(!run_one(&mut waits, &[8], &[], quiet), "CONTROL");
            waits.went_whole(&|_, rid| rid == whole);
            assert_eq!(waits.run_again(NonNull::from(&node)), Ok(()));
            assert!(run_one(&mut waits, &[], &[], quiet));
            assert_eq!(node.told(), (false, false), "it ends yet");
            assert!(run_one(&mut waits, &[7], &[], quiet));
            assert_eq!(node.told(), (true, cut));
            assert!(!run_one(&mut waits, &[7], &[], quiet), "told once");
            assert_eq!(waits.run_again(NonNull::from(&node)), Ok(()));
            assert!(run_one(&mut waits, &[7], &[], quiet));
            assert_eq!((ran.get(), node.told()), (3, (true, cut)));
            assert_eq!(passed(&waits, FILTER), [3], "it stands");
            assert_eq!(waits.let_go(NonNull::from(&node)), Ok(None));
        }
    }

    /// A node that gives its answer up is told so, whatever the Final leaves behind, as is every node of
    /// that query. Turned red by an answer given up that is told whole.
    #[test]
    fn an_answer_a_node_gives_up_is_told_short() {
        let ran = Cell::new(0);
        let (keeps, gives_up) = (node(&ran, Awaited::Over), node(&ran, Awaited::OverShort));
        let mut waits = table();
        assert_eq!(keep(&mut waits, &keeps, of(3, 7)), Ok(()));
        waits.went_whole(&|_, _| true);
        assert_eq!(keep(&mut waits, &gives_up, of(3, 7)), Ok(()));
        waits.went_whole(&|_, _| true);
        for _ in 0..2 {
            assert!(run_one(&mut waits, &[7], &[], quiet));
        }
        assert_eq!(
            (keeps.told(), gives_up.told()),
            ((true, true), (true, true))
        );
        for node in [&keeps, &gives_up] {
            assert_eq!(waits.let_go(NonNull::from(node)), Ok(None));
        }
    }

    /// A run whose put found its link with no room comes again once that link was looked at and not
    /// before, however often it is asked to, and holds the node of another link up not at all. The link
    /// keeps a chain for it until a put of it was made, or the node was let go of, which names the chain.
    /// Turned red by one node that waits for the room of another's link, by a run made for the asking
    /// while there is no room, or by a chain left with no one told of it.
    #[test]
    fn a_node_waits_for_the_room_of_its_own_link() {
        let ran: [Cell<u32>; 2] = Default::default();
        let nodes = [node(&ran[0], Awaited::Over), node(&ran[1], Awaited::Over)];
        let counts = || ran.each_ref().map(Cell::get);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &nodes[0], of(1, 5)), Ok(()));
        assert_eq!(keep(&mut waits, &nodes[1], of(2, 6)), Ok(()));
        assert!(run_one(&mut waits, &[5], &[], |waits, run| {
            assert!(waits.puts_now() && waits.link_runs());
            assert!(run.puts(FILTER) && !run.puts(FILTER + 1));
            assert_eq!(run.at(), (1, 11));
            assert!(!run.waits());
            run.lacks();
            assert!(run.lacked() && run.waits() && !run.take_chain());
        }));
        assert_eq!(waits.run_again(NonNull::from(&nodes[0])), Ok(()));
        assert!(!run_one(&mut waits, &[5], &[], quiet), "no room yet");
        assert!(run_one(&mut waits, &[5, 6], &[], quiet), "the other");
        assert_eq!(counts(), [1, 1]);
        waits.links_looked(&|place| place == 2);
        assert!(
            !run_one(&mut waits, &[5, 6], &[], quiet),
            "the other's room"
        );
        waits.links_looked(&|place| place == 1);
        assert!(run_one(&mut waits, &[5, 6], &[], |_, run| {
            run.made();
            assert!(!run.leaves_a_chain() && !run.take_chain(), "went on with");
        }));
        assert_eq!(counts(), [2, 1]);
        for _ in 0..2 {
            assert_eq!(waits.run_again(NonNull::from(&nodes[0])), Ok(()));
            assert!(run_one(&mut waits, &[5, 6], &[], |_, run| run.lacks()));
            waits.links_looked(&|_| true);
        }
        assert!(run_one(&mut waits, &[5, 6], &[], |_, run| {
            run.misses();
            run.made();
            assert!(run.leaves_a_chain(), "a put nothing took is not it");
            assert!(run.take_chain() && !run.leaves_a_chain(), "named once");
        }));
        assert_eq!(waits.run_again(NonNull::from(&nodes[0])), Ok(()));
        assert!(run_one(&mut waits, &[5, 6], &[], |_, run| run.lacks()));
        let chain = waits.let_go(NonNull::from(&nodes[0]));
        assert!(matches!(chain, Ok(Some((1, 11, _)))), "{chain:?}");
        assert_eq!(passed(&waits, FILTER), [2]);
        assert_eq!(waits.let_go(NonNull::from(&nodes[1])), Ok(None));
    }

    /// The puts a program gives up are lost where it lets go of its node, in a run or outside one, and
    /// none where the run comes again or its link went before it. Turned red by a put that comes again
    /// told as lost, or by one given up that is not.
    #[test]
    fn the_puts_given_up_with_a_node_are_lost() {
        let ran = Cell::new(0);
        for (gone, lets_go, gives_up, lost) in [
            (false, true, 3, 3),
            (false, true, 0, 0),
            (false, false, 3, 0),
            (true, true, 3, 0),
        ] {
            let node = node(&ran, Awaited::Over);
            let mut waits = table();
            assert_eq!(keep(&mut waits, &node, of(3, 7)), Ok(()));
            let gone: &[u32] = if gone { &[3] } else { &[] };
            assert!(run_one(&mut waits, &[7], gone, |_, run| {
                run.lacks();
                if lets_go {
                    node.give_up(gives_up);
                    assert!(node.let_go_here(HERE) || !gone.is_empty());
                }
                assert_eq!(run.lost(), lost, "{gone:?} {lets_go} {gives_up}");
            }));
            node.give_up(gives_up);
            let left = waits.let_go(NonNull::from(&node));
            assert_eq!(left.is_ok(), !lets_go && gone.is_empty());
            if left.is_ok() {
                assert_eq!(node.given_up(), (3, 13, gives_up));
            }
        }
    }

    /// The nodes that stand at one time are each numbered by themselves, since a link names whose chain
    /// it keeps by that number. Turned red by a number given twice.
    #[test]
    fn no_two_nodes_that_stand_have_one_number() {
        let ran = Cell::new(0);
        let nodes = [(); 3].map(|()| node(&ran, Awaited::Over));
        let mut waits = table();
        let number = |waits: &mut AnswerWaits, at: usize| {
            let mut number = None;
            assert_eq!(waits.run_again(NonNull::from(&nodes[at])), Ok(()));
            assert!(run_one(waits, &[], &[], |_, run| number = Some(run.number())));
            number
        };
        for node in &nodes {
            assert_eq!(keep(&mut waits, node, of(1, 5)), Ok(()));
        }
        let [a, b, c] = [0, 1, 2].map(|at| number(&mut waits, at));
        assert!(a != b && b != c && a != c, "{a:?} {b:?} {c:?}");
        assert_eq!(waits.let_go(NonNull::from(&nodes[1])), Ok(None));
        assert_eq!(keep(&mut waits, &nodes[1], of(2, 5)), Ok(()));
        let again = number(&mut waits, 1);
        assert!(again != a && again != c);
        for node in &nodes {
            assert_eq!(waits.let_go(NonNull::from(node)), Ok(None));
        }
    }

    /// A node is let go of by its own run on the thread of that run alone: its link is passed over no
    /// more from there on, its puts go nowhere else than any other's, and it never runs again. Another
    /// thread is refused while the run is under way. Turned red by a run that has its node stand on, by
    /// a node read once it was let go of, or by a thread that lets go of a node another runs.
    #[test]
    fn a_run_lets_go_of_its_node() {
        let ran = Cell::new(0);
        let mut waits = table();
        let node = std::boxed::Box::new(node(&ran, Awaited::Over));
        assert_eq!(keep(&mut waits, &node, of(1, 5)), Ok(()));
        assert!(!node.let_go_here(HERE), "no run is under way");
        let node = Cell::new(Some(node));
        assert!(run_one(&mut waits, &[5], &[], |waits, run| {
            let own = node.take().expect("the node");
            let at = NonNull::from(&*own);
            assert_eq!(waits.let_go(at), Err(AfterRefused::Runs));
            assert!(!own.let_go_here(ELSEWHERE) && !own.let_go_here(0));
            assert_eq!(passed(waits, FILTER), [1]);
            assert_eq!(waits.run_again(at), Ok(()), "it comes after this run");
            run.lacks();
            assert!(own.let_go_here(HERE));
            assert!(!own.let_go_here(HERE), "once");
            assert!(passed(waits, FILTER).is_empty());
            assert!(!run.puts(FILTER) && !run.waits() && run.leaves_a_chain());
            assert_eq!(waits.let_go(at), Err(AfterRefused::Over));
            assert_eq!(waits.run_again(at), Err(AfterRefused::Over));
            // Freed as its program frees it: nothing reads it from here on.
            drop(own);
        }));
        assert!(waits.is_empty() && !waits.puts_now());
        waits.links_looked(&|_| true);
        assert!(!run_one(&mut waits, &[5], &[1], quiet));
        assert_eq!(ran.get(), 1);
    }

    /// A run refuses one put past its count, and comes again once its link was looked at, however often it
    /// is asked for before, with no chain of a put to go on with; a program that makes the put again in
    /// the same run goes on, and one that lets go of its node leaves nothing. The CONTROL is a run of the
    /// count and no more. Turned red by a run that ends only once its program has nothing to send, by one
    /// that comes again on the same look, or by a refusal taken for a link with no room.
    #[test]
    fn a_run_makes_so_many_puts_and_comes_again() {
        let ran = Cell::new(0);
        let node = node(&ran, Awaited::Over);
        let at = NonNull::from(&node);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &node, of(1, 5)), Ok(()));
        let puts = |run: &LinkRun| {
            for _ in 0..MOST_PUTS {
                assert!(run.begins());
                run.made();
            }
            assert!(!run.waits() && !run.paused(), "CONTROL");
        };
        assert!(run_one(&mut waits, &[5], &[], |waits, run| {
            puts(run);
            assert_eq!(waits.run_again(at), Ok(()));
            assert!(!run.begins());
            assert!(run.waits() && run.paused() && !run.lacked() && !run.leaves_a_chain());
        }));
        assert_eq!(waits.run_again(at), Ok(()));
        assert!(!run_one(&mut waits, &[5], &[], quiet), "not looked at yet");
        waits.links_looked(&|_| true);
        assert!(run_one(&mut waits, &[5], &[], |_, run| {
            assert!(!run.take_chain(), "no put of it was cut");
            puts(run);
            assert!(!run.begins());
            puts(run);
        }));
        assert!(!run_one(&mut waits, &[5], &[], quiet), "nothing was left");
        assert_eq!(waits.run_again(at), Ok(()));
        assert!(run_one(&mut waits, &[5], &[], |_, run| {
            puts(run);
            assert!(!run.begins());
            run.lacks();
            assert!(
                run.waits() && !run.paused(),
                "its room is what it waits for"
            );
            assert!(!run.begins(), "behind it");
            assert!(node.let_go_here(HERE) && !run.waits());
        }));
        assert!(waits.is_empty());
        assert_eq!(ran.get(), 3);
    }

    /// A run asked for from inside the run comes once after it. Turned red by an asking the end of the
    /// run forgets.
    #[test]
    fn a_run_asked_for_in_a_run_comes_after_it() {
        let ran = Cell::new(0);
        let node = node(&ran, Awaited::Over);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &node, of(1, 5)), Ok(()));
        assert!(run_one(&mut waits, &[5], &[], |waits, _| {
            assert_eq!(waits.run_again(NonNull::from(&node)), Ok(()));
        }));
        assert!(run_one(&mut waits, &[5], &[], quiet));
        assert!(!run_one(&mut waits, &[5], &[], quiet));
        assert_eq!(ran.get(), 2);
        assert_eq!(waits.let_go(NonNull::from(&node)), Ok(None));
    }

    /// The end of an answer is told only once no query of its link waits, and by the run its program asks
    /// for meanwhile no sooner; the end of the link is told all the same. Turned red by an end told while
    /// the link has another answer to come, behind which its sends go.
    #[test]
    fn an_answers_end_is_told_once_no_query_of_its_link_waits() {
        let ran = Cell::new(0);
        let node = node(&ran, Awaited::Over);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &node, of(1, 5)), Ok(()));
        waits.went_whole(&|_, _| true);
        assert!(!run_asked(&mut waits, &[5], &[], &[1], quiet));
        assert_eq!(waits.run_again(NonNull::from(&node)), Ok(()));
        assert!(run_asked(&mut waits, &[5], &[], &[1], quiet));
        assert_eq!(node.told(), (false, false));
        assert!(
            run_asked(&mut waits, &[5], &[], &[2], quiet),
            "another link's"
        );
        assert_eq!(node.told(), (true, false));
        assert!(run_asked(&mut waits, &[5], &[1], &[1], |_, run| {
            assert!(run.is_last());
        }));
        assert_eq!(ran.get(), 3);
    }

    /// The link going ends what stands for it, with one more run that is told so, though it waited for the
    /// link's room, and the close ends every node so. Its last run is asked for no other and lets go of
    /// its node by itself. Turned red by a node left standing for a link that is gone, which nothing would
    /// run, by a last run told that the answer went whole, or by one told as any other.
    #[test]
    fn a_node_runs_a_last_time_as_its_link_goes() {
        for closes in [false, true] {
            let ran: [Cell<u32>; 2] = Default::default();
            let nodes = [node(&ran[0], Awaited::Over), node(&ran[1], Awaited::Over)];
            let mut waits = table();
            for (node, place) in nodes.iter().zip([1, 2]) {
                assert_eq!(keep(&mut waits, node, of(place, 5)), Ok(()));
            }
            waits.went_whole(&|_, _| true);
            assert!(run_one(&mut waits, &[5], &[2], |_, run| {
                assert!(!run.is_last(), "the one kept longest first");
                run.lacks();
            }));
            assert_ne!(nodes[0].after.number() & super::super::LINK, 0, "CONTROL");
            if closes {
                assert!(waits.close().is_none(), "no node of the other kind");
            }
            let gone: &[u32] = if closes { &[] } else { &[1, 2] };
            for node in [&nodes[1], &nodes[0]] {
                assert!(run_one(&mut waits, &[5], gone, |waits, run| {
                    assert!(run.is_last());
                    run.lacks();
                    assert!(!run.waits() && !run.leaves_a_chain(), "no link is left");
                    assert_eq!(
                        waits.run_again(NonNull::from(node)),
                        Err(AfterRefused::Over)
                    );
                    assert!(node.let_go_here(HERE), "in its run");
                }));
                assert_eq!(node.told(), (true, true));
                assert_eq!(node.after.number() & super::super::LINK, 0, "told apart");
            }
            assert!(waits.is_empty());
            assert_eq!(ran.each_ref().map(Cell::get), [2, 1]);
            let kept = keep(&mut waits, &nodes[0], of(3, 5));
            assert_eq!(kept.is_ok(), !closes);
            if !closes {
                assert_eq!(waits.let_go(NonNull::from(&nodes[0])), Ok(None));
            }
        }
    }

    /// A node its last run let go of may be kept for another link before that run returned, and stands
    /// past it as any node does, and what is put in the rest of that run is no more that link's. The CONTROL
    /// is the same asked before it was let go of. Turned red by the run of the link that went taken for
    /// the node, which its program has again.
    #[test]
    fn a_node_is_kept_anew_in_the_last_run_that_let_go_of_it() {
        let ran = Cell::new(0);
        let node = node(&ran, Awaited::Over);
        let mut waits = table();
        assert_eq!(keep(&mut waits, &node, of(1, 5)), Ok(()));
        assert!(run_one(&mut waits, &[], &[1], |waits, run| {
            assert!(run.is_last());
            let again = |waits: &mut AnswerWaits| keep(waits, &node, of(2, 6));
            assert_eq!(again(waits), Err(AfterRefused::Waits), "CONTROL");
            assert!(run.puts(FILTER), "CONTROL: told that its link is lost");
            assert!(node.let_go_here(HERE));
            assert!(!run.puts(FILTER), "a put behind it is no more the run's");
            assert_eq!(again(waits), Ok(()));
            assert_eq!(again(waits), Err(AfterRefused::Waits), "it stands");
            assert_eq!(waits.run_again(NonNull::from(&node)), Ok(()));
        }));
        assert_eq!(passed(&waits, FILTER), [2]);
        assert!(run_one(&mut waits, &[6], &[1], |_, run| assert_eq!(
            run.at(),
            (2, 12)
        )));
        assert_eq!(ran.get(), 2);
        assert_eq!(waits.let_go(NonNull::from(&node)), Ok(None));
        assert!(waits.is_empty());
    }

    /// The runs that put come one at a time, of either kind, and one that waits for room holds up none of
    /// the other kind. Turned red by a link's run beside the run of what was held back for every link, or
    /// by one kept from running while that one waits.
    #[test]
    fn the_runs_of_both_kinds_come_one_at_a_time() {
        let ran: [Cell<u32>; 2] = Default::default();
        let link = node(&ran[0], Awaited::Over);
        let context = core::ptr::from_ref(&ran[1]).cast_mut().cast();
        let every = AfterAnswer::new(count, context).putting();
        let mut waits = table();
        assert_eq!(keep(&mut waits, &link, of(1, 5)), Ok(()));
        // SAFETY: the node outlives the table.
        assert_eq!(
            unsafe { waits.keep(NonNull::from(&every), (12, 5)) },
            Ok(())
        );
        assert!(run_one(&mut waits, &[5], &[], |waits, _| {
            assert!(waits.take_over(&|_, _, _| true, &|| true, true).is_none());
        }));
        let run = waits
            .take_over(&|_, _, _| true, &|| true, true)
            .expect("its turn");
        let turn = run.puts().expect("it puts");
        run.run();
        assert_eq!(waits.run_again(NonNull::from(&link)), Ok(()));
        assert!(!run_one(&mut waits, &[5], &[], quiet), "beside it");
        waits.end_run(turn, true);
        assert!(run_one(&mut waits, &[5], &[], quiet), "while it waits");
        assert_eq!(ran.each_ref().map(Cell::get), [2, 1]);
        while let Some(run) = waits.close() {
            let turn = run.puts();
            run.run();
            waits.end_run(turn.expect("it puts"), false);
        }
        assert!(run_one(&mut waits, &[], &[], quiet));
        assert!(waits.is_empty());
    }

    /// A put that no link it goes to took is refused as lost, but for one that passed a link over: that
    /// link's program sends it there. Turned red by a program told that a put is lost it is to send yet.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_put_that_passes_a_link_over_is_not_lost() {
        let mut stands = PutStands::<1>::NONE;
        stands.untaken();
        assert!(stands.went_nowhere(true), "CONTROL");
        let mut stands = PutStands::<1>::NONE;
        stands.passes_over();
        stands.untaken();
        assert!(!stands.went_nowhere(true));
        assert_eq!(stands.end_put(true), PutSettles::AsSent);
        stands.untaken();
        assert!(stands.went_nowhere(true), "the next passed none");
    }
}
