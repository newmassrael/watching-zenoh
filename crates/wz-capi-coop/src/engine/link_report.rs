// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get's or a write's report of its sends, link by link (`link-report`). Each face the call is
//! sent to is noted as its leg is decided, by its link's slot and its peer's identity, read under
//! the decision's hold (`FaceWires::note_leg`), as a send not made: dropped while its link is up.
//! A leg sent after that hold knows its face by its place alone, so each entry is kept by the
//! face's place and settled by the send of the leg, in the hold or after it: a get's as its message
//! is told the face (`GetSend::told`), a write's by its leg (`ReportedLegs::settle_on`). A leg never handed
//! its link, behind another holder of its place, past its wait or with no room in the plan, so
//! reads as a send that did not leave. One left to wait for its link's room reads by what ends the
//! wait (`ReportedLegs::left_waiting`): cut off where the link or the session goes, dropped where the
//! wait is given up. Its report is told that end alone, once, for a report counts what it is told. A group is noted once its leg was written or not, by its
//! slot alone, or by each member where the report asks it. A send its link's end cut off is noted
//! or settled as such (`LinkOutcome::Aborted`), and a write's group that held no member is told so
//! (`LinkReason::NoPeer`).

#[cfg(all(test, feature = "std"))]
use wz_session_core::link_report::LinkReport;
use wz_session_core::link_report::ReportRef;
pub(super) use wz_session_core::link_report::{LinkOutcome, LinkRefusal};
use wz_session_core::link_restriction::{FaceLink, LinkSlot};
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_zid::SessionZid;

/// The index of no entry: a place not noted, or noted past the report's room.
const UNNOTED: u16 = u16::MAX;

/// The caller's report of one get or one write, and the entry each face's place was noted under.
/// Noted and settled through a shared borrow, as the report itself is (`LinkReport`): a write's
/// legs and its groups' hold the one report at once.
pub(super) struct ReportedLegs<'r> {
    report: ReportRef<'r>,
    entries: [core::cell::Cell<u16>; super::registry::LEG_FACES],
    /// The places of the legs left waiting for their links' room (`Self::left_waiting`), each until
    /// it is settled: those still here as the call lets go of its report were cut off.
    waits: core::cell::Cell<crate::arena::DroppedOn>,
    /// How many entries a write's take noted for the members of the group at each place, from the
    /// entry `entries` keeps for that place: its leg settles them all (`Self::keep_members`).
    #[cfg(all(feature = "group", wz_write_reports))]
    members: [core::cell::Cell<u16>; super::registry::LEG_FACES],
    /// Whether a write's take found the group at each place holding no member
    /// (`Self::keep_members`): its leg's entry is told so (`LinkReason::NoPeer`).
    #[cfg(all(feature = "group", wz_write_reports))]
    no_member: [core::cell::Cell<bool>; super::registry::LEG_FACES],
}

impl<'r> ReportedLegs<'r> {
    pub(super) fn new(report: ReportRef<'r>) -> Self {
        Self {
            report,
            entries: [const { core::cell::Cell::new(UNNOTED) }; super::registry::LEG_FACES],
            waits: core::cell::Cell::new(crate::arena::DroppedOn::none(0)),
            #[cfg(all(feature = "group", wz_write_reports))]
            members: [const { core::cell::Cell::new(0) }; super::registry::LEG_FACES],
            #[cfg(all(feature = "group", wz_write_reports))]
            no_member: [const { core::cell::Cell::new(false) }; super::registry::LEG_FACES],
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
        if let Some(kept) = self.entries.get(at) {
            kept.set(
                entry
                    .and_then(|entry| u16::try_from(entry).ok())
                    .unwrap_or(UNNOTED),
            );
        }
    }

    /// Note one entry for each member of a group, read row by row off `members`, by the group's
    /// `slot` and the member's identity, as a face is noted by its peer, where the report notes a
    /// group by its members: `None` where the group holds no member, else the entry the first was
    /// given (`None` past the report's room) and how many were noted, none for a report that notes
    /// a group once. The one walk of a group's members, for a get's group as for a write's, and one
    /// body: the members are read through `MemberIds`, not an iterator of the table's own shape.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn note_members(
        &self,
        slot: Option<LinkSlot>,
        members: &dyn MemberIds,
        outcome: LinkOutcome,
    ) -> Option<(Option<usize>, u16)> {
        let by_member = self.report.by_member();
        let (mut held, mut first, mut count) = (false, None, 0u16);
        for id in (0..).map_while(|row| members.id_at(row)) {
            let Some(member) = id else {
                continue;
            };
            held = true;
            if !by_member {
                break;
            }
            let entry = self.report.note(slot, Some(member), outcome);
            if count == 0 {
                first = entry;
            }
            count = count.saturating_add(1);
        }
        held.then_some((first, count))
    }

