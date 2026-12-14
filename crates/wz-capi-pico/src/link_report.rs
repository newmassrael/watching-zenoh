// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The report of what became of each send of one get, link by link (`zext_link_report_t`): an
//! array the program owns, which the engine fills with one entry for each face or group a send of
//! the get was decided for, in the order it decided them, and the count of the sends that found no
//! room left in it. The report is the `report` member of `zext_get`'s options (`link-report`).
//! Nothing is allocated: the entries are the program's, and so are the counts, zero from the door's
//! read of the report on and counted in it as the entries are written. zenoh-pico reports no link
//! apart.

/// The slot of an entry for a link no slot names (a port past the slots `zext_link_set_t`
/// numbers).
pub const ZEXT_LINK_SLOT_NONE: u8 = u8::MAX;

/// Why a send came to its outcome, where the engine judged more than the outcome says (a
/// `ZEXT_SEND_REASON_*` value).
pub type zext_send_reason_t = u8;
/// `reason`: nothing judged beyond the outcome; what a library before the member writes.
pub const ZEXT_SEND_REASON_NONE: zext_send_reason_t = 0;
/// `reason`: the link was up when the operation was decided for it and ended within the call that
/// sent it, or before, so whether the send reached the peer is not known; the outcome no route.
pub const ZEXT_SEND_REASON_ABORTED: zext_send_reason_t = 1;
/// `reason`: the group held no member when its send was decided, no node there to take it.
pub const ZEXT_SEND_REASON_NO_PEER: zext_send_reason_t = 2;

/// What became of one send on one link or group: the link's slot, as `zext_link_set_t` numbers
/// it, what became of the send (a `ZEXT_SEND_*` value), the code the operation answers for a send
/// that came to it, why it came to it where the engine judged that, and the node at the link's far
/// end, all zero for a group or a peer that named none.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_link_outcome_t {
    pub slot: u8,
    pub outcome: u8,
    pub result: crate::result::ZResult,
    pub reason: zext_send_reason_t,
    /// Written zero.
    pub reserved: [u8; 4],
    pub node: crate::zid::z_id_t,
}

/// How a report notes a group's send: once, by the group's slot alone.
pub const ZEXT_GROUP_ENTRIES_ONCE: u8 = 0;
/// How a report notes a group's send: once for each member the group's table holds as the send is
/// decided, by the member's id, and once by the slot alone for a group that holds none.
pub const ZEXT_GROUP_ENTRIES_PER_MEMBER: u8 = 1;

/// The program's report of a get's sends. `entries` and `capacity` are the program's; `count`
/// and `past_capacity` are written by the door, on every path it read the report on.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_link_report_t {
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The program's array of `capacity` entries; NULL with a capacity of zero.
    pub entries: *mut zext_link_outcome_t,
    pub capacity: usize,
    /// The entries written, from the first.
    pub count: usize,
    /// The sends that found no room left in the array.
    pub past_capacity: usize,
    /// How a group's send is noted: `ZEXT_GROUP_ENTRIES_ONCE`, a program's built before the
    /// member, or `ZEXT_GROUP_ENTRIES_PER_MEMBER`.
    pub group_entries: u8,
    /// Zero.
    pub reserved_group_entries: [u8; 7],
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults (no entry, no
// room, a group once).
#[cfg(feature = "link-report")]
unsafe impl crate::sized_in::SizedIn for zext_link_report_t {
    const BASE: usize = core::mem::offset_of!(zext_link_report_t, group_entries);
}

/// The operation a report is of: an entry's code is the one that operation answers for a send
/// that came to the entry's outcome.
#[cfg(feature = "link-report")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReportOf {
    /// A get (`zext_get`).
    Get,
    /// A put or a delete (`zext_put` and its kin, `publication-fallback`).
    #[cfg(feature = "publication-fallback")]
    Write,
}

/// What counts the sends of one get or write: a program's report a door read and found it can
/// fill, where it lies, which holds its own counts.
#[cfg(feature = "link-report")]
pub(crate) struct ReportOut {
    /// None where no program handed one (`ReportOut::unread`).
    at: Option<core::ptr::NonNull<zext_link_report_t>>,
    /// The operation the report is of: the code each entry holds is the one it answers.
    of: ReportOf,
    /// Whether a group's send is noted once for each of its members.
    by_member: bool,
    /// The sends noted, with a program's report or without one.
    #[cfg(feature = "publication-reached-targets")]
    made: core::cell::Cell<usize>,
    /// The sends settled as taken by their links, those past the array's room among them.
    #[cfg(feature = "publication-reached-targets")]
    took: core::cell::Cell<usize>,
}

