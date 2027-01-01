// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the answering of a peer's query stands on a session of the slot profile, whose link had no
//! room for the rest of its answers.
//!
//! Such a session keeps no reply and waits for no room: its one thread reads the very peer whose
//! reads make the room. The query is still where its link holds it, so nothing of it is copied to
//! wait. The read of the link stops before a query the link has no room to answer, or at one it had
//! room to answer in part, and goes on from there on a later step; the peer's own window then says
//! that it is not read. What is kept is how many answers of that one query left, which the next
//! dispatch of it passes over.
//!
//! A query is dispatched again only where every queryable it reached says that it may be asked again
//! ([`QuerySink::answers_again`](crate::query_sink::QuerySink::answers_again)). Any other is told
//! that the link had no room for its answer ([`ReplyError::NoRoom`]), and the query is ended.
//!
//! The count is of the answers as the queryables make them, so one whose answers another dispatch
//! would order otherwise says that it may not be asked again.

use core::cell::Cell;

use crate::query_sink::ReplyError;

/// How far the answering of the query at the front of a link's input went. Two bytes, all zero
/// where no query waits, and otherwise one more than its answers that left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AnswerPlace(u16);

impl AnswerPlace {
    /// No query waits.
    pub(crate) const NONE: Self = Self(0);
    /// A query the read may stop at, none of whose answers left.
    pub(crate) const BEGUN: Self = Self(1);
    /// Every answer of the query left, and its `Final` is owed.
    const FINAL: Self = Self(u16::MAX);

    /// Whether the query was handed and is to be handed again.
    pub(crate) fn midway(self) -> bool {
        self.0 > Self::BEGUN.0
    }

    /// The answers that left; none where only the `Final` is owed, whose dispatch asks nobody.
    fn answers(self) -> u16 {
        if self == Self::FINAL {
            0
        } else {
            self.0.saturating_sub(Self::BEGUN.0)
        }
    }
}

/// One dispatch of a query a link holds: what its answers and its `Final` read of the dispatches
/// before it, and where it leaves the query. Shared by the writer of the answers and the keeper of
/// the `Final`, which one dispatch holds beside each other.
pub(crate) struct AnswerRun {
    /// The answers left to pass over, which an earlier dispatch sent.
    skip: Cell<u16>,
    /// The answers the query was given, those passed over among them.
    given: Cell<u16>,
    /// Whether the link hands the query again if it is left.
    comes: bool,
    /// Whether every queryable asked so far may be asked again; none until one was asked, so the
    /// answers of a dispatch that asks no such thing are never put off.
    again: Cell<Option<bool>>,
    /// Whether this dispatch sent an answer. One that sent none had the link's room to itself, so
    /// what the link refused it is not taken by a later one either.
    gained: Cell<bool>,
    /// Whether the query is left at the answer after `given`.
    left: Cell<bool>,
    /// Whether only the `Final` was owed as the dispatch began.
    ends: bool,
    /// Whether the `Final` was refused and is owed still.
    owes_final: Cell<bool>,
}

impl AnswerRun {
    /// The dispatch of a query `place` says was answered so far, which the link hands again where
    /// `comes`.
    pub(crate) fn from(place: AnswerPlace, comes: bool) -> Self {
        Self {
            skip: Cell::new(place.answers()),
            given: Cell::new(0),
            comes,
            again: Cell::new(None),
            gained: Cell::new(false),
            left: Cell::new(false),
            ends: place == AnswerPlace::FINAL,
            owes_final: Cell::new(false),
        }
    }

    /// Whether the queryable the dispatch comes to next is asked, one that may be asked again where
    /// `again`: none behind the answer the query was left at, which the next dispatch asks, and none
    /// where only the `Final` is owed.
    pub(crate) fn asks(&self, again: bool) -> bool {
        if self.left.get() || self.ends {
            return false;
        }
        self.again
            .set(Some(self.again.get().unwrap_or(self.comes) && again));
        if !again {
            // What was sent before was sent by the queryables ahead of this one, so nothing of its
            // own is passed over, however many answers those gave this time.
            self.skip.set(0);
        }
        true
    }

    /// One answer of a queryable, sent by `send` unless an earlier dispatch sent it or the query was
    /// left before it: what the queryable is told. An answer the next dispatch makes again is
    /// nothing lost, so its queryable is told of no refusal.
    pub(crate) fn answer(
        &self,
        send: impl FnOnce() -> Result<(), ReplyError>,
    ) -> Result<(), ReplyError> {
        if self.left.get() {
            return Ok(());
        }
        let skip = self.skip.get();
        if skip > 0 {
            self.skip.set(skip.saturating_sub(1));
            self.count();
            return Ok(());
        }
        let sent = send();
        if sent == Err(ReplyError::NoRoom) && self.again.get() == Some(true) && self.gained.get() {
            self.left.set(true);
            return Ok(());
        }
        self.count();
        self.gained.set(self.gained.get() || sent.is_ok());
        sent
    }

