// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The answers a link's read leaves where the link holds them. The calls of one get never overlap, so
//! what a second link brings while one runs waits for its end in the session's hold of replies. Where
//! that has no room for one more, the read of the link that brought it stops before it, and its thread
//! goes on to the other links: a callback slower than the links holds back the peers that answer it,
//! by their own streams, and nothing of theirs is lost. The links left stand in one line
//! (`wz_session_core::answer_line`): what comes free, a place or the call of a get, is the link's that
//! waited longest for it, which is told and read on from the answer it left
//! (`Session::tell_line`; docs/design/reader-stops-for-room.md).
//!
//! What an answer is handed or kept by is taken in the hold that asks for it, before the answer is
//! read, counted or admitted, and held till it is handed (`FaceRecords::taken`): the call of its get,
//! or a place to wait in. So no answer of another link comes between.
//!
//! A Declare is left the same way where the declaration watches' room has no place for what it tells
//! them, a call of one of them running on another thread, and read on once that call ended, in its
//! link's turn of the same line (`DirectSink::leaves_declare`).
//!
//! What waited is handed one reply at a time, its room given to the line after each, by a thread that holds the read of no link: the one whose step found that something waits, once the
//! step let go of its link (`Session::hand_waited`), whose links another thread reads meanwhile.

use core::hint::cold_path;
use core::sync::atomic::Ordering;

use wz_session_core::answer_line::{self, Has, LinePlace, Turn, Waited};
#[cfg(wz_leaves_declares)]
use wz_session_core::network_message::declares;
use wz_session_core::network_message::{answered_by, Answered};
use wz_session_core::session_tables::{AnswerPlace, GetKind, Reserved};

use super::super::get::GetCall;
use super::super::CallEnd;
use super::*;

/// What a step of a link does of the answers it reads, beside the link's records: kept from one unit
/// of its input to the next, and let go of as it ends (`Session::answers_ended`).
pub(super) struct StepAnswers<Abi: EngineCallbacks> {
    /// What the answer read next is handed or kept by (`DirectSink::leaves_behind`).
    pub(super) taken: Option<registry::Reserved<Abi>>,
    /// Whether that is the call of its get.
    calls: bool,
    /// Whether the step left an answer, the link marked.
    left: bool,
}

