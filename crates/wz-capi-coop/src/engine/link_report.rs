// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get's report of its sends, link by link (`link-report`), as the issue fills it. Each face the
//! walk asks is noted as its leg is decided, by its link's slot and its peer's identity, read under
//! the decision's hold. Where the build writes its sends after that hold, from a plan or under the
//! send lock, the write knows a face by its place alone, so each entry is kept by the face's place
//! and settled once the write came to it (`GetSend::told`), from the record of its legs' outcomes
//! the issue reads after the write. A group is noted once its leg was written or not, by its slot alone: no one node
//! answers for a group.

pub(super) use wz_session_core::link_report::LinkOutcome;
use wz_session_core::link_report::LinkReport;
use wz_session_core::link_restriction::{FaceLink, LinkSlot};
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_zid::SessionZid;

/// The index of no entry: a place not noted, or noted past the report's room.
#[cfg(any(wz_plans, wz_send_lock))]
const UNNOTED: u16 = u16::MAX;

/// The caller's report of one get, and, where a write after the hold settles them, the entry each
/// face's place was noted under.
pub(super) struct ReportedLegs<'r> {
    report: &'r dyn LinkReport,
    #[cfg(any(wz_plans, wz_send_lock))]
    entries: [u16; super::registry::LEG_FACES],
}

impl<'r> ReportedLegs<'r> {
    pub(super) fn new(report: &'r dyn LinkReport) -> Self {
        Self {
            report,
            #[cfg(any(wz_plans, wz_send_lock))]
            entries: [UNNOTED; super::registry::LEG_FACES],
        }
    }

    /// Note the leg decided for the face at place `at`, whose link is `link` and whose peer
    /// announced `node`, as `outcome`.
    pub(super) fn note_face(
        &mut self,
        at: usize,
        link: FaceLink,
        node: Option<&SessionZid>,
        outcome: LinkOutcome,
    ) {
        let entry = self.report.note(slot_of(link), node, outcome);
        #[cfg(any(wz_plans, wz_send_lock))]
        if let Some(kept) = self.entries.get_mut(at) {
            *kept = entry
                .and_then(|entry| u16::try_from(entry).ok())
                .unwrap_or(UNNOTED);
        }
        #[cfg(not(any(wz_plans, wz_send_lock)))]
        let _ = (at, entry);
    }

    /// Note the leg of the group whose link is `link` as `outcome`.
    #[cfg(feature = "group")]
    pub(super) fn note_group(&self, link: FaceLink, outcome: LinkOutcome) {
        let _ = self.report.note(slot_of(link), None, outcome);
    }

    /// The send of the face at place `at` came to `outcome` at the plan's write. A place never
    /// noted, or noted past the report's room, settles nothing.
    #[cfg(any(wz_plans, wz_send_lock))]
    pub(super) fn settle(&self, at: usize, outcome: LinkOutcome) {
        if let Some(&entry) = self.entries.get(at).filter(|entry| **entry != UNNOTED) {
            self.report.settle(usize::from(entry), outcome);
        }
    }
}

/// The slot of `link`: none in a build that numbers no link.
fn slot_of(link: FaceLink) -> Option<LinkSlot> {
    #[cfg(feature = "link-sets")]
    {
        link.slot()
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = link;
        None
    }
}

