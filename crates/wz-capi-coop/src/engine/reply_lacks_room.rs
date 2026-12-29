// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A reply its link had no room for, and the session no place to hold (`owed`): waited with where it is
//! made, or refused to its maker (docs/design/reader-stops-for-room.md, section 6, "A reply longer than
//! the store").
//!
//! A callback of a query runs on the session's reader, which waits for no room: two sessions whose
//! readers wait on each other's would both stand. A reply made there waits all the same where another
//! thread reads every other link meanwhile, or the session has no other: the link it waits on is the
//! asker's own, whose peer reads the answer it asked for. Nothing of the session or of a face is held
//! while it waits, and a chain of it goes on from the fragment that found no room.
//!
//! A reply the program makes outside a callback waits as every send of that thread does. In a form that
//! writes no plan it is offered to its link in the take that decided it, so its wait is made here too.

use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::ClockSource;

use super::own_msg::AnswerReply;
#[cfg(wz_replies_wait)]
use super::{
    own_msg::OwnMsg,
    query::Answer,
    room_wait::{EachPass, SendWait},
    Again, DroppedOn,
};
use super::{CoopLinks, QueryPlace, Session};

/// What a reply that waits holds: the mark of the owner whose turn its callback runs in, so another
/// reads its other links meanwhile; none where the session has no other link, or its maker reads none.
#[cfg(wz_replies_wait)]
struct LeavesReads {
    #[cfg(wz_owners)]
    _mark: Option<super::owners::Blocked>,
}

impl<L, C, Abi> Session<L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// `reply`, which its link had no room for and the session no place to hold: written again as its
    /// link has room, where its maker may wait for it (`Self::reply_waits`), and else, or once that wait
    /// is spent, refused and counted. `place` and what it answers are those of
    /// `Self::write_at_query_place`.
    #[cold]
    #[inline(never)]
    pub(super) fn reply_lacks_room(
        &self,
        reply: &AnswerReply<'_, L, C, Abi>,
        place: &mut QueryPlace<'_, L, C, Abi>,
    ) -> Option<bool> {
        let answer = reply.answer;
        #[cfg(not(wz_replies_wait))]
        let (stale, _) = (Some(false), place);
        #[cfg(wz_replies_wait)]
        let mut stale = Some(false);
        #[cfg(wz_replies_wait)]
        if let Some(_reads) = self.reply_waits(answer) {
            let at = answer.at;
            // Where no other thread makes one go on, no other answer goes on while this one waits, and a
            // chain kept of one would hold it up: it gives way.
            let alone = !cfg!(feature = "threads") || self.reads_here();
            #[cfg(wz_answers_go_on)]
            if alone {
                use wz_session_core::tx_deadline::{answer_sender, names_an_answer};
                let mine = answer_sender(answer.rid);
                let held = self.answers_owed.first_at(at);
                let held = held.map(|of| answer_sender(of.rid()));
                let others = |kept| names_an_answer(kept) && kept != mine && Some(kept) != held;
                self.give_chain_on(answer.generation, &others, 0);
            }
            reply.waits.set(true);
            let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
                // The room the link makes is that of what goes ahead of this one in its line: another's
                // send, or the answers held for the link before it.
                #[cfg(wz_replies_in_line)]
                {
                    let keeps = || {
                        let sender = reply.sender();
                        sender.is_some_and(|sender| self.keeps_chain_at(at, sender))
                    };
                    if self.passes_over_owing(at, again, || self.face_owes(at), keeps) {
                        no_room.insert(at);
                        return;
                    }
                }
                #[cfg(not(wz_replies_in_line))]
                let _ = again;
                reply.went.set(None);
                reply.lacks.set(false);
                reply.spent.set(spent);
                stale = self.write_at_query_place(answer.generation, &OwnMsg::Reply(reply), place);
                if stale == Some(false) && reply.lacked() {
                    no_room.insert(at);
                }
            };
            let mut no_room = DroppedOn::none(0);
            no_room.insert(at);
            self.until_room(
                0,
                &SendWait::past_the_store().of_a_late_answer(!self.reads_here()),
                ((), no_room),
                EachPass::new(&mut pass),
                |(), _| (),
            );
            // No other thread read the link meanwhile, a read its peer may have waited for as long.
            if alone {
                self.owed_waits_anew(at);
            }
        }
        if stale != Some(false) || !reply.lacked() {
            return stale;
        }
        self.answers_owed.count_unheld();
        // Whether its maker comes back with it is said by its ask for the room alone
        // (`Self::answer_comes_back`).
        #[cfg(wz_answers_go_on)]
        {
            use wz_session_core::tx_deadline::{answer_sender, refused_answer};
            let name = answer_sender(answer.rid);
            let mine = |kept| kept == name;
            self.give_chain_on(answer.generation, &mine, refused_answer(answer.rid));
        }
        #[cfg(not(any(wz_answers_go_on, wz_replies_wait)))]
        let _ = answer;
        stale
    }

    /// Whether the maker of a reply of `answer` waits for its link's room: a thread of the program's
    /// outside every callback, as each send of its own waits, and the session's reader in the callback
    /// of the query, on a link its peer still takes bytes from, where the wait leaves every other link
    /// read. No reply is waited with whose maker goes on from it (`ReplyFrom::goes_on`), nor on the
    /// reader one of a link a node of the program stands for, whose run comes back with it.
    #[cfg(wz_replies_wait)]
    fn reply_waits(&self, answer: &Answer) -> Option<LeavesReads> {
        if self.program_drives() || self.comes_back() {
            return None;
        }
        #[cfg(feature = "replay-cache")]
        if answer.goes_on {
            return None;
        }
        // Nor on a link that is gone, whose place lends none.
        let rests = self.peer_rests(answer.at)?;
        if !self.reads_here() {
            return Some(LeavesReads {
                #[cfg(wz_owners)]
                _mark: None,
            });
        }
        if !answer.in_call {
            return None;
        }
        #[cfg(feature = "replay-cache")]
        if self.answered.stands_at(answer.at, answer.generation) {
            return None;
        }
        // Nor on a link whose peer rests.
        if rests {
            return None;
        }
        self.leaves_reads()
    }

    /// Have the calling thread, the session's reader in a callback, wait with no link of the session
    /// unread but the one the callback answers: `None` where the wait would leave another so.
    #[cfg(wz_replies_wait)]
    fn leaves_reads(&self) -> Option<LeavesReads> {
        #[cfg(wz_owners)]
        {
            use super::owners::Marking;
            match self.pool().mark_here() {
                Marking::Marked(mark) => return Some(LeavesReads { _mark: Some(mark) }),
                Marking::MarkedAlready => return Some(LeavesReads { _mark: None }),
                Marking::LastOwner | Marking::LastBuffer => return None,
                Marking::NoOwner => {}
            }
        }
        let core = self.live()?;
        let placed = wz_runtime_coop::faces::FacePlaces::placed(&core.0.faces);
        let wired = placed
            .filter(|(_, place)| wz_runtime_coop::faces::LinkWire::wire(&place.link).is_some());
        let links = wired.count();
        #[cfg(feature = "group")]
        let links = links.saturating_add(super::groups_up(&core.0.faces));
        (links == 1).then_some(LeavesReads {
            #[cfg(wz_owners)]
            _mark: None,
        })
    }
}
