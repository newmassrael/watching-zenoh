// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the program runs once an answer is over, or once there is room to go on with one
//! (`wz_capi_port::SessionApi::after_answer`): the session's table of what waits (`AnswerWaits`),
//! under its lock.
//!
//! A query's row of the plane stands until its Final left (`FinalHolds::has_row`), so a node waits
//! while its query holds a row and is run by whoever looks next: the end of the answer, or the walk
//! of what the links are owed, which sent a Final its link had no room for. The session's close runs
//! what waits still. Each is run out of the lock with nothing of the session held, since it sends.
//!
//! A node whose run puts what its program held back for the answer (`AfterAnswer::putting`) runs on
//! whatever thread ended the answer, the session's reader among them, which waits for no room. A put
//! of its run therefore waits nowhere and is dropped nowhere: the links that had room take it, and
//! the ones that had none are what the put stands on (`PutStands`), each marked
//! (`owed::OwesMark`) to be looked at with what it is owed. The node keeps its turn, and the walk
//! that looked at them runs it again, whose first put goes to those links alone, from the fragment
//! a link stopped at. A link that went meanwhile is looked at too, and the put then goes to the links
//! that stand. A run makes `MOST_PUTS` puts and is then told the same of the next one, to come again
//! behind a look at one link of the session's: its program may be given more to put meanwhile, and the
//! thread it is on may be the one that reads that link. A put of the run that nothing takes, a link of
//! the session's or a subscriber of its own, is answered as one its link lost
//! (`FanoutError::LinkLost`), though one a peer makes by itself with no link is answered as sent: it
//! was held back, and its program was told it would go.
//!
//! A node may stand for the link its query came by instead (`AfterLink`): while it does, the puts of its
//! publisher that its program keeps for it (`LeftPut`) pass that link over, and a put of its run
//! goes there alone, comes back where the link has no room and goes to no group and no subscriber of the
//! session's. Such runs and those of the nodes
//! above come one at a time, and none holds another up between its runs. What a put asks to find it has
//! nothing to do with either is one word ([`Answered::asks`]).

#[cfg(wz_owes_answers)]
use core::cell::Cell;
use core::marker::PhantomData;
use core::ptr::{addr_of_mut, NonNull};

#[cfg(wz_owes_answers)]
use crate::atomic::AtomicPtr;
use crate::atomic::{AtomicBool, AtomicUsize, Ordering};
use wz_capi_port::{AfterAnswer, AfterRefused, AfterRun, EngineCallbacks, FanoutError, QueryRow};
use wz_platform::os::{self, Mutex};
#[cfg(wz_owes_answers)]
use wz_session_core::after_answer::{AfterLink, LinkAsk, LinkOf, LinkRun, MOST_PUTS};
use wz_session_core::after_answer::{AnswerWaits, LeftPut, OverAsk, MOST_QUERIES};
#[cfg(wz_owes_answers)]
use wz_session_core::wire_id::RequestId;

#[cfg(wz_owes_answers)]
use super::room_wait::{link_sender, COMES_BACK};
use super::seat::this_thread;
use super::table_rows::{RowsHeld, UnmadeRows};

/// The rows of the queries waited for, which the engine's open hands the table's maker.
pub(super) type WaitedRows =
    UnmadeRows<wz_session_core::after_answer::WaitedQuery, { MOST_QUERIES }>;

/// What the put of the run that puts stands on. Where every send ends in its call each such put waits
/// there, and stands on nothing.
#[cfg(wz_owes_answers)]
type PutStands = wz_session_core::after_answer::PutStands<{ crate::arena::FACE_SLOT_WORDS }>;

/// What a run asks of the faces its puts stand on.
#[cfg(wz_owes_answers)]
#[derive(Clone, Copy)]
pub(super) struct FacesAsked<'a> {
    /// Whether each was looked at since `ask` named it.
    pub(super) looked: &'a dyn Fn(&PutFaces) -> bool,
    /// Bring a look at each: at once, whatever room its link has, or as it has room.
    pub(super) ask: &'a dyn Fn(&PutFaces, bool),
    /// Give up the chain each may keep of a put that is not made again, its sender the number.
    pub(super) leave: &'a dyn Fn(&PutFaces, u64),
    /// A run that went on with an answer returned: a Request that waited behind it may be handed.
    pub(super) went_on: &'a dyn Fn(),
}

/// The faces a put waits for to come again, the set a write names of them.
#[cfg(wz_owes_answers)]
pub(super) type PutFaces = wz_session_core::handed::FaceSlots<{ crate::arena::FACE_SLOT_WORDS }>;

/// How a put of the calling thread begins ([`Answered::begin_put`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PutBegins {
    /// It is no put of a run that puts, or one made inside such a put.
    Ordinary,
    /// It is a put of the run, until [`Answered::end_put`].
    OfRun,
    /// It is a put of a run that stands for a link, and goes there alone, until
    /// [`Answered::end_put_to_link`].
    #[cfg(wz_owes_answers)]
    ToLink,
    /// The run's last put waits for its links, so this one, behind it, is sent nowhere; nor is one past
    /// the count of a run ([`LinkRun::begins`], `PutStands::pauses`).
    #[cfg(wz_owes_answers)]
    Behind,
}

/// Which of the faces it reaches a put goes to ([`Answered::narrow`]).
#[cfg(wz_owes_answers)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Goes {
    /// To each of them.
    ToAll,
    /// To each of them, a put of a run that puts, which the puts after it are planned by no more than
    /// one made again.
    Held,
    /// To all but those a node stands for.
    PastSome,
    /// To those alone it is made again for, or to the one link it is made for, and to nothing beside
    /// the links.
    Alone,
}

/// The set of the one face at `place`.
#[cfg(wz_owes_answers)]
fn one_face(place: u32) -> PutFaces {
    let mut one = PutFaces::none(0);
    one.insert(place as usize);
    one
}

/// Whether the link of the generation `generation` stands, whose reader is then among those `leaves`
/// names.
#[cfg(wz_owes_answers)]
#[cold]
fn reads(link: &LinkAsk<'_>, leaves: &Cell<PutFaces>, generation: u64) -> bool {
    let mut places = 0..crate::arena::MAX_FACE_SETS;
    let stands = |at: &usize| u32::try_from(*at).is_ok_and(|at| (link.stands)(at, generation));
    let Some(at) = places.find(stands) else {
        return false;
    };
    let mut faces = leaves.get();
    faces.insert(at);
    leaves.set(faces);
    true
}

/// One of the calls [`Answered`] counts in its `rooms`, until it goes with nothing of the session held.
/// A Request read meanwhile waits behind it (`Answered::past_goes_on`), whether it found room or not, so
/// it tells `went_on` as it goes while a node waits past the table still.
#[cfg(wz_owes_answers)]
pub(super) struct TakesRoom<'a, Abi: EngineCallbacks> {
    of: &'a Answered<Abi>,
    went_on: &'a dyn Fn(),
}

#[cfg(wz_owes_answers)]
impl<Abi: EngineCallbacks> Drop for TakesRoom<'_, Abi> {
    fn drop(&mut self) {
        self.of.rooms.fetch_sub(1, Ordering::SeqCst);
        // Against the read that kept a Request before it asked (`Answered::past_goes_on`).
        crate::atomic::fence(Ordering::SeqCst);
        let waits = self.of.nodes.lock().count_past() != 0;
        if waits {
            (self.went_on)();
        }
    }
}

/// The nodes that wait for the Final of their queries.
pub(super) struct Answered<Abi: EngineCallbacks> {
    /// Whether a node may wait, so an answer of a session with none costs one atomic read.
    waits: AtomicBool,
    /// Whether a run that puts is under way or a node stands for a link: the one word a put asks to find
    /// it goes to every face it reaches. Written under the lock of the nodes.
    asks: AtomicBool,
    /// The run that puts is inside a put of its own.
    in_put: AtomicBool,
    /// A link asked for its room was looked at since a node kept past the table ran
    /// (`AnswerWaits::keep_past`).
    #[cfg(wz_owes_answers)]
    looked: AtomicBool,
    /// The calls that took a link's ask for its room and are to tell that it was looked at
    /// ([`Self::takes_room`]), and those that run what that look brings of the nodes kept past the table.
    #[cfg(wz_owes_answers)]
    rooms: AtomicUsize,
    nodes: Mutex<AnswerWaits<RowsHeld>>,
    /// The thread that run is on ([`this_thread`]), 0 for none and while it is inside a call of the
    /// program's that is none of its own.
    run_on: AtomicUsize,
    /// That run where it stands for a link, null for one that puts to every link: read by its thread
    /// alone.
    #[cfg(wz_owes_answers)]
    link: AtomicPtr<LinkRun>,
    /// Taken with nothing else taken under it.
    #[cfg(wz_owes_answers)]
    stands: Mutex<PutStands>,
    /// How the ABI runs its program's callbacks.
    _abi: PhantomData<fn() -> Abi>,
}