impl<Abi: EngineCallbacks> StepAnswers<Abi> {
    pub(super) const NONE: Self = Self {
        taken: None,
        calls: false,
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

    /// Take, under the session's lock, what the answer that begins with `head` is handed or kept by in
    /// its link's turn (`SessionTables::place_answer`): held with the read's records till the answer is
    /// handed, or none, and the link marked and in line. The turn is spent here, by the take: the next
    /// answer of the link asks behind every link that waits by then.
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
        let place = &row.words.line;
        let lined = engine.links_left.load(Ordering::Relaxed);
        let asked = if lined {
            tables.get_of_answer(get)
        } else {
            None
        };
        let turn = asked.map_or(Turn::ALONE, |get| {
            answer_line::turn(engine.line(), place, Waited::answer_of(get))
        });
        match tables.place_answer(get, answers, at, wire.saturating_add(key), turn) {
            AnswerPlace::Unneeded => {}
            AnswerPlace::Taken(taken) => {
                let answers = &mut *self.records.answers;
                answers.calls = matches!(taken, Reserved::Call(_));
                answers.taken = Some(taken);
            }
            AnswerPlace::Full => {
                cold_path();
                if let Some(get) = tables.get_of_answer(get) {
                    engine.stand_in_line(row, Waited::answer_of(get));
                }
                self.records.answers.left = true;
                #[cfg(test)]
                engine.takes.answers_left.fetch_add(1, Ordering::Relaxed);
                return true;
            }
        }
        if lined {
            engine.leave_line(state, row);
        }
        false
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
        let (engine, row) = (self.engine, self.turned_row());
        let Some(held) = self.held.as_mut() else {
            return false;
        };
        let lined = engine.links_left.load(Ordering::Relaxed);
        let first = !lined
            || answer_line::turn(engine.line(), &row.words.line, Waited::WATCHES).first_of_its;
        if first && engine.decl_watches.has_place() {
            if lined {
                engine.leave_line(&mut held.0, row);
            }
            return false;
        }
        engine.stand_in_line(row, Waited::WATCHES);
        if !engine.decl_watches.leave_link() && first {
            row.words.owes.take_behind();
            engine.leave_line(&mut held.0, row);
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
    /// go of here. A call for which something waits ends the step ([`StepCalls`]): that is handed before
    /// what the link brings next.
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
        if engine.waits_owed.load(Ordering::Acquire) {
            self.calls.end();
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

    /// The places the session's links have in its line, read and written under its lock.
    fn line(&self) -> impl Iterator<Item = &LinePlace> {
        self.link_faces().map(|face| &face.words.line)
    }

    /// Have the link of `face` wait for `waited` in the session's line, by its read and under the
    /// session's lock: marked, so it is read no further until it is told (`Self::tell_line`).
    fn stand_in_line(&self, face: &DirectFace<L, C, Abi>, waited: Waited) {
        answer_line::join(self.line(), &face.words.line, waited);
        face.words.owes.leave_answer();
        self.links_left.store(true, Ordering::Release);
    }

    /// Have the link of `face` wait in the line no more, under the session's lock `core` holds: it took
    /// what it waited for, needs it no more, or is over. Those behind it are told.
    pub(in crate::engine) fn leave_line(
        &self,
        core: &mut EngineState<L, C, Abi>,
        face: &DirectFace<L, C, Abi>,
    ) {
        // A session released has no room left to tell of.
        if answer_line::leave(self.line(), &face.words.line) && !core.engine.released {
            self.tell_line(core);
        }
    }

    /// The step that read `face`'s link found it over, nothing of the session held: it asks for nothing
    /// more, and those behind it wait for no look at its end.
    #[cold]
    pub(super) fn leave_line_over(&self, face: &DirectFace<L, C, Abi>) {
        if face.words.line.waited().is_some() {
            if let Some(mut core) = self.unreleased() {
                self.leave_line(&mut core.0, face);
            }
        }
    }

    /// Have each link in line whose turn may have come read on from what it left, under the session's
    /// lock `core` holds (`answer_line::told`). Run by whoever frees what the line waits for, a place, the
    /// call of a get or the watches' room, by each end of a get, and by each link that leaves the line.
    /// One that was told already is not told again: it stands where it stood, and asks under this lock.
    #[inline(always)]
    pub(in crate::engine) fn tell_line(&self, core: &mut EngineState<L, C, Abi>) {
        if self.links_left.load(Ordering::Relaxed) {
            cold_path();
            self.tell_those_in_line(core);
        }
    }

    #[inline(never)]
    fn tell_those_in_line(&self, core: &mut EngineState<L, C, Abi>) {
        let mut lined = false;
        for face in self.link_faces() {
            let place = &face.words.line;
            let Some(waited) = place.waited() else {
                continue;
            };
            lined = true;
            if !face.words.owes.word().behind() {
                continue;
            }
            let has = match waited.row() {
                Some(get) => tables_mut(&mut core.app).left_answer_has(get, face.at()),
                // One that finds the room full again is noted anew, as the caller of the call that frees a
                // place took the note this telling came by (`Self::read_left_declares`).
                #[cfg(wz_leaves_declares)]
                None if self.decl_watches.has_place() || !self.decl_watches.leave_link() => {
                    Has::Free
                }
                None => Has::Busy,
            };
            if answer_line::told(self.line(), place, has) && face.words.owes.take_behind() {
                self.wake_face(face);
            }
        }
        self.links_left.store(lined, Ordering::Release);
    }

    /// [`Self::tell_line`] with nothing of the session held: after room was given back with no lock, or
    /// a get ended whose row a call of it still holds.
    #[inline(always)]
    pub(in crate::engine) fn tell_left(&self) {
        if self.links_left.load(Ordering::Acquire) {
            cold_path();
            self.tell_left_held();
        }
    }

    #[inline(never)]
    fn tell_left_held(&self) {
        if let Some(mut core) = self.unreleased() {
            self.tell_line(&mut core.0);
        }
    }

    /// Tell the line that a call of a declaration watch ended, which frees a place of their room, where
    /// a link's read left a Declare.
    #[cfg(wz_leaves_declares)]
    #[inline(always)]
    pub(in crate::engine) fn read_left_declares(&self) {
        if self.decl_watches.take_links_left() {
            cold_path();
            self.tell_left();
        }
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
            Reserved::Place(_) => {
                // A session released has no hold left to give it back to.
                if let Some(mut core) = self.unreleased() {
                    self.let_go_unplaced(&mut core.0, &mut Some(taken));
                }
            }
        }
    }

    /// Let go of the place `taken` holds, whose answer waits in none, under the session's lock `core`
    /// holds, and tell the line. A call is left: it is ended with nothing held.
    #[inline(always)]
    pub(in crate::engine) fn let_go_unplaced(
        &self,
        core: &mut EngineState<L, C, Abi>,
        taken: &mut Option<registry::Reserved<Abi>>,
    ) {
        if matches!(taken, Some(Reserved::Place(_))) {
            cold_path();
            if let Some(Reserved::Place(place)) = taken.take() {
                tables_mut(&mut core.app).let_go_place(place);
                self.tell_line(core);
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
    /// call that may stand. Whether anything waited.
    #[cfg(wz_leaders)]
    #[inline(always)]
    pub(super) fn hand_waited(&self) -> bool {
        let owed = self.waits_owed.load(Ordering::Acquire);
        if owed {
            cold_path();
            #[cfg(wz_owners)]
            if self.give_calls(SeatCalls {
                gets_ended: true,
                ..SeatCalls::default()
            }) {
                return owed;
            }
            self.waits_owed.store(false, Ordering::Release);
            self.hand_what_waited();
        }
        owed
    }

    /// Leave what waits still for the calls of the gets owed to the pool (`OwnerPool::owe`), from an
    /// owner in a turn of the session whose calls took long since `began_us` (`CALLS_US`): whether it
    /// was left. The answers read meanwhile wait behind it, as far as there is room.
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