    /// Count one answer given. A count that could be read as another place ends the leaving.
    fn count(&self) {
        let given = self.given.get().saturating_add(1);
        self.given.set(given);
        if given >= AnswerPlace::FINAL.0.saturating_sub(2) {
            self.again.set(Some(false));
        }
    }

    /// The query's `Final`, sent by `send` where every answer before it left: whether it went is
    /// what `send` answers.
    pub(crate) fn end(&self, send: impl FnOnce() -> bool) {
        if self.left.get() || send() {
            return;
        }
        self.owes_final.set(self.comes && self.gained.get());
    }

    /// Where the dispatch leaves the query.
    pub(crate) fn place(&self) -> AnswerPlace {
        if self.left.get() {
            AnswerPlace(self.given.get().saturating_add(AnswerPlace::BEGUN.0))
        } else if self.owes_final.get() {
            AnswerPlace::FINAL
        } else {
            AnswerPlace::NONE
        }
    }
}

/// Where the queryables of one dispatch write their answers: into `replies`, by what `run` says of
/// each. Outside the pass that holds an answer to the session's bounds, so that an answer passed over
/// is one its queryable made, whatever the pass wrote in its place.
#[cfg(wz_requests_stay)]
pub(crate) struct StayingReplies<'r, S> {
    pub(crate) run: &'r AnswerRun,
    pub(crate) replies: S,
}

#[cfg(wz_requests_stay)]
impl<S: crate::reply_stage::StagesReplies> crate::reply_stage::StagesReplies
    for StayingReplies<'_, S>
{
    fn stage_reply(
        &mut self,
        parts: &crate::reply_stage::ReplyParts<'_>,
    ) -> Result<(), ReplyError> {
        self.run.answer(|| self.replies.stage_reply(parts))
    }

    fn asks(&mut self, again: bool) -> bool {
        self.run.asks(again)
    }
}

/// The sink the `Final` of a dispatch is written into, `sink` with every `Final` by what `run` says of
/// it.
#[cfg(wz_requests_stay)]
pub(crate) struct StayingFinals<'r> {
    pub(crate) run: &'r AnswerRun,
    pub(crate) sink: &'r dyn crate::response_sink::ResponseSink,
}

#[cfg(wz_requests_stay)]
impl crate::response_sink::ResponseSink for StayingFinals<'_> {
    fn send_reply_parts(
        &self,
        parts: &crate::reply_stage::ReplyParts<'_>,
    ) -> crate::response_sink::ReplySent {
        self.sink.send_reply_parts(parts)
    }

    fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        qos: crate::sample::QosLevel,
    ) -> crate::response_sink::ReplySent {
        let mut sent = Ok(());
        self.run.end(|| {
            sent = self.sink.send_response_final(request_id, qos);
            sent.is_ok()
        });
        sent
    }

    /// No window for a query the link hands again: an answer put in one is told as sent before its
    /// frame asks for room, and a frame that then finds none is lost with every answer in it. Each
    /// answer is a frame of its own there, so what its queryable is told is what the link took.
    fn begin_burst(&self) -> bool {
        !self.run.comes && self.sink.begin_burst()
    }

    fn end_burst(&self, opened: bool) -> bool {
        self.sink.end_burst(opened)
    }
}

#[cfg(test)]
mod tests {
    use super::{AnswerPlace, AnswerRun};
    use crate::query_sink::ReplyError;

    /// What the queryable was told of each answer it gave: `None` for one it was not asked for.
    type Told = [Option<Result<(), ReplyError>>; 8];

    /// A dispatch over a link with room for `room` messages, of a queryable that gives `answers`
    /// answers and may be asked again where `again`: the answers that left, whether the `Final` did,
    /// what the queryable was told of each, and the place.
    fn dispatch(
        place: AnswerPlace,
        comes: bool,
        again: bool,
        answers: usize,
        mut room: usize,
    ) -> (usize, bool, Told, AnswerPlace) {
        let run = AnswerRun::from(place, comes);
        let mut told: Told = [None; 8];
        let mut left = 0;
        let mut send = || {
            if room == 0 {
                return Err(ReplyError::NoRoom);
            }
            room -= 1;
            Ok(())
        };
        if run.asks(again) {
            for told in told.iter_mut().take(answers) {
                *told = Some(run.answer(|| {
                    let sent = send();
                    left += usize::from(sent.is_ok());
                    sent
                }));
            }
        }
        let mut ended = false;
        run.end(|| {
            ended = send().is_ok();
            ended
        });
        (left, ended, told, run.place())
    }

    /// A query with more answers than its link takes at once is answered over as many dispatches as
    /// that takes, each answer once and the `Final` last. Turned red by a dispatch that sends again
    /// what an earlier one sent, or that ends a query it left.
    #[test]
    fn a_query_left_for_room_goes_on_at_the_answer_it_was_left_at() {
        let (left, ended, told, place) = dispatch(AnswerPlace::BEGUN, true, true, 5, 2);
        assert_eq!((left, ended), (2, false));
        assert_eq!(
            told[..5],
            [Some(Ok(())); 5],
            "nothing is lost, so none is told"
        );
        assert!(place.midway());
        let (left, ended, _, place) = dispatch(place, true, true, 5, 2);
        assert_eq!((left, ended), (2, false), "the third and the fourth");
        let (left, ended, _, place) = dispatch(place, true, true, 5, 2);
        assert_eq!((left, ended), (1, true), "the fifth, and the Final");
        assert_eq!(place, AnswerPlace::NONE);
    }

