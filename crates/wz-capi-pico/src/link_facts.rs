// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program reads of each link of its session beyond what zenoh-pico's link holds: which
//! end opened it, whether the two ends have told each other the declarations they held when it
//! came up, how many frames the session handed it that it did not write, and how many messages it
//! did not carry in its current life (`zext_link_get_facts`), and the session's links counted by
//! the first two, with their losses summed, each group's link once (`zext_session_get_links`).
//! The capability `link-facts`, off by default: zenoh-pico's `z_loaned_link_t` is upstream's
//! layout and has room for neither, so the facts are read beside it, through the session, and
//! written into a struct the program sized (`crate::sized`).
//!
//! Each is read as it stands when it is asked (`wz_capi_port::SessionApi::face_link_facts_at`); nothing is
//! sent and nothing waits.

use crate::connectivity::{facts_of_link, z_loaned_link_t};
use crate::result::{ZResult, ZEXT_ERR_LINK_UNKNOWN, ZEXT_ERR_UNSUPPORTED, Z_ERR_NULL, Z_OK};
use crate::session::{engine_ref, session_handle, z_loaned_session_t, PicoSessionHandle};
use crate::sized::{Out, SizedOut};
pub use wz_capi_port::SessionLinkCounts;
use wz_capi_port::{LinkFacts, LinkRole};

/// Which end opened a link (`ZEXT_LINK_ROLE_*`).
pub type zext_link_role_t = u8;
/// The engine cannot say which end opened the link.
pub const ZEXT_LINK_ROLE_UNSTATED: zext_link_role_t = LinkRole::Unstated as zext_link_role_t;
/// This session dialled the link.
pub const ZEXT_LINK_ROLE_DIALLED: zext_link_role_t = LinkRole::Dialled as zext_link_role_t;
/// The peer dialled the link, on a port the session listens on.
pub const ZEXT_LINK_ROLE_ACCEPTED: zext_link_role_t = LinkRole::Accepted as zext_link_role_t;
/// The link is a member of a multicast group the session joined.
pub const ZEXT_LINK_ROLE_GROUP: zext_link_role_t = LinkRole::Group as zext_link_role_t;
/// `zext_link_facts_t::lost_frames` of a link whose count the session does not keep: a group's
/// member, whose frames the group's link sends.
pub const ZEXT_LINK_LOST_FRAMES_UNREAD: u64 = u64::MAX;
/// `zext_link_facts_t::messages_lost_this_life` of a link whose count the session does not keep.
pub const ZEXT_LINK_LOST_MESSAGES_UNREAD: u64 = u64::MAX;
/// `zext_session_links_t::links_lost` of a session whose engine keeps no such count.
pub const ZEXT_LINKS_LOST_UNREAD: u64 = SessionLinkCounts::UNREAD;
/// `zext_link_facts_t::dispatch_lost` of a link whose path runs no dispatch task, and
/// `zext_session_links_t::dispatch_lost` of a session whose engine runs none.
pub const ZEXT_DISPATCH_LOST_UNREAD: u64 = u64::MAX;

/// What the session says of one of its links (`zext_link_get_facts`). Sized by the program: a later
/// build appends its fields at the end, and the door writes no further than `struct_size`. 48
/// bytes on every target; a program sized before `lost_frames` hands 16, one sized before
/// `messages_lost_this_life` 24, one sized before `dispatch_lost` 32, and one sized before
/// `messages_lost_every_life` 40, which the door still writes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_link_facts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// Which end opened the link: `ZEXT_LINK_ROLE_*`.
    pub role: zext_link_role_t,
    /// Whether both ends have told each other what they held when the link came up.
    pub declarations_synced: bool,
    /// Zero. It names the bytes a C compiler would pad the struct with, so a field a later build
    /// appends lies past every byte this build's `struct_size` covers.
    pub reserved: [u8; 6],
    /// The frames the session handed the link that it did not write, counted since the link
    /// came up; `ZEXT_LINK_LOST_FRAMES_UNREAD` for a link whose count the session does not keep.
    pub lost_frames: u64,
    /// The network messages sent for the link that the session did not put on the wire in the
    /// link's current life, for any cause on its own side and whatever the calls that sent them
    /// answered: every message of a frame the link did not write or a batch given up, one dropped
    /// for want of room, and one sent in fragments once. A group's member reports its group's link's. `ZEXT_LINK_LOST_MESSAGES_UNREAD` for a link
    /// whose count the session does not keep.
    pub messages_lost_this_life: u64,
    /// The samples the dispatch lane of the link's path lost since the session opened: refused,
    /// taken out for a newer one, or left waiting when the session ended, every link of the path
    /// reporting its path's lane. `ZEXT_DISPATCH_LOST_UNREAD` for a link whose path runs no
    /// dispatch task.
    pub dispatch_lost: u64,
    /// `messages_lost_this_life` of the link and of each link before it that the same dial of the
    /// session brought up, summed, saturating: a link dialled again goes on from the count the one
    /// before it ended at, while its current life's count starts at 0, and an accepted link counts
    /// its own life alone. `ZEXT_LINK_LOST_MESSAGES_UNREAD` for a count the session does not
    /// keep, a group's member's among them.
    pub messages_lost_every_life: u64,
}