/// What a note past the array's room answers: no entry, or, where a write to a list of nodes is
/// answered by how many of its links took it, an index past every entry, under which the engine
/// settles the send all the same. Under the engine's own mark of no entry, `u16::MAX`.
#[cfg(feature = "link-report")]
const PAST_ROOM: Option<usize> = if cfg!(feature = "publication-reached-targets") {
    Some(u16::MAX as usize - 1)
} else {
    None
};

// SAFETY: a report is read by `zext_get` and lent to the one get of the call, whose options keep
// none of it past the call (`QueryAsk::to_owned_options`); the engine that honours a report notes
// and settles its entries within the call, on the calling thread, and an engine that cannot
// refuses it by name, so no two threads touch its counts or its entries.
#[cfg(feature = "link-report")]
unsafe impl Sync for ReportOut {}

// The report trait asks for `Debug` so the options that lend a report can be printed; its name is
// what they print, and a derived one would link the formatting of a pointer.
#[cfg(feature = "link-report")]
impl core::fmt::Debug for ReportOut {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ReportOut")
    }
}

#[cfg(feature = "link-report")]
impl ReportOut {
    /// The program's report at `at` of the operation `of`, read under the size rule: its codes,
    /// `ZEXT_ERR_UNSUPPORTED` for a reserved byte set or a way of noting groups this library does
    /// not name, and `Z_EINVAL` for a NULL array with room, with nothing written. One taken counts
    /// nothing yet.
    ///
    /// # Safety
    /// `at` points at a report of its `struct_size`, and its `entries` at `capacity` entries,
    /// both writable for as long as the [`ReportOut`] is used. No alignment is assumed.
    // Out of line: the get's door and the writes' read a report by this one body.
    #[inline(never)]
    pub(crate) unsafe fn of(
        at: *mut zext_link_report_t,
        of: ReportOf,
    ) -> Result<Self, crate::result::ZResult> {
        // SAFETY: the caller's.
        let read = unsafe { crate::sized_in::read_in(at.cast_const()) }?;
        if read.reserved_size.iter().any(|byte| *byte != 0)
            || read.reserved_group_entries.iter().any(|byte| *byte != 0)
        {
            return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
        }
        let by_member = match read.group_entries {
            ZEXT_GROUP_ENTRIES_ONCE => false,
            ZEXT_GROUP_ENTRIES_PER_MEMBER => true,
            _ => return Err(crate::result::ZEXT_ERR_UNSUPPORTED),
        };
        if read.entries.is_null() && read.capacity != 0 {
            return Err(crate::result::Z_EINVAL);
        }
        let at = core::ptr::NonNull::new(at).ok_or(crate::result::Z_ERR_NULL)?;
        let taken = Self::counting(Some(at), of, by_member);
        taken.count(0, 0);
        Ok(taken)
    }

    /// A report at `at` of the operation `of`, noting a group by its members where `by_member`,
    /// no send of it counted yet.
    const fn counting(
        at: Option<core::ptr::NonNull<zext_link_report_t>>,
        of: ReportOf,
        by_member: bool,
    ) -> Self {
        Self {
            at,
            of,
            by_member,
            #[cfg(feature = "publication-reached-targets")]
            made: core::cell::Cell::new(0),
            #[cfg(feature = "publication-reached-targets")]
            took: core::cell::Cell::new(0),
        }
    }

    /// A report of no program's, with no room for an entry: what counts the sends of a write to a
    /// list whose program handed none.
    #[cfg(feature = "publication-reached-targets")]
    pub(crate) const fn unread() -> Self {
        Self::counting(None, ReportOf::Write, false)
    }

    /// How many sends were noted, and how many of them were settled as taken: a write's faces are
    /// each noted as its leg is decided and settled once its link took it.
    #[cfg(feature = "publication-reached-targets")]
    pub(crate) fn sends(&self) -> (usize, usize) {
        (self.made.get(), self.took.get())
    }

