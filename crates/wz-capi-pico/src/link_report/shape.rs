// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the program and the engine lay out of a report of a write's or a get's sends
//! (`zext_link_report_t`), its entries and their words: types and constants alone, compiled here
//! and in the doors' own library, which hands the core a report of its own
//! (`wz-capi-pico-ext/src/lib.rs`).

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

/// How a report notes a group's send (`ZEXT_GROUP_ENTRIES_*`).
pub type zext_group_entries_t = u8;
/// How a report notes a group's send: once, by the group's slot alone.
pub const ZEXT_GROUP_ENTRIES_ONCE: zext_group_entries_t = 0;
/// How a report notes a group's send: once for each member the group's table holds as the send is
/// decided, by the member's id, and once by the slot alone for a group that holds none.
pub const ZEXT_GROUP_ENTRIES_PER_MEMBER: zext_group_entries_t = 1;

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
    pub group_entries: zext_group_entries_t,
    /// Zero.
    pub reserved_group_entries: [u8; 7],
}