impl zext_link_facts_t {
    /// What `facts` say, in a struct of this build's size.
    fn of(facts: LinkFacts) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            role: facts.role as zext_link_role_t,
            declarations_synced: facts.declarations_synced,
            reserved: [0; 6],
            lost_frames: facts.lost_frames.unwrap_or(ZEXT_LINK_LOST_FRAMES_UNREAD),
            messages_lost_this_life: facts
                .messages_lost_this_life
                .unwrap_or(ZEXT_LINK_LOST_MESSAGES_UNREAD),
            dispatch_lost: facts.dispatch_lost.unwrap_or(ZEXT_DISPATCH_LOST_UNREAD),
            messages_lost_every_life: facts
                .messages_lost_every_life
                .unwrap_or(ZEXT_LINK_LOST_MESSAGES_UNREAD),
        }
    }
}

// The layout `zext.h` declares: the facts the same on every target, the counts of the links a
// pointer wide each.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_link_facts_t, role) == 8);
    assert!(offset_of!(zext_link_facts_t, declarations_synced) == 9);
    assert!(offset_of!(zext_link_facts_t, reserved) == 10);
    assert!(offset_of!(zext_link_facts_t, lost_frames) == 16);
    assert!(offset_of!(zext_link_facts_t, messages_lost_this_life) == 24);
    assert!(offset_of!(zext_link_facts_t, dispatch_lost) == 32);
    assert!(offset_of!(zext_link_facts_t, messages_lost_every_life) == 40);
    assert!(size_of::<zext_link_facts_t>() == 48);
    assert!(offset_of!(zext_session_links_t, counts.dialled) == 8);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, counts.lost_frames) == 40);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, counts.messages_lost_this_life) == 48);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, counts.links_lost) == 56);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, counts.framed_data_lost_this_life) == 64);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, counts.declared_links_lost) == 72);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, counts.lost_frames) == 24);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, counts.messages_lost_this_life) == 32);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, counts.links_lost) == 40);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, counts.framed_data_lost_this_life) == 48);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, counts.declared_links_lost) == 56);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, counts.loss_detail_result) == 76);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, counts.loss_detail_result) == 60);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, counts.dispatch_lost) == 80);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, counts.dispatch_lost) == 64);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, counts.unread_key_lost) == 88);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, counts.unread_key_lost) == 72);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, counts.messages_lost_since_open) == 96);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, counts.messages_lost_since_open) == 80);
    #[cfg(target_pointer_width = "64")]
    assert!(size_of::<zext_session_links_t>() == 104);
    #[cfg(target_pointer_width = "32")]
    assert!(size_of::<zext_session_links_t>() == 88);
};

// SAFETY: `#[repr(C)]`, `struct_size` first. The base is the struct before `lost_frames`, the size
// a program sized before it hands, which is still written.
unsafe impl SizedOut for zext_link_facts_t {
    const BASE: usize = core::mem::offset_of!(Self, reserved) + core::mem::size_of::<[u8; 6]>();
}

/// The session's unicast links counted by the end that opened each and by whether its
/// declarations are synced, with the frames they did not write summed, and the messages its links
/// lost in their current lives, each group's link once (`zext_session_get_links`). A group's
/// members, and a link whose role the engine cannot say, are counted in none. Sized by the program
/// as [`zext_link_facts_t`] is: the base is the struct before `lost_frames`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_session_links_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// What the engine counted, written where the program reads it: the header's fields after
    /// `struct_size`, in the header's order. `links_lost` is `ZEXT_LINKS_LOST_UNREAD` where the
    /// session keeps no such count, `dispatch_lost` `ZEXT_DISPATCH_LOST_UNREAD` where its engine
    /// runs no dispatch task, `unread_key_lost` and `messages_lost_since_open`
    /// `ZEXT_LINK_LOST_MESSAGES_UNREAD` where it keeps none, and `loss_detail_result` says whether the two counts of a loss's
    /// detail, `framed_data_lost_this_life` and `declared_links_lost`, were read: `Z_OK`, or
    /// `ZEXT_ERR_UNSUPPORTED` where the session keeps neither (a build without
    /// `link-loss-detail`), which leaves both 0.
    pub counts: SessionLinkCounts,
}

