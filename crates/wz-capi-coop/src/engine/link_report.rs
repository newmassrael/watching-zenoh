// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get's or a write's report of its sends, link by link (`link-report`). Each face the call is
//! sent to is noted as its leg is decided, by its link's slot and its peer's identity, read under
//! the decision's hold. Where the build writes its sends after that hold, from a plan or under the
//! send lock, and for every write, whose legs are sent once the take that decided them let the
//! session go, the write knows a face by its place alone, so each entry is kept by the face's place
//! and settled once the write came to it: a get's from the columns the issue reads after the write
//! (`GetSend::told`), a write's by its leg (`LinkLeg::settle`). A write's face is noted dropped as
//! its leg is decided, so one whose leg was never handed its link, behind another holder of its
//! place or past its wait, reads as a send that did not leave. A group is noted once its leg was
//! written or not, by its slot alone: no one node answers for a group.

use wz_session_core::link_report::LinkReport;
pub(super) use wz_session_core::link_report::{LinkOutcome, LinkRefusal};
use wz_session_core::link_restriction::{FaceLink, LinkSlot};
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_zid::SessionZid;

/// The index of no entry: a place not noted, or noted past the report's room.
#[cfg(any(feature = "threads", wz_write_reports))]
const UNNOTED: u16 = u16::MAX;

/// The caller's report of one get or one write, and, where a write after the hold settles them, the
/// entry each face's place was noted under. Noted and settled through a shared borrow, as the
/// report itself is (`LinkReport`): a write's legs and its groups' hold the one report at once.
pub(super) struct ReportedLegs<'r> {
    report: &'r dyn LinkReport,
    #[cfg(any(feature = "threads", wz_write_reports))]
    entries: [core::cell::Cell<u16>; super::registry::LEG_FACES],
}

impl<'r> ReportedLegs<'r> {
    pub(super) fn new(report: &'r dyn LinkReport) -> Self {
        Self {
            report,
            #[cfg(any(feature = "threads", wz_write_reports))]
            entries: [const { core::cell::Cell::new(UNNOTED) }; super::registry::LEG_FACES],
        }
    }

    /// Note the leg decided for the face at place `at`, whose link is `link` and whose peer
    /// announced `node`, as `outcome`.
    pub(super) fn note_face(
        &self,
        at: usize,
        link: FaceLink,
        node: Option<&SessionZid>,
        outcome: LinkOutcome,
    ) {
        let entry = self.report.note(slot_of(link), node, outcome);
        #[cfg(any(feature = "threads", wz_write_reports))]
        if let Some(kept) = self.entries.get(at) {
            kept.set(
                entry
                    .and_then(|entry| u16::try_from(entry).ok())
                    .unwrap_or(UNNOTED),
            );
        }
        #[cfg(not(any(feature = "threads", wz_write_reports)))]
        let _ = (at, entry);
    }

    /// Note the leg of the group whose link is `link` as `outcome`.
    #[cfg(feature = "group")]
    pub(super) fn note_group(&self, link: FaceLink, outcome: LinkOutcome) {
        let _ = self.report.note(slot_of(link), None, outcome);
    }

