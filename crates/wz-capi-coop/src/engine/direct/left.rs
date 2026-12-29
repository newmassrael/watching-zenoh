// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The answers a link's read leaves where the link holds them. The calls of one get never overlap, so
//! what a second link brings while one runs waits for its end in the session's hold of replies. Where
//! that has no room for one more, the read of the link that brought it stops before it, and its thread
//! goes on to the other links: a callback slower than the links holds back the peers that answer it,
//! by their own streams, and nothing of theirs is lost. The end of the call, or of the get, has the
//! links left read on (docs/design/reader-stops-for-room.md).
//!
//! What an answer is handed or kept by is taken in the hold that asks for it, before the answer is
//! read, counted or admitted, and held till it is handed (`FaceRecords::taken`): the call of its get,
//! or a place to wait in. So no answer of another link comes between.
//!
//! A Declare is left the same way where the declaration watches' room has no place for what it tells
//! them, a call of one of them running on another thread, and read on once that call ended
//! (`DirectSink::leaves_declare`).
//!
//! What waited is handed one reply at a time, its room given to one of the links left after each, by a
//! thread that holds the read of no link: the one whose step found that something waits, once the
//! step let go of its link (`Session::hand_waited`), whose links another thread reads meanwhile.

use core::hint::cold_path;
use core::sync::atomic::Ordering;

#[cfg(wz_leaves_declares)]
use wz_session_core::network_message::declares;
use wz_session_core::network_message::{answered_by, Answered};
use wz_session_core::session_tables::{AnswerPlace, GetKind, Reserved};

use super::super::get::GetCall;
use super::super::CallEnd;
use super::*;

/// How long a step of a link may have taken once a call of a get it made returns, for the step to go
/// on: past it the step ends there, so the other links the thread reads each wait for one such call and
/// not for those of a batch, however the replies lie in their frames.
#[cfg(any(feature = "listen", feature = "group"))]
const CALLS_US: u64 = 10_000;

/// What a step of a link does of the answers it reads, beside the link's records: kept from one unit
/// of its input to the next, and let go of as it ends (`Session::answers_ended`).
pub(super) struct StepAnswers<Abi: EngineCallbacks> {
    /// What the answer read next is handed or kept by (`DirectSink::leaves_behind`).
    pub(super) taken: Option<registry::Reserved<Abi>>,
    /// Whether that is the call of its get.
    calls: bool,
    /// Whether the step reads no more, of any kind: a call it made is over for which something waits,
    /// which is handed before what the link brings next, or which took long (`CALLS_US`).
    pub(super) ends_step: bool,
    /// Whether the step left an answer, the link marked.
    left: bool,
}