    /// The program's report as it stands, its fields before `group_entries` read, which every
    /// program's struct holds (`SizedIn::BASE`), the way of noting groups kept apart
    /// (`Self::by_member`); where no program handed one, one with no room.
    fn read(&self) -> zext_link_report_t {
        let mut report = zext_link_report_t {
            struct_size: 0,
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            entries: core::ptr::null_mut(),
            capacity: 0,
            count: 0,
            past_capacity: 0,
            group_entries: ZEXT_GROUP_ENTRIES_ONCE,
            reserved_group_entries: [0; 7],
        };
        let Some(at) = self.at else {
            return report;
        };
        let at = at.as_ptr();
        // SAFETY: `of`'s caller's: the report is readable for its `struct_size`, which covers
        // every field up to `group_entries`, the size rule's base.
        unsafe {
            report.struct_size = core::ptr::addr_of!((*at).struct_size).read_unaligned();
            report.entries = core::ptr::addr_of!((*at).entries).read_unaligned();
            report.capacity = core::ptr::addr_of!((*at).capacity).read_unaligned();
            report.count = core::ptr::addr_of!((*at).count).read_unaligned();
            report.past_capacity = core::ptr::addr_of!((*at).past_capacity).read_unaligned();
        }
        report
    }

    /// Write the counts into the program's report, where one was handed: `count` entries, and
    /// `past` sends past them.
    fn count(&self, count: usize, past: usize) {
        let Some(at) = self.at else {
            return;
        };
        let at = at.as_ptr();
        // SAFETY: as `read`'s, the report writable as well.
        unsafe {
            core::ptr::addr_of_mut!((*at).count).write_unaligned(count);
            core::ptr::addr_of_mut!((*at).past_capacity).write_unaligned(past);
        }
    }
}

/// The `ZEXT_SEND_*` value an entry holds for `outcome`.
#[cfg(feature = "link-report")]
fn outcome_code(outcome: wz_session_core::link_report::LinkOutcome) -> u8 {
    use wz_session_core::link_report::LinkOutcome;
    match outcome {
        LinkOutcome::Sent => crate::publication::ZEXT_SEND_SENT,
        LinkOutcome::NoRoute | LinkOutcome::Aborted => crate::publication::ZEXT_SEND_NO_ROUTE,
        LinkOutcome::Dropped => crate::publication::ZEXT_SEND_DROPPED,
        LinkOutcome::Refused(_) => crate::publication::ZEXT_SEND_REFUSED,
    }
}

/// The code the operation `of` answers for a send that came to `outcome`, as its door answers
/// it for the whole operation: a get's request no link took is pico's send on a transport that is
/// not there (`crate::refusal::refusal_code`, `Door::Get`), a write's drop pico's failed send
/// (`crate::pubsub`'s `publish_code`), a link gone either's transport that is not there, a
/// message too large for the codec the generic error at both doors, and a statement the link
/// cannot carry out wz's `ZEXT_ERR_UNSUPPORTED`. A gate's refusal and one with no cause kept have
/// no pico code, pico having neither, and hold the generic error.
#[cfg(feature = "link-report")]
fn outcome_result(
    outcome: wz_session_core::link_report::LinkOutcome,
    of: ReportOf,
) -> crate::result::ZResult {
    use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_GENERIC, Z_ERR_TRANSPORT_NOT_AVAILABLE, Z_OK};
    use wz_session_core::link_report::{LinkOutcome, LinkRefusal};
    match outcome {
        LinkOutcome::Sent => Z_OK,
        LinkOutcome::NoRoute | LinkOutcome::Aborted => Z_ERR_TRANSPORT_NOT_AVAILABLE,
        LinkOutcome::Dropped => match of {
            ReportOf::Get => Z_ERR_TRANSPORT_NOT_AVAILABLE,
            #[cfg(feature = "publication-fallback")]
            ReportOf::Write => crate::result::Z_ERR_TRANSPORT_TX_FAILED,
        },
        LinkOutcome::Refused(LinkRefusal::Unsupported) => ZEXT_ERR_UNSUPPORTED,
        LinkOutcome::Refused(LinkRefusal::TooLarge | LinkRefusal::Gate | LinkRefusal::Unstated) => {
            Z_ERR_GENERIC
        }
    }
}

#[cfg(feature = "link-report")]
impl wz_session_core::link_report::LinkReport for ReportOut {
    fn note(
        &self,
        slot: Option<wz_session_core::link_restriction::LinkSlot>,
        node: Option<&wz_session_core::session_zid::SessionZid>,
        outcome: wz_session_core::link_report::LinkOutcome,
    ) -> Option<usize> {
        #[cfg(feature = "publication-reached-targets")]
        self.made.set(self.made.get().saturating_add(1));
        let report = self.read();
        let at = report.count;
        if at >= report.capacity {
            self.count(at, report.past_capacity.saturating_add(1));
            return PAST_ROOM;
        }
        let entry = zext_link_outcome_t {
            slot: slot.map_or(ZEXT_LINK_SLOT_NONE, |slot| slot.get()),
            outcome: outcome_code(outcome),
            result: outcome_result(outcome, self.of),
            reason: outcome_reason(outcome),
            reserved: [0; 4],
            node: node.map_or_else(crate::zid::z_id_t::empty, |node| {
                crate::zid::z_id_t::from_wire(node.as_slice())
            }),
        };
        // SAFETY: `of`'s caller's: `at` is under `capacity`, within the program's array.
        unsafe { report.entries.add(at).write_unaligned(entry) };
        self.count(at.saturating_add(1), report.past_capacity);
        Some(at)
    }

