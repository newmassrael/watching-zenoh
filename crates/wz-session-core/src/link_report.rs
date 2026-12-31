// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What became of each send of one get or one write, link by link: the caller's report, which the
//! engine that sends it notes an entry in for each face or group a send of it was decided for, in
//! the order it decides them. Upstream reports no link apart; a get or a write that states no
//! report is upstream's. The shape is upstream's router's own: it sends each face its own push and
//! reads whether that face took it (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
//! `if dst_face.primitives.send_push(msg, reliability) {`), and keeps the answer to itself.
//!
//! The report is the caller's and lives for the call alone: options kept past their call
//! (`QueryOptionsOf::into_owned`, `PublishOptions::lend_apart`) keep none, and an engine that
//! cannot say what became of a send link by link refuses a report by name rather than leave it
//! empty. Nothing here allocates.

use crate::link_restriction::LinkSlot;
use crate::session_zid::SessionZid;

/// What became of one send on one link or group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOutcome {
    /// The link or the group took it.
    Sent,
    /// The link was gone when its send was made: nothing sent.
    NoRoute,
    /// The link was up when the operation was decided for it and ended within the call that sent
    /// it, or before: the send was cut off by the link's end, and whether it reached the peer is
    /// not known. A caller that reads no more than whether a route took it reads it as
    /// [`Self::NoRoute`].
    Aborted,
    /// The link had no room for it, or the operation's row on the face had none: nothing sent.
    Dropped,
    /// The link refused it, or its egress gate did, for the cause named: nothing sent.
    Refused(LinkRefusal),
}

/// Why a link refused a send: what the engine read off the refusal, so the caller can be told the
/// code the operation answers for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRefusal {
    /// The message is larger than the bounded codec of the build: no link of the session could
    /// carry it.
    TooLarge,
    /// The link's egress gate refused it.
    Gate,
    /// The link cannot carry it out as the operation states it: a retried chain of fragments longer
    /// than the link's queue, or a message the build writes no codec for.
    Unsupported,
    /// The link refused it and the engine kept no cause.
    Unstated,
}

/// Why a send came to its outcome, where the engine judged more of the place it was sent to than
/// the outcome says. A send the engine judged nothing more of is told no reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkReason {
    /// The group held no member when its send was decided: no node was there to take it.
    NoPeer,
}

/// A report of what became of each send of one operation, link by link.
///
/// The engine notes one entry for each face or group a send was decided for: a face by its link's
/// slot and the node at its far end, a group by its slot alone, or, where the report asks it
/// (`Self::by_member`), by its slot and each member's identity. A send whose end the engine learns
/// only later (written after the decision) is noted as decided and settled once its end is known,
/// so the entry holds the last outcome. Both take `&self`: the report is filled while the
/// operation's own state is borrowed. `Sync`, as the options that lend it are sent and shared by
/// the engines that run a call apart from its caller's thread. Options lend it as a [`ReportRef`].
pub trait LinkReport: Sync {
    /// Note the send decided for the link in `slot` (`None` for a link no slot names) to `node`
    /// (`None` for a group, or a peer that announced no identity), as `outcome`: the entry's
    /// index, or `None` once the report has no room left, which the report counts.
    fn note(
        &self,
        slot: Option<LinkSlot>,
        node: Option<&SessionZid>,
        outcome: LinkOutcome,
    ) -> Option<usize>;

    /// The send of entry `entry`, which `Self::note` answered, came to `outcome`: told once its end
    /// is known and never of one that still waits, so a report may count what it is told.
    fn settle(&self, entry: usize, outcome: LinkOutcome);

    /// Whether a group's send is noted once for each member its table holds as the send is
    /// decided, by the member's identity, rather than once by the group's slot alone. A group that
    /// holds no member is noted once either way.
    fn by_member(&self) -> bool {
        false
    }

    /// Tell entry `entry`, which `Self::note` answered, why its send came to its last outcome.
    /// Nothing by default: a report that keeps no reason has the outcome alone.
    fn tell_reason(&self, entry: usize, reason: LinkReason) {
        let _ = (entry, reason);
    }

    /// Whether the operation goes on where its engine reports no operation of its kind, `noted`
    /// saying whether its sends are noted here all the same. A report the caller asked for refuses
    /// it, as every one does by default. One that lets it go on with nothing noted is not to read
    /// the want of a note as the want of a link.
    fn goes_without(&self, noted: bool) -> bool {
        let _ = noted;
        false
    }
}

/// One call of a [`LinkReport`]'s methods.
enum ReportAsk<'a> {
    Note(Option<LinkSlot>, Option<&'a SessionZid>, LinkOutcome),
    Settle(usize, LinkOutcome),
    ByMember,
    TellReason(usize, LinkReason),
    GoesWithout(bool),
}

crate::thin_fn! {
    /// A report called by one function: the entry a note answers, or an entry where it is asked
    /// whether it notes a group by its members, or whether its operation goes on without it, and
    /// does; nothing for the others.
    struct ReportCall: Fn(ask: ReportAsk<'_>) -> Option<usize>;
}

/// A [`LinkReport`] as an operation's options lend it: the report's address and one function, with
/// the report's methods.
#[derive(Clone, Copy)]
pub struct ReportRef<'a>(ReportCall<'a>);

// SAFETY: what it holds is a shared borrow of a report, which is `Sync` (`ReportRef::of` takes no
// other), and the address of a function.
unsafe impl Send for ReportRef<'_> {}
// SAFETY: as above.
unsafe impl Sync for ReportRef<'_> {}

impl core::fmt::Debug for ReportRef<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ReportRef")
    }
}

