// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A reply its link had no room for, and the session no place to hold (`owed`): waited with where it is
//! made, or refused to its maker (docs/design/reader-stops-for-room.md, section 6, "A reply longer than
//! the store").
//!
//! A callback of a query runs on the session's reader, whose links would go unread while it waits, and
//! two sessions whose readers wait on each other's would both stand. So a reply made there reads while it
//! waits: the asker's own link always, and every other link and group no thread is left to read. What it
//! reads it hands to nobody, as a callback is the program's and the program is inside one: it lies in each
//! link's buffer, and past that in the session's store, in its order, for the turn that comes once the
//! callback returned. Nothing of the session or
//! of a face is held while it waits, and a chain of it goes on from the fragment that found no room.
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
/// takes its other links meanwhile; none where no owner's turn runs it.
#[cfg(wz_replies_wait)]
struct LeavesReads {
    #[cfg(wz_owners)]
    _mark: Option<super::owners::Blocked>,
}

/// Whether a reply of `answer` may be dropped for want of room by the `queue` of its link: its congestion
/// control is its query's, which a queue whose answers block does not read.
#[cfg(wz_replies_wait)]
pub(super) fn may_be_dropped(
    answer: &Answer,
    queue: &wz_session_core::session_init_params::TxQueueConf,
) -> bool {
    queue.drops_answer(answer.qos.congestion())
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
            if alone {
                use wz_session_core::tx_deadline::{answer_sender, names_an_answer};
                let mine = answer_sender(answer.rid);
                let held = self.answers_owed.first_at(at);
                let held = held.map(|of| answer_sender(of.rid()));
                let others = |kept| names_an_answer(kept) && kept != mine && Some(kept) != held;
                self.give_chain_on(answer.generation, &others, 0);
            }
            #[cfg(wz_replies_in_line)]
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
                &SendWait::past_the_store(self.reply_may_be_dropped(answer), alone.then_some(at))
                    .of_a_late_answer(!self.reads_here()),
                ((), no_room),
                EachPass::new(&mut pass),
                |(), _| (),
            );
            // What the link owes was judged by no turn of its face meanwhile.
            if alone {
                self.owed_waits_anew(at);
            }
        }
        if stale != Some(false) || !reply.lacked() {
            return stale;
        }
        self.answers_owed.count_unheld();
        // Whether its maker comes back with it is said by its ask for the room alone
        // (`Self::answer_comes_back`), which a build without `replay-cache` has none of.
        // A chain left under its maker's name would hold up the Err and the Final behind it: for good in
        // a session its program drives, where no wait of the maker's ends it.
        let name = self.answer_sender(answer.rid);
        let mine = |kept| kept == name;
        let no_ones = wz_session_core::tx_deadline::refused_answer(answer.rid);
        self.give_chain_on(answer.generation, &mine, no_ones);
        stale
    }

    /// [`may_be_dropped`] by the session's queue.
    #[cfg(wz_replies_wait)]
    fn reply_may_be_dropped(&self, answer: &Answer) -> bool {
        self.live()
            .is_some_and(|core| may_be_dropped(answer, &core.0.engine.config.tx_queue))
    }

    /// Whether the maker of a reply of `answer` waits for its link's room: a thread of the program's
    /// outside every callback, as each send of its own waits, and the session's reader in the callback
    /// of the query, unless the session's `callback-reply-waits` policy is off, on a link its peer still
    /// takes bytes from, where every link is read meanwhile (`Self::leaves_reads`). The reader does not in
    /// a step of the program's (`Self::steps_for_program`), nor where a node of the program stands for the
    /// link, whose run comes back with what it was refused; nor does any thread for a maker that goes on
    /// from the reply itself (`ReplyFrom::goes_on`), which may hold a lock its program's puts take.
    #[cfg(wz_replies_wait)]
    fn reply_waits(&self, answer: &Answer) -> Option<LeavesReads> {
        if self.program_drives() || self.comes_back() {
            return None;
        }
        #[cfg(feature = "replay-cache")]
        if answer.goes_on {
            return None;
        }
        // A build with no put keeps no bound of a message that may be dropped.
        #[cfg(not(feature = "push"))]
        if self.reply_may_be_dropped(answer) {
            return None;
        }
        let reads = self.reads_here();
        if reads && self.steps_for_program() {
            return None;
        }
        // Nor on a link that is gone, whose place lends none.
        let rests = self.peer_rests(answer.at)?;
        if !reads {
            return Some(LeavesReads {
                #[cfg(wz_owners)]
                _mark: None,
            });
        }
        if !answer.in_call || !self.live()?.0.engine.policy.callback_reply_waits() {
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

    /// Have the calling thread, the session's reader in a callback, wait with every link read meanwhile:
    /// by another owner, which takes the links of the one whose turn this is, or by the wait itself
    /// (`SendWait::reads_on`). `None` where neither would: the wait would hold the last of the receive
    /// buffers the session's links share, so no other link could read; or the build's links are read
    /// nowhere but in their steps and another link or group would go unread beside it.
    #[cfg(wz_replies_wait)]
    fn leaves_reads(&self) -> Option<LeavesReads> {
        /// Whether a link is read into its buffer with nothing of it handed over.
        const READS_ON: bool = cfg!(wz_reads_on);
        #[cfg(wz_owners)]
        let (mark, alone) = {
            use super::owners::Marking;
            match self.pool().mark_here(READS_ON) {
                Marking::Marked(mark) => (Some(mark), self.none_left_to_read()),
                Marking::MarkedAlready => (None, self.none_left_to_read()),
                Marking::LastOwner | Marking::LastBuffer => return None,
                Marking::NoOwner => (None, true),
            }
        };
        #[cfg(not(wz_owners))]
        let alone = true;
        if alone && !READS_ON {
            let core = self.live()?;
            let placed = wz_runtime_coop::faces::FacePlaces::placed(&core.0.faces);
            let wired = placed
                .filter(|(_, place)| wz_runtime_coop::faces::LinkWire::wire(&place.link).is_some());
            let links = wired.count();
            #[cfg(feature = "group")]
            let groups = super::groups_up(&core.0.faces);
            #[cfg(not(feature = "group"))]
            let groups = 0;
            if links.saturating_add(groups) != 1 {
                return None;
            }
        }
        Some(LeavesReads {
            #[cfg(wz_owners)]
            _mark: mark,
        })
    }

    /// Whether no owner of the pool is left to take the links of the one that waits.
    #[cfg(all(wz_replies_wait, wz_owners))]
    fn none_left_to_read(&self) -> bool {
        self.pool().none_left_to_read()
    }
}