/// What a send its link refused for `why` came to: a link already gone is no route, a send the
/// link had no room for or gave up waiting on is dropped, and every other refusal is the link's.
pub(super) fn refused(why: Option<SendWireError>) -> LinkOutcome {
    match why {
        Some(SendWireError::TransportUnavailable) => LinkOutcome::NoRoute,
        Some(
            SendWireError::HeldConduit
            | SendWireError::NoRoom
            | SendWireError::Expired
            | SendWireError::FragmentTxBudgetExhausted,
        ) => LinkOutcome::Dropped,
        _ => LinkOutcome::Refused,
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use std::sync::Mutex;

    type Entry = (Option<LinkSlot>, Option<SessionZid>, LinkOutcome);

    /// A report of two entries, and the notes past them.
    #[derive(Debug, Default)]
    struct Two {
        entries: Mutex<([Option<Entry>; 2], usize)>,
    }

    impl Two {
        fn entry(&self, at: usize) -> Option<Entry> {
            self.entries.lock().unwrap().0[at]
        }

        fn past(&self) -> usize {
            self.entries.lock().unwrap().1
        }
    }

    impl LinkReport for Two {
        fn note(
            &self,
            slot: Option<LinkSlot>,
            node: Option<&SessionZid>,
            outcome: LinkOutcome,
        ) -> Option<usize> {
            let mut held = self.entries.lock().unwrap();
            let (entries, past) = &mut *held;
            let Some(at) = entries.iter().position(Option::is_none) else {
                *past += 1;
                return None;
            };
            entries[at] = Some((slot, node.copied(), outcome));
            Some(at)
        }

        fn settle(&self, entry: usize, outcome: LinkOutcome) {
            if let Some(Some(noted)) = self.entries.lock().unwrap().0.get_mut(entry) {
                noted.2 = outcome;
            }
        }
    }

    /// A face is noted by its peer and, where the build numbers links, its slot; a refusal is
    /// read as what it was. Turned red by a slot read off the wrong link, or a link gone read as
    /// the link's refusal.
    #[test]
    fn a_face_is_noted_by_its_slot_and_its_peer() {
        let two = Two::default();
        let mut reported = ReportedLegs::new(&two);
        let node = SessionZid::from_array([0xc1]);
        #[cfg(feature = "link-sets")]
        let (link, slot) = (FaceLink::of(LinkSlot::new(1)), LinkSlot::new(1));
        #[cfg(not(feature = "link-sets"))]
        let (link, slot) = (FaceLink::UNNAMED, None);
        reported.note_face(1, link, Some(&node), LinkOutcome::Sent);
        assert_eq!(two.entry(0), Some((slot, Some(node), LinkOutcome::Sent)));
        assert_eq!(
            refused(Some(SendWireError::TransportUnavailable)),
            LinkOutcome::NoRoute
        );
        assert_eq!(refused(Some(SendWireError::NoRoom)), LinkOutcome::Dropped);
        assert_eq!(
            refused(Some(SendWireError::EgressRefused)),
            LinkOutcome::Refused
        );
        assert_eq!(
            refused(None),
            LinkOutcome::Refused,
            "CONTROL: no cause kept"
        );
    }

    /// The write settles the entry the face's place was noted under, whatever order the faces
    /// were noted in, and a place noted past the report's room settles nothing. Turned red by an
    /// entry kept by the order of the notes rather than by the place, or by a place noted past the
    /// room settling the entry another note took.
    #[cfg(any(wz_plans, wz_send_lock))]
    #[test]
    fn the_write_settles_the_entry_its_face_was_noted_under() {
        // A build that writes plans holds two places at least: the dial role's and another.
        let last = super::super::registry::LEG_FACES - 1;
        let two = Two::default();
        let mut reported = ReportedLegs::new(&two);
        reported.note_face(last, FaceLink::UNNAMED, None, LinkOutcome::Sent);
        reported.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Sent);
        reported.settle(0, LinkOutcome::Refused);
        assert_eq!(two.entry(0).map(|entry| entry.2), Some(LinkOutcome::Sent));
        assert_eq!(
            two.entry(1).map(|entry| entry.2),
            Some(LinkOutcome::Refused)
        );
        // The report is full: a place noted now is past its room.
        let mut later = ReportedLegs::new(&two);
        later.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Sent);
        assert_eq!(
            two.past(),
            1,
            "the note past the room is the report's to count"
        );
        later.settle(0, LinkOutcome::Dropped);
        assert_eq!(
            two.entry(1).map(|entry| entry.2),
            Some(LinkOutcome::Refused),
            "a place noted past the room settles nothing"
        );
    }
}
