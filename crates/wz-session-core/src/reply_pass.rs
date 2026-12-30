// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A reply handed on as its queryable makes it, held to the session's payload bound and to no
//! count: what a queryable answers through, its callback run with no lock of the session held.
//!
//! Nothing keeps a reply past the call that made it. zenoh-pico sends each reply at the
//! call (`vendor/zenoh-pico/src/net/primitives.c` @
//! `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`),
//! and rows kept for replies would bound how many replies one query may have by a memory that
//! keeps none of them past the call: a queryable that answers one query with more replies than
//! the rows (a publisher's cache answering a history query) would be refused the rest.
//!
//! A pass refuses a reply of its own only by its length ([`ReplyError::PayloadTooLarge`],
//! counted), and never as full; it hands on an Err in that reply's place
//! ([`ReplyParts::cut_in_place`]).

use crate::bounded::Profile;
use crate::query_sink::ReplyError;
use crate::reply_stage::{ReplyBounds, ReplyParts, ReplyRefusals, RequestFinals, StagesReplies};
use crate::response_sink::ResponseSink;
use crate::sample::QosLevel;
use crate::wire_id::RequestId;

/// What became of a reply handed to a [`ReplyPass`]'s `pass`: taken, for one that says nothing, or
/// refused to its queryable.
pub trait Passed {
    /// The answer the queryable is given.
    fn passed(self) -> Result<(), ReplyError>;
}

impl Passed for () {
    fn passed(self) -> Result<(), ReplyError> {
        Ok(())
    }
}

impl Passed for Result<(), ReplyError> {
    fn passed(self) -> Result<(), ReplyError> {
        self
    }
}

/// Where a responder's replies go when each is to leave as it is made: `pass` is handed every
/// reply the bounds admit, borrowed, at the call that made it, and an Err in the place of each they
/// do not, and keeps nothing of it past the call unless it copies it. What it answers is the queryable's answer ([`Passed`]).
pub struct ReplyPass<F> {
    /// The payload bound the session's creator stated (`MAX_REPLY_PAYLOAD_BYTES`).
    bounds: ReplyBounds,
    refusals: ReplyRefusals,
    pass: F,
}

impl<F: FnMut(&ReplyParts<'_>) -> R, R: Passed> ReplyPass<F> {
    /// A pass that hands each reply within `bounds` to `pass`.
    pub fn new(bounds: ReplyBounds, pass: F) -> Self {
        Self {
            bounds,
            refusals: ReplyRefusals::default(),
            pass,
        }
    }

    /// What the pass refused since it was made: replies too long for the payload bound alone,
    /// since it has no rows to be full.
    pub fn refusals(&self) -> ReplyRefusals {
        self.refusals
    }

    /// Hand on the Err in the place of the reply `parts`, refused for its length or as one whose own
    /// bytes cannot be written, which the bound of the program's replies does not hold: its queryable
    /// alone would know otherwise, and whoever asked would take the rest for the whole answer.
    #[cold]
    #[inline(never)]
    fn refuse(&mut self, parts: &ReplyParts<'_>) {
        if let Some(cut) = parts.cut_in_place() {
            // One its link does not take is lost as any reply is, and its maker is refused already.
            let _ = (self.pass)(&cut).passed();
        }
    }
}

impl<F: FnMut(&ReplyParts<'_>) -> R, R: Passed> StagesReplies for ReplyPass<F> {
    fn stage_reply(&mut self, parts: &ReplyParts<'_>) -> Result<(), ReplyError> {
        // Held as this build's profile holds a reply, so a reply is refused by its length alike
        // on every runtime of the build.
        if let Err(refused) = self.bounds.admit::<Profile>(parts) {
            self.refusals.payload_too_large = self.refusals.payload_too_large.saturating_add(1);
            self.refuse(parts);
            return Err(refused);
        }
        let passed = (self.pass)(parts).passed();
        if passed == Err(ReplyError::Unwritable) {
            self.refuse(parts);
        }
        passed
    }
}