impl Default for zext_session_links_t {
    /// No link, in a struct of this build's size.
    fn default() -> Self {
        Self::of(SessionLinkCounts::default())
    }
}

impl zext_session_links_t {
    /// What the engine counted, as the program is told it. An engine that keeps no count of the
    /// links it lost keeps none of the detail of a loss.
    #[inline(always)]
    fn of(mut counts: SessionLinkCounts) -> Self {
        let kept =
            cfg!(feature = "link-loss-detail") && counts.links_lost != ZEXT_LINKS_LOST_UNREAD;
        counts.loss_detail_result = if kept { Z_OK } else { ZEXT_ERR_UNSUPPORTED };
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            counts,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first. The base is the struct before `lost_frames`, the size
// a program sized before it hands, which is still written.
unsafe impl SizedOut for zext_session_links_t {
    const BASE: usize =
        core::mem::offset_of!(Self, counts.accepted_synced) + core::mem::size_of::<usize>();
}

/// The session `session` names, while it is open: `Z_ERR_NULL` for a null one,
/// `Z_ERR_SESSION_CLOSED` for one closed.
///
/// # Safety
/// `session` is a loaned session of this library, or null.
unsafe fn open_session<'a>(
    session: *const z_loaned_session_t,
) -> Result<&'a PicoSessionHandle, ZResult> {
    let handle = session_handle(session).ok_or(Z_ERR_NULL)?;
    match crate::session::shut_code(handle.drive.engine_ref()) {
        Some(code) => Err(code),
        None => Ok(handle),
    }
}

/// Write what `session` says of `link` into `out`, as the link stands now: which end opened
/// it, whether both ends have told each other what they held when it came up, and the frames it
/// did not write. `link` is a
/// link `z_info_links` or a link event handed the program, or a clone of one; it is found among
/// the session's links by its peer and its two ends.
///
/// `Z_OK`, `out` written no further than its `struct_size`; `Z_ERR_NULL` for a NULL
/// `session`, `link` or `out`; `Z_EINVAL` for a `struct_size` short of the struct;
/// `Z_ERR_SESSION_CLOSED` for a closed session; `ZEXT_ERR_LINK_UNKNOWN` when no link of the
/// session is `link` (it went since, or its ends were taken out of the value);
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room to write a link's ends to compare
/// them, as `z_info_links` answers a link it has no room for. `out` is written only with `Z_OK`.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `link` is null or a link of this
/// library; `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_link_get_facts(
    session: *const z_loaned_session_t,
    link: *const z_loaned_link_t,
    out: *mut zext_link_facts_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(link) = link.as_ref() else {
            return Z_ERR_NULL;
        };
        let handle = match open_session(session) {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        match facts_of_link(engine_ref(handle), link) {
            Ok(Some(facts)) => {
                out.put(&zext_link_facts_t::of(facts));
                Z_OK
            }
            Ok(None) => ZEXT_ERR_LINK_UNKNOWN,
            Err(no_room) => crate::bytes::no_room_code(no_room),
        }
    })
}