    /// Where the link takes every answer and no `Final`, the next dispatch sends that alone and asks
    /// no queryable. Turned red by a `Final` lost, or by the answers sent again before it.
    #[test]
    fn a_query_whose_final_alone_is_owed_asks_nobody_again() {
        let (left, ended, _, place) = dispatch(AnswerPlace::BEGUN, true, true, 2, 2);
        assert_eq!((left, ended), (2, false));
        assert!(place.midway());
        let (left, ended, told, place) = dispatch(place, true, true, 2, 1);
        assert_eq!((left, ended, told[0]), (0, true, None));
        assert_eq!(place, AnswerPlace::NONE);
    }

    /// A queryable that may not be asked again is told that the link had no room, and its query is
    /// ended and not left. Turned red by a query handed to it twice.
    #[test]
    fn a_queryable_asked_once_is_told_of_no_room() {
        let (left, _, told, place) = dispatch(AnswerPlace::BEGUN, true, false, 3, 1);
        assert_eq!(left, 1);
        assert_eq!(told[0], Some(Ok(())));
        assert_eq!(told[1], Some(Err(ReplyError::NoRoom)));
        assert_eq!(told[2], Some(Err(ReplyError::NoRoom)));
        // Its Final asks no queryable, so it alone may be owed.
        let (left, ended, told, place) = dispatch(place, true, false, 3, 1);
        assert_eq!((left, ended, told[0]), (0, true, None));
        assert_eq!(place, AnswerPlace::NONE);
    }

    /// A query its link does not hand again (one rejoined from fragments) is left nowhere. Turned
    /// red by a place kept for a query that never comes back.
    #[test]
    fn a_query_that_does_not_come_again_is_left_nowhere() {
        let (left, ended, told, place) = dispatch(AnswerPlace::NONE, false, true, 3, 1);
        assert_eq!((left, ended), (1, false));
        assert_eq!(told[1], Some(Err(ReplyError::NoRoom)));
        assert_eq!(place, AnswerPlace::NONE);
    }

    /// An answer refused by a link that had room as the dispatch began is one the link never takes
    /// without a wait: its queryable is told, and the query goes on past it. Turned red by a query
    /// left at the same answer for ever.
    #[test]
    fn an_answer_the_link_never_takes_is_passed_over() {
        let (left, ended, told, place) = dispatch(AnswerPlace::BEGUN, true, true, 2, 0);
        assert_eq!((left, ended), (0, false));
        assert_eq!(told[0], Some(Err(ReplyError::NoRoom)));
        assert_eq!(place, AnswerPlace::NONE);
    }

    /// The answers behind a queryable that may be asked once are never passed over for those of the
    /// queryables ahead of it. Turned red by a skip that outlives the queryables it was counted of.
    #[test]
    fn what_earlier_queryables_sent_is_not_counted_against_a_later_one() {
        let run = AnswerRun::from(AnswerPlace(3), true);
        assert!(run.asks(true));
        assert_eq!(
            run.answer(|| Err(ReplyError::NoRoom)),
            Ok(()),
            "passed over"
        );
        // One answer fewer than the last time, so one is left to pass over.
        assert!(run.asks(false));
        assert_eq!(
            run.answer(|| Err(ReplyError::NoQuery)),
            Err(ReplyError::NoQuery)
        );
    }
}

#[cfg(all(test, wz_requests_stay))]
mod burst_tests {
    use super::{AnswerPlace, AnswerRun, StayingFinals};
    use crate::response_sink::{ReplySent, ResponseSink};
    use core::cell::Cell;

    /// A sink that counts the windows opened on it and sends nothing.
    #[derive(Default)]
    struct Windows(Cell<usize>);

    impl ResponseSink for Windows {
        fn send_reply_parts(&self, _parts: &crate::reply_stage::ReplyParts<'_>) -> ReplySent {
            Ok(())
        }

        fn send_response_final(
            &self,
            _request_id: crate::wire_id::RequestId,
            _qos: crate::sample::QosLevel,
        ) -> ReplySent {
            Ok(())
        }

        fn begin_burst(&self) -> bool {
            self.0.set(self.0.get() + 1);
            true
        }
    }

    /// A query its link hands again is answered in no window, and one it hands once in its sink's.
    /// Turned red by a window opened whatever the link does with the query.
    #[test]
    fn a_query_its_link_hands_again_is_answered_in_no_window() {
        for (comes, windows) in [(true, 0), (false, 1)] {
            let sink = Windows::default();
            let run = AnswerRun::from(AnswerPlace::NONE, comes);
            let finals = StayingFinals {
                run: &run,
                sink: &sink,
            };
            assert_eq!(finals.begin_burst(), !comes);
            assert_eq!(sink.0.get(), windows, "comes again: {comes}");
        }
    }
}
