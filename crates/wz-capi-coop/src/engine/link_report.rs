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
//! written or not, by its slot alone: no one node answers for a group. Where the engine judged why
//! a send came to its outcome, a link's end cutting it off or a group with no member, the entry is
//! told so (`LinkReason`).

use wz_session_core::link_report::LinkReport;
pub(super) use wz_session_core::link_report::{LinkOutcome, LinkReason, LinkRefusal};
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
    /// How many entries a write's take noted for the members of the group at each place, from the
    /// entry `entries` keeps for that place: its leg settles them all (`Self::keep_members`).
    #[cfg(all(feature = "group", wz_write_reports))]
    members: [core::cell::Cell<u16>; super::registry::LEG_FACES],
    /// Whether a write's take found the group at each place holding no member
    /// (`Self::keep_no_member`): its leg's entry is told so (`LinkReason::NoPeer`).
    #[cfg(all(feature = "group", wz_write_reports))]
    no_member: [core::cell::Cell<bool>; super::registry::LEG_FACES],
}

impl<'r> ReportedLegs<'r> {
    pub(super) fn new(report: &'r dyn LinkReport) -> Self {
        Self {
            report,
            #[cfg(any(feature = "threads", wz_write_reports))]
            entries: [const { core::cell::Cell::new(UNNOTED) }; super::registry::LEG_FACES],
            #[cfg(all(feature = "group", wz_write_reports))]
            members: [const { core::cell::Cell::new(0) }; super::registry::LEG_FACES],
            #[cfg(all(feature = "group", wz_write_reports))]
            no_member: [const { core::cell::Cell::new(false) }; super::registry::LEG_FACES],
        }
    }

    /// Whether a group is noted once for each of its members (`LinkReport::by_member`).
    #[cfg(feature = "group")]
    pub(super) fn by_member(&self) -> bool {
        self.report.by_member()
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
        let _ = self.note_face_entry(at, link, node, outcome);
    }

    /// [`Self::note_face`], answering the entry the report gave the face.
    fn note_face_entry(
        &self,
        at: usize,
        link: FaceLink,
        node: Option<&SessionZid>,
        outcome: LinkOutcome,
    ) -> Option<usize> {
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
        let _ = at;
        entry
    }

    /// Note the leg decided for the face at place `at`, whose link is `link` and whose peer
    /// announced `node`, as a send its link's end cut off under the call: no route, told why
    /// (`LinkReason::Aborted`).
    pub(super) fn note_face_aborted(&self, at: usize, link: FaceLink, node: Option<&SessionZid>) {
        if let Some(entry) = self.note_face_entry(at, link, node, LinkOutcome::NoRoute) {
            self.report.tell_reason(entry, LinkReason::Aborted);
        }
    }