/// Write into `out` the session's unicast links that are up, counted by the end that opened
/// each and by whether its declarations are synced, with the frames they did not write and the
/// messages they lost in their current lives summed, its groups' links' messages added once each:
/// no row of a link read and no callback. The links counted are those up at one moment; a session
/// that routes counts them one peer at a time.
///
/// `Z_OK`, `out` written no further than its `struct_size`; `Z_ERR_NULL` for a NULL
/// `session` or `out`; `Z_EINVAL` for a `struct_size` short of the struct;
/// `Z_ERR_SESSION_CLOSED` for a closed session. `out` is written only with `Z_OK`.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_links(
    session: *const z_loaned_session_t,
    out: *mut zext_session_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let handle = match open_session(session) {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        let counts = wz_capi_port::SessionApi::session_link_counts(engine_ref(handle));
        out.put_in_line(|| zext_session_links_t::of(counts));
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectivity::ConnValue;
    use crate::result::Z_EINVAL;
    use crate::sized::a_short_struct_is_refused_untouched;

    fn facts(role: LinkRole, declarations_synced: bool) -> LinkFacts {
        LinkFacts {
            role,
            declarations_synced,
            lost_frames: Some(0),
            messages_lost_this_life: Some(0),
            messages_lost_every_life: Some(0),
            dispatch_lost: None,
            #[cfg(feature = "link-loss-detail")]
            framed_data_lost_this_life: Some(0),
        }
    }

    /// The program is told the port's numbers. Turned red by a role written under another.
    #[test]
    fn a_link_is_written_with_its_role_and_whether_it_is_synced() {
        let written = zext_link_facts_t::of(facts(LinkRole::Accepted, true));
        assert_eq!(written.role, ZEXT_LINK_ROLE_ACCEPTED);
        assert!(written.declarations_synced);
        assert_eq!(written.reserved, [0; 6]);
        assert!(written.reserved_size.iter().all(|byte| *byte == 0));
        assert_eq!(
            written.struct_size,
            core::mem::size_of::<zext_link_facts_t>()
        );
        let written = zext_link_facts_t::of(facts(LinkRole::Dialled, false));
        assert_eq!(written.role, ZEXT_LINK_ROLE_DIALLED);
        assert!(!written.declarations_synced);
        assert_eq!(
            [
                ZEXT_LINK_ROLE_UNSTATED,
                ZEXT_LINK_ROLE_DIALLED,
                ZEXT_LINK_ROLE_ACCEPTED,
                ZEXT_LINK_ROLE_GROUP
            ],
            [0, 1, 2, 3]
        );
    }

    /// A link's lost frames are written as the engine read them, and a count it does not keep as
    /// the unread mark, never as none lost. Turned red by an unkept count written as 0.
    #[test]
    fn a_link_is_written_with_its_lost_frames_or_the_unread_mark() {
        let lost = LinkFacts {
            lost_frames: Some(5),
            ..facts(LinkRole::Dialled, true)
        };
        assert_eq!(zext_link_facts_t::of(lost).lost_frames, 5);
        let unread = LinkFacts {
            lost_frames: None,
            ..facts(LinkRole::Dialled, true)
        };
        assert_eq!(
            zext_link_facts_t::of(unread).lost_frames,
            ZEXT_LINK_LOST_FRAMES_UNREAD
        );
        assert_eq!(ZEXT_LINK_LOST_FRAMES_UNREAD, u64::MAX);
    }

    /// Each struct's base is the size a program sized before `lost_frames` hands, so that program
    /// is still written, and no byte past its size is. Turned red by a base of the struct's whole
    /// size, which refuses that program.
    #[test]
    fn a_program_sized_before_the_lost_frames_is_still_written_to_its_size() {
        let word = core::mem::size_of::<usize>();
        assert_eq!(zext_link_facts_t::BASE, 16);
        assert_eq!(zext_session_links_t::BASE, 8 + 4 * word);
        assert!(zext_link_facts_t::BASE < core::mem::size_of::<zext_link_facts_t>());
        assert!(zext_session_links_t::BASE < core::mem::size_of::<zext_session_links_t>());

        let mut held = zext_link_facts_t {
            struct_size: zext_link_facts_t::BASE,
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            role: 0,
            declarations_synced: false,
            reserved: [0; 6],
            lost_frames: 0xA5A5,
            messages_lost_this_life: 0xA5A5,
            dispatch_lost: 0xA5A5,
            messages_lost_every_life: 0xA5A5,
        };
        // SAFETY: `held` is a live struct of more bytes than its `struct_size`.
        let out = unsafe { Out::of(&mut held) }.expect("a struct of the base is written");
        let value = LinkFacts {
            lost_frames: Some(3),
            ..facts(LinkRole::Accepted, true)
        };
        out.put(&zext_link_facts_t::of(value));
        assert_eq!(held.struct_size, zext_link_facts_t::BASE);
        assert_eq!(held.role, ZEXT_LINK_ROLE_ACCEPTED);
        assert!(held.declarations_synced);
        assert_eq!(held.lost_frames, 0xA5A5, "nothing past the program's size");
        assert_eq!(held.messages_lost_this_life, 0xA5A5);

        // A program sized before the messages lost is written its lost frames and no further.
        let mut held = zext_link_facts_t {
            struct_size: core::mem::offset_of!(zext_link_facts_t, messages_lost_this_life),
            ..held
        };
        // SAFETY: `held` is a live struct of more bytes than its `struct_size`.
        let out = unsafe { Out::of(&mut held) }.expect("a struct past the base is written");
        out.put(&zext_link_facts_t::of(LinkFacts {
            messages_lost_this_life: Some(4),
            ..value
        }));
        assert_eq!(held.struct_size, 24);
        assert_eq!(held.lost_frames, 3);
        assert_eq!(
            held.messages_lost_this_life, 0xA5A5,
            "nothing past the program's size"
        );
    }

    /// The engine's counts reach the program as they are, but for the answer of a loss's detail,
    /// which is this ABI's. Their places are the layout's above. Turned red by a count changed on
    /// its way.
    #[test]
    fn the_engines_counts_reach_the_program_as_they_are() {
        let counts = SessionLinkCounts {
            dialled: 1,
            accepted: 2,
            dialled_synced: 3,
            accepted_synced: 4,
            lost_frames: 5,
            messages_lost_this_life: 6,
            links_lost: 7,
            framed_data_lost_this_life: 8,
            declared_links_lost: 9,
            loss_detail_result: 0,
            reserved: [0; 3],
            dispatch_lost: 10,
            unread_key_lost: 11,
            messages_lost_since_open: 12,
        };
        let written = zext_session_links_t::of(counts);
        assert_eq!(
            written.counts,
            SessionLinkCounts {
                loss_detail_result: written.counts.loss_detail_result,
                ..counts
            }
        );
        assert_eq!(
            written.struct_size,
            core::mem::size_of::<zext_session_links_t>()
        );
        assert!(written.reserved_size.iter().all(|byte| *byte == 0));
    }

    /// A program sized before the messages of an unread key is written up to `dispatch_lost`, and
    /// nothing past what it sized; one sized before those lost since the open is written the first
    /// alone. Turned red by a door that writes past the program's size.
    #[test]
    fn a_program_sized_before_a_count_is_written_up_to_it() {
        use core::mem::offset_of;
        let counts = SessionLinkCounts {
            dispatch_lost: 10,
            unread_key_lost: 11,
            messages_lost_since_open: 12,
            ..SessionLinkCounts::default()
        };
        const HELD: u64 = 0xA5A5;
        let written = |struct_size: usize| {
            let mut held = zext_session_links_t {
                struct_size,
                ..zext_session_links_t::of(SessionLinkCounts {
                    dispatch_lost: HELD,
                    unread_key_lost: HELD,
                    messages_lost_since_open: HELD,
                    ..SessionLinkCounts::default()
                })
            };
            // SAFETY: `held` is a live struct of no fewer bytes than its `struct_size`.
            let out = unsafe { Out::of(&mut held) }.expect("a struct past the base is written");
            out.put(&zext_session_links_t::of(counts));
            assert_eq!(held.struct_size, struct_size);
            let counts = held.counts;
            (
                counts.dispatch_lost,
                counts.unread_key_lost,
                counts.messages_lost_since_open,
            )
        };
        let before = offset_of!(zext_session_links_t, counts.unread_key_lost);
        assert_eq!(written(before), (10, HELD, HELD));
        let between = offset_of!(zext_session_links_t, counts.messages_lost_since_open);
        assert_eq!(written(between), (10, 11, HELD));
        let whole = core::mem::size_of::<zext_session_links_t>();
        assert_eq!(written(whole), (10, 11, 12));
    }

    /// A link's lost messages are written as the engine read them, and a count it does not keep as
    /// the unread mark, never as none lost. Turned red by an unkept count written as 0, or the
    /// frames written in the messages' place.
    #[test]
    fn lost_messages_of_a_link_are_written_or_the_unread_mark() {
        let lost = LinkFacts {
            lost_frames: Some(1),
            messages_lost_this_life: Some(6),
            ..facts(LinkRole::Dialled, true)
        };
        let written = zext_link_facts_t::of(lost);
        assert_eq!(
            (written.lost_frames, written.messages_lost_this_life),
            (1, 6)
        );
        let unread = LinkFacts {
            messages_lost_this_life: None,
            ..facts(LinkRole::Group, false)
        };
        assert_eq!(
            zext_link_facts_t::of(unread).messages_lost_this_life,
            ZEXT_LINK_LOST_MESSAGES_UNREAD
        );
        assert_eq!(ZEXT_LINK_LOST_MESSAGES_UNREAD, u64::MAX);
    }

    /// A link's messages lost over every life are written as the engine read them, apart from its
    /// current life's, and a count it does not keep as the unread mark, never as none lost; a
    /// program sized before them is written up to the dispatch lane's losses and no further.
    /// Turned red by the current life's count written in their place, an unkept count written as
    /// 0, or a write past the program's size.
    #[test]
    fn lost_messages_over_every_life_are_written_or_the_unread_mark() {
        let lost = LinkFacts {
            messages_lost_this_life: Some(0),
            messages_lost_every_life: Some(7),
            ..facts(LinkRole::Dialled, true)
        };
        let written = zext_link_facts_t::of(lost);
        assert_eq!(
            (
                written.messages_lost_this_life,
                written.messages_lost_every_life
            ),
            (0, 7)
        );
        let unread = LinkFacts {
            messages_lost_every_life: None,
            ..facts(LinkRole::Group, false)
        };
        assert_eq!(
            zext_link_facts_t::of(unread).messages_lost_every_life,
            ZEXT_LINK_LOST_MESSAGES_UNREAD
        );

        let mut held = zext_link_facts_t {
            struct_size: core::mem::offset_of!(zext_link_facts_t, messages_lost_every_life),
            dispatch_lost: 0xA5A5,
            messages_lost_every_life: 0xA5A5,
            ..zext_link_facts_t::of(unread)
        };
        // SAFETY: `held` is a live struct of more bytes than its `struct_size`.
        let out = unsafe { Out::of(&mut held) }.expect("a struct past the base is written");
        out.put(&zext_link_facts_t::of(LinkFacts {
            dispatch_lost: Some(2),
            ..lost
        }));
        assert_eq!(held.struct_size, 40);
        assert_eq!(held.dispatch_lost, 2);
        assert_eq!(
            held.messages_lost_every_life, 0xA5A5,
            "nothing past the program's size"
        );
    }

    /// The samples a link's path's dispatch lane lost are written as the engine read them, and a
    /// link of no such lane, or a session whose engine runs none, as the unread mark, never as
    /// none lost. Turned red by an unread count written as 0.
    #[test]
    fn dispatch_losses_are_the_lanes_count_or_the_unread_mark() {
        let lost = LinkFacts {
            dispatch_lost: Some(3),
            ..facts(LinkRole::Accepted, true)
        };
        assert_eq!(zext_link_facts_t::of(lost).dispatch_lost, 3);
        assert_eq!(
            zext_link_facts_t::of(facts(LinkRole::Accepted, true)).dispatch_lost,
            ZEXT_DISPATCH_LOST_UNREAD
        );
        assert_eq!(ZEXT_DISPATCH_LOST_UNREAD, u64::MAX);
        assert_eq!(
            zext_session_links_t::default().counts.dispatch_lost,
            ZEXT_DISPATCH_LOST_UNREAD,
            "an engine that says nothing of its lanes"
        );
    }

    /// The links lost of an engine that says nothing of them read as the unread mark, never as none
    /// lost. Turned red by an unkept count written as 0.
    #[test]
    fn links_lost_an_engine_does_not_count_are_the_unread_mark() {
        assert_eq!(
            zext_session_links_t::default().counts.links_lost,
            ZEXT_LINKS_LOST_UNREAD
        );
        assert_eq!(ZEXT_LINKS_LOST_UNREAD, u64::MAX);
    }

    /// The detail of a loss is read where the build keeps it, a count at its ceiling a count too,
    /// and refused where the build keeps none or the engine counts no link lost, whatever its links
    /// said: never as none lost. Turned red by a refusal a session's counts overwrite, or an unkept
    /// count that reads as none lost.
    #[test]
    fn the_detail_of_a_loss_is_read_or_refused() {
        let answer = |links_lost, declared_links_lost| {
            zext_session_links_t::of(SessionLinkCounts {
                links_lost,
                declared_links_lost,
                ..SessionLinkCounts::default()
            })
            .counts
            .loss_detail_result
        };
        let kept = if cfg!(feature = "link-loss-detail") {
            Z_OK
        } else {
            ZEXT_ERR_UNSUPPORTED
        };
        assert_eq!(answer(3, 2), kept);
        assert_eq!(answer(3, u32::MAX), kept);
        assert_eq!(answer(ZEXT_LINKS_LOST_UNREAD, 0), ZEXT_ERR_UNSUPPORTED);
    }

    /// A struct short of its base is refused before anything else is looked at, untouched; a NULL
    /// struct, link or session is refused as NULL. Turned red by a door that reads the session
    /// before the struct, or writes before it reads the size.
    #[test]
    fn a_door_refuses_a_short_struct_and_a_null_argument_untouched() {
        let link = z_loaned_link_t::null();
        a_short_struct_is_refused_untouched(
            // SAFETY: a null session, a live link and the helper's struct.
            |out| unsafe { zext_link_get_facts(core::ptr::null(), &link, out) },
            Z_EINVAL,
        );
        a_short_struct_is_refused_untouched(
            // SAFETY: a null session and the helper's struct.
            |out| unsafe { zext_session_get_links(core::ptr::null(), out) },
            Z_EINVAL,
        );
        let mut out = zext_link_facts_t::of(facts(LinkRole::Unstated, false));
        // SAFETY: each pointer is null or to a live local.
        unsafe {
            assert_eq!(
                zext_link_get_facts(core::ptr::null(), &link, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_link_get_facts(core::ptr::null(), core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_link_get_facts(core::ptr::null(), &link, &mut out),
                Z_ERR_NULL
            );
            let mut counts = zext_session_links_t::default();
            assert_eq!(
                zext_session_get_links(core::ptr::null(), core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_session_get_links(core::ptr::null(), &mut counts),
                Z_ERR_NULL
            );
            assert_eq!(counts, zext_session_links_t::default(), "nothing written");
        }
        assert_eq!(
            out,
            zext_link_facts_t::of(facts(LinkRole::Unstated, false)),
            "nothing written"
        );
    }
}

/// The doors over two sessions of the simulated world (`crate::sim_world`), one listening and one
/// dialling it, each reading the link the other's open brought up.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "time-base"
))]
mod world_tests {
    use super::*;
    use core::ffi::c_void;
    use std::sync::Mutex as StdMutex;

