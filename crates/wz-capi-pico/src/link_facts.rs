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

use crate::connectivity::{each_link_facts, facts_of_link, z_loaned_link_t};
use crate::result::{
    ZResult, ZEXT_ERR_LINK_UNKNOWN, ZEXT_ERR_UNSUPPORTED, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK,
};
use crate::session::{engine_ref, session_handle, z_loaned_session_t, PicoSessionHandle};
use crate::sized::{Out, SizedOut};
use wz_capi_port::{LinkFacts, LinkRole, SessionLinkCounts};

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
pub const ZEXT_LINKS_LOST_UNREAD: u64 = u64::MAX;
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
    /// The network messages the session accepted for the link and did not put on the wire in the
    /// link's current life, for any cause on its own side: every message of a frame the link did
    /// not write or a batch given up, one dropped for want of room, and one sent in fragments once.
    /// A group's member reports its group's link's. `ZEXT_LINK_LOST_MESSAGES_UNREAD` for a link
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
    assert!(offset_of!(zext_session_links_t, dialled) == 8);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, lost_frames) == 40);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, messages_lost_this_life) == 48);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, links_lost) == 56);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, framed_data_lost_this_life) == 64);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, declared_links_lost) == 72);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, lost_frames) == 24);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, messages_lost_this_life) == 32);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, links_lost) == 40);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, framed_data_lost_this_life) == 48);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, declared_links_lost) == 56);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, loss_detail_result) == 76);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, loss_detail_result) == 60);
    #[cfg(target_pointer_width = "64")]
    assert!(offset_of!(zext_session_links_t, dispatch_lost) == 80);
    #[cfg(target_pointer_width = "32")]
    assert!(offset_of!(zext_session_links_t, dispatch_lost) == 64);
    #[cfg(target_pointer_width = "64")]
    assert!(size_of::<zext_session_links_t>() == 88);
    #[cfg(target_pointer_width = "32")]
    assert!(size_of::<zext_session_links_t>() == 72);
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
    /// The links up that the session dialled.
    pub dialled: usize,
    /// The links up that the session accepted.
    pub accepted: usize,
    /// Of `dialled`, those whose declarations are synced.
    pub dialled_synced: usize,
    /// Of `accepted`, those whose declarations are synced.
    pub accepted_synced: usize,
    /// The frames the session handed the counted links that they did not write, summed; at
    /// `u64::MAX` it stays there. A link whose count the engine does not keep adds none.
    pub lost_frames: u64,
    /// The messages the counted links lost in their current lives, and those the links of the
    /// groups the session joined lost in their joins' lives, each group's link once however many
    /// members it has, summed; at `u64::MAX` it stays there. A link whose count the engine does
    /// not keep adds none.
    pub messages_lost_this_life: u64,
    /// The unicast links of the session that went since it opened, each departure of a link that
    /// came up counted (a link that comes back and goes again counts again), whether or not a
    /// listener of its links was declared; no link's life resets it. Saturating;
    /// `ZEXT_LINKS_LOST_UNREAD` where the session keeps no such count. An operating observation: a
    /// program that wants a count from a moment of its own subtracts the value it read then.
    pub links_lost: u64,
    /// The data messages (a put, a delete, a query, a reply, the end of a query's replies) the
    /// links up now lost after a frame had taken them, summed over the links and the groups as
    /// `messages_lost_this_life` is: each data message of a batch that did not reach the wire,
    /// and the one message of a chain of fragments once any of them was lost or the chain was cut
    /// with some of it gone. A message dropped for want of room before a frame took any of it, and
    /// a declaration, are none of them. A count of a loss's detail (`loss_detail_result`).
    pub framed_data_lost_this_life: u64,
    /// Of `links_lost`, the links whose peer the session had begun to tell its declarations before
    /// they went: its first send of them was made ready, or it had none to send and its telling
    /// ended. A link that went as soon as its handshake ended is none. Saturating, at
    /// `u32::MAX` a count like any other. A count of a loss's detail (`loss_detail_result`).
    pub declared_links_lost: u32,
    /// Whether the two counts of a loss's detail, `framed_data_lost_this_life` and
    /// `declared_links_lost`, were read: `Z_OK`, or `ZEXT_ERR_UNSUPPORTED` where the session keeps
    /// neither (a build without `link-loss-detail`), which leaves both 0.
    pub loss_detail_result: ZResult,
    /// Zero, as `zext_link_facts_t::reserved` is.
    pub reserved: [u8; 3],
    /// The samples the dispatch lanes of the session's paths lost since it opened, summed,
    /// saturating; `ZEXT_DISPATCH_LOST_UNREAD` where the session's engine runs no dispatch task.
    pub dispatch_lost: u64,
}