impl<Abi: EngineCallbacks> StepAnswers<Abi> {
    pub(super) const NONE: Self = Self {
        taken: None,
        calls: false,
        ends_step: false,
        left: false,
    };
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    DirectSink<'_, L, C, Abi>
{
    /// Whether the answer that begins with `head`, of at most `wire` bytes, is left where the link
    /// holds it. None is, nor is anything asked, while every get of the session's was asked of one place
    /// alone: the answers of one link come one after the other. A group's read never stops: its
    /// members' answers wait in the session's hold or are told lost.
    #[inline(always)]
    pub(super) fn leaves_behind(&mut self, head: &[u8], wire: usize) -> bool {
        if !self.engine.answers_meet.load(Ordering::Acquire) {
            return false;
        }
        #[cfg(feature = "group")]
        if self.group.is_some() {
            return false;
        }
        self.take_for_answer(head, wire)
    }

    /// Take, under the session's lock, what the answer that begins with `head` is handed or kept by
    /// (`SessionTables::place_answer`): held with the read's records till the answer is handed, or none,
    /// and the link marked. One is left as well where what waited is about to be handed: its link is
    /// let go of at once, and read on once that is made.
    #[inline(never)]
    fn take_for_answer(&mut self, head: &[u8], wire: usize) -> bool {
        // One taken for an answer that was dropped before it was read is not written over: a call no one
        // ends would have its get stand past its time.
        self.let_go_answer();
        let Some((answered, named)) = answered_by(head) else {
            return false;
        };
        let engine = self.engine;
        let row = self.turned_row();
        let at = self.records.face.at();
        let mut own;
        let state = match self.held.as_mut() {
            Some(held) => &mut held.0,
            None => {
                own = engine.live();
                match own.as_mut() {
                    Some(held) => &mut held.0,
                    None => return false,
                }
            }
        };
        // A key said by a declared one's id is longer written out than on the wire.
        let key = if named {
            let longest = state.engine.limits.max_keyexpr_bytes().most();
            // A session that states no bound keeps the reply where its key fits beside the rest of it.
            longest.unwrap_or(0)
        } else {
            0
        };
        let tables = tables_mut(&mut state.app);
        let (get, answers) = match answered {
            Answered::Request(rid) => (
                wz_session_core::session_tables::get_of_request(rid),
                GetKind::Query,
            ),
            #[cfg(feature = "liveliness-get")]
            Answered::Interest(id) => (
                registry::snapshot_asked_of(tables, id, at),
                GetKind::Snapshot,
            ),
            #[cfg(not(feature = "liveliness-get"))]
            Answered::Interest(_) => return false,
        };
        let Some(get) = get else {
            return false;
        };
        let full = engine.waits_owed.load(Ordering::Acquire)
            || match tables.place_answer(get, answers, at, wire.saturating_add(key)) {
                AnswerPlace::Unneeded => false,
                AnswerPlace::Taken(taken) => {
                    let answers = &mut *self.records.answers;
                    answers.calls = matches!(taken, Reserved::Call(_));
                    answers.taken = Some(taken);
                    false
                }
                AnswerPlace::Full => true,
            };
        if full {
            cold_path();
            self.records.answers.left = true;
            row.words.owes.leave_answer();
            engine.links_left.store(true, Ordering::Release);
            #[cfg(test)]
            engine.takes.answers_left.fetch_add(1, Ordering::Relaxed);
        }
        full
    }

    /// Whether the message that begins with `head` is a Declare left where the link holds it: a watch
    /// is declared, and the room of the watches has no place for one event more. A call of a watch
    /// runs on another thread, or below on this one's stack, and what other links' reads told since
    /// waits behind it. No key is read for it, so a Declare that reaches no watch is left too.
    #[cfg(wz_leaves_declares)]
    #[inline(always)]
    pub(super) fn leaves_declare(&mut self, head: &[u8]) -> bool {
        declares(head) && self.engine.decl_watches.watched() && self.left_for_watches()
    }

    /// [`Self::leaves_declare`] where a watch is declared. The hold the room is asked under is kept for
    /// the Declare's own dispatch, which takes it over (`Self::take_session`), so no other link's event
    /// comes between the answer and this one's. What a group's member declares is told no watch.
    #[cfg(wz_leaves_declares)]
    #[inline(never)]
    fn left_for_watches(&mut self) -> bool {
        #[cfg(feature = "group")]
        if self.group.is_some() {
            return false;
        }
        self.let_go_answer();
        if self.held.is_none() {
            let Some(held) = self.engine.live() else {
                return false;
            };
            self.held = Some(held.into_guard());
            self.quiet = true;
        }
        let engine = self.engine;
        if engine.decl_watches.has_place() {
            return false;
        }
        let owes = &self.turned_row().words.owes;
        owes.leave_answer();
        if !engine.decl_watches.leave_link() {
            owes.take_behind();
            return false;
        }
        self.records.answers.left = true;
        #[cfg(test)]
        engine.takes.declares_left.fetch_add(1, Ordering::Relaxed);
        #[cfg(not(wz_one_lock))]
        self.let_go();
        true
    }

    /// Let go of what was taken for an answer and not used, with the session's lock let go of first.
    #[inline(always)]
    pub(super) fn let_go_answer(&mut self) {
        if self.records.answers.taken.is_some() {
            cold_path();
            self.let_go();
            self.engine.let_go_unused(&mut self.records.answers.taken);
            #[cfg(wz_one_lock)]
            self.take_again();
        }
    }

    /// The answer read last, a Response or a Declare made for an Interest, was handed; or it needed
    /// nothing of what was taken for it, as the Final of a snapshot and one its get refused, which is let
    /// go of here. After a call, the step is judged ([`StepAnswers::ends_step`]).
    #[inline(always)]
    pub(super) fn answer_handed(&mut self) {
        self.let_go_answer();
        if self.records.answers.calls {
            self.answer_called();
        }
    }

    #[inline(never)]
    fn answer_called(&mut self) {
        let engine = self.engine;
        let answers = &mut *self.records.answers;
        answers.calls = false;
        answers.ends_step |= engine.waits_owed.load(Ordering::Acquire);
        // The dial role's one link has no other beside it to wait for its step.
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            answers.ends_step |= engine.due.now_us().saturating_sub(self.read_us) >= CALLS_US;
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Note, under the hold `core` that begins a get and before anyone is asked, that its answers may
    /// meet: it is asked of more than one link, or `beside_link`, of what the session itself holds.
    /// Every answer to a session that asked one so takes what it is handed or kept by
    /// (`DirectSink::leaves_behind`), from there on.
    #[inline(always)]
    pub(in crate::engine) fn note_answerers(
        &self,
        core: &EngineState<L, C, Abi>,
        beside_link: bool,
    ) {
        if beside_link || Self::links_up_in(core) > 1 {
            self.answers_meet.store(true, Ordering::Release);
        }
    }

    /// Have each link whose read left an answer read on from it: a get is over, or nothing waits any
    /// more. Made with nothing of the session held, after the hold that made the answer's wait over.
    #[inline(always)]
    pub(in crate::engine) fn read_left_links(&self) {
        if self.links_left.load(Ordering::Acquire) {
            cold_path();
            self.read_each_left();
        }
    }

    #[inline(never)]
    fn read_each_left(&self) {
        // Cleared before the marks are read: a link left past this sets it again.
        self.links_left.swap(false, Ordering::AcqRel);
        for face in self.link_faces() {
            if face.words.owes.take_behind() {
                self.wake_face(face);
            }
        }
    }

    /// Have each link whose read left a Declare read on from it: a call of a declaration watch ended,
    /// which frees a place of their room. The links left behind a get are asked again too, and left
    /// again where their answer still has no place.
    #[cfg(wz_leaves_declares)]
    #[inline(always)]
    pub(in crate::engine) fn read_left_declares(&self) {
        if self.decl_watches.take_links_left() {
            cold_path();
            self.read_each_left();
        }
    }

    /// Have one link whose read left an answer read on from it, the next after the one the last room
    /// went to: a reply that waited was handed and left its room. So peers that answer faster than the
    /// callback takes are read in turn, and none waits for another's last answer. One whose link is
    /// over reads none, and the room goes to the one after it.
    #[inline(always)]
    pub(in crate::engine) fn read_next_left(&self) {
        if self.links_left.load(Ordering::Acquire) {
            cold_path();
            self.read_one_left();
        }
    }

    #[inline(never)]
    fn read_one_left(&self) {
        let last = self.left_last.load(Ordering::Relaxed);
        let after = self.link_faces().filter(|face| face.at() > last);
        let from_first = self.link_faces().filter(|face| face.at() <= last);
        for face in after.chain(from_first) {
            if face.words.owes.take_behind() {
                self.left_last.store(face.at(), Ordering::Relaxed);
                self.wake_face(face);
                if !face.words.owes.word().link_over() {
                    return;
                }
            }
        }
        self.read_each_left();
    }

    /// The rows whose links' reads may leave an answer.
    #[inline(always)]
    fn link_faces(&self) -> impl Iterator<Item = &DirectFace<L, C, Abi>> {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct.walked()
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            core::iter::once(self.direct.dial())
        }
    }

    /// How many links' reads left an answer that waits still.
    // Read by the listening tests and the model's alone, which this names.
    #[cfg(all(
        test,
        feature = "std",
        any(
            all(wz_leaders, feature = "read-team", wz_host_listen_tests),
            all(feature = "model", feature = "local-queryable")
        )
    ))]
    pub(crate) fn links_behind(&self) -> usize {
        self.link_faces()
            .filter(|face| face.words.owes.word().behind())
            .count()
    }

    /// Let go of what a read took for an answer it handed to no get.
    #[inline(always)]
    pub(in crate::engine) fn let_go_unused(&self, taken: &mut Option<registry::Reserved<Abi>>) {
        if let Some(taken) = taken.take() {
            self.let_go_taken(taken);
        }
    }

    #[inline(never)]
    fn let_go_taken(&self, taken: registry::Reserved<Abi>) {
        match taken {
            Reserved::Call(call) => self.link_call_ended(GetCall::<Abi>::new(call).end()),
            Reserved::Place(place) => {
                // A session released has no hold left to give it back to.
                if let Some(mut core) = self.unreleased() {
                    tables_mut(&mut core.0.app).let_go_place(place);
                }
            }
        }
    }

    /// End a call of a get that a link's read began, its step still holding the link: where something
    /// waits for the call's end, it is handed once the step let go of the link (`Self::hand_waited`).
    pub(in crate::engine) fn link_call_ended(&self, end: CallEnd) {
        #[cfg(wz_leaders)]
        if matches!(end, CallEnd::Again) && !self.sole_reader {
            cold_path();
            self.waits_owed.store(true, Ordering::Release);
            return;
        }
        self.get_call_ended(end);
    }

    /// Hand what waited for the calls the step just made, the step's links let go of
    /// (`Self::link_call_ended`): by an owner of the pool where the step was the seat's, which makes no
    /// call that may stand.
    #[cfg(wz_leaders)]
    #[inline(always)]
    pub(super) fn hand_waited(&self) {
        if self.waits_owed.load(Ordering::Acquire) {
            cold_path();
            #[cfg(wz_owners)]
            if self.give_calls(SeatCalls {
                gets_ended: true,
                ..SeatCalls::default()
            }) {
                return;
            }
            self.waits_owed.store(false, Ordering::Release);
            self.hand_what_waited();
        }
    }

    /// Leave what waits still for the calls of the gets owed to the pool (`OwnerPool::owe`), from an
    /// owner in a turn of the session whose calls took long since `began_us` (`CALLS_US`): whether it
    /// was left. The answers read meanwhile are left behind
    /// it, as those read while a step's call is owed what waited.
    #[cfg(wz_owners)]
    pub(in crate::engine) fn owe_waiting(&self, began_us: u64) -> bool {
        let long = self.owners_now_us().saturating_sub(began_us) >= CALLS_US;
        if !long || !self.owner_turns_here() {
            return false;
        }
        self.waits_owed.store(true, Ordering::Release);
        self.owe_to_pool(SeatCalls {
            gets_ended: true,
            ..SeatCalls::default()
        })
    }

    /// The step that read `read`'s link is over: what it took for an answer it did not hand is let go
    /// of. Whether it left one.
    #[inline(always)]
    pub(super) fn answers_ended(&self, read: &mut RowRead<L, C, Abi>) -> bool {
        let RowRecords::Link(records) = read.beside_mut() else {
            return false;
        };
        let answers = &mut records.answers;
        self.let_go_unused(&mut answers.taken);
        answers.ends_step = false;
        core::mem::take(&mut answers.left)
    }

    /// Have `face` read at once where its step left an answer that was told to be read on while the
    /// step said when the row is due next: one told before that has its due written over.
    #[cold]
    pub(super) fn left_meanwhile(&self, face: &DirectFace<L, C, Abi>) {
        if !face.words.owes.still_behind() {
            self.wake_face(face);
        }
    }
}