    use crate::connectivity::{
        z_closure_link, z_closure_link_move, z_info_links, z_owned_closure_link_t, ConnValue,
    };
    use crate::result::Z_ERR_SESSION_CLOSED;
    use crate::sim_world::{Node, World};
    use crate::{z_owned_session_t, z_session_loan};

    /// What a session of this build answers of a loss's detail: read where the build keeps it.
    const DETAIL_READ: ZResult = if cfg!(feature = "link-loss-detail") {
        Z_OK
    } else {
        ZEXT_ERR_UNSUPPORTED
    };

    /// What a session of this build answers of its paths' dispatch losses: none lost where its
    /// engine runs a dispatch task, and the unread mark where it runs none.
    const DISPATCH_LOST: u64 = if cfg!(feature = "link-dispatch") {
        0
    } else {
        ZEXT_DISPATCH_LOST_UNREAD
    };

    /// What one walk of a session's links read: each link's answer and facts.
    struct Read {
        session: *const z_owned_session_t,
        facts: StdMutex<Vec<(ZResult, zext_link_facts_t)>>,
    }

    unsafe extern "C" fn read_link(link: *mut z_loaned_link_t, context: *mut c_void) {
        // SAFETY: the context is the test's `Read`, standing for the walk, and the link the
        // walk's for the call.
        let read = unsafe { &*context.cast::<Read>() };
        let mut out = zext_link_facts_t::of(LinkFacts {
            role: LinkRole::Unstated,
            declarations_synced: false,
            lost_frames: None,
            messages_lost_this_life: None,
            messages_lost_every_life: None,
            dispatch_lost: None,
            #[cfg(feature = "link-loss-detail")]
            framed_data_lost_this_life: None,
        });
        // SAFETY: the session the walk is of, the link it handed, and a local struct.
        let code = unsafe { zext_link_get_facts(z_session_loan(read.session), link, &mut out) };
        read.facts
            .lock()
            .expect("an unpoisoned lock")
            .push((code, out));
    }