    fn settle(&self, entry: usize, outcome: wz_session_core::link_report::LinkOutcome) {
        #[cfg(feature = "publication-reached-targets")]
        if outcome == wz_session_core::link_report::LinkOutcome::Sent {
            self.took.set(self.took.get().saturating_add(1));
        }
        let report = self.read();
        if entry >= report.count {
            return;
        }
        // SAFETY: as `note`'s: `entry` was written, so it lies within the program's array.
        unsafe {
            let at = report.entries.add(entry);
            core::ptr::addr_of_mut!((*at).outcome).write_unaligned(outcome_code(outcome));
            core::ptr::addr_of_mut!((*at).result).write_unaligned(outcome_result(outcome, self.of));
            core::ptr::addr_of_mut!((*at).reason).write_unaligned(outcome_reason(outcome));
        }
    }

    fn by_member(&self) -> bool {
        self.by_member
    }

    fn tell_reason(&self, entry: usize, reason: wz_session_core::link_report::LinkReason) {
        let report = self.read();
        if entry >= report.count {
            return;
        }
        // SAFETY: as `note`'s: `entry` was written, so it lies within the program's array.
        unsafe {
            core::ptr::addr_of_mut!((*report.entries.add(entry)).reason)
                .write_unaligned(reason_code(reason));
        }
    }
}

/// The `ZEXT_SEND_REASON_*` value an entry holds for `outcome` itself: a send its link's end cut
/// off says so beside its no route, and any other outcome says nothing more.
#[cfg(feature = "link-report")]
fn outcome_reason(outcome: wz_session_core::link_report::LinkOutcome) -> zext_send_reason_t {
    if outcome == wz_session_core::link_report::LinkOutcome::Aborted {
        ZEXT_SEND_REASON_ABORTED
    } else {
        ZEXT_SEND_REASON_NONE
    }
}

/// The `ZEXT_SEND_REASON_*` value of `reason`.
#[cfg(feature = "link-report")]
fn reason_code(reason: wz_session_core::link_report::LinkReason) -> zext_send_reason_t {
    use wz_session_core::link_report::LinkReason;
    match reason {
        LinkReason::NoPeer => ZEXT_SEND_REASON_NO_PEER,
    }
}

#[cfg(all(test, feature = "link-report"))]
mod tests {
    use super::*;
    use wz_session_core::link_report::{LinkOutcome, LinkRefusal, LinkReport};
    use wz_session_core::link_restriction::LinkSlot;
    use wz_session_core::session_zid::SessionZid;

    const BLANK: zext_link_outcome_t = zext_link_outcome_t {
        slot: 0xee,
        outcome: 0xee,
        result: 0x6e,
        reason: 0xee,
        reserved: [0xee; 4],
        node: crate::zid::z_id_t { id: [0xee; 16] },
    };

    fn report_of(entries: *mut zext_link_outcome_t, capacity: usize) -> zext_link_report_t {
        zext_link_report_t {
            struct_size: core::mem::size_of::<zext_link_report_t>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            entries,
            capacity,
            count: 7,
            past_capacity: 7,
            group_entries: ZEXT_GROUP_ENTRIES_ONCE,
            reserved_group_entries: [0; 7],
        }
    }