impl<'a> ReportRef<'a> {
    /// `report`, lent for as long as the answer lives.
    pub fn of<R: LinkReport>(report: &'a R) -> Self {
        Self(ReportCall::over(report, |report, ask| match ask {
            ReportAsk::Note(slot, node, outcome) => report.note(slot, node, outcome),
            ReportAsk::Settle(entry, outcome) => {
                report.settle(entry, outcome);
                None
            }
            ReportAsk::ByMember => report.by_member().then_some(0),
            ReportAsk::TellReason(entry, reason) => {
                report.tell_reason(entry, reason);
                None
            }
            ReportAsk::GoesWithout(noted) => report.goes_without(noted).then_some(0),
        }))
    }

    /// [`LinkReport::note`].
    pub fn note(
        &self,
        slot: Option<LinkSlot>,
        node: Option<&SessionZid>,
        outcome: LinkOutcome,
    ) -> Option<usize> {
        self.0.call(ReportAsk::Note(slot, node, outcome))
    }

    /// [`LinkReport::settle`].
    pub fn settle(&self, entry: usize, outcome: LinkOutcome) {
        let _ = self.0.call(ReportAsk::Settle(entry, outcome));
    }

    /// [`LinkReport::by_member`].
    pub fn by_member(&self) -> bool {
        self.0.call(ReportAsk::ByMember).is_some()
    }

    /// [`LinkReport::tell_reason`].
    pub fn tell_reason(&self, entry: usize, reason: LinkReason) {
        let _ = self.0.call(ReportAsk::TellReason(entry, reason));
    }

    /// [`LinkReport::goes_without`].
    pub fn goes_without(&self, noted: bool) -> bool {
        self.0.call(ReportAsk::GoesWithout(noted)).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::vec::Vec;

    type Entry = (Option<LinkSlot>, Option<SessionZid>, LinkOutcome);

    /// A report of two entries, as a caller's array of two would be, and the notes past them.
    #[derive(Debug, Default)]
    struct Two {
        entries: Mutex<([Option<Entry>; 2], usize, usize)>,
    }

    impl LinkReport for Two {
        fn note(
            &self,
            slot: Option<LinkSlot>,
            node: Option<&SessionZid>,
            outcome: LinkOutcome,
        ) -> Option<usize> {
            let mut held = self.entries.lock().unwrap();
            let (entries, count, past) = &mut *held;
            let at = *count;
            let Some(entry) = entries.get_mut(at) else {
                *past += 1;
                return None;
            };
            *entry = Some((slot, node.copied(), outcome));
            *count = at + 1;
            Some(at)
        }

        fn settle(&self, entry: usize, outcome: LinkOutcome) {
            if let Some(Some(noted)) = self.entries.lock().unwrap().0.get_mut(entry) {
                noted.2 = outcome;
            }
        }
    }

    /// A report is reached as an engine holds it (`ReportRef`): an entry noted then
    /// settled holds the settled outcome, the other entry keeps its own, and a note past the room
    /// is counted and given no index. Turned red by a call handed to another method than its own
    /// (`ReportRef::of`), or a settle that cannot reach the entry its note answered.
    #[test]
    fn a_noted_entry_holds_the_outcome_it_was_last_settled_with() {
        let two = Two::default();
        let report = ReportRef::of(&two);
        let node = SessionZid::from_array([0xc1]);
        assert!(!report.by_member(), "a group once unless the report asks");
        // A report that keeps no reason is told one through the provided method, which changes
        // nothing of it.
        report.tell_reason(0, LinkReason::NoPeer);
        let first = report.note(LinkSlot::new(1), Some(&node), LinkOutcome::Sent);
        let group = report.note(LinkSlot::new(32), None, LinkOutcome::Sent);
        assert_eq!((first, group), (Some(0), Some(1)));
        assert_eq!(report.note(None, None, LinkOutcome::Sent), None);
        report.settle(0, LinkOutcome::Refused(LinkRefusal::Gate));
        let held = two.entries.lock().unwrap();
        let (entries, _, past) = &*held;
        assert_eq!(
            entries[0],
            Some((
                LinkSlot::new(1),
                Some(node),
                LinkOutcome::Refused(LinkRefusal::Gate)
            ))
        );
        assert_eq!(
            entries[1],
            Some((LinkSlot::new(32), None, LinkOutcome::Sent))
        );
        assert_eq!(*past, 1, "the note past the room is counted");
    }

    /// A report that notes a group by its members, keeps reasons and lets its operation go on
    /// without it where its sends are noted is asked and told each through its `ReportRef`; one that
    /// says nothing of the last refuses. Turned red by a `ReportRef` that answers the trait's
    /// provided methods for the report's own.
    #[test]
    fn a_reports_own_answers_are_reached_through_its_reference() {
        #[derive(Default)]
        struct Reasons(Mutex<Vec<(usize, LinkReason)>>);
        impl LinkReport for Reasons {
            fn note(
                &self,
                _: Option<LinkSlot>,
                _: Option<&SessionZid>,
                _: LinkOutcome,
            ) -> Option<usize> {
                None
            }
            fn settle(&self, _: usize, _: LinkOutcome) {}
            fn by_member(&self) -> bool {
                true
            }
            fn tell_reason(&self, entry: usize, reason: LinkReason) {
                self.0.lock().unwrap().push((entry, reason));
            }
            fn goes_without(&self, noted: bool) -> bool {
                noted
            }
        }
        let reasons = Reasons::default();
        let report = ReportRef::of(&reasons);
        assert!(report.by_member());
        report.tell_reason(3, LinkReason::NoPeer);
        assert_eq!(*reasons.0.lock().unwrap(), [(3, LinkReason::NoPeer)]);
        assert_eq!(
            [true, false].map(|noted| report.goes_without(noted)),
            [true, false]
        );
        let two = Two::default();
        assert!(
            !ReportRef::of(&two).goes_without(true),
            "refused by default"
        );
    }
}