/// The keeper of the `Final`s of a dispatch whose queryables answer where they are called, each
/// reply written through a [`ReplyPass`] into `sink` as it is made: each query's `Final` is
/// written into `sink` when its dispatch owes it, after every reply its queryables wrote, as
/// zenoh-pico's queryable sends its `Final` once its callbacks returned. The first query of the
/// dispatch opens the burst its replies and `Final`s leave in ([`ResponseSink::begin_burst`]),
/// closed when this is dropped, so a dispatch that takes no query opens none. Nothing is held, so
/// no query is refused for want of a row.
pub struct FinalsAtOnce<'s, S: ResponseSink + ?Sized> {
    sink: &'s S,
    /// What [`ResponseSink::begin_burst`] answered, once the first query arrived.
    burst: Option<bool>,
}

impl<'s, S: ResponseSink + ?Sized> FinalsAtOnce<'s, S> {
    /// A keeper that writes each `Final` into `sink`.
    pub fn new(sink: &'s S) -> Self {
        Self { sink, burst: None }
    }
}

impl<S: ResponseSink + ?Sized> RequestFinals for FinalsAtOnce<'_, S> {
    fn arrive(&mut self, _rid: RequestId) -> bool {
        if self.burst.is_none() {
            self.burst = Some(self.sink.begin_burst());
        }
        true
    }

    fn owe_final(&mut self, rid: RequestId, qos: QosLevel) {
        #[cfg(feature = "codec-response-final")]
        if let Err(refused) = self.sink.send_response_final(rid, qos) {
            // Nobody made it to be told, and the get it ends waits out its timeout.
            core::hint::cold_path();
            crate::diag_debug!(
                target: crate::diag::LINK_TARGET,
                "the Final of request {rid} did not leave: {refused:?}"
            );
        }
        // A build that writes no `Final` ends no query on the wire.
        #[cfg(not(feature = "codec-response-final"))]
        let _ = (rid, qos);
    }

    fn close(&mut self, _rid: RequestId) {}

    fn forget(&mut self, rid: RequestId) {
        self.owe_final(rid, QosLevel::DEFAULT);
    }
}

impl<S: ResponseSink + ?Sized> Drop for FinalsAtOnce<'_, S> {
    fn drop(&mut self) {
        if let Some(opened) = self.burst {
            self.sink.end_burst(opened);
        }
    }
}

/// Where a reply made under a lock of the session goes when nothing may leave from under it:
/// nowhere. A host whose every queryable answers from a job it runs once the lock is let go, each
/// reply written through a [`ReplyPass`] as it is made, lends this to the dispatch it makes under
/// the lock, so a responder handed out there refuses each reply ([`ReplyError::NoQuery`]: the
/// query has no route from under the lock) instead of keeping it for a send that would wait for
/// room on the link with the lock held.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoReplyUnderLock;

impl StagesReplies for NoReplyUnderLock {
    fn stage_reply(&mut self, parts: &ReplyParts<'_>) -> Result<(), ReplyError> {
        let _ = parts;
        Err(ReplyError::NoQuery)
    }
}

/// What a test's responder wrote, kept in the order it was written, held to the build's bound as
/// a [`ReplyPass`] holds a session's: the replies themselves where the build owns them
/// (`alloc`), and their count on every build. Each test module that lends one reads what its
/// own features let it, so a form of the crate reads a part of it.
#[cfg(test)]
#[allow(dead_code)]
pub(crate) struct KeptReplies {
    count: usize,
    #[cfg(feature = "alloc")]
    replies: alloc::vec::Vec<crate::query::QueryReply>,
}

#[cfg(test)]
#[allow(dead_code)]
impl KeptReplies {
    /// A keeper held to the build's bounds.
    pub(crate) fn new() -> Self {
        Self {
            count: 0,
            #[cfg(feature = "alloc")]
            replies: alloc::vec::Vec::new(),
        }
    }