    /// Each note fills the next entry with the link's slot, the send's code and the peer's id
    /// (all zero for none), a settle rewrites the outcome of a written entry alone, and a note
    /// past the room is counted; the report counts nothing from the door's read of it on. Turned red
    /// by a note that writes past `capacity`, a settle of an entry never written, a node not zeroed
    /// for a group, or counts the program left taken for the door's.
    #[test]
    fn a_report_fills_the_programs_entries_and_counts_the_sends_past_them() {
        let mut entries = [BLANK; 3];
        let mut report = report_of(entries.as_mut_ptr(), 2);
        // SAFETY: `report` and its entries stand for the test.
        let out =
            unsafe { ReportOut::of(&mut report, ReportOf::Get) }.expect("a report of two entries");
        let read = out.read();
        assert_eq!((read.count, read.past_capacity), (0, 0), "nothing noted");
        let peer = SessionZid::from_array([3; 16]);
        assert_eq!(
            out.note(LinkSlot::new(2), Some(&peer), LinkOutcome::Sent),
            Some(0)
        );
        assert_eq!(
            out.note(LinkSlot::new(33), None, LinkOutcome::Dropped),
            Some(1)
        );
        assert_eq!(
            out.note(None, None, LinkOutcome::Refused(LinkRefusal::Gate)),
            PAST_ROOM
        );
        out.settle(0, LinkOutcome::Refused(LinkRefusal::TooLarge));
        out.settle(2, LinkOutcome::Sent);
        let read = out.read();
        assert_eq!((read.count, read.past_capacity), (2, 1));
        let [first, second, third] = entries;
        assert_eq!(
            (
                first.slot,
                first.outcome,
                first.reason,
                first.reserved,
                first.node.id
            ),
            (
                2,
                crate::publication::ZEXT_SEND_REFUSED,
                ZEXT_SEND_REASON_NONE,
                [0; 4],
                [3; 16]
            )
        );
        assert_eq!(
            first.result,
            crate::result::Z_ERR_GENERIC,
            "the settled outcome's code"
        );
        assert_eq!(
            (second.slot, second.outcome, second.node.id),
            (33, crate::publication::ZEXT_SEND_DROPPED, [0; 16])
        );
        assert_eq!(second.result, crate::result::Z_ERR_TRANSPORT_NOT_AVAILABLE);
        assert_eq!(
            (third.slot, third.outcome),
            (0xee, 0xee),
            "nothing past the room"
        );
    }

    /// A report the door cannot fill is refused before anything is written: a NULL array with
    /// room, a size short of the struct, a reserved byte set. No room and no array counts every
    /// send past it. Turned red by `ReportOut::of` taking any of the refused ones.
    #[test]
    fn a_report_the_door_cannot_fill_is_refused() {
        let mut report = report_of(core::ptr::null_mut(), 1);
        // SAFETY: as above; the refusals read the struct alone.
        assert_eq!(
            unsafe { ReportOut::of(&mut report, ReportOf::Get) }.err(),
            Some(crate::result::Z_EINVAL)
        );
        report.capacity = 0;
        report.struct_size = <zext_link_report_t as crate::sized_in::SizedIn>::BASE - 1;
        // SAFETY: as above.
        assert_eq!(
            unsafe { ReportOut::of(&mut report, ReportOf::Get) }.err(),
            Some(crate::result::Z_EINVAL),
            "a size short of the base"
        );
        report.struct_size = core::mem::size_of::<zext_link_report_t>();
        // A 64-bit target has no reserved byte to set.
        if let Some(byte) = report.reserved_size.first_mut() {
            *byte = 1;
        }
        if report.reserved_size.iter().any(|byte| *byte != 0) {
            // SAFETY: as above.
            assert_eq!(
                unsafe { ReportOut::of(&mut report, ReportOf::Get) }.err(),
                Some(crate::result::ZEXT_ERR_UNSUPPORTED)
            );
            report.reserved_size = [0; 8 - core::mem::size_of::<usize>()];
        }
        // SAFETY: as above.
        let out = unsafe { ReportOut::of(&mut report, ReportOf::Get) }
            .expect("CONTROL: no room, no array");
        let past = out.note(None, None, LinkOutcome::Dropped);
        assert_eq!(past, PAST_ROOM);
        // A send past the room is settled as any is, where the write is answered by how many took it.
        #[cfg(feature = "publication-reached-targets")]
        {
            assert_eq!(out.sends(), (1, 0));
            out.settle(past.expect("an index to settle"), LinkOutcome::Sent);
            assert_eq!(out.sends(), (1, 1));
        }
        let read = out.read();
        assert_eq!((read.count, read.past_capacity), (0, 1));
    }

    /// A report no program handed keeps no entry and counts its sends: each noted, those past the
    /// room as any are, and those their links took. Turned red by a report that reads a program's
    /// struct where none was handed, or one that counts only the sends it has an entry for.
    #[cfg(feature = "publication-reached-targets")]
    #[test]
    fn a_report_no_program_handed_counts_its_sends_alone() {
        let out = ReportOut::unread();
        assert_eq!(out.sends(), (0, 0));
        let first = out.note(LinkSlot::new(0), None, LinkOutcome::Dropped);
        let second = out.note(LinkSlot::new(1), None, LinkOutcome::Dropped);
        assert_eq!((first, second), (PAST_ROOM, PAST_ROOM));
        out.settle(first.expect("an index to settle"), LinkOutcome::Sent);
        out.settle(second.expect("an index to settle"), LinkOutcome::Dropped);
        assert_eq!(out.sends(), (2, 1), "one of the two was taken");
    }