impl<Abi: EngineCallbacks> Answered<Abi> {
    /// A table no node waits in over `rows`, made at `at`, its lock where it stays.
    ///
    /// # Safety
    /// `at` is valid for writes of a table and aligned for it, and what it held is overwritten
    /// without being dropped. The table is not moved from `at` until it is dropped there.
    pub(super) unsafe fn init_at(at: NonNull<Self>, rows: WaitedRows) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract; each field is written once, the lock where it stays.
        unsafe {
            addr_of_mut!((*at).waits).write(AtomicBool::new(false));
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).nodes)), |nodes| {
                nodes.write(AnswerWaits::over(rows.table()))
            });
            addr_of_mut!((*at).asks).write(AtomicBool::new(false));
            addr_of_mut!((*at).run_on).write(AtomicUsize::new(0));
            addr_of_mut!((*at).in_put).write(AtomicBool::new(false));
            #[cfg(wz_owes_answers)]
            addr_of_mut!((*at).looked).write(AtomicBool::new(false));
            #[cfg(wz_owes_answers)]
            addr_of_mut!((*at).rooms).write(AtomicUsize::new(0));
            #[cfg(wz_owes_answers)]
            addr_of_mut!((*at).link).write(AtomicPtr::new(core::ptr::null_mut()));
            #[cfg(wz_owes_answers)]
            os::mutex_in(
                NonNull::new_unchecked(addr_of_mut!((*at).stands)),
                |stands| stands.write(PutStands::NONE),
            );
        }
    }

    /// Keep `node` until what it waits for of `row` has come, `waits` saying whether it has not: whether
    /// it is kept for that query, and not past the table for want of a place, or for its turn alone
    /// (`AnswerWaits::keep_past`).
    ///
    /// # Safety
    /// `AnswerWaits::keep`'s.
    pub(super) unsafe fn keep(
        &self,
        node: NonNull<AfterAnswer>,
        row: QueryRow,
        waits: impl FnOnce(QueryRow) -> bool,
    ) -> Result<bool, AfterRefused> {
        // SAFETY: the caller's.
        let awaited = unsafe { node.as_ref() }.awaited();
        let mut nodes = self.nodes.lock();
        // Told before the row is read: an answer that ends after the read finds it told, and looks.
        self.waits.store(true, Ordering::SeqCst);
        // A look before the node asks for its room below is not for it, and nobody may run for that one.
        #[cfg(wz_owes_answers)]
        if nodes.count_past() == 0 {
            self.looked.store(false, Ordering::SeqCst);
        }
        let kept = if awaited == wz_capi_port::Awaited::Turn {
            // SAFETY: the caller's, whose node stands as one kept for a query does.
            unsafe { nodes.keep_past(node) }.map(|()| false)
        } else if waits(row) {
            // SAFETY: the caller's.
            match unsafe { nodes.keep(node, (row.generation, row.rid)) } {
                // Under the hold that found no place, so none comes unseen between the two.
                #[cfg(wz_owes_answers)]
                Err(AfterRefused::Full) if awaited == wz_capi_port::Awaited::Room => {
                    // SAFETY: the caller's, whose node stands as one kept for a query does.
                    unsafe { nodes.keep_past(node) }.map(|()| false)
                }
                kept => kept.map(|()| true),
            }
        } else {
            Err(AfterRefused::Over)
        };
        self.tell(&nodes);
        kept
    }

    /// The caller is about to take a link's ask for its room, and tells that it was looked at
    /// ([`Self::room_looked`]) before it lets go of what it is handed. `went_on` is what a run's end
    /// tells ([`FacesAsked::went_on`]).
    #[cfg(wz_owes_answers)]
    pub(super) fn takes_room<'a>(&'a self, went_on: &'a dyn Fn()) -> TakesRoom<'a, Abi> {
        self.rooms.fetch_add(1, Ordering::SeqCst);
        TakesRoom { of: self, went_on }
    }

    /// A link whose room was asked for was looked at, or went: a node kept past the table may wait for it.
    #[cfg(wz_owes_answers)]
    pub(super) fn room_looked(&self) {
        self.looked.store(true, Ordering::SeqCst);
    }

    /// Whether a node kept past the table is to run for a room that came: which link's it waits for is not
    /// known, so none of any link is answered before it ran.
    #[cfg(wz_owes_answers)]
    #[cold]
    fn past_goes_on(&self) -> bool {
        let taken = || self.rooms.load(Ordering::SeqCst) != 0;
        // The Request that asks was kept before this (`TakesRoom`).
        crate::atomic::fence(Ordering::SeqCst);
        // Each is written before the one before it is taken back, and read in that order: a room that
        // is taken, told of, and run for.
        (taken() || self.looked.load(Ordering::SeqCst) || taken())
            && self.nodes.lock().count_past() != 0
    }

    /// Whether a node waits for the room to go on with the answer to the query `rid` of the link of
    /// `generation`, or to any of that link for none (`AnswerWaits::awaits_room`).
    #[cfg(wz_owes_answers)]
    pub(super) fn awaits_room(&self, generation: u64, rid: Option<RequestId>) -> bool {
        self.waits.load(Ordering::SeqCst) && self.nodes.lock().awaits_room(generation, rid)
    }

    /// Whether an answer over the link of `generation` is to be gone on with before another query of that
    /// link is answered: of the table's (`AnswerWaits::goes_on`) or past it.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn goes_on(&self, generation: u64) -> bool {
        self.waits.load(Ordering::SeqCst)
            && (self.past_goes_on() || self.nodes.lock().goes_on(generation))
    }

    /// Have `node` stand for the link `of` names, `answers` saying whether its query is answered still
    /// (`AnswerWaits::keep_link`).
    ///
    /// # Safety
    /// `AnswerWaits::keep_link`'s.
    #[cfg(wz_owes_answers)]
    pub(super) unsafe fn keep_link(
        &self,
        node: NonNull<AfterLink>,
        of: LinkOf,
        answers: impl FnOnce() -> bool,
    ) -> Result<(), AfterRefused> {
        let mut nodes = self.nodes.lock();
        // Told before the row is read, as `Self::keep` tells it.
        self.waits.store(true, Ordering::SeqCst);
        let kept = if answers() {
            // SAFETY: the caller's.
            unsafe { nodes.keep_link(node, of) }
        } else {
            Err(AfterRefused::Over)
        };
        self.tell(&nodes);
        kept
    }

    /// Ask for one more run of `node` (`AnswerWaits::run_again`), which the caller looks for next.
    #[cfg(wz_owes_answers)]
    pub(super) fn run_again(&self, node: NonNull<AfterLink>) -> Result<(), AfterRefused> {
        self.nodes.lock().run_again(node)
    }

    /// Let go of `node` from outside its run (`AnswerWaits::let_go`): the face whose link may keep a
    /// chain of its put, with the name that put is sent by.
    #[cfg(wz_owes_answers)]
    pub(super) fn let_go(
        &self,
        node: NonNull<AfterLink>,
    ) -> Result<Option<(PutFaces, u64)>, AfterRefused> {
        let mut nodes = self.nodes.lock();
        let chain = nodes.let_go(node)?;
        self.tell(&nodes);
        Ok(chain.map(|(place, _, number)| (one_face(place), link_sender(number))))
    }

    /// Say what stands of `nodes`, under whose lock this is called.
    fn tell(&self, nodes: &AnswerWaits<RowsHeld>) {
        self.waits.store(!nodes.is_empty(), Ordering::SeqCst);
        let asks = nodes.puts_now();
        #[cfg(wz_owes_answers)]
        let asks = asks || nodes.stands_for_links();
        self.asks.store(asks, Ordering::Relaxed);
    }

    /// The Final of the query `names` answers for left behind the whole of its answer, told before its
    /// row goes (`AnswerWaits::went_whole`): one atomic read where no node waits.
    pub(super) fn went_whole(&self, names: &dyn Fn(QueryRow) -> bool) {
        if self.waits.load(Ordering::SeqCst) {
            self.nodes
                .lock()
                .went_whole(&|generation, rid| names(QueryRow { generation, rid }));
        }
    }

    /// The answer to `query` is over, and what waits for that is left to the next call of
    /// [`Self::run`] (`AnswerWaits::end_told`).
    pub(super) fn end_told(&self, query: QueryRow) {
        if self.waits.load(Ordering::SeqCst) {
            self.nodes
                .lock()
                .end_told(&|generation, rid| QueryRow { generation, rid } == query);
        }
    }

    /// Run each node of a query `over` answers for, once for the query, asked with what the node waits
    /// for of it. A run that puts and found links with no room has `ask`
    /// mark their faces, and runs again once `looked` answers that each was looked at; so does one that
    /// made its count of puts, which `ask` is told, as its link's room brings no such look, and which
    /// whoever looks runs, not this call. One that came again and did not make that put has `leave` let go
    /// of what the links keep of it. `call` calls the program with each. A node that stands for a link
    /// runs as `link` says, asked for and left by the same calls. The runs of those make as many puts as one may ([`MOST_PUTS`]) and then no more, but for
    /// the last of a node whose link went: whoever calls this is stepping a link or in a put of the
    /// program's, and other threads make nodes due meanwhile. Those that are due still then have `ask`
    /// bring a look at the link of each, which goes on from there.
    ///
    /// Nor does it run more of the nodes that put nothing than waited as it began, or any where not
    /// `quiet`: one that comes due meanwhile is run by the call that whoever brought it makes, which
    /// counts it among its own, so the last of the calls leaves none. A node that puts is no part of that
    /// count: the call that brought it finds the turn taken and leaves it to the one that has it. As the
    /// peers bring such ends for as long as they ask, a call makes as many of those runs as the table has
    /// places and has `ask` bring a look at the link of each query that is over still, whose reader makes
    /// the rest; the end of an answer whose link went is told here, as none comes behind it.
    ///
    /// Each node kept past the table (`AnswerWaits::keep_past`) is run once by a `quiet` call that finds
    /// a link it may wait for looked at: a place that is free is not the room it waits for. Called with
    /// nothing of the session held.
    pub(super) fn run(
        &self,
        over: &dyn Fn(OverAsk, QueryRow) -> bool,
        call: &dyn Fn(AfterRun),
        #[cfg(wz_owes_answers)] asks: FacesAsked<'_>,
        #[cfg(wz_owes_answers)] link: &LinkAsk<'_>,
        quiet: bool,
    ) {
        #[cfg(wz_owes_answers)]
        let FacesAsked {
            looked,
            ask,
            leave,
            went_on,
        } = asks;
        #[cfg(wz_owes_answers)]
        let (mut left, mut rests) = (MOST_PUTS, false);
        #[cfg(wz_owes_answers)]
        let (mut ends, leaves) = (MOST_QUERIES, Cell::new(PutFaces::none(0)));
        // The runs left of the nodes kept past the table, and whether they were counted.
        #[cfg(wz_owes_answers)]
        let (mut past, mut counted) = (0_u32, !quiet);
        #[cfg(wz_owes_answers)]
        let mut passes = None;
        let mut runs = (!quiet).then_some(0);
        while self.waits.load(Ordering::SeqCst) {
            let mut nodes = self.nodes.lock();
            #[cfg(wz_owes_answers)]
            nodes.links_looked(&|place| looked(&one_face(place)));
            let runs = runs.get_or_insert_with(|| nodes.runs_kept());
            let taken = nodes.take_over(
                &|asks, generation, rid| {
                    let over = over(asks, QueryRow { generation, rid });
                    #[cfg(wz_owes_answers)]
                    let room = asks == OverAsk::Room;
                    #[cfg(wz_owes_answers)]
                    let over = over && (room || ends != 0 || !reads(link, &leaves, generation));
                    over
                },
                &|| {
                    #[cfg(wz_owes_answers)]
                    {
                        let faces = *self.stands.lock().faces();
                        !rests && looked(&faces)
                    }
                    // No run of it asked to come again.
                    #[cfg(not(wz_owes_answers))]
                    true
                },
                *runs > 0,
            );
            #[cfg(wz_owes_answers)]
            let taken = taken.or_else(|| {
                // Before their runs ask anew, which a look that comes then is for.
                if !core::mem::replace(&mut counted, true) && self.looked.load(Ordering::SeqCst) {
                    // Kept until this call ends, as it goes under the nodes' lock nowhere.
                    passes = Some(self.takes_room(went_on));
                    if self.looked.swap(false, Ordering::SeqCst) {
                        past = nodes.count_past();
                    }
                }
                past = past.checked_sub(1)?;
                nodes.take_past()
            });
            // Known of from under the hold that took it, so no Request read meanwhile finds neither the
            // wait nor the run.
            #[cfg(wz_owes_answers)]
            let room = taken.as_ref().and_then(wz_capi_port::AfterRun::goes_on);
            #[cfg(wz_owes_answers)]
            if let Some(room) = &room {
                // SAFETY: the run stays in its place until this call ends it below.
                unsafe { nodes.begin_room(room) };
            }
            self.tell(&nodes);
            #[cfg(wz_owes_answers)]
            let links = taken.is_none() && nodes.stands_for_links();
            drop(nodes);
            #[cfg(wz_owes_answers)]
            if links && self.run_a_link(link, call, asks, &mut left) {
                continue;
            }
            let Some(after) = taken else {
                #[cfg(wz_owes_answers)]
                if !leaves.get().is_empty() {
                    ask(&leaves.get(), true);
                }
                break;
            };
            let Some(turn) = after.puts() else {
                *runs = runs.saturating_sub(1);
                self.outside_run(|| call(after));
                #[cfg(wz_owes_answers)]
                if let Some(room) = &room {
                    let mut nodes = self.nodes.lock();
                    nodes.end_room(room);
                    self.tell(&nodes);
                    drop(nodes);
                    went_on();
                }
                continue;
            };
            #[cfg(wz_owes_answers)]
            {
                ends = ends.saturating_sub(1);
            }
            self.run_on.store(this_thread(), Ordering::Relaxed);
            call(after);
            self.run_on.store(0, Ordering::Relaxed);
            #[cfg(wz_owes_answers)]
            let mut paused = None;
            #[cfg(wz_owes_answers)]
            let again = match self.run_ended() {
                Some((faces, true, true)) => {
                    paused = Some(faces);
                    true
                }
                // Asked before the node waits: a look that comes first is read at the next turn here.
                Some((faces, true, false)) => {
                    ask(&faces, false);
                    true
                }
                Some((faces, false, _)) => {
                    leave(&faces, COMES_BACK);
                    false
                }
                None => false,
            };
            #[cfg(not(wz_owes_answers))]
            let again = false;
            let mut nodes = self.nodes.lock();
            nodes.end_run(turn, again);
            self.tell(&nodes);
            #[cfg(wz_owes_answers)]
            if let Some(faces) = paused {
                // Asked once the node waits, as whoever looks runs it and not this call.
                drop(nodes);
                ask(&faces, true);
                // Looked at already, or its link went: no look comes.
                rests |= !looked(&faces);
            }
        }
        #[cfg(wz_owes_answers)]
        drop(passes);
    }

    /// Run the node that stands for a link and is due, if one is, whether one was: the run has a node of
    /// its own on this call's stack, so none of the program's is read once it let go of it. `left` is how
    /// many puts the caller's runs have still ([`Self::run`]).
    #[cfg(wz_owes_answers)]
    #[cold]
    #[inline(never)]
    fn run_a_link(
        &self,
        link: &LinkAsk<'_>,
        call: &dyn Fn(AfterRun),
        FacesAsked { ask, leave, .. }: FacesAsked<'_>,
        left: &mut u32,
    ) -> bool {
        let mut nodes = self.nodes.lock();
        let Some(run) = nodes.take_link(link, *left == 0) else {
            let mut due = PutFaces::none(0);
            if *left == 0 {
                nodes.left_due(link, &mut |place| due.insert(place as usize));
            }
            // Asked with no run under way: whoever looks at the link meanwhile runs the node itself.
            drop(nodes);
            if !due.is_empty() {
                ask(&due, true);
            }
            return false;
        };
        // SAFETY: the run stays in its place until this call ends it below.
        unsafe { nodes.begin_link(&run, this_thread()) };
        self.tell(&nodes);
        drop(nodes);
        self.link
            .store(core::ptr::from_ref(&run).cast_mut(), Ordering::Relaxed);
        self.run_on.store(this_thread(), Ordering::Relaxed);
        call(run.call());
        self.run_on.store(0, Ordering::Relaxed);
        self.link.store(core::ptr::null_mut(), Ordering::Relaxed);
        *left = left.saturating_sub(run.spent());
        let on = one_face(run.at().0);
        if run.waits() {
            // Asked before the node waits, as a run that puts asks for the links of its put.
            ask(&on, run.paused());
        } else if run.leaves_a_chain() {
            leave(&on, link_sender(run.number()));
        }
        let lost = run.lost();
        if lost != 0 {
            let (place, generation) = run.at();
            (link.lost)(place, generation, lost);
        }
        let mut nodes = self.nodes.lock();
        nodes.end_link(&run);
        self.tell(&nodes);
        true
    }

    /// What the put of the run that ended stands on, and whether that comes again (`PutStands::end_run`)
    /// and for its count alone.
    #[cfg(wz_owes_answers)]
    fn run_ended(&self) -> Option<(PutFaces, bool, bool)> {
        let mut stands = self.stands.lock();
        let paused = stands.paused();
        stands
            .end_run()
            .map(|(faces, again)| (faces, again, paused))
    }

    /// Whether a look may be asked for of a link: a node waits, or a put has anything to ask of the nodes.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn asks_for_looks(&self) -> bool {
        self.asks() || self.waits.load(Ordering::SeqCst)
    }

    /// Whether a put has anything to ask of the nodes: a run that puts is under way, on this thread or
    /// another, or a node stands for a link.
    #[inline(always)]
    pub(super) fn asks(&self) -> bool {
        self.asks.load(Ordering::Relaxed)
    }

    /// Whether a node stands for the link of the generation `generation` at place `at`: what that is
    /// owed holds up no other's sends, so no clock ends its wait.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn stands_at(&self, at: usize, generation: u64) -> bool {
        self.asks()
            && u32::try_from(at).is_ok_and(|at| self.nodes.lock().stands_for(at, generation))
    }

    /// Whether no run that puts is under way, on any thread, a callback made in one of its puts among it.
    #[cfg(wz_owes_answers)]
    pub(super) fn is_idle(&self) -> bool {
        self.run_on.load(Ordering::Relaxed) == 0
            && !self.in_put.load(Ordering::Relaxed)
            && self.link.load(Ordering::Relaxed).is_null()
    }

    /// Whether the calling thread is in a run that puts.
    fn runs_here(&self) -> bool {
        self.run_on.load(Ordering::Relaxed) == this_thread()
    }

    /// The run the calling thread is in, where that stands for a link.
    #[cfg(wz_owes_answers)]
    fn link_here(&self) -> Option<&LinkRun> {
        if !self.runs_here() {
            return None;
        }
        // SAFETY: the thread is inside the call `Self::run_a_link` makes for this run, which stands
        // until it returned.
        unsafe { self.link.load(Ordering::Relaxed).as_ref() }
    }

    /// Whether a put is decided by a take, which reads the faces it goes to: one made in a run that
    /// puts, and one left to the nodes as `left_by` where one keeps it for a link.
    #[cfg(wz_prepared_puts)]
    #[cold]
    #[inline(never)]
    pub(super) fn takes_apart(&self, left_by: Option<LeftPut>) -> bool {
        if self.runs_here() {
            return true;
        }
        #[cfg(wz_owes_answers)]
        {
            let Some(put) = left_by else {
                return false;
            };
            let mut passes = false;
            self.nodes.lock().each_link(put, &mut |_, _| passes = true);
            passes
        }
        #[cfg(not(wz_owes_answers))]
        {
            let _ = left_by;
            false
        }
    }

    /// Whether the calling thread is in a put of such a run, which waits for no room and comes back.
    #[inline(always)]
    pub(super) fn comes_back(&self) -> bool {
        self.asks() && self.comes_back_here()
    }

    #[cold]
    #[inline(never)]
    fn comes_back_here(&self) -> bool {
        self.runs_here() && self.in_put.load(Ordering::Relaxed)
    }

    /// Begin a put of the calling thread, through the write filter `filter` reads. `a_link` answers the face
    /// of a link that is up, by a look at which a run past its count comes again, or none.
    #[inline(always)]
    pub(super) fn begin_put(
        &self,
        filter: impl FnOnce() -> Option<u32>,
        #[cfg(wz_owes_answers)] a_link: &dyn Fn() -> PutFaces,
    ) -> PutBegins {
        if !self.asks() {
            return PutBegins::Ordinary;
        }
        self.begin_put_asked(
            filter(),
            #[cfg(wz_owes_answers)]
            a_link,
        )
    }

    #[cold]
    #[inline(never)]
    fn begin_put_asked(
        &self,
        filter: Option<u32>,
        #[cfg(wz_owes_answers)] a_link: &dyn Fn() -> PutFaces,
    ) -> PutBegins {
        if !self.runs_here() || self.in_put.load(Ordering::Relaxed) {
            return PutBegins::Ordinary;
        }
        #[cfg(wz_owes_answers)]
        if let Some(run) = self.link_here() {
            if !filter.is_some_and(|filter| run.puts(filter)) {
                return PutBegins::Ordinary;
            }
            if !run.begins() {
                return PutBegins::Behind;
            }
            self.in_put.store(true, Ordering::Relaxed);
            return PutBegins::ToLink;
        }
        #[cfg(not(wz_owes_answers))]
        let _ = filter;
        #[cfg(wz_owes_answers)]
        {
            let counted_out = self.stands.lock().counted_out();
            // Read with nothing taken.
            let up = counted_out.then(a_link).filter(|up| !up.is_empty());
            let mut stands = self.stands.lock();
            if let Some(up) = up {
                stands.pauses(&up);
            }
            if !stands.begins() {
                return PutBegins::Behind;
            }
        }
        self.in_put.store(true, Ordering::Relaxed);
        PutBegins::OfRun
    }

    /// The name a put that comes back is sent by at its links.
    #[cfg(wz_owes_answers)]
    pub(super) fn sender(&self) -> u64 {
        self.link_here()
            .map_or(COMES_BACK, |run| link_sender(run.number()))
    }

    /// Bring `reached`, the faces a put reaches, down to those it goes to, which it answers: a put left
    /// to the nodes as `left_by` passes over each link one keeps it for, and any other goes
    /// there as to any; `link_of` reads the generation of the link a face holds, as another than the one a node
    /// stands for is none it passes over.
    #[cfg(wz_owes_answers)]
    #[cold]
    #[inline(never)]
    pub(super) fn narrow(
        &self,
        left_by: Option<LeftPut>,
        reached: &mut PutFaces,
        link_of: &dyn Fn(usize) -> u64,
    ) -> Goes {
        let comes_back = self.comes_back_here();
        if comes_back {
            if let Some(run) = self.link_here() {
                let (place, generation) = run.at();
                let at = place as usize;
                let goes = link_of(at) == generation && reached.contains(at);
                let mut alone = PutFaces::none(reached.as_of());
                if goes {
                    alone.insert(at);
                }
                *reached = alone;
                return Goes::Alone;
            }
            let left = self.stands.lock().left(|at| reached.contains(at));
            if let Some(left) = left {
                *reached = left.stamped(reached.as_of());
                return Goes::Alone;
            }
        }
        let mut passes = false;
        if let Some(put) = left_by {
            self.nodes.lock().each_link(put, &mut |place, generation| {
                let at = place as usize;
                if link_of(at) == generation {
                    reached.set(at, false);
                    passes = true;
                }
            });
        }
        match (passes, comes_back) {
            (true, true) => {
                self.stands.lock().passes_over();
                Goes::PastSome
            }
            (true, false) => Goes::PastSome,
            (false, true) => Goes::Held,
            (false, false) => Goes::ToAll,
        }
    }

    /// The put [`Self::begin_put`] began for the run's link alone came to `sent`, `stands` saying
    /// whether that link is the one its node stands for still: what its caller is told.
    #[cfg(wz_owes_answers)]
    pub(super) fn end_put_to_link(
        &self,
        sent: Result<usize, FanoutError>,
        stands: impl FnOnce(u32, u64) -> bool,
    ) -> Result<usize, FanoutError> {
        self.leave_put();
        let Some(run) = self.link_here() else {
            return sent;
        };
        if run.lacked() {
            return Err(FanoutError::ComesBack);
        }
        if !self.link_stands(stands) {
            return Err(FanoutError::LinkLost);
        }
        if sent.is_ok() {
            run.made();
        }
        sent
    }

    /// Whether the run the calling thread is in stands for a link, so its put is no group's and no
    /// subscriber's of the session.
    #[cfg(all(
        wz_owes_answers,
        feature = "local-subscriber",
        feature = "transport-shm"
    ))]
    pub(super) fn goes_to_link(&self) -> bool {
        self.link_here().is_some()
    }

    /// The face whose link may keep a chain of a put for one link that was not made now, with the name
    /// it was sent by, once.
    #[cfg(wz_owes_answers)]
    pub(super) fn chain_left(&self) -> Option<(PutFaces, u64)> {
        let run = self.link_here().filter(|run| run.take_chain())?;
        Some((one_face(run.at().0), link_sender(run.number())))
    }

    /// The faces whose links may keep a chain of the put of a run that puts, as it is made again
    /// (`PutStands::stood_on`): none for one of a run that stands for a link, whose chain
    /// [`Self::chain_left`] says.
    #[cfg(all(wz_owes_answers, feature = "router"))]
    pub(super) fn stood_on(&self) -> Option<PutFaces> {
        match self.link_here() {
            Some(_) => None,
            None => self.stands.lock().stood_on(),
        }
    }

    /// The router sent the put to the faces `offered`, and nothing took it: for a link alone, it is the
    /// link's put that went untaken, and one no face was offered is wanted by no peer.
    #[cfg(all(wz_owes_answers, feature = "router"))]
    pub(super) fn none_took_of(&self, offered: &PutFaces) {
        if let Some(run) = self.link_here() {
            if !run.lacked() {
                run.misses();
            }
            return;
        }
        let mut stands = self.stands.lock();
        if !offered.is_empty() && !stands.lacked() {
            stands.untaken();
        }
    }

    /// Whether the link of the run the calling thread is in stands still, by `stands`.
    #[cfg(wz_owes_answers)]
    pub(super) fn link_stands(&self, stands: impl FnOnce(u32, u64) -> bool) -> bool {
        self.link_here().is_some_and(|run| {
            let (place, generation) = run.at();
            !run.is_last() && stands(place, generation)
        })
    }

    /// End the put [`Self::begin_put`] began, which came to `sent`: what its caller is told.
    pub(super) fn end_put(&self, sent: Result<usize, FanoutError>) -> Result<usize, FanoutError> {
        self.in_put.store(false, Ordering::Relaxed);
        #[cfg(wz_owes_answers)]
        let sent = self.stands.lock().end_put(sent, FanoutError::ComesBack);
        sent
    }

    /// End a put that its door makes again another way.
    pub(super) fn leave_put(&self) {
        self.in_put.store(false, Ordering::Relaxed);
    }

    /// End a put its filter held back: the faces whose links may keep a chain of it.
    #[cfg(wz_owes_answers)]
    pub(super) fn drop_put(&self) -> Option<PutFaces> {
        self.leave_put();
        self.stands.lock().drop_put()
    }

    /// Nothing took the put, though no link refused it.
    #[cfg(wz_owes_answers)]
    pub(super) fn untaken(&self) {
        if let Some(run) = self.link_here() {
            run.misses();
            return;
        }
        self.stands.lock().untaken();
    }

    /// Whether the put went nowhere, `up` saying whether a link or a group is up
    /// (`PutStands::went_nowhere`).
    #[cfg(wz_owes_answers)]
    pub(super) fn went_nowhere(&self, up: bool) -> bool {
        self.stands.lock().went_nowhere(up)
    }

    /// Whether the put its filter held back is lost and not unwanted, `gone` saying whether a link of
    /// those it stood on went (`PutStands::lost`).
    #[cfg(wz_owes_answers)]
    pub(super) fn lost(&self, gone: impl FnOnce(&PutFaces) -> bool) -> bool {
        self.stands.lock().lost(gone)
    }

    /// What the sends of the put on its links came to, as its caller reads on
    /// (`PutStands::settle`).
    #[cfg(wz_owes_answers)]
    pub(super) fn settle(&self, sent: Result<usize, FanoutError>) -> Result<usize, FanoutError> {
        if let Some(run) = self.link_here() {
            return if run.lacked() {
                Err(FanoutError::ComesBack)
            } else {
                sent
            };
        }
        self.stands.lock().settle(sent, FanoutError::ComesBack)
    }

    /// The put found no room on `faces`, and a link or a group took it where `took`.
    #[cfg(all(wz_owes_answers, not(wz_dial_alone)))]
    pub(super) fn lacks(&self, faces: &PutFaces, took: bool) {
        if let Some(run) = self.link_here() {
            run.lacks();
            return;
        }
        self.stands.lock().lacks(faces, took);
    }

    /// The put found no room on the dial role's one face.
    #[cfg(all(wz_owes_answers, wz_dial_alone))]
    pub(super) fn lacks_dial(&self) {
        if let Some(run) = self.link_here() {
            run.lacks();
            return;
        }
        self.stands.lock().lacks(&one_face(0), false);
    }

    /// Whether the put is sent no group: it is made again and something took it before, or it is made
    /// for one link.
    #[cfg(all(
        wz_owes_answers,
        any(
            all(wz_puts_let_go, not(any(wz_face_places, wz_send_lock))),
            all(
                feature = "group",
                any(wz_face_places, wz_atomic_tx, feature = "multicast-beside-unicast")
            )
        )
    ))]
    pub(super) fn took_before(&self) -> bool {
        self.link_here().is_some() || self.stands.lock().took_before()
    }

    /// Run `f`, which hands the program's own subscribers a put, with no put they make taken for one of
    /// a run that puts; `None`, with nothing handed, for a put made for one link.
    #[cfg(feature = "local-subscriber")]
    #[inline(always)]
    pub(super) fn outside_put<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        if !self.comes_back() {
            return Some(f());
        }
        #[cfg(wz_owes_answers)]
        if self.link_here().is_some() {
            return None;
        }
        Some(self.outside_run(f))
    }

    /// Run `f`, which calls into the program for something else than the run the calling thread is in,
    /// if it is in one.
    fn outside_run<R>(&self, f: impl FnOnce() -> R) -> R {
        if !self.runs_here() {
            return f();
        }
        let on = self.run_on.swap(0, Ordering::Relaxed);
        let done = f();
        self.run_on.store(on, Ordering::Relaxed);
        done
    }

    /// Run whatever waits, and keep nothing from here on.
    #[inline(never)]
    pub(super) fn close(&self) {
        loop {
            // The lock is let go of before the node runs.
            let taken = self.nodes.lock().close();
            let Some(after) = taken else {
                // Each link's node is told of the end of its link, one a run of it is under way of by
                // who runs that.
                #[cfg(wz_owes_answers)]
                if self.run_a_link(
                    &LinkAsk {
                        over: &|_, _| true,
                        stands: &|_, _| false,
                        asks: &|_| false,
                        lost: &|_, _, _| {},
                    },
                    &Abi::run_after,
                    FacesAsked {
                        looked: &|_| true,
                        ask: &|_, _| {},
                        leave: &|_, _| {},
                        went_on: &|| {},
                    },
                    &mut 0,
                ) {
                    continue;
                }
                return;
            };
            // Its puts are ordinary ones, refused by a closed session: none waits for a link.
            let turn = after.puts();
            Abi::run_after(after);
            if let Some(turn) = turn {
                self.nodes.lock().end_run(turn, false);
            }
        }
    }
}