    /// The facts of each link of `node`'s session, read inside `z_info_links` as a program does.
    fn links_of(node: &Node) -> Vec<(ZResult, zext_link_facts_t)> {
        let read = Read {
            session: node.place(),
            facts: StdMutex::new(Vec::new()),
        };
        // SAFETY: a zeroed closure is the null one, which the constructor overwrites.
        let mut closure: z_owned_closure_link_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local closure; its context outlives the walk, which consumes it.
        unsafe {
            assert_eq!(
                z_closure_link(
                    &mut closure,
                    Some(read_link),
                    None,
                    core::ptr::from_ref(&read).cast_mut().cast()
                ),
                Z_OK
            );
            assert_eq!(
                z_info_links(
                    z_session_loan(node.place()),
                    z_closure_link_move(&mut closure),
                    core::ptr::null_mut()
                ),
                Z_OK
            );
        }
        read.facts.into_inner().expect("an unpoisoned lock")
    }

    fn counts_of(node: &Node) -> (ZResult, SessionLinkCounts) {
        let mut out = zext_session_links_t::default();
        // SAFETY: a session of the world's and a local struct.
        let code = unsafe { zext_session_get_links(z_session_loan(node.place()), &mut out) };
        (code, out.counts)
    }

    fn synced(node: &Node) -> bool {
        links_of(node)
            .iter()
            .all(|(code, facts)| *code == Z_OK && facts.declarations_synced)
    }

