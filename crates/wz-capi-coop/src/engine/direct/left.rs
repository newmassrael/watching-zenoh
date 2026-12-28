// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The answers a link's read leaves where the link holds them. The calls of one get never overlap, so
//! what a second link brings while one runs waits for its end in the session's hold of replies. Where
//! that has no room for one more, the read of the link that brought it stops before it, and its thread
//! goes on to the other links: a callback slower than the links holds back the peers that answer it,
//! by their own streams, and nothing of theirs is lost. The end of the call, or of the get, has the
//! links left read on (docs/design/reader-stops-for-room.md).
//!
//! The room is asked for before the answer is read, counted or admitted, and kept for it till it is
//! handed (`FaceRecords::place`), so no answer of another link takes it in between.

use core::hint::cold_path;
use core::sync::atomic::Ordering;

use wz_session_core::network_message::{answered_by, Answered};
use wz_session_core::reply_hold::HeldPlace;
use wz_session_core::session_tables::{AnswerPlace, GetKind};

use super::super::owed::Debts;
use super::super::registry;
use super::*;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    DirectSink<'_, L, C, Abi>
{
    /// Whether the answer that begins with `head`, of at most `wire` bytes, is left where the link
    /// holds it. None is while no callback runs and no reply waits: a call begun and not made yet, which
    /// is seen as neither, has the first reply that comes beside it wait with no place asked for. A
    /// group's read never stops: its members' answers wait in the session's hold or are told lost.
    #[inline(always)]
    pub(super) fn leaves_behind(&mut self, head: &[u8], wire: usize) -> bool {
        #[cfg(feature = "group")]
        if self.group.is_some() {
            return false;
        }
        if self.engine.deliveries.none_in_flight()
            && !self.engine.replies_wait.load(Ordering::Acquire)
        {
            return false;
        }
        cold_path();
        self.ask_place(head, wire)
    }

    /// Ask the session's tables for the place of the answer that begins with `head`
    /// (`SessionTables::place_answer`), under the session's lock: kept with the read's records till the
    /// answer is handed, or none, and the link marked.
    #[inline(never)]
    fn ask_place(&mut self, head: &[u8], wire: usize) -> bool {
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
        if let Some(unused) = self.records.place.take() {
            tables.let_go_place(unused);
        }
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
        match tables.place_answer(get, answers, at, wire.saturating_add(key)) {
            AnswerPlace::Unneeded => {
                // Left by a get that ended with replies that waited, which its end was handed.
                if engine.deliveries.none_in_flight() {
                    engine.replies_wait.store(false, Ordering::Release);
                }
                false
            }
            AnswerPlace::Taken(taken) => {
                *self.records.place = Some(taken);
                false
            }
            AnswerPlace::Full => {
                row.words.owes.leave_answer();
                engine.links_left.store(true, Ordering::Release);
                #[cfg(test)]
                engine.takes.answers_left.fetch_add(1, Ordering::Relaxed);
                true
            }
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Have each link whose read left an answer read on from it: a call of a get ended, what waited
    /// for it was taken, or a get is over. Made with nothing of the session held, after the hold that
    /// made the answer's wait over.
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
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn links_behind(&self) -> usize {
        self.link_faces()
            .filter(|face| face.words.owes.word().behind())
            .count()
    }

    /// Let go of the place a step of a read took for an answer it handed to no get.
    #[inline(always)]
    pub(super) fn let_go_unused<A>(&self, records: &mut FaceRecords<A, Abi>) {
        if let Some(place) = records.place.take() {
            cold_path();
            self.let_go_place(place);
        }
    }

    #[inline(never)]
    fn let_go_place(&self, place: HeldPlace) {
        // A session released has no hold left to give it back to.
        if let Some(mut core) = self.unreleased() {
            tables_mut(&mut core.0.app).let_go_place(place);
        }
    }

    /// Have `face` read at once where the answer its step left behind, as the word `debts` said, was
    /// told to read on while the step said when the row is due next.
    #[inline(always)]
    pub(super) fn left_meanwhile(&self, face: &DirectFace<L, C, Abi>, debts: Debts) {
        if debts.behind() {
            cold_path();
            if !face.words.owes.still_behind() {
                self.wake_face(face);
            }
        }
    }
}