/// A session let go of unclosed runs what waits still, which lets go of what the program handed it.
impl<Abi: EngineCallbacks> Drop for Answered<Abi> {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use core::cell::Cell;
    use std::boxed::Box;
    use wz_capi_port::PortCallbacks;

    /// A query answered already keeps nothing, and leaves an answer's end nothing to look for; one
    /// that waits is looked for until it ran, and a table let go of unclosed runs what waits. Turned
    /// red by a refusal that leaves the table to be looked through at every answer's end, one that
    /// hides a node that waits, or a table dropped with a node in it.
    #[test]
    fn a_table_is_looked_through_while_a_node_waits() {
        unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
            // SAFETY: the counter below, which outlives the table.
            let ran = unsafe { &*context.cast::<Cell<u32>>() };
            ran.set(ran.get() + 1);
        }
        let ran = Cell::new(0);
        let node = AfterAnswer::new(count, core::ptr::from_ref(&ran).cast_mut().cast());
        let place = Box::into_raw(Box::new(
            core::mem::MaybeUninit::<Answered<PortCallbacks>>::uninit(),
        ));
        let place = place.cast::<Answered<PortCallbacks>>();
        // SAFETY: the box's memory is a table's, and stays where it is until the box is dropped.
        let table = unsafe {
            Answered::init_at(NonNull::new_unchecked(place), UnmadeRows::for_a_test(0xa5));
            Box::from_raw(place)
        };
        let keep = |rid, answers| {
            let row = QueryRow { generation: 1, rid };
            // SAFETY: the node outlives the table, and runs on this thread alone.
            unsafe { table.keep(NonNull::from(&node), row, |_| answers) }
        };
        assert_eq!(keep(1, false), Err(AfterRefused::Over));
        assert!(!table.waits.load(Ordering::SeqCst));
        assert_eq!(keep(2, true), Ok(true));
        assert_eq!(keep(3, false), Err(AfterRefused::Over));
        assert!(table.waits.load(Ordering::SeqCst), "one waits");
        let run = |over: &dyn Fn(OverAsk, QueryRow) -> bool| {
            table.run(
                over,
                &PortCallbacks::run_after,
                #[cfg(wz_owes_answers)]
                FacesAsked {
                    looked: &|_| true,
                    ask: &|_, _| unreachable!("no run of the table puts"),
                    leave: &|_, _| unreachable!("no run of the table puts"),
                    went_on: &|| {},
                },
                #[cfg(wz_owes_answers)]
                &LinkAsk {
                    over: &|_, _| unreachable!("no node stands for a link"),
                    stands: &|_, _| unreachable!("no node stands for a link"),
                    asks: &|_| unreachable!("no node stands for a link"),
                    lost: &|_, _, _| unreachable!("no node stands for a link"),
                },
                true,
            )
        };
        run(&|_, _| false);
        assert_eq!(ran.get(), 0, "CONTROL: answered yet");
        run(&|_, row| row.rid == 2);
        assert_eq!(ran.get(), 1);
        assert!(!table.waits.load(Ordering::SeqCst), "nothing looked for");
        assert_eq!(keep(4, true), Ok(true));
        drop(table);
        assert_eq!(ran.get(), 2, "the drop ran what waited");
    }

    /// A call that runs what waits for room comes back though the room of each it ran comes again at
    /// once, as the looks of other readers bring it: it runs no more than waited as it began, what came
    /// due meanwhile is left to the next call, and that one runs it. A call that is told to runs none of
    /// them. Turned red by a call that goes on while a node is due, whose thread reads its own link no
    /// more, by one that leaves what waited, or by a program's own call that runs them.
    #[test]
    fn a_call_that_runs_what_waits_for_room_ends_while_room_comes() {
        const ENOUGH: u32 = 500;
        struct Program {
            table: *const Answered<PortCallbacks>,
            node: Cell<*const AfterAnswer>,
            ran: Cell<u32>,
        }
        impl Program {
            fn waits(&self, rid: wz_session_core::wire_id::RequestId) {
                let node = NonNull::new(self.node.get().cast_mut()).expect("the node");
                let row = QueryRow { generation: 1, rid };
                // SAFETY: the table stands while a run of its is under way, and the node outlives it.
                let _ = unsafe { (*self.table).keep(node, row, |_| true) };
            }
        }
        unsafe extern "C" fn waits_again(context: *mut core::ffi::c_void) {
            // SAFETY: the program below, which outlives the table, as its node does.
            let program = unsafe { &*context.cast::<Program>() };
            program.ran.set(program.ran.get() + 1);
            if program.ran.get() < ENOUGH {
                for rid in [1, 2, 3] {
                    program.waits(rid);
                }
            }
        }
        let place = Box::into_raw(Box::new(
            core::mem::MaybeUninit::<Answered<PortCallbacks>>::uninit(),
        ));
        let place = place.cast::<Answered<PortCallbacks>>();
        // SAFETY: the box's memory is a table's, and stays where it is until the box is dropped.
        let table = unsafe {
            Answered::init_at(NonNull::new_unchecked(place), UnmadeRows::for_a_test(0xa5));
            Box::from_raw(place)
        };
        let program = Program {
            table: core::ptr::from_ref(&*table),
            node: Cell::new(core::ptr::null()),
            ran: Cell::new(0),
        };
        let context = core::ptr::from_ref(&program).cast_mut().cast();
        let node = AfterAnswer::awaiting(waits_again, context, wz_capi_port::Awaited::Room);
        program.node.set(&node);
        let run = |came: bool, quiet: bool| {
            table.run(
                &|asks, _| asks == OverAsk::Room && came,
                &PortCallbacks::run_after,
                #[cfg(wz_owes_answers)]
                FacesAsked {
                    looked: &|_| true,
                    ask: &|_, _| unreachable!("no run of the table puts"),
                    leave: &|_, _| unreachable!("no run of the table puts"),
                    went_on: &|| {},
                },
                #[cfg(wz_owes_answers)]
                &LinkAsk {
                    over: &|_, _| unreachable!("no node stands for a link"),
                    stands: &|_, _| unreachable!("no node stands for a link"),
                    asks: &|_| unreachable!("no node stands for a link"),
                    lost: &|_, _, _| unreachable!("no node stands for a link"),
                },
                quiet,
            );
            program.ran.replace(0)
        };
        program.waits(1);
        assert_eq!(run(false, true), 0, "CONTROL: no room came");
        assert_eq!(run(true, false), 0, "left to who looks at the link");
        assert_eq!(run(true, true), 1, "one waited");
        assert_eq!(run(true, true), 3, "as many as waited");
        program.ran.set(ENOUGH);
        drop(table);
        assert_eq!(program.ran.get(), ENOUGH + 3, "the drop ran what waited");
    }

    /// A call that runs the nodes of links comes back though each run finds another due, as the puts of
    /// the program's threads and the looks of another reader make them: what is left goes on by the look
    /// it asks for at one's link, with no run under way that would keep whoever looks from it, and a node
    /// whose link is gone has its last run in the call. Turned red by a call that goes on while a node is
    /// due, whose thread reads its own link no more, or by one that asks before its run is over.
    #[cfg(wz_owes_answers)]
    #[test]
    fn a_call_that_runs_nodes_leaves_those_that_stay_due() {
        const ENOUGH: u32 = 500;
        struct Program {
            table: *const Answered<PortCallbacks>,
            nodes: Cell<[*const AfterLink; 2]>,
            ran: Cell<u32>,
        }
        unsafe extern "C" fn asks_for_both(context: *mut core::ffi::c_void) {
            // SAFETY: the program below, which outlives the table, as its nodes do.
            let program = unsafe { &*context.cast::<Program>() };
            program.ran.set(program.ran.get() + 1);
            if program.ran.get() < ENOUGH {
                for node in program.nodes.get() {
                    let node = NonNull::new(node.cast_mut()).expect("a node");
                    // Refused in the last run of one.
                    // SAFETY: the table stands while a run of its is under way.
                    let _ = unsafe { &*program.table }.run_again(node);
                }
            }
        }
        let place = Box::into_raw(Box::new(
            core::mem::MaybeUninit::<Answered<PortCallbacks>>::uninit(),
        ));
        let place = place.cast::<Answered<PortCallbacks>>();
        // SAFETY: the box's memory is a table's, and stays where it is until the box is dropped.
        let table = unsafe {
            Answered::init_at(NonNull::new_unchecked(place), UnmadeRows::for_a_test(0xa5));
            Box::from_raw(place)
        };
        let program = Program {
            table: core::ptr::from_ref(&*table),
            nodes: Cell::new([core::ptr::null(); 2]),
            ran: Cell::new(0),
        };
        let nodes = [(); 2].map(|()| {
            let context = core::ptr::from_ref(&program).cast_mut().cast();
            let node = AfterLink::new(asks_for_both, context, wz_capi_port::Awaited::Over);
            node.pass_from(1);
            node
        });
        program
            .nodes
            .set([&nodes[0], &nodes[1]].map(core::ptr::from_ref));
        for (node, place) in nodes.iter().zip(3_u32..) {
            let of = LinkOf {
                generation: 1,
                rid: place,
                place,
                filter: 9,
            };
            // SAFETY: the nodes outlive the table, and run on this thread alone.
            let kept = unsafe { table.keep_link(NonNull::from(node), of, || true) };
            assert_eq!(kept, Ok(()));
        }
        let asked = Cell::new(0);
        let run = |gone: bool| {
            table.run(
                &|_, _| false,
                &PortCallbacks::run_after,
                FacesAsked {
                    looked: &|_| true,
                    ask: &|faces, at_once| {
                        assert!(at_once, "no put waits for room");
                        let both = faces.contains(3) && faces.contains(4);
                        assert!(both && faces.len() == 2, "a look for each that is due");
                        assert!(!table.nodes.lock().puts_now(), "the run is over");
                        asked.set(asked.get() + 1);
                    },
                    leave: &|_, _| unreachable!("no link keeps a put"),
                    went_on: &|| {},
                },
                &LinkAsk {
                    over: &|_, _| false,
                    stands: &|_, _| !gone,
                    asks: &|_| false,
                    lost: &|_, _, _| {},
                },
                true,
            );
        };
        run(false);
        assert_eq!((program.ran.get(), asked.get()), (0, 0), "CONTROL");
        assert_eq!(table.run_again(NonNull::from(&nodes[0])), Ok(()));
        for calls in 1..=3 {
            run(false);
            assert_eq!((program.ran.get(), asked.get()), (calls * MOST_PUTS, calls));
        }
        run(true);
        assert_eq!(program.ran.get(), 3 * MOST_PUTS + 2, "each its last run");
        assert_eq!(asked.get(), 3);
        assert!(!table.waits.load(Ordering::SeqCst));
    }

    /// A call that tells of the ends of answers comes back though each run finds another answer over, as
    /// peers that ask on bring them: it tells as many as the table has places, and what is over still is
    /// left to a look at its link, asked for with no run under way, by which a later call goes on. The end
    /// of an answer whose link went is told by the call itself. Turned red by a call that goes on while
    /// an answer is over, a put of the program's that stands for as long as its peers ask, or by one that
    /// comes back with an end left and no look asked for.
    #[cfg(wz_owes_answers)]
    #[test]
    fn a_call_that_tells_of_ends_leaves_those_that_go_on_coming() {
        const ENOUGH: u32 = 100;
        struct Program {
            table: *const Answered<PortCallbacks>,
            node: Cell<*const AfterAnswer>,
            ran: Cell<u32>,
        }
        impl Program {
            fn another_is_over(&self) {
                let node = NonNull::new(self.node.get().cast_mut()).expect("the node");
                let row = QueryRow {
                    generation: 1,
                    rid: self.ran.get(),
                };
                // SAFETY: the table stands while a run of its is under way, and the node outlives it.
                let kept = unsafe { (*self.table).keep(node, row, |_| true) };
                assert_eq!(kept, Ok(true));
            }
        }
        unsafe extern "C" fn told(context: *mut core::ffi::c_void) {
            // SAFETY: the program below, which outlives the table, as its node does.
            let program = unsafe { &*context.cast::<Program>() };
            program.ran.set(program.ran.get() + 1);
            if program.ran.get() < ENOUGH {
                program.another_is_over();
            }
        }
        let place = Box::into_raw(Box::new(
            core::mem::MaybeUninit::<Answered<PortCallbacks>>::uninit(),
        ));
        let place = place.cast::<Answered<PortCallbacks>>();
        // SAFETY: the box's memory is a table's, and stays where it is until the box is dropped.
        let table = unsafe {
            Answered::init_at(NonNull::new_unchecked(place), UnmadeRows::for_a_test(0xa5));
            Box::from_raw(place)
        };
        let program = Program {
            table: core::ptr::from_ref(&*table),
            node: Cell::new(core::ptr::null()),
            ran: Cell::new(0),
        };
        let context = core::ptr::from_ref(&program).cast_mut().cast();
        let node = AfterAnswer::new(told, context).putting();
        program.node.set(&node);
        let asked = Cell::new(0);
        let run = |gone: bool| {
            table.run(
                &|asks, _| asks != OverAsk::Room,
                &PortCallbacks::run_after,
                FacesAsked {
                    looked: &|_| true,
                    ask: &|faces, at_once| {
                        assert!(at_once && faces.contains(3) && faces.len() == 1);
                        assert!(!table.nodes.lock().puts_now(), "the run is over");
                        asked.set(asked.get() + 1);
                    },
                    leave: &|_, _| unreachable!("no link keeps a put"),
                    went_on: &|| {},
                },
                &LinkAsk {
                    over: &|_, _| unreachable!("no node stands for a link"),
                    stands: &|place, generation| !gone && (place, generation) == (3, 1),
                    asks: &|_| unreachable!("no node stands for a link"),
                    lost: &|_, _, _| unreachable!("no node stands for a link"),
                },
                false,
            );
        };
        program.another_is_over();
        for calls in 1..=2 {
            run(false);
            let most = calls * MOST_QUERIES as u32;
            assert_eq!((program.ran.get(), asked.get()), (most, calls));
        }
        run(true);
        assert_eq!((program.ran.get(), asked.get()), (ENOUGH, 2), "every one");
        assert!(!table.waits.load(Ordering::SeqCst));
    }

    /// What waits for the room of a query a full table has no place for is kept past it and run once: by
    /// the call of a read that looked at a link whose room was asked for, and as the table goes. A place
    /// that is freed runs none of it, whether by the call of a put or of a read, and whether that query's
    /// link stands: it is no room. From the taking of a link's ask for its room until that run, an answer
    /// may be gone on with over any link, and over none before or after. Turned red by a wait refused for
    /// want of a place, by a run no look is behind, by a node nobody runs, or by a room taken with nothing
    /// to say so before its run.
    #[cfg(wz_owes_answers)]
    #[test]
    fn what_waits_past_the_table_runs_once_a_link_was_looked_at() {
        unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
            // SAFETY: the counter below, which outlives the table.
            let ran = unsafe { &*context.cast::<Cell<u32>>() };
            ran.set(ran.get() + 1);
        }
        const GONE: u64 = 2;
        const ANOTHERS: QueryRow = QueryRow {
            generation: 3,
            rid: 0,
        };
        let (ended, ran) = (Cell::new(0), Cell::new(0));
        let context = |of: &Cell<u32>| core::ptr::from_ref(of).cast_mut().cast();
        let ends = AfterAnswer::new(count, context(&ended)).putting();
        let room = AfterAnswer::awaiting(count, context(&ran), wz_capi_port::Awaited::Room);
        let place = Box::into_raw(Box::new(
            core::mem::MaybeUninit::<Answered<PortCallbacks>>::uninit(),
        ));
        let place = place.cast::<Answered<PortCallbacks>>();
        // SAFETY: the box's memory is a table's, and stays where it is until the box is dropped.
        let table = unsafe {
            Answered::init_at(NonNull::new_unchecked(place), UnmadeRows::for_a_test(0xa5));
            Box::from_raw(place)
        };
        let keep = |node: &AfterAnswer, row| {
            // SAFETY: the nodes outlive the table, and run on this thread alone.
            unsafe { table.keep(NonNull::from(node), row, |_| true) }
        };
        let of = |generation: u64, rid: usize| QueryRow {
            generation,
            rid: rid as RequestId,
        };
        let run = |over: Option<QueryRow>, quiet: bool| {
            table.run(
                &|_, row| Some(row) == over,
                &PortCallbacks::run_after,
                FacesAsked {
                    looked: &|_| true,
                    ask: &|_, _| unreachable!("no look is asked for"),
                    leave: &|_, _| unreachable!("no link keeps a put"),
                    went_on: &|| {},
                },
                &LinkAsk {
                    over: &|_, _| unreachable!("no node stands for a link"),
                    stands: &|_, generation| generation != GONE,
                    asks: &|_| unreachable!("no node stands for a link"),
                    lost: &|_, _, _| unreachable!("no node stands for a link"),
                },
                quiet,
            );
            (ended.get(), ran.get())
        };
        assert_eq!(keep(&ends, of(GONE, 0)), Ok(true));
        for rid in 1..MOST_QUERIES {
            assert_eq!(keep(&ends, of(1, rid)), Ok(true));
        }
        table.room_looked();
        assert_eq!(keep(&room, ANOTHERS), Ok(false), "past the table");
        assert_eq!(keep(&room, ANOTHERS), Err(AfterRefused::Waits), "once");
        assert!(!table.goes_on(9), "CONTROL: a look before it asked");
        assert_eq!(run(None, true), (0, 0), "CONTROL: no look");
        assert_eq!(run(Some(of(1, 1)), false), (1, 0), "a put's call");
        assert_eq!(run(Some(of(GONE, 0)), false), (2, 0), "of a link that went");
        assert_eq!(run(Some(of(1, 2)), true), (3, 0), "a read's");
        let told = Cell::new(0);
        let tells = || {
            assert!(!table.goes_on(9), "told once it went");
            told.set(told.get() + 1);
        };
        let takes = table.takes_room(&tells);
        assert!(table.goes_on(9), "its room is taken");
        drop(takes);
        assert_eq!(told.get(), 1, "it found none, and says that it went");
        let takes = table.takes_room(&|| {});
        table.room_looked();
        drop(takes);
        assert!(table.goes_on(9), "and looked at");
        assert_eq!(run(None, false), (3, 0), "left to the read");
        assert!(table.goes_on(9), "not run yet");
        let behind = Cell::new(false);
        table.run(
            &|_, _| false,
            &|after| {
                behind.set(table.goes_on(9));
                PortCallbacks::run_after(after);
            },
            FacesAsked {
                looked: &|_| true,
                ask: &|_, _| unreachable!("no look is asked for"),
                leave: &|_, _| unreachable!("no link keeps a put"),
                went_on: &|| assert!(!table.goes_on(9), "told once it ran"),
            },
            &LinkAsk {
                over: &|_, _| unreachable!("no node stands for a link"),
                stands: &|_, _| true,
                asks: &|_| unreachable!("no node stands for a link"),
                lost: &|_, _, _| unreachable!("no node stands for a link"),
            },
            true,
        );
        assert_eq!((ended.get(), ran.get()), (3, 1), "looked at");
        assert!(behind.get(), "while it runs");
        assert_eq!(run(None, true), (3, 1), "once");

        for rid in 0..3 {
            assert_eq!(keep(&ends, of(1, rid)), Ok(true));
        }
        assert_eq!(keep(&room, ANOTHERS), Ok(false));
        drop(table);
        let all = 3 + MOST_QUERIES as u32;
        assert_eq!((ended.get(), ran.get()), (all, 2), "each as the table goes");
    }

    /// An answer that ends inside the run of a link's node is told by the call that has that run under
    /// way, though nothing waited as the call began: the call its end makes finds the turn taken. The
    /// CONTROL is that one. Turned red by a call that takes no more than waited as it began of what
    /// another left to it, which nobody runs then.
    #[cfg(wz_owes_answers)]
    #[test]
    fn an_end_inside_a_links_run_is_told_by_the_call_that_runs_it() {
        struct Program {
            table: *const Answered<PortCallbacks>,
            waits: AfterAnswer,
            told: Cell<u32>,
            told_inside: Cell<Option<u32>>,
        }
        const ROW: QueryRow = QueryRow {
            generation: 1,
            rid: 7,
        };
        unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
            // SAFETY: the counter of the program below, which outlives the table.
            let told = unsafe { &*context.cast::<Cell<u32>>() };
            told.set(told.get() + 1);
        }
        unsafe extern "C" fn an_answer_ends(context: *mut core::ffi::c_void) {
            // SAFETY: the program below, which outlives the table, as its node does.
            let program = unsafe { &*context.cast::<Program>() };
            if program.told_inside.get().is_some() {
                return;
            }
            // SAFETY: the table stands while a run of its is under way.
            let table = unsafe { &*program.table };
            // SAFETY: the node outlives the table.
            let kept = unsafe { table.keep(NonNull::from(&program.waits), ROW, |_| true) };
            assert_eq!(kept, Ok(true));
            run(table);
            program.told_inside.set(Some(program.told.get()));
        }
        fn run(table: &Answered<PortCallbacks>) {
            table.run(
                &|asks, row| asks != OverAsk::Room && row == ROW,
                &PortCallbacks::run_after,
                FacesAsked {
                    looked: &|_| true,
                    ask: &|_, _| {},
                    leave: &|_, _| unreachable!("no link keeps a put"),
                    went_on: &|| {},
                },
                &LinkAsk {
                    over: &|_, _| false,
                    stands: &|_, _| true,
                    asks: &|_| false,
                    lost: &|_, _, _| {},
                },
                true,
            );
        }
        let place = Box::into_raw(Box::new(
            core::mem::MaybeUninit::<Answered<PortCallbacks>>::uninit(),
        ));
        let place = place.cast::<Answered<PortCallbacks>>();
        // SAFETY: the box's memory is a table's, and stays where it is until the box is dropped.
        let table = unsafe {
            Answered::init_at(NonNull::new_unchecked(place), UnmadeRows::for_a_test(0xa5));
            Box::from_raw(place)
        };
        let mut program = Program {
            table: core::ptr::from_ref(&*table),
            waits: AfterAnswer::new(count, core::ptr::null_mut()),
            told: Cell::new(0),
            told_inside: Cell::new(None),
        };
        let told = core::ptr::from_ref(&program.told).cast_mut().cast();
        program.waits = AfterAnswer::new(count, told).putting();
        let context = core::ptr::from_ref(&program).cast_mut().cast();
        let link = AfterLink::new(an_answer_ends, context, wz_capi_port::Awaited::Over);
        link.pass_from(1);
        let of = LinkOf {
            generation: 1,
            rid: 3,
            place: 0,
            filter: 9,
        };
        // SAFETY: the node outlives the table, and runs on this thread alone.
        let kept = unsafe { table.keep_link(NonNull::from(&link), of, || true) };
        assert_eq!(kept, Ok(()));
        assert_eq!(table.run_again(NonNull::from(&link)), Ok(()));
        run(&table);
        assert_eq!(program.told_inside.get(), Some(0), "CONTROL: left");
        assert_eq!(program.told.get(), 1, "told by the call that had the turn");
        drop(table);
    }

    /// An answer ends on one thread beside another's run of the node that stands for a link, every
    /// schedule of the two run by the model checker: the node that waits for its end is told, once,
    /// by the last of the two calls to come back. The CONTROL is that some schedule had it run by the
    /// thread that did not end it. Turned red by a call that found the turn taken and left a node to one
    /// that began before that waited and passes it over, which nobody runs then.
    #[cfg(all(wz_owes_answers, feature = "threads", feature = "model"))]
    #[test]
    fn an_end_beside_another_threads_run_is_told() {
        use core::sync::atomic::AtomicBool as Seen;
        use std::sync::Arc;
        use wz_host_sync::model::{check, scope};

        struct Nodes {
            waits: AfterAnswer,
            stands: AfterLink,
        }
        // SAFETY: the nodes are the table's, which reads and writes them under its lock.
        unsafe impl Sync for Nodes {}
        impl Nodes {
            fn waiting(&self) -> NonNull<AfterAnswer> {
                NonNull::from(&self.waits)
            }
        }
        unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
            // SAFETY: the word below, which outlives the table.
            let by = unsafe { &*context.cast::<AtomicUsize>() };
            let was = by.swap(this_thread(), Ordering::SeqCst);
            assert_eq!(was, 0, "the end is told once");
        }
        unsafe extern "C" fn nothing(_: *mut core::ffi::c_void) {}

        const ROW: QueryRow = QueryRow {
            generation: 1,
            rid: 7,
        };
        let by_the_other = Arc::new(Seen::new(false));
        let seen = Arc::clone(&by_the_other);
        check(move || {
            let (by, ended) = (AtomicUsize::new(0), AtomicBool::new(false));
            let nodes = Nodes {
                waits: AfterAnswer::new(count, core::ptr::from_ref(&by).cast_mut().cast())
                    .putting(),
                stands: AfterLink::new(nothing, core::ptr::null_mut(), wz_capi_port::Awaited::Over),
            };
            let place = Box::into_raw(Box::new(
                core::mem::MaybeUninit::<Answered<PortCallbacks>>::uninit(),
            ));
            let place = place.cast::<Answered<PortCallbacks>>();
            // SAFETY: the box's memory is a table's, and stays where it is until the box is dropped.
            let table = unsafe {
                Answered::init_at(NonNull::new_unchecked(place), UnmadeRows::for_a_test(0xa5));
                Box::from_raw(place)
            };
            nodes.stands.pass_from(1);
            let of = LinkOf {
                generation: 1,
                rid: 3,
                place: 0,
                filter: 9,
            };
            // SAFETY: the nodes outlive the table.
            let kept = unsafe { table.keep_link(NonNull::from(&nodes.stands), of, || true) };
            assert_eq!(kept, Ok(()));
            assert_eq!(table.run_again(NonNull::from(&nodes.stands)), Ok(()));
            let run = || {
                table.run(
                    &|asks, row| {
                        asks != OverAsk::Room && row == ROW && ended.load(Ordering::SeqCst)
                    },
                    &PortCallbacks::run_after,
                    FacesAsked {
                        looked: &|_| true,
                        ask: &|_, _| {},
                        leave: &|_, _| unreachable!("no link keeps a put"),
                        went_on: &|| {},
                    },
                    &LinkAsk {
                        over: &|_, _| false,
                        stands: &|_, _| true,
                        asks: &|_| false,
                        lost: &|_, _, _| {},
                    },
                    true,
                )
            };
            let ends = scope(|threads| {
                let ends = threads.spawn(|| {
                    // SAFETY: the node outlives the table, which this scope does not.
                    let kept = unsafe { table.keep(nodes.waiting(), ROW, |_| true) };
                    assert_eq!(kept, Ok(true));
                    ended.store(true, Ordering::SeqCst);
                    run();
                    this_thread()
                });
                run();
                ends.join()
            });
            let by = by.load(Ordering::SeqCst);
            assert_ne!(by, 0, "the end is told to nobody");
            if by != ends {
                seen.store(true, Ordering::Relaxed);
            }
        });
        assert!(by_the_other.load(Ordering::Relaxed), "CONTROL");
    }
}