    /// The send of the face at place `at` came to `outcome` at the plan's write, or at the write
    /// of a put's leg. A place never noted, or noted past the report's room, settles nothing.
    #[cfg(any(feature = "threads", wz_write_reports))]
    pub(super) fn settle(&self, at: usize, outcome: LinkOutcome) {
        if let Some(entry) = self
            .entries
            .get(at)
            .map(core::cell::Cell::get)
            .filter(|entry| *entry != UNNOTED)
        {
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

/// What one send of a write's leg on a face or a group came to: `took` where the link or the
/// group took it; otherwise what the send answered the write, a link that was down passed over as
/// no failure (`leg_outcome`), a refusal of its size the link's refusal of a message too large, a
/// chain no retry begins (`FanoutError::RetriedChain`, of a list alone, whose retry is reported)
/// one it cannot carry out as stated, and every other failure a send that did not leave for want
/// of room or time.
#[cfg(wz_write_reports)]
pub(super) fn of_leg(took: bool, sent: &Result<usize, wz_capi_port::FanoutError>) -> LinkOutcome {
    use wz_capi_port::FanoutError;
    match (took, sent) {
        (true, _) => LinkOutcome::Sent,
        (false, Ok(_)) => LinkOutcome::NoRoute,
        (false, Err(FanoutError::ExceedsCapacity)) => LinkOutcome::Refused(LinkRefusal::TooLarge),
        #[cfg(feature = "publish-reached-targets")]
        (false, Err(FanoutError::RetriedChain)) => LinkOutcome::Refused(LinkRefusal::Unsupported),
        (false, Err(_)) => LinkOutcome::Dropped,
    }
}

/// What a send its link refused for `why` came to: a link already gone is no route, a send the
/// link had no room for or gave up waiting on is dropped, and every other refusal is the link's,
/// by its cause: a message past the codec's bound or the reassembly cap too large, one the build
/// writes no codec for or the link cannot carry unsupported, its egress gate's, and any other with
/// no cause kept.
pub(super) fn refused(why: Option<SendWireError>) -> LinkOutcome {
    match why {
        Some(SendWireError::TransportUnavailable) => LinkOutcome::NoRoute,
        Some(
            SendWireError::HeldConduit
            | SendWireError::NoRoom
            | SendWireError::Expired
            | SendWireError::FragmentTxBudgetExhausted,
        ) => LinkOutcome::Dropped,
        Some(SendWireError::Codec(_) | SendWireError::ExceedsReassemblyCap) => {
            LinkOutcome::Refused(LinkRefusal::TooLarge)
        }
        Some(SendWireError::FeatureDisabled | SendWireError::UnsupportedVariant) => {
            LinkOutcome::Refused(LinkRefusal::Unsupported)
        }
        Some(SendWireError::EgressRefused) => LinkOutcome::Refused(LinkRefusal::Gate),
        _ => LinkOutcome::Refused(LinkRefusal::Unstated),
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
        let reported = ReportedLegs::new(&two);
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
            LinkOutcome::Refused(LinkRefusal::Gate)
        );
        assert_eq!(
            refused(None),
            LinkOutcome::Refused(LinkRefusal::Unstated),
            "CONTROL: no cause kept"
        );
    }

    /// A refusal is told by its cause: a message past the reassembly cap is too large, one the
    /// build writes no codec for is unsupported, and the gate's is the gate's. Turned red by a
    /// cause read as another, or every refusal folded into one with no cause.
    #[test]
    fn a_refusal_is_noted_by_its_cause() {
        assert_eq!(
            refused(Some(SendWireError::ExceedsReassemblyCap)),
            LinkOutcome::Refused(LinkRefusal::TooLarge)
        );
        assert_eq!(
            refused(Some(SendWireError::FeatureDisabled)),
            LinkOutcome::Refused(LinkRefusal::Unsupported)
        );
        assert_eq!(
            refused(Some(SendWireError::UnsupportedVariant)),
            LinkOutcome::Refused(LinkRefusal::Unsupported)
        );
        assert_eq!(
            refused(Some(SendWireError::EgressRefused)),
            LinkOutcome::Refused(LinkRefusal::Gate)
        );
    }

    /// The write settles the entry the face's place was noted under, whatever order the faces
    /// were noted in, and a place noted past the report's room settles nothing. Turned red by an
    /// entry kept by the order of the notes rather than by the place, or by a place noted past the
    /// room settling the entry another note took.
    #[cfg(any(feature = "threads", wz_write_reports))]
    #[test]
    fn the_write_settles_the_entry_its_face_was_noted_under() {
        // A build that writes plans holds two places at least: the dial role's and another.
        let last = super::super::registry::LEG_FACES - 1;
        let two = Two::default();
        let reported = ReportedLegs::new(&two);
        reported.note_face(last, FaceLink::UNNAMED, None, LinkOutcome::Sent);
        reported.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Sent);
        reported.settle(0, LinkOutcome::Refused(LinkRefusal::Unstated));
        assert_eq!(two.entry(0).map(|entry| entry.2), Some(LinkOutcome::Sent));
        assert_eq!(
            two.entry(1).map(|entry| entry.2),
            Some(LinkOutcome::Refused(LinkRefusal::Unstated))
        );
        // The report is full: a place noted now is past its room.
        let later = ReportedLegs::new(&two);
        later.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Sent);
        assert_eq!(
            two.past(),
            1,
            "the note past the room is the report's to count"
        );
        later.settle(0, LinkOutcome::Dropped);
        assert_eq!(
            two.entry(1).map(|entry| entry.2),
            Some(LinkOutcome::Refused(LinkRefusal::Unstated)),
            "a place noted past the room settles nothing"
        );
    }

    /// A write's leg reads as what its link made of it: taken is sent whatever the write was
    /// answered, a link down is no route, a refusal of its size is the link's refusal of a message
    /// too large, and a drop for want of room or time is a drop. Turned red by a leg the link took
    /// read by the write's answer, a link down read as a drop, or a refusal given another cause.
    #[cfg(wz_write_reports)]
    #[test]
    fn a_writes_leg_reads_as_what_its_link_made_of_it() {
        use wz_capi_port::FanoutError;
        assert_eq!(of_leg(true, &Ok(0)), LinkOutcome::Sent);
        assert_eq!(
            of_leg(true, &Err(FanoutError::HeldConduit)),
            LinkOutcome::Sent,
            "a link that took it"
        );
        assert_eq!(of_leg(false, &Ok(0)), LinkOutcome::NoRoute);
        assert_eq!(
            of_leg(false, &Err(FanoutError::HeldConduit)),
            LinkOutcome::Dropped
        );
        assert_eq!(
            of_leg(false, &Err(FanoutError::Expired)),
            LinkOutcome::Dropped
        );
        assert_eq!(
            of_leg(false, &Err(FanoutError::ExceedsCapacity)),
            LinkOutcome::Refused(LinkRefusal::TooLarge)
        );
        #[cfg(feature = "publish-reached-targets")]
        assert_eq!(
            of_leg(false, &Err(FanoutError::RetriedChain)),
            LinkOutcome::Refused(LinkRefusal::Unsupported)
        );
    }
}