    /// Note the leg of the group whose link is `link` as `outcome`, where its members are read as
    /// it is decided (a get's, under the session's lock): once for each of `members` where the
    /// report asks it (`Self::note_members`), and once by the group's slot alone otherwise, where
    /// the group holds no member, or where there is no group to read (`None`).
    #[cfg(feature = "group")]
    pub(super) fn note_group_of(
        &self,
        link: FaceLink,
        members: Option<&dyn MemberIds>,
        outcome: LinkOutcome,
    ) {
        let slot = slot_of(link);
        let noted = members.and_then(|members| self.note_members(slot, members, outcome));
        if !matches!(noted, Some((_, 1..))) {
            let _ = self.report.note(slot, None, outcome);
        }
    }

    /// Read `members`, the members of the group at place `at`, whose link is `link`, as the take
    /// that decides a write reads them: where the report asks it, one entry for each member, noted
    /// dropped as a face is and settled by the group's leg once it was sent (`Self::note_members`,
    /// `Self::note_group`), and, where the group holds none, that its leg's entry is told so.
    /// Nothing kept for a place past the ones kept, whose leg notes the group once.
    #[cfg(all(feature = "group", wz_write_reports))]
    pub(super) fn keep_members(&self, at: usize, link: FaceLink, members: &dyn MemberIds) {
        let (Some(first), Some(count), Some(none)) = (
            self.entries.get(at),
            self.members.get(at),
            self.no_member.get(at),
        ) else {
            return;
        };
        match self.note_members(slot_of(link), members, LinkOutcome::Dropped) {
            None => none.set(true),
            Some((entry, kept @ 1..)) => {
                first.set(
                    entry
                        .and_then(|entry| u16::try_from(entry).ok())
                        .unwrap_or(UNNOTED),
                );
                count.set(kept);
            }
            Some(_) => {}
        }
    }

    /// Note the leg of a write's group at place `at`, whose link is `link`, as `outcome`: the
    /// entries its take kept for the group's members settled (`Self::keep_members`), or one entry
    /// by the group's slot alone where it kept none, told that no member was there where its take
    /// found none.
    #[cfg(all(feature = "group", wz_write_reports))]
    pub(super) fn note_group(&self, at: usize, link: FaceLink, outcome: LinkOutcome) {
        self.waits_no_more(at);
        let kept = self.members.get(at).map_or(0, core::cell::Cell::get);
        if kept == 0 {
            let entry = self.report.note(slot_of(link), None, outcome);
            if let Some(entry) =
                entry.filter(|_| self.no_member.get(at).is_some_and(core::cell::Cell::get))
            {
                self.report
                    .tell_reason(entry, wz_session_core::link_report::LinkReason::NoPeer);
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

    /// The send of the face at place `at` came to `outcome`, as its leg was written. A place
    /// never noted, or noted past the report's room, settles nothing.
    // Out of line: a get settles a leg at each place it may end, and a write at its own.
    #[inline(never)]
    pub(super) fn settle(&self, at: usize, outcome: LinkOutcome) {
        self.waits_no_more(at);
        if let Some(entry) = self.entry_of(at) {
            self.report.settle(entry, outcome);
        }
    }

    /// The legs of the faces `on` found no room on their links. A wait with nothing held may end
    /// with no pass that finds the link, or the session, still there, so a leg left waiting that no
    /// pass settles is cut off by its link's end, told as the call lets go of its report
    /// (`Drop`); one `given_up`, whose sender waits no more, is dropped.
    #[cfg(any(
        wz_issue_waits,
        all(
            wz_write_reports,
            feature = "push",
            any(
                wz_send_waits,
                all(
                    feature = "publish-reached-targets",
                    feature = "admission-retry",
                    feature = "listen"
                )
            )
        )
    ))]
    #[inline(never)]
    pub(super) fn left_waiting(&self, on: &crate::arena::DroppedOn, given_up: bool) {
        let mut waits = self.waits.get();
        let mut from = 0;
        while let Some(at) = on.next_from(from) {
            from = at.saturating_add(1);
            if given_up {
                self.settle(at, LinkOutcome::Dropped);
            } else {
                waits.insert(at);
            }
        }
        if !given_up {
            self.waits.set(waits);
        }
    }