    /// The listening session reads the link it took as accepted and the dialling one reads its
    /// own as dialled, each found by the value `z_info_links` handed; once both sides told each
    /// other their declarations, both read synced, and the counts agree. A link value of no link
    /// of the session is unknown; a closed session refuses both doors. Turned red by a role read
    /// from the face's place rather than the establishment, or by a link matched by its peer
    /// alone (the null link has none).
    #[test]
    fn each_end_reads_which_side_opened_their_link() {
        let world = World::new();
        let listener = world.listening();
        let mut dialler = world.dialling();
        world.turns_until("both sides to read their link synced", || {
            synced(&listener) && synced(&dialler) && links_of(&listener).len() == 1
        });

        let accepted = links_of(&listener);
        assert_eq!(accepted.len(), 1, "one link on the listener");
        assert_eq!(accepted[0].0, Z_OK);
        assert_eq!(accepted[0].1.role, ZEXT_LINK_ROLE_ACCEPTED);
        let dialled = links_of(&dialler);
        assert_eq!(dialled.len(), 1, "one link on the dialler");
        assert_eq!(dialled[0].0, Z_OK);
        assert_eq!(dialled[0].1.role, ZEXT_LINK_ROLE_DIALLED);
        // The world's links write every frame: each count is read, and nothing is lost.
        assert_eq!(
            accepted[0].1.lost_frames, 0,
            "the listener's link lost none"
        );
        assert_eq!(dialled[0].1.lost_frames, 0, "the dialler's link lost none");
        assert_eq!(
            (
                accepted[0].1.messages_lost_this_life,
                dialled[0].1.messages_lost_this_life
            ),
            (0, 0),
            "nor any message"
        );

        assert_eq!(
            counts_of(&listener),
            (
                Z_OK,
                SessionLinkCounts {
                    accepted: 1,
                    accepted_synced: 1,
                    links_lost: 0,
                    loss_detail_result: DETAIL_READ,
                    dispatch_lost: DISPATCH_LOST,
                    unread_key_lost: 0,
                    messages_lost_since_open: 0,
                    ..SessionLinkCounts::default()
                }
            )
        );
        assert_eq!(
            counts_of(&dialler),
            (
                Z_OK,
                SessionLinkCounts {
                    dialled: 1,
                    dialled_synced: 1,
                    links_lost: 0,
                    loss_detail_result: DETAIL_READ,
                    dispatch_lost: DISPATCH_LOST,
                    unread_key_lost: 0,
                    messages_lost_since_open: 0,
                    ..SessionLinkCounts::default()
                }
            )
        );

        let none = z_loaned_link_t::null();
        let mut out = zext_link_facts_t::of(LinkFacts {
            role: LinkRole::Unstated,
            declarations_synced: false,
            lost_frames: None,
            messages_lost_this_life: None,
            messages_lost_every_life: None,
            dispatch_lost: None,
            #[cfg(feature = "link-loss-detail")]
            framed_data_lost_this_life: None,
        });
        // SAFETY: a session of the world's, a local link and a local struct.
        let unknown =
            unsafe { zext_link_get_facts(z_session_loan(listener.place()), &none, &mut out) };
        assert_eq!(unknown, ZEXT_ERR_LINK_UNKNOWN);

        assert_eq!(world.close(&mut dialler), Z_OK);
        // SAFETY: a closed session of the world's, a local link and a local struct.
        let closed =
            unsafe { zext_link_get_facts(z_session_loan(dialler.place()), &none, &mut out) };
        assert_eq!(closed, Z_ERR_SESSION_CLOSED);
        assert_eq!(counts_of(&dialler).0, Z_ERR_SESSION_CLOSED);
        world.end([dialler, listener]);
    }
}