    /// How many replies were written.
    pub(crate) fn len(&self) -> usize {
        self.count
    }

    /// Whether no reply was written.
    pub(crate) fn is_empty(&self) -> bool {
        self.count == 0
    }
}

#[cfg(all(test, feature = "alloc"))]
#[allow(dead_code)]
impl KeptReplies {
    /// The `index`-th reply written.
    pub(crate) fn nth(&self, index: usize) -> Option<crate::query::QueryReply> {
        self.replies.get(index).cloned()
    }

    /// Take the reply written last.
    pub(crate) fn pop(&mut self) -> Option<crate::query::QueryReply> {
        let reply = self.replies.pop()?;
        self.count -= 1;
        Some(reply)
    }

    /// Take every reply written, in the order they were written.
    pub(crate) fn drain(&mut self) -> alloc::vec::Drain<'_, crate::query::QueryReply> {
        self.count = 0;
        self.replies.drain(..)
    }

    /// The replies written, in the order they were written.
    pub(crate) fn iter(&self) -> core::slice::Iter<'_, crate::query::QueryReply> {
        self.replies.iter()
    }
}

/// The replies written, taken in the order they were written.
#[cfg(all(test, feature = "alloc"))]
impl IntoIterator for KeptReplies {
    type Item = crate::query::QueryReply;
    type IntoIter = alloc::vec::IntoIter<crate::query::QueryReply>;

    fn into_iter(self) -> Self::IntoIter {
        self.replies.into_iter()
    }
}

#[cfg(test)]
impl StagesReplies for KeptReplies {
    fn stage_reply(&mut self, parts: &ReplyParts<'_>) -> Result<(), ReplyError> {
        ReplyBounds::BUILD.admit::<Profile>(parts)?;
        self.count += 1;
        #[cfg(feature = "alloc")]
        self.replies
            .push(crate::query::QueryReply::from_parts(parts));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limit_binding::{LimitSpec, Quota};
    use crate::limits::{MaxReplyPayloadBytes, SessionLimits};
    use crate::reply_stage::{AnswerParts, PartsKind};

    /// `answer` on `"a/b"` answering `rid`.
    fn put<'a>(rid: RequestId, answer: &'a AnswerParts<'a>) -> ReplyParts<'a> {
        ReplyParts::new(
            rid,
            "a/b",
            None,
            QosLevel::DEFAULT,
            PartsKind::Reply {
                answer,
                stamp: None,
            },
        )
    }

    /// Far more replies to one query than any count of rows a session keeps: the pass hands on
    /// every one, in the order they were made, and refuses none. Turned red by a pass that bounds
    /// how many replies it takes.
    #[test]
    fn a_pass_hands_on_every_reply_however_many_one_query_has() {
        let bounds = ReplyBounds::of(&SessionLimits::defaults());
        let many = 256usize;

        let mut handed = 0usize;
        // The pass borrows the count for as long as it stands, so it stands in this block alone.
        let refusals = {
            let mut pass = ReplyPass::new(bounds, |parts: &ReplyParts<'_>| {
                assert_eq!(
                    parts.rid as usize, handed,
                    "handed on in the order they were made"
                );
                handed += 1;
            });
            for rid in 0..many as RequestId {
                assert_eq!(pass.stage_reply(&put(rid, &AnswerParts::put(b"x"))), Ok(()));
            }
            pass.refusals()
        };
        assert_eq!(refusals, ReplyRefusals::default());
        assert_eq!(handed, many, "every reply was handed on");
    }