    /// The leg at place `at` waits for its link's room no more, its end known.
    fn waits_no_more(&self, at: usize) {
        let mut waits = self.waits.get();
        if waits.contains(at) {
            waits.set(at, false);
            self.waits.set(waits);
        }
    }

    /// The entry the face at place `at` was noted under, where it was noted within the room.
    fn entry_of(&self, at: usize) -> Option<usize> {
        self.entries
            .get(at)
            .map(core::cell::Cell::get)
            .filter(|entry| *entry != UNNOTED)
            .map(usize::from)
    }
}

impl Drop for ReportedLegs<'_> {
    /// The call is over: a leg it left waiting that no pass settled lost its link in the wait.
    fn drop(&mut self) {
        let waits = self.waits.get();
        let mut from = 0;
        while let Some(at) = waits.next_from(from) {
            from = at.saturating_add(1);
            if let Some(entry) = self.entry_of(at) {
                self.report.settle(entry, LinkOutcome::Aborted);
            }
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

/// A group's members as a report reads them, row by row (`ReportedLegs::note_members`): the walk
/// is one body for every table, each row read through this one call.
#[cfg(feature = "group")]
pub(super) trait MemberIds {
    /// The identity of the member at row `row`: `None` past the last row, `Some(None)` for a
    /// row no member holds. Rows run from 0 with no gap.
    fn id_at(&self, row: usize) -> Option<Option<&SessionZid>>;
}

/// What one send of a write's leg on a face or a group came to: `took` where the link or the
/// group took it; otherwise what the send answered the write, a link that was down passed over as
/// no failure (`leg_failure`), one lost under the send cut off by its end, a refusal of its size the link's refusal of a message too large, a
/// chain no retry begins (`FanoutError::RetriedChain`, of a list alone, whose retry is reported)
/// one it cannot carry out as stated, and every other failure a send that did not leave for want
/// of room or time.
#[cfg(wz_write_reports)]
pub(super) fn of_leg(took: bool, failed: Option<wz_capi_port::FanoutError>) -> LinkOutcome {
    use wz_capi_port::FanoutError;
    match (took, failed) {
        (true, _) => LinkOutcome::Sent,
        (false, None) => LinkOutcome::NoRoute,
        (false, Some(FanoutError::LinkLost)) => LinkOutcome::Aborted,
        (false, Some(FanoutError::ExceedsCapacity)) => LinkOutcome::Refused(LinkRefusal::TooLarge),
        #[cfg(feature = "publish-reached-targets")]
        (false, Some(FanoutError::RetriedChain)) => LinkOutcome::Refused(LinkRefusal::Unsupported),
        (false, Some(_)) => LinkOutcome::Dropped,
    }
}

/// What a send came to whose link's sends are closed once it returns, `took` being whether the link
/// answered that it took it: cut off by the link's end, but for the send whose own wait for room was
/// spent on a link that is closed for it (`tx-expiry-keeps-session` off), which the link answers as
/// taken. The face's place is held over the send, which found the link open if it was taken, so no
/// other send ordered that close.
pub(super) fn of_closed<C: wz_runtime_coop::ClockSource + 'static, D: ?Sized + super::DynSink>(
    actions: &super::LinkActions<C, D>,
    took: bool,
) -> LinkOutcome {
    if took && actions.congestion_close_ordered() {
        LinkOutcome::Dropped
    } else {
        LinkOutcome::Aborted
    }
}

/// What a send its link refused for `why` came to: a link already gone is no route, a send the
/// link had no room for or gave up waiting on is dropped, and every other refusal is the link's,
/// by its cause: a message past the codec's bound too large, one the build
/// writes no codec for or the link cannot carry unsupported, its egress gate's, and any other with
/// no cause kept.
pub(super) fn refused(why: Option<SendWireError>) -> LinkOutcome {
    match why {
        Some(SendWireError::TransportUnavailable | SendWireError::NotCarried) => {
            LinkOutcome::NoRoute
        }
        Some(
            SendWireError::HeldConduit
            | SendWireError::NoRoom
            | SendWireError::Expired
            | SendWireError::FragmentTxBudgetExhausted,
        ) => LinkOutcome::Dropped,
        Some(SendWireError::Codec(_)) => LinkOutcome::Refused(LinkRefusal::TooLarge),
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
    #[cfg(feature = "group")]
    use wz_session_core::link_report::LinkReason;

    /// A group's member rows as a test lays them out, `None` for a row no member holds.
    #[cfg(feature = "group")]
    struct Rows<'a>(&'a [Option<SessionZid>]);

    #[cfg(feature = "group")]
    impl MemberIds for Rows<'_> {
        fn id_at(&self, row: usize) -> Option<Option<&SessionZid>> {
            self.0.get(row).map(Option::as_ref)
        }
    }

    type Entry = (Option<LinkSlot>, Option<SessionZid>, LinkOutcome);

    /// A report of two entries and the notes past them.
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
    /// found a member in is told no reason, nor one whose members the take did not read (its
    /// session ended). Turned red by `note_group` telling no reason, by `keep_members` marking
    /// no group empty, or marking one empty that holds a member because the report notes a group
    /// once (`note_members` leaving the walk before it found one).
    #[cfg(all(feature = "group", wz_write_reports))]
    #[test]
    fn a_writes_group_its_take_found_empty_is_told_no_peer() {
        let member = SessionZid::from_array([0xc1]);
        for report in [Many::default(), Many::by_member()] {
            let reported = ReportedLegs::new(ReportRef::of(&report));
            reported.keep_members(0, FaceLink::UNNAMED, &Rows(&[None, None]));
            reported.keep_members(1, FaceLink::UNNAMED, &Rows(&[None, Some(member)]));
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
        let unread = Many::default();
        ReportedLegs::new(ReportRef::of(&unread)).note_group(
            0,
            FaceLink::UNNAMED,
            LinkOutcome::NoRoute,
        );
        assert!(
            unread.reasons().is_empty(),
            "CONTROL: a group whose members were not read is told nothing"
        );
    }

    /// A group read as it is decided is noted once for each member where the report asks it, by
    /// the member's id and the group's outcome, and once by its slot alone where the report does
    /// not ask it, the group holds no member, or there is no group to read; a row no member holds
    /// is passed over. Turned red by members noted where the report did not ask, a group that
    /// holds none left unnoted, a member's entry without its id, or a walk that ends at a free row.
    #[cfg(feature = "group")]
    #[test]
    fn a_group_is_noted_once_for_each_member_where_the_report_asks_it() {
        let slot = slot_of(FaceLink::UNNAMED);
        let members = [
            SessionZid::from_array([0xa1]),
            SessionZid::from_array([0xa2]),
        ];
        let per_member = Many::by_member();
        ReportedLegs::new(ReportRef::of(&per_member)).note_group_of(
            FaceLink::UNNAMED,
            Some(&Rows(&[Some(members[0]), None, Some(members[1])])),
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
        ReportedLegs::new(ReportRef::of(&none)).note_group_of(
            FaceLink::UNNAMED,
            Some(&Rows(&[None])),
            LinkOutcome::NoRoute,
        );
        assert_eq!(
            none.entries(),
            vec![(slot, None, LinkOutcome::NoRoute)],
            "a group with no member, once"
        );
        let unread = Many::by_member();
        ReportedLegs::new(ReportRef::of(&unread)).note_group_of(
            FaceLink::UNNAMED,
            None,
            LinkOutcome::Aborted,
        );
        assert_eq!(
            unread.entries(),
            vec![(slot, None, LinkOutcome::Aborted)],
            "a group whose members are not read, once"
        );
        let once = Many::default();
        ReportedLegs::new(ReportRef::of(&once)).note_group_of(
            FaceLink::UNNAMED,
            Some(&Rows(&[Some(members[0]), Some(members[1])])),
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
        let reported = ReportedLegs::new(ReportRef::of(&report));
        // A face noted before the group, as the take notes the faces first.
        reported.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Dropped);
        reported.keep_members(1, FaceLink::UNNAMED, &Rows(&members.map(Some)));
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
        let reported = ReportedLegs::new(ReportRef::of(&once));
        reported.keep_members(1, FaceLink::UNNAMED, &Rows(&members.map(Some)));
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
        let reported = ReportedLegs::new(ReportRef::of(&two));
        let node = SessionZid::from_array([0xc1]);
        #[cfg(feature = "link-sets")]
        let (link, slot) = (FaceLink::of(LinkSlot::listener(0)), LinkSlot::listener(0));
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

    /// A refusal is told by its cause: a message its codec cannot write is too large, one the
    /// build writes no codec for is unsupported, and the gate's is the gate's. Turned red by a
    /// cause read as another, or every refusal folded into one with no cause.
    #[test]
    fn a_refusal_is_noted_by_its_cause() {
        assert_eq!(
            refused(Some(SendWireError::Codec(
                sce_forge_runtime::codec::CodecError::LengthOutOfRange
            ))),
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
    #[test]
    fn the_write_settles_the_entry_its_face_was_noted_under() {
        let last = super::super::registry::LEG_FACES - 1;
        let two = Two::default();
        let reported = ReportedLegs::new(ReportRef::of(&two));
        reported.note_face(last, FaceLink::UNNAMED, None, LinkOutcome::Sent);
        reported.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Sent);
        reported.settle(0, LinkOutcome::Refused(LinkRefusal::Unstated));
        assert_eq!(two.entry(0).map(|entry| entry.2), Some(LinkOutcome::Sent));
        assert_eq!(
            two.entry(1).map(|entry| entry.2),
            Some(LinkOutcome::Refused(LinkRefusal::Unstated))
        );
        // The report is full: a place noted now is past its room.
        let later = ReportedLegs::new(ReportRef::of(&two));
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

    /// A leg left waiting for its link's room is told its report once, by what ended the wait:
    /// dropped where it was given up or a later pass dropped it, sent where a pass was taken, and cut
    /// off where the call let go of its report with no pass having come to it. Turned red by a report
    /// told of a wait before it ended (`ReportedLegs::left_waiting`), whose counts take none of it
    /// back, or by one told nothing of a leg its link's end cut off.
    #[cfg(any(
        wz_issue_waits,
        all(
            wz_write_reports,
            feature = "push",
            any(
                wz_send_waits,
                all(
                    feature = "publish-reached-targets",
                    feature = "admission-retry",
                    feature = "listen"
                )
            )
        )
    ))]
    #[test]
    fn a_leg_left_waiting_is_told_once_by_what_ended_its_wait() {
        /// The ends a report is told, one after another.
        #[derive(Debug, Default)]
        struct Told(Mutex<Vec<(usize, LinkOutcome)>>);
        impl LinkReport for Told {
            fn note(
                &self,
                _: Option<LinkSlot>,
                _: Option<&SessionZid>,
                _: LinkOutcome,
            ) -> Option<usize> {
                Some(7)
            }
            fn settle(&self, entry: usize, outcome: LinkOutcome) {
                self.0.lock().unwrap().push((entry, outcome));
            }
        }
        let on_the_first = || {
            let mut on = crate::arena::DroppedOn::none(0);
            on.insert(0);
            on
        };
        type End<'a> = &'a dyn Fn(&ReportedLegs<'_>);
        let ends: [(End<'_>, LinkOutcome); 4] = [
            (
                &|legs| legs.left_waiting(&on_the_first(), true),
                LinkOutcome::Dropped,
            ),
            (
                &|legs| legs.settle(0, LinkOutcome::Dropped),
                LinkOutcome::Dropped,
            ),
            (&|legs| legs.settle(0, LinkOutcome::Sent), LinkOutcome::Sent),
            (&|_| {}, LinkOutcome::Aborted),
        ];
        for (end, outcome) in ends {
            let told = Told::default();
            let legs = ReportedLegs::new(ReportRef::of(&told));
            legs.note_face(0, FaceLink::UNNAMED, None, LinkOutcome::Dropped);
            for _pass in 0..2 {
                legs.left_waiting(&on_the_first(), false);
            }
            assert!(told.0.lock().unwrap().is_empty(), "it waits: {outcome:?}");
            end(&legs);
            drop(legs);
            assert_eq!(*told.0.lock().unwrap(), [(7, outcome)]);
        }
    }

    /// The mark of a drop its answer does not tell (`SessionLinkActions::note_untold_drop`) takes no
    /// memory of its own of a link: the marks of a byte each, this one among them, lie in the one
    /// word between the link's counters and its parameters that the others begin without it. The
    /// builds left out hold marks more, which reach the next word. Turned red by a mark past the
    /// first.
    #[cfg(not(any(
        feature = "interceptors",
        feature = "static-key-ids",
        feature = "transport-closed-whole"
    )))]
    #[test]
    fn the_mark_of_an_untold_drop_takes_no_memory_of_its_own() {
        use super::super::{CoopTime, LinkRuntime, SinkOf};
        use core::mem::{offset_of, size_of};
        type Clock = wz_runtime_posix::host::Clock;
        type Links = crate::tests::HostLinks;
        type Kernel = wz_session_core::session_actions::SessionCore<
            LinkRuntime<Clock, SinkOf<Links>>,
            CoopTime<Clock>,
        >;
        let counters_and_marks =
            offset_of!(Kernel, params) - offset_of!(Kernel, next_outbound_request_id);
        assert_eq!(counters_and_marks, 2 * size_of::<u64>());
    }

    /// A write's leg reads as what its link made of it: taken is sent whatever the write was
    /// answered, a link down is no route, a refusal of its size is the link's refusal of a message
    /// too large, and a drop for want of room or time is a drop. Turned red by a leg the link took
    /// read by the write's answer, a link down read as a drop, or a refusal given another cause.
    #[cfg(wz_write_reports)]
    #[test]
    fn a_writes_leg_reads_as_what_its_link_made_of_it() {
        use wz_capi_port::FanoutError;
        assert_eq!(of_leg(true, None), LinkOutcome::Sent);
        assert_eq!(
            of_leg(true, Some(FanoutError::HeldConduit)),
            LinkOutcome::Sent,
            "a link that took it"
        );
        assert_eq!(of_leg(false, None), LinkOutcome::NoRoute);
        assert_eq!(
            of_leg(false, Some(FanoutError::LinkLost)),
            LinkOutcome::Aborted,
            "a link lost under it"
        );
        assert_eq!(
            of_leg(false, Some(FanoutError::HeldConduit)),
            LinkOutcome::Dropped
        );
        assert_eq!(
            of_leg(false, Some(FanoutError::Expired)),
            LinkOutcome::Dropped
        );
        assert_eq!(
            of_leg(false, Some(FanoutError::ExceedsCapacity)),
            LinkOutcome::Refused(LinkRefusal::TooLarge)
        );
        #[cfg(feature = "publish-reached-targets")]
        assert_eq!(
            of_leg(false, Some(FanoutError::RetriedChain)),
            LinkOutcome::Refused(LinkRefusal::Unsupported)
        );
    }
}