impl Default for zext_session_links_t {
    /// No link, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            dialled: 0,
            accepted: 0,
            dialled_synced: 0,
            accepted_synced: 0,
            lost_frames: 0,
            messages_lost_this_life: 0,
            links_lost: 0,
            framed_data_lost_this_life: 0,
            declared_links_lost: 0,
            loss_detail_result: ZEXT_ERR_UNSUPPORTED,
            reserved: [0; 3],
            dispatch_lost: 0,
        }
    }
}

impl zext_session_links_t {
    /// Count one link of `facts`.
    fn count(&mut self, facts: LinkFacts) {
        let (all, synced) = match facts.role {
            LinkRole::Dialled => (&mut self.dialled, &mut self.dialled_synced),
            LinkRole::Accepted => (&mut self.accepted, &mut self.accepted_synced),
            LinkRole::Group | LinkRole::Unstated => return,
        };
        *all = all.saturating_add(1);
        if facts.declarations_synced {
            *synced = synced.saturating_add(1);
        }
        if let Some(lost) = facts.lost_frames {
            self.lost_frames = self.lost_frames.saturating_add(lost);
        }
        if let Some(lost) = facts.messages_lost_this_life {
            self.messages_lost_this_life = self.messages_lost_this_life.saturating_add(lost);
        }
        #[cfg(feature = "link-loss-detail")]
        self.add_framed_data(facts.framed_data_lost_this_life);
    }

    /// Add `lost` data messages lost after a frame took them, none for a count not kept.
    #[cfg(feature = "link-loss-detail")]
    fn add_framed_data(&mut self, lost: Option<u64>) {
        self.framed_data_lost_this_life = self
            .framed_data_lost_this_life
            .saturating_add(lost.unwrap_or(0));
    }

    /// Add what the engine counts of its links as a whole, after the links: its groups' links,
    /// which no member's facts are summed for, and the links the session lost. A session whose
    /// engine keeps no count of a loss's detail leaves both of them 0, whatever a link said. A
    /// build without `link-loss-detail` reads none, so both stay as `Default` wrote them.
    fn add_session(&mut self, counts: SessionLinkCounts) {
        if let Some(lost) = counts.groups_messages_lost_this_life {
            self.messages_lost_this_life = self.messages_lost_this_life.saturating_add(lost);
        }
        self.links_lost = counts.links_lost.unwrap_or(ZEXT_LINKS_LOST_UNREAD);
        self.dispatch_lost = counts.dispatch_lost.unwrap_or(ZEXT_DISPATCH_LOST_UNREAD);
        #[cfg(feature = "link-loss-detail")]
        self.add_loss_detail(counts);
    }