    /// A report says how it notes a group: once where it states nothing, a program's built before
    /// the member among them, whose struct ends where the member begins, and once for each member
    /// where it states so. A way this library does not name, and a reserved byte past it, are
    /// refused. Turned red by a report whose base takes the member in (the short struct refused),
    /// a member read as another, or an unnamed way taken.
    #[test]
    fn a_report_says_whether_a_group_is_noted_once_for_each_member() {
        let mut entries = [BLANK; 1];
        let mut report = report_of(entries.as_mut_ptr(), 1);
        // SAFETY: `report` and its entries stand for the test.
        let read =
            |report: &mut zext_link_report_t| unsafe { ReportOut::of(report, ReportOf::Get) };
        assert!(
            !read(&mut report)
                .expect("CONTROL: a group once")
                .by_member(),
            "a group once where the report states nothing"
        );
        report.struct_size = core::mem::offset_of!(zext_link_report_t, group_entries);
        report.group_entries = 0xee;
        assert!(
            !read(&mut report)
                .expect("a struct of a program built before the member")
                .by_member(),
            "the member past the program's struct is not read"
        );
        report.struct_size = core::mem::size_of::<zext_link_report_t>();
        report.group_entries = ZEXT_GROUP_ENTRIES_PER_MEMBER;
        assert!(read(&mut report).expect("per member").by_member());
        report.group_entries = ZEXT_GROUP_ENTRIES_PER_MEMBER + 1;
        assert_eq!(
            read(&mut report).err(),
            Some(crate::result::ZEXT_ERR_UNSUPPORTED)
        );
        report.group_entries = ZEXT_GROUP_ENTRIES_PER_MEMBER;
        report.reserved_group_entries[6] = 1;
        assert_eq!(
            read(&mut report).err(),
            Some(crate::result::ZEXT_ERR_UNSUPPORTED)
        );
    }

    /// Each entry holds the code its operation answers for a send that came to its outcome: a get's
    /// drop is a transport that is not there, a write's a failed send, a link gone either's
    /// transport that is not there, and a refusal the code of its cause. Turned red by a code read
    /// off the outcome alone where a get and a write answer apart, or a refusal's cause left out.
    #[test]
    fn an_entrys_code_is_the_one_its_operation_answers_for_its_outcome() {
        use crate::result::{
            ZEXT_ERR_UNSUPPORTED, Z_ERR_GENERIC, Z_ERR_TRANSPORT_NOT_AVAILABLE, Z_OK,
        };
        let get = |outcome| outcome_result(outcome, ReportOf::Get);
        assert_eq!(get(LinkOutcome::Sent), Z_OK);
        assert_eq!(get(LinkOutcome::NoRoute), Z_ERR_TRANSPORT_NOT_AVAILABLE);
        assert_eq!(get(LinkOutcome::Aborted), Z_ERR_TRANSPORT_NOT_AVAILABLE);
        assert_eq!(get(LinkOutcome::Dropped), Z_ERR_TRANSPORT_NOT_AVAILABLE);
        assert_eq!(
            get(LinkOutcome::Refused(LinkRefusal::TooLarge)),
            Z_ERR_GENERIC
        );
        assert_eq!(
            get(LinkOutcome::Refused(LinkRefusal::Unsupported)),
            ZEXT_ERR_UNSUPPORTED
        );
        assert_eq!(get(LinkOutcome::Refused(LinkRefusal::Gate)), Z_ERR_GENERIC);
        #[cfg(feature = "publication-fallback")]
        {
            let write = |outcome| outcome_result(outcome, ReportOf::Write);
            assert_eq!(write(LinkOutcome::Sent), Z_OK);
            assert_eq!(
                write(LinkOutcome::Dropped),
                crate::result::Z_ERR_TRANSPORT_TX_FAILED,
                "a write's drop is pico's failed send"
            );
            assert_eq!(write(LinkOutcome::NoRoute), Z_ERR_TRANSPORT_NOT_AVAILABLE);
            assert_eq!(write(LinkOutcome::Aborted), Z_ERR_TRANSPORT_NOT_AVAILABLE);
            assert_eq!(
                write(LinkOutcome::Refused(LinkRefusal::Unsupported)),
                ZEXT_ERR_UNSUPPORTED
            );
        }
    }