    /// What the pass answers of a reply is the responder's answer: one it could not write is refused,
    /// not counted as one of the bounds, and an Err handed on in its place, once though that cannot be
    /// written either. The CONTROL is one its link had no room for, in whose place none is, which its
    /// maker may make again. Turned red by a pass whose answer is let go, or that tells the responder
    /// alone.
    #[test]
    fn a_pass_that_refuses_a_reply_refuses_it_to_its_responder() {
        let mut handed = std::vec::Vec::new();
        let mut pass = ReplyPass::new(ReplyBounds::BUILD, |parts: &ReplyParts<'_>| {
            handed.push((parts.rid, matches!(parts.kind, PartsKind::Reply { .. })));
            match parts.rid {
                1 => Ok(()),
                2 => Err(ReplyError::Unwritable),
                _ => Err(ReplyError::NoRoom),
            }
        });
        let x = AnswerParts::put(b"x");
        assert_eq!(pass.stage_reply(&put(1, &x)), Ok(()));
        let unwritable = Err(ReplyError::Unwritable);
        assert_eq!(pass.stage_reply(&put(2, &x)), unwritable);
        assert_eq!(pass.stage_reply(&put(3, &x)), Err(ReplyError::NoRoom));
        assert_eq!(pass.refusals(), ReplyRefusals::default());
        let errs = usize::from(cfg!(feature = "query-reply-err"));
        let told = [(1, true), (2, true), (2, false), (3, true)];
        let told = told.iter().filter(|(_, reply)| *reply || errs == 1);
        assert_eq!(handed, told.copied().collect::<std::vec::Vec<_>>());
    }

    /// The payload bound holds a pass as it holds a stage: stated as two, a reply of three is
    /// refused to the responder and counted, and an Err handed on in its place; a reply of two is
    /// handed on as it is. Turned red by a pass that says nothing of the reply it refused, or one
    /// that holds the Err to the bound.
    #[test]
    fn a_pass_refuses_a_payload_past_the_stated_bound_and_hands_none_of_it_on() {
        let mut limits = SessionLimits::defaults();
        let stated = limits.select_max_reply_payload_bytes(Quota::at_most(2));
        if MaxReplyPayloadBytes::DOMAIN.is_singleton() {
            assert!(stated.is_err(), "a build of one value refuses two");
            return;
        }
        stated.expect("two is inside the domain");

        let mut handed = std::vec::Vec::new();
        // The pass borrows the list for as long as it stands, so it stands in this block alone.
        let refusals = {
            let mut pass = ReplyPass::new(ReplyBounds::of(&limits), |parts: &ReplyParts<'_>| {
                handed.push((parts.rid, parts.keyexpr == "a/b", parts.bounded_lengths().0));
            });
            assert_eq!(
                pass.stage_reply(&put(1, &AnswerParts::put(b"abc"))),
                Err(ReplyError::PayloadTooLarge)
            );
            assert_eq!(pass.stage_reply(&put(2, &AnswerParts::put(b"ab"))), Ok(()));
            pass.refusals()
        };
        assert_eq!(
            refusals,
            ReplyRefusals {
                payload_too_large: 1,
            }
        );
        #[cfg(feature = "query-reply-err")]
        assert_eq!(
            handed,
            [(1, true, ReplyParts::CUT_PAYLOAD.len()), (2, true, 2)],
            "an Err for the first, and the reply within the bound"
        );
        #[cfg(not(feature = "query-reply-err"))]
        assert_eq!(handed, [(2, true, 2)], "a build with no Err says nothing");
    }

    /// A reply made under the lock is refused, whatever it carries, and the refusal says the query
    /// has no route from there: an empty reply as a full one. Turned red by a writer that keeps
    /// a reply, or refuses it as a full stage would.
    #[test]
    fn a_reply_made_under_the_lock_has_no_route() {
        let mut under_lock = NoReplyUnderLock;
        assert_eq!(
            under_lock.stage_reply(&put(1, &AnswerParts::put(b""))),
            Err(ReplyError::NoQuery)
        );
        assert_eq!(
            under_lock.stage_reply(&put(2, &AnswerParts::put(b"a full reply"))),
            Err(ReplyError::NoQuery)
        );
    }
}