    /// Note one entry for each of `members` by the group's `slot` and the member's identity, as
    /// a face is noted by its peer, where the report notes a group by its members: the entry the
    /// first was given (`None` past the report's room) and how many were noted, none for a report
    /// that notes a group once. The one walk of a group's members, for a get's group as for
    /// a write's.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn note_members(
        &self,
        slot: Option<LinkSlot>,
        members: impl Iterator<Item = SessionZid>,
        outcome: LinkOutcome,
    ) -> (Option<usize>, u16) {
        let (mut first, mut count) = (None, 0u16);
        if !self.by_member() {
            return (first, count);
        }
        for member in members {
            let entry = self.report.note(slot, Some(&member), outcome);
            if count == 0 {
                first = entry;
            }
            count = count.saturating_add(1);
        }
        (first, count)
    }

    /// Note the leg of the group whose link is `link` as `outcome`, where its members are read as
    /// it is decided (a get's, under the session's lock): once for each of `members` where the
    /// report asks it (`Self::note_members`), and once by the group's slot alone otherwise, or where
    /// the group holds no member.
    #[cfg(feature = "group")]
    pub(super) fn note_group_of(
        &self,
        link: FaceLink,
        members: impl Iterator<Item = SessionZid>,
        outcome: LinkOutcome,
    ) {
        let slot = slot_of(link);
        if self.note_members(slot, members, outcome).1 == 0 {
            let _ = self.report.note(slot, None, outcome);
        }
    }

    /// Note, where the report asks it, one entry for each of `members` of the group at place `at`,
    /// whose link is `link`, as the take that decides a write reads them (`Self::note_members`):
    /// noted dropped, as a face is, and settled by the group's leg once it was sent
    /// (`Self::note_group`). Nothing for a report that notes a group once, for a group that holds
    /// no member, nor for a place past the ones kept, whose leg notes the group once.
    #[cfg(all(feature = "group", wz_write_reports))]
    pub(super) fn keep_members(
        &self,
        at: usize,
        link: FaceLink,
        members: impl Iterator<Item = SessionZid>,
    ) {
        let (Some(first), Some(count)) = (self.entries.get(at), self.members.get(at)) else {
            return;
        };
        let (entry, kept) = self.note_members(slot_of(link), members, LinkOutcome::Dropped);
        if kept > 0 {
            first.set(
                entry
                    .and_then(|entry| u16::try_from(entry).ok())
                    .unwrap_or(UNNOTED),
            );
            count.set(kept);
        }
    }

    /// A write's take found the group at place `at` holding no member: its leg's entry is told
    /// so (`Self::note_group`).
    #[cfg(all(feature = "group", wz_write_reports))]
    pub(super) fn keep_no_member(&self, at: usize) {
        if let Some(none) = self.no_member.get(at) {
            none.set(true);
        }
    }

    /// Note the leg of a write's group at place `at`, whose link is `link`, as `outcome`: the
    /// entries its take kept for the group's members settled (`Self::keep_members`), or one entry
    /// by the group's slot alone where it kept none, told that no member was there where its take
    /// found none (`Self::keep_no_member`).
    #[cfg(all(feature = "group", wz_write_reports))]
    pub(super) fn note_group(&self, at: usize, link: FaceLink, outcome: LinkOutcome) {
        let kept = self.members.get(at).map_or(0, core::cell::Cell::get);
        if kept == 0 {
            let entry = self.report.note(slot_of(link), None, outcome);
            if let Some(entry) =
                entry.filter(|_| self.no_member.get(at).is_some_and(core::cell::Cell::get))
            {
                self.report.tell_reason(entry, LinkReason::NoPeer);
            }
            return;
        }
        let first = self.entries.get(at).map_or(UNNOTED, core::cell::Cell::get);
        if first == UNNOTED {
            return;
        }
        // The take noted the members one after another, so their entries follow the first; one
        // past the report's room settles nothing.
        for entry in 0..kept {
            self.report.settle(
                usize::from(first).saturating_add(usize::from(entry)),
                outcome,
            );
        }
    }

    /// The send of the face at place `at` came to `outcome` at the plan's write, or at the write
    /// of a put's leg. A place never noted, or noted past the report's room, settles nothing.
    #[cfg(any(feature = "threads", wz_write_reports))]
    pub(super) fn settle(&self, at: usize, outcome: LinkOutcome) {
        if let Some(entry) = self.entry_of(at) {
            self.report.settle(entry, outcome);
        }
    }

    /// The face at place `at`, which the decision found up, held no link by its write: its send
    /// was cut off by its link's end, settled as no route and told why (`LinkReason::Aborted`).
    #[cfg(any(feature = "threads", wz_write_reports))]
    pub(super) fn settle_aborted(&self, at: usize) {
        if let Some(entry) = self.entry_of(at) {
            self.report.settle(entry, LinkOutcome::NoRoute);
            self.report.tell_reason(entry, LinkReason::Aborted);
        }
    }

    /// The entry the face at place `at` was noted under, where it was noted within the room.
    #[cfg(any(feature = "threads", wz_write_reports))]
    fn entry_of(&self, at: usize) -> Option<usize> {
        self.entries
            .get(at)
            .map(core::cell::Cell::get)
            .filter(|entry| *entry != UNNOTED)
            .map(usize::from)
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

    /// A report of two entries, the notes past them, and each reason told, by entry.
    #[derive(Debug, Default)]
    struct Two {
        entries: Mutex<([Option<Entry>; 2], usize)>,
        reasons: Mutex<Vec<(usize, LinkReason)>>,
    }

    impl Two {
        fn reasons(&self) -> Vec<(usize, LinkReason)> {
            self.reasons.lock().unwrap().clone()
        }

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

        fn tell_reason(&self, entry: usize, reason: LinkReason) {
            self.reasons.lock().unwrap().push((entry, reason));
        }
    }

    /// A send its link's end cut off under the call is noted no route and told so, whether its
    /// face is noted so as its leg is decided or settled so once the write found its link gone; a
    /// face noted or settled otherwise is told no reason, and a place never noted settles nothing.
    /// Turned red by `note_face_aborted` or `settle_aborted` telling no reason, or noting
    /// another outcome.
    #[test]
    fn a_send_its_links_end_cut_off_is_noted_aborted() {
        let two = Two::default();
        let reported = ReportedLegs::new(&two);
        reported.note_face_aborted(0, FaceLink::UNNAMED, None);
        assert_eq!(
            two.entry(0).map(|entry| entry.2),
            Some(LinkOutcome::NoRoute)
        );
        assert_eq!(two.reasons(), vec![(0, LinkReason::Aborted)]);
        reported.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Dropped);
        assert_eq!(
            two.reasons().len(),
            1,
            "CONTROL: a face noted dropped, no reason"
        );
        // A build may hold one place alone: the settle is read off a report of its own.
        #[cfg(any(feature = "threads", wz_write_reports))]
        {
            let later = Two::default();
            let reported = ReportedLegs::new(&later);
            reported.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Dropped);
            reported.settle(0, LinkOutcome::NoRoute);
            assert!(
                later.reasons().is_empty(),
                "CONTROL: a plain settle, no reason"
            );
            reported.settle_aborted(0);
            assert_eq!(
                later.entry(0).map(|entry| entry.2),
                Some(LinkOutcome::NoRoute)
            );
            assert_eq!(later.reasons(), vec![(0, LinkReason::Aborted)]);
            reported.settle_aborted(super::super::registry::LEG_FACES);
            assert_eq!(later.reasons().len(), 1, "a place past the column");
        }
    }

    /// A report of any count of entries that notes a group by its members where `by_member`.
    #[cfg(feature = "group")]
    #[derive(Debug, Default)]
    struct Many {
        entries: Mutex<Vec<Entry>>,
        by_member: bool,
        reasons: Mutex<Vec<(usize, LinkReason)>>,
    }

    #[cfg(feature = "group")]
    impl Many {
        fn by_member() -> Self {
            Self {
                by_member: true,
                ..Self::default()
            }
        }

        fn entries(&self) -> Vec<Entry> {
            self.entries.lock().unwrap().clone()
        }

        #[cfg(wz_write_reports)]
        fn reasons(&self) -> Vec<(usize, LinkReason)> {
            self.reasons.lock().unwrap().clone()
        }
    }

    #[cfg(feature = "group")]
    impl LinkReport for Many {
        fn note(
            &self,
            slot: Option<LinkSlot>,
            node: Option<&SessionZid>,
            outcome: LinkOutcome,
        ) -> Option<usize> {
            let mut entries = self.entries.lock().unwrap();
            entries.push((slot, node.copied(), outcome));
            Some(entries.len() - 1)
        }

        fn settle(&self, entry: usize, outcome: LinkOutcome) {
            if let Some(noted) = self.entries.lock().unwrap().get_mut(entry) {
                noted.2 = outcome;
            }
        }

        fn by_member(&self) -> bool {
            self.by_member
        }

        fn tell_reason(&self, entry: usize, reason: LinkReason) {
            self.reasons.lock().unwrap().push((entry, reason));
        }
    }

    /// A write's group its take found holding no member is noted once at its leg and told that no
    /// member was there, whether the report notes a group once or by its members; a group the take
    /// found members in is told no reason. Turned red by `note_group` telling no reason, or one
    /// told where the take found members (`keep_no_member` read for another place).
    #[cfg(all(feature = "group", wz_write_reports))]
    #[test]
    fn a_writes_group_its_take_found_empty_is_told_no_peer() {
        let member = SessionZid::from_array([0xc1]);
        for report in [Many::default(), Many::by_member()] {
            let reported = ReportedLegs::new(&report);
            reported.keep_no_member(0);
            reported.keep_members(0, FaceLink::UNNAMED, core::iter::empty());
            reported.keep_members(1, FaceLink::UNNAMED, core::iter::once(member));
            reported.note_group(0, FaceLink::UNNAMED, LinkOutcome::Sent);
            reported.note_group(1, FaceLink::UNNAMED, LinkOutcome::Sent);
            let entries = report.entries();
            let empty = entries
                .iter()
                .position(|entry| entry.1.is_none())
                .expect("the empty group's one entry");
            assert_eq!(entries[empty].2, LinkOutcome::Sent);
            assert_eq!(
                report.reasons(),
                vec![(empty, LinkReason::NoPeer)],
                "the empty group's alone: {entries:?}"
            );
        }
    }

    /// A group read as it is decided is noted once for each member where the report asks it, by
    /// the member's id and the group's outcome, and once by its slot alone where the report does
    /// not ask it or the group holds no member. Turned red by members noted where the report did
    /// not ask, a group that holds none left unnoted, or a member's entry without its id.
    #[cfg(feature = "group")]
    #[test]
    fn a_group_is_noted_once_for_each_member_where_the_report_asks_it() {
        let slot = slot_of(FaceLink::UNNAMED);
        let members = [
            SessionZid::from_array([0xa1]),
            SessionZid::from_array([0xa2]),
        ];
        let per_member = Many::by_member();
        ReportedLegs::new(&per_member).note_group_of(
            FaceLink::UNNAMED,
            members.into_iter(),
            LinkOutcome::Dropped,
        );
        assert_eq!(
            per_member.entries(),
            members
                .iter()
                .map(|member| (slot, Some(*member), LinkOutcome::Dropped))
                .collect::<Vec<_>>()
        );
        let none = Many::by_member();
        ReportedLegs::new(&none).note_group_of(
            FaceLink::UNNAMED,
            core::iter::empty(),
            LinkOutcome::NoRoute,
        );
        assert_eq!(
            none.entries(),
            vec![(slot, None, LinkOutcome::NoRoute)],
            "a group with no member, once"
        );
        let once = Many::default();
        ReportedLegs::new(&once).note_group_of(
            FaceLink::UNNAMED,
            members.into_iter(),
            LinkOutcome::Sent,
        );
        assert_eq!(
            once.entries(),
            vec![(slot, None, LinkOutcome::Sent)],
            "CONTROL: a report that does not ask notes the group once"
        );
    }

    /// A write's take keeps one entry for each member of a group, noted dropped, and the group's
    /// leg settles every one of them with what the group's send came to; a group whose take kept
    /// none is noted once at its leg, and a report that does not ask keeps none. Turned red by a
    /// leg that notes the group again over its members, settles only the first member, or by
    /// members kept for a report that notes a group once.
    #[cfg(all(feature = "group", wz_write_reports))]
    #[test]
    fn a_writes_group_leg_settles_the_entries_its_take_kept_for_its_members() {
        let slot = slot_of(FaceLink::UNNAMED);
        let members = [
            SessionZid::from_array([0xb1]),
            SessionZid::from_array([0xb2]),
        ];
        let report = Many::by_member();
        let reported = ReportedLegs::new(&report);
        // A face noted before the group, as the take notes the faces first.
        reported.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Dropped);
        reported.keep_members(1, FaceLink::UNNAMED, members.into_iter());
        assert_eq!(
            report
                .entries()
                .iter()
                .map(|entry| entry.2)
                .collect::<Vec<_>>(),
            vec![LinkOutcome::Dropped; 3],
            "the members noted as sends not made yet"
        );
        reported.note_group(1, FaceLink::UNNAMED, LinkOutcome::Sent);
        assert_eq!(
            report.entries()[1..],
            [
                (slot, Some(members[0]), LinkOutcome::Sent),
                (slot, Some(members[1]), LinkOutcome::Sent),
            ]
        );
        assert_eq!(
            report.entries()[0].2,
            LinkOutcome::Dropped,
            "the face's own"
        );
        // A group at a place no member was kept for is noted once at its leg.
        reported.note_group(0, FaceLink::UNNAMED, LinkOutcome::NoRoute);
        assert_eq!(report.entries().len(), 4);
        assert_eq!(report.entries()[3], (slot, None, LinkOutcome::NoRoute));
        let once = Many::default();
        let reported = ReportedLegs::new(&once);
        reported.keep_members(1, FaceLink::UNNAMED, members.into_iter());
        assert!(
            once.entries().is_empty(),
            "nothing kept where a group is noted once"
        );
        reported.note_group(1, FaceLink::UNNAMED, LinkOutcome::Sent);
        assert_eq!(
            once.entries(),
            vec![(slot, None, LinkOutcome::Sent)],
            "CONTROL: the group once"
        );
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