    /// An entry holds the reason of its own outcome as its last note or settle gave it: an aborted
    /// send's says so beside its no route, as noted and as settled, and a send settled after that
    /// says nothing more; a group's with no member is told apart, past the room nothing. Turned
    /// red by an aborted send written without its reason (`outcome_reason`) or as another code, a
    /// settle that leaves the reason before it, or a told reason left out (`tell_reason`).
    #[test]
    fn an_entry_holds_the_reason_it_was_told() {
        use crate::publication::ZEXT_SEND_NO_ROUTE;
        use wz_session_core::link_report::LinkReason;
        let mut entries = [BLANK; 3];
        let mut report = report_of(entries.as_mut_ptr(), 3);
        // SAFETY: `report` and its entries stand for the test.
        let out = unsafe { ReportOut::of(&mut report, ReportOf::Get) }.expect("a report");
        assert_eq!(out.note(None, None, LinkOutcome::Aborted), Some(0));
        assert_eq!(out.note(None, None, LinkOutcome::Sent), Some(1));
        assert_eq!(out.note(None, None, LinkOutcome::NoRoute), Some(2));
        // SAFETY: the entries were written by the notes.
        let read = |at: usize| unsafe {
            let entry = report.entries.add(at);
            ((*entry).outcome, (*entry).reason)
        };
        assert_eq!(read(0), (ZEXT_SEND_NO_ROUTE, ZEXT_SEND_REASON_ABORTED));
        assert_eq!(
            (read(1).1, read(2)),
            (
                ZEXT_SEND_REASON_NONE,
                (ZEXT_SEND_NO_ROUTE, ZEXT_SEND_REASON_NONE)
            ),
            "CONTROL: a plain no route says nothing more"
        );
        out.settle(2, LinkOutcome::Aborted);
        assert_eq!(read(2), (ZEXT_SEND_NO_ROUTE, ZEXT_SEND_REASON_ABORTED));
        out.settle(2, LinkOutcome::Sent);
        assert_eq!(read(2).1, ZEXT_SEND_REASON_NONE, "settled past it");
        out.tell_reason(1, LinkReason::NoPeer);
        out.tell_reason(3, LinkReason::NoPeer);
        assert_eq!(read(1).1, ZEXT_SEND_REASON_NO_PEER);
        assert_eq!(out.read().count, 3, "a reason past the room writes nothing");
    }

    /// The entry and the report have the layout the header declares: an entry of 24 bytes on
    /// every target, its node at 8, and a report sized by its first field whose members past
    /// `struct_size` start at 8 on every target, with no byte a C compiler pads. Turned red by a
    /// report without `reserved_size` on a 32-bit target, a member moved, or tail padding.
    #[test]
    fn the_entry_and_the_report_have_the_layout_the_header_declares() {
        use crate::sized_in::SizedIn;
        use core::mem::{align_of, offset_of, size_of};
        assert_eq!(offset_of!(zext_link_outcome_t, slot), 0);
        assert_eq!(offset_of!(zext_link_outcome_t, outcome), 1);
        assert_eq!(offset_of!(zext_link_outcome_t, result), 2);
        assert_eq!(offset_of!(zext_link_outcome_t, reason), 3);
        assert_eq!(offset_of!(zext_link_outcome_t, reserved), 4);
        assert_eq!(offset_of!(zext_link_outcome_t, node), 8);
        assert_eq!(size_of::<zext_link_outcome_t>(), 24);
        assert_eq!(align_of::<zext_link_outcome_t>(), 1);
        let word = size_of::<usize>();
        assert_eq!(offset_of!(zext_link_report_t, struct_size), 0);
        assert_eq!(offset_of!(zext_link_report_t, entries), 8);
        assert_eq!(offset_of!(zext_link_report_t, capacity), 8 + word);
        assert_eq!(offset_of!(zext_link_report_t, count), 8 + 2 * word);
        assert_eq!(offset_of!(zext_link_report_t, past_capacity), 8 + 3 * word);
        assert_eq!(offset_of!(zext_link_report_t, group_entries), 8 + 4 * word);
        assert_eq!(
            offset_of!(zext_link_report_t, reserved_group_entries),
            9 + 4 * word
        );
        assert_eq!(size_of::<zext_link_report_t>(), 16 + 4 * word);
        assert_eq!(
            <zext_link_report_t as SizedIn>::BASE,
            8 + 4 * word,
            "a program built before group_entries hands the struct up to it"
        );
    }
}