    /// Add the engine's counts of a loss's detail, or refuse both where it keeps none.
    #[cfg(feature = "link-loss-detail")]
    fn add_loss_detail(&mut self, counts: SessionLinkCounts) {
        self.add_framed_data(counts.groups_framed_data_lost_this_life);
        match counts.declared_links_lost {
            Some(lost) => {
                self.declared_links_lost = lost;
                self.loss_detail_result = Z_OK;
            }
            None => {
                self.framed_data_lost_this_life = 0;
                self.declared_links_lost = 0;
                self.loss_detail_result = ZEXT_ERR_UNSUPPORTED;
            }
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first. The base is the struct before `lost_frames`, the size
// a program sized before it hands, which is still written.
unsafe impl SizedOut for zext_session_links_t {
    const BASE: usize =
        core::mem::offset_of!(Self, accepted_synced) + core::mem::size_of::<usize>();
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
    if handle.is_closed() {
        return Err(Z_ERR_SESSION_CLOSED);
    }
    Ok(handle)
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
/// one walk of the links, as `z_info_links` makes, and no callback.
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
        let engine = engine_ref(handle);
        let mut counts = zext_session_links_t::default();
        each_link_facts(engine, |facts| counts.count(facts));
        counts.add_session(wz_capi_port::SessionApi::session_link_counts(engine));
        out.put(&counts);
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

    /// Each unicast link is counted by its role, and among the synced of that role when it is,
    /// and its lost frames summed; a group's member and a link of no stated role are counted in
    /// none, their frames included. Turned red by a count that takes a member for a dialled link,
    /// a synced count that ignores the role, or a sum over the links counted in none.
    #[test]
    fn the_links_are_counted_by_role_and_by_sync() {
        let mut counts = zext_session_links_t::default();
        for (role, synced, lost) in [
            (LinkRole::Dialled, true, Some(1)),
            (LinkRole::Dialled, false, Some(2)),
            (LinkRole::Accepted, false, None),
            (LinkRole::Accepted, false, Some(4)),
            (LinkRole::Accepted, true, Some(0)),
            (LinkRole::Group, true, None),
            (LinkRole::Unstated, true, Some(64)),
        ] {
            counts.count(LinkFacts {
                lost_frames: lost,
                ..facts(role, synced)
            });
        }
        assert_eq!(
            counts,
            zext_session_links_t {
                dialled: 2,
                accepted: 3,
                dialled_synced: 1,
                accepted_synced: 1,
                lost_frames: 7,
                ..zext_session_links_t::default()
            }
        );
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

    /// The messages lost are summed over the unicast links counted, and each group's link is added
    /// once from what the engine counts as a whole, though each of its members reports it; an
    /// engine that keeps no such count adds none, and the sum stays at its ceiling. The CONTROL is
    /// the walk alone, which leaves the members' counts out. Turned red by a sum over the members
    /// (a group counted once a member), or one that leaves out the groups.
    #[test]
    fn lost_messages_are_summed_over_the_links_and_each_group_once() {
        let mut counts = zext_session_links_t::default();
        for (role, lost) in [
            (LinkRole::Dialled, Some(2)),
            (LinkRole::Accepted, Some(3)),
            (LinkRole::Accepted, None),
            (LinkRole::Group, Some(9)),
            (LinkRole::Group, Some(9)),
            (LinkRole::Unstated, Some(64)),
        ] {
            counts.count(LinkFacts {
                messages_lost_this_life: lost,
                ..facts(role, false)
            });
        }
        assert_eq!(counts.messages_lost_this_life, 5, "CONTROL: the walk alone");
        counts.add_session(SessionLinkCounts {
            groups_messages_lost_this_life: Some(9),
            ..SessionLinkCounts::default()
        });
        assert_eq!(counts.messages_lost_this_life, 14, "the group once");
        counts.add_session(SessionLinkCounts::default());
        assert_eq!(
            counts.messages_lost_this_life, 14,
            "an unkept count adds none"
        );
        counts.add_session(SessionLinkCounts {
            groups_messages_lost_this_life: Some(u64::MAX - 1),
            ..SessionLinkCounts::default()
        });
        assert_eq!(counts.messages_lost_this_life, u64::MAX);
    }

    /// The samples a link's path's dispatch lane lost are written as the engine read them, and a
    /// link of no such lane, or a session whose engine runs none, as the unread mark, never as
    /// none lost; the session's count is the engine's, not a sum over its links, each of which
    /// reports its path's lane. Turned red by an unread count written as 0, a link's count summed
    /// into the session's, or the session's count summed over reads.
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

        let mut counts = zext_session_links_t::default();
        counts.count(lost);
        counts.count(lost);
        assert_eq!(
            counts.dispatch_lost, 0,
            "CONTROL: no link's count is summed"
        );
        counts.add_session(SessionLinkCounts {
            dispatch_lost: Some(3),
            ..SessionLinkCounts::default()
        });
        assert_eq!(counts.dispatch_lost, 3);
        counts.add_session(SessionLinkCounts::default());
        assert_eq!(counts.dispatch_lost, ZEXT_DISPATCH_LOST_UNREAD);
    }

    /// The data messages lost after a frame took them are summed as the messages lost are, over
    /// the unicast links counted and each group's link once, apart from that sum, and stay at their
    /// ceiling, in a session whose engine keeps the detail of a loss. The CONTROL is the messages
    /// lost, which another count moves. Turned red by one count written in the other's place, or a
    /// sum over the members.
    #[cfg(feature = "link-loss-detail")]
    #[test]
    fn framed_data_lost_is_summed_over_the_links_and_each_group_once() {
        let mut counts = zext_session_links_t::default();
        for (role, lost) in [
            (LinkRole::Dialled, Some(2)),
            (LinkRole::Accepted, None),
            (LinkRole::Accepted, Some(3)),
            (LinkRole::Group, Some(9)),
            (LinkRole::Unstated, Some(64)),
        ] {
            counts.count(LinkFacts {
                messages_lost_this_life: Some(1),
                framed_data_lost_this_life: lost,
                ..facts(role, false)
            });
        }
        assert_eq!(counts.framed_data_lost_this_life, 5, "the walk alone");
        assert_eq!(
            counts.messages_lost_this_life, 3,
            "CONTROL: their own count"
        );
        for (groups, sum) in [(Some(4), 9), (None, 9), (Some(u64::MAX - 1), u64::MAX)] {
            counts.add_session(SessionLinkCounts {
                groups_framed_data_lost_this_life: groups,
                declared_links_lost: Some(0),
                ..SessionLinkCounts::default()
            });
            assert_eq!(counts.framed_data_lost_this_life, sum, "{groups:?}");
        }
    }

    /// The links the session lost are written as its engine counts them, and a count it does not
    /// keep as the unread mark, never as none lost. Turned red by an unkept count written as 0, or
    /// a count summed into rather than written.
    #[test]
    fn links_lost_are_the_engines_count_or_the_unread_mark() {
        let mut counts = zext_session_links_t::default();
        counts.add_session(SessionLinkCounts {
            links_lost: Some(3),
            ..SessionLinkCounts::default()
        });
        assert_eq!(counts.links_lost, 3);
        counts.add_session(SessionLinkCounts {
            links_lost: Some(4),
            ..SessionLinkCounts::default()
        });
        assert_eq!(
            counts.links_lost, 4,
            "the engine's count, not a sum of reads"
        );
        counts.add_session(SessionLinkCounts::default());
        assert_eq!(counts.links_lost, ZEXT_LINKS_LOST_UNREAD);
        assert_eq!(ZEXT_LINKS_LOST_UNREAD, u64::MAX);
    }

    /// The links lost whose peer was being told the declarations are the engine's count, its
    /// ceiling a count too, and a session whose engine keeps no count of a loss's detail answers
    /// both of them 0 and says so by their result, whatever its links said, never as none lost.
    /// The CONTROL is the count of every link lost, which another member of the engine's answer
    /// moves. Turned red by one count written for the other, an unkept count that reads as none
    /// lost, or a link's data count kept beside a refusal.
    #[cfg(feature = "link-loss-detail")]
    #[test]
    fn the_detail_of_a_loss_is_the_engines_count_or_a_refusal_of_both() {
        let mut counts = zext_session_links_t::default();
        assert_eq!(counts.loss_detail_result, ZEXT_ERR_UNSUPPORTED);
        for lost in [2, u32::MAX] {
            counts.add_session(SessionLinkCounts {
                links_lost: Some(3),
                declared_links_lost: Some(lost),
                ..SessionLinkCounts::default()
            });
            assert_eq!(
                (counts.loss_detail_result, counts.declared_links_lost),
                (Z_OK, lost)
            );
            assert_eq!(counts.links_lost, 3, "CONTROL: their own count");
        }
        counts.count(LinkFacts {
            framed_data_lost_this_life: Some(7),
            ..facts(LinkRole::Dialled, false)
        });
        assert_eq!(counts.framed_data_lost_this_life, 7, "a link's own count");
        counts.add_session(SessionLinkCounts::default());
        assert_eq!(
            (
                counts.loss_detail_result,
                counts.declared_links_lost,
                counts.framed_data_lost_this_life
            ),
            (ZEXT_ERR_UNSUPPORTED, 0, 0)
        );
    }

    /// A build that keeps no detail of a loss answers both of its counts 0 and refuses them by their
    /// result, whatever the engine counted of its links. The CONTROL is the count of every link
    /// lost, which the engine's answer moves. Turned red by a refusal that a session's counts
    /// overwrite, or a detail count written where none is read.
    #[cfg(not(feature = "link-loss-detail"))]
    #[test]
    fn a_build_without_the_detail_of_a_loss_refuses_both_counts() {
        let mut counts = zext_session_links_t::default();
        counts.count(facts(LinkRole::Dialled, true));
        counts.add_session(SessionLinkCounts {
            links_lost: Some(3),
            ..SessionLinkCounts::default()
        });
        assert_eq!(counts.links_lost, 3, "CONTROL: their own count");
        assert_eq!(
            (
                counts.loss_detail_result,
                counts.declared_links_lost,
                counts.framed_data_lost_this_life
            ),
            (ZEXT_ERR_UNSUPPORTED, 0, 0)
        );
    }

    /// The sum of the lost frames stays at its ceiling rather than wrapping to a small count.
    /// Turned red by a wrapping sum.
    #[test]
    fn the_lost_frames_summed_stay_at_their_ceiling() {
        let mut counts = zext_session_links_t::default();
        for lost in [u64::MAX - 1, 5] {
            counts.count(LinkFacts {
                lost_frames: Some(lost),
                ..facts(LinkRole::Dialled, false)
            });
        }
        assert_eq!(counts.lost_frames, u64::MAX);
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

    fn counts_of(node: &Node) -> (ZResult, zext_session_links_t) {
        let mut counts = zext_session_links_t::default();
        // SAFETY: a session of the world's and a local struct.
        let code = unsafe { zext_session_get_links(z_session_loan(node.place()), &mut counts) };
        (code, counts)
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
                zext_session_links_t {
                    accepted: 1,
                    accepted_synced: 1,
                    loss_detail_result: DETAIL_READ,
                    dispatch_lost: DISPATCH_LOST,
                    ..zext_session_links_t::default()
                }
            )
        );
        assert_eq!(
            counts_of(&dialler),
            (
                Z_OK,
                zext_session_links_t {
                    dialled: 1,
                    dialled_synced: 1,
                    loss_detail_result: DETAIL_READ,
                    dispatch_lost: DISPATCH_LOST,
                    ..zext_session_links_t::default()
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