/// A report of a get the program asks through `zext_get` on the simulated world's sessions.
#[cfg(all(
    test,
    feature = "link-report",
    feature = "queryable",
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
mod world_tests {
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::get::{z_moved_closure_reply_t, z_owned_closure_reply_t};
    use crate::get_end::{zext_get, zext_get_options_t};
    use crate::sim_world::{Node, World};
    use crate::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_owned_closure_query_t,
        z_owned_queryable_t, z_queryable_drop, z_queryable_move, z_session_loan,
        z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
    };

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        // SAFETY: the context is a live counter of the test's frame.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    /// `zext_get` on `node`'s session of `key` with `report`, its closure's drop counted in
    /// `ended`, and what it answered.
    fn get(
        node: &Node,
        key: &z_view_keyexpr_t,
        report: &mut zext_link_report_t,
        ended: &AtomicUsize,
    ) -> crate::result::ZResult {
        let ext = zext_get_options_t {
            report,
            ..zext_get_options_t::default()
        };
        let mut callback = z_moved_closure_reply_t {
            _this: z_owned_closure_reply_t {
                context: core::ptr::from_ref(ended).cast_mut().cast(),
                call: None,
                drop: Some(count_drop),
            },
        };
        // SAFETY: a session of the world's, a key, closure and options of this frame, and a
        // report whose entries stand for the call.
        unsafe {
            zext_get(
                z_session_loan(node.place()),
                z_view_keyexpr_loan(key),
                core::ptr::null(),
                &mut callback,
                core::ptr::null_mut(),
                &ext,
            )
        }
    }

    /// A get the dialling session asks through `zext_get` reports the one link it went out on:
    /// the link the session dialled, slot 0, the listening session's id at its far end and the
    /// send taken; a report with no room counts the same send past it. The CONTROL is the get's
    /// end, answered by the listening session's queryable. Turned red by a door that lends the
    /// options no report (`get_family`'s `link_report`), counts them anywhere but in the
    /// program's report (`ReportOut::count`), or names the peer by another id.
    #[test]
    fn a_gets_report_names_the_link_it_went_out_on_by_its_slot_and_its_peer() {
        let world = World::new();
        let listening = world.listening();
        let dialling = world.dialling();
        // SAFETY: all-zero blocks are null ones.
        let (mut key, mut queryable): (z_view_keyexpr_t, z_owned_queryable_t) =
            unsafe { (core::mem::zeroed(), core::mem::zeroed()) };
        // SAFETY: every pointer is to a live value of this frame or the node's session.
        unsafe {
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/report".as_ptr()),
                Z_OK
            );
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(listening.place()),
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    z_closure_query_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
        }
        world.turns_to_rest();
        // SAFETY: a session of the world's.
        let peer = unsafe { crate::zid::z_info_zid(z_session_loan(listening.place())) };

        let mut entries = [zext_link_outcome_t {
            slot: 0xee,
            outcome: 0xee,
            result: 0x6e,
            reason: 0xee,
            reserved: [0xee; 4],
            node: crate::zid::z_id_t { id: [0xee; 16] },
        }];
        let mut report = zext_link_report_t {
            struct_size: core::mem::size_of::<zext_link_report_t>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            entries: entries.as_mut_ptr(),
            capacity: entries.len(),
            count: 7,
            past_capacity: 7,
            group_entries: 0,
            reserved_group_entries: [0; 7],
        };
        let ended = AtomicUsize::new(0);
        assert_eq!(get(&dialling, &key, &mut report, &ended), Z_OK);
        assert_eq!((report.count, report.past_capacity), (1, 0));
        let [entry] = entries;
        assert_eq!(
            (
                entry.slot,
                entry.outcome,
                entry.result,
                entry.reason,
                entry.reserved
            ),
            (
                0,
                crate::publication::ZEXT_SEND_SENT,
                Z_OK,
                ZEXT_SEND_REASON_NONE,
                [0; 4]
            )
        );
        assert_eq!(entry.node.id, peer.id, "the listening session, by its id");
        world.turns_until("CONTROL: the get to end", || {
            ended.load(Ordering::SeqCst) == 1
        });

        let mut no_room = zext_link_report_t {
            entries: core::ptr::null_mut(),
            capacity: 0,
            ..report
        };
        assert_eq!(get(&dialling, &key, &mut no_room, &ended), Z_OK);
        assert_eq!((no_room.count, no_room.past_capacity), (0, 1));
        world.turns_until("the second get to end", || {
            ended.load(Ordering::SeqCst) == 2
        });
        // SAFETY: the queryable of this frame, declared above.
        unsafe { z_queryable_drop(z_queryable_move(&mut queryable)) };
        world.end([dialling, listening]);
    }
}
