// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why a link went, across the C ABI (`zext_link_cause_t`): what a program's transport states of a
//! link it ends (`zext_transport_failed`), and what wz's link events listener tells of a link that
//! left (`zext_loaned_link_event_with_cause_t`). The kinds' numbers are `wz_link_cause`'s, the one
//! table every engine reads a socket's failure through.
//!
//! zenoh-pico's link event has a layout of its own, which a program allocates by pico's header and
//! which has no room for a cause, so pico's listener is handed pico's event as it is. The cause is
//! wz's: a listener declared through wz's door (`zext_declare_link_events_listener`) is lent wz's
//! event, which holds pico's event and the cause beside it. The event is a handle of zenoh-pico's
//! three forms: the loaned form the library's value, reached only through a pointer, and the
//! owned form a word that holds a clone of it on the heap, so its layout is the library's alone.

#[cfg(feature = "link-event-cause")]
use core::ffi::c_void;
#[cfg(any(feature = "app-transport", feature = "link-event-cause"))]
use wz_session_core::link::LinkCause;
use wz_session_core::link::LinkCauseKind;

#[cfg(feature = "link-event-cause")]
use crate::closures::zext_loaned_link_event_with_cause_t;
#[cfg(feature = "link-event-cause")]
use crate::connectivity::{
    z_link_event_clone, z_link_event_drop, z_link_event_loan, z_link_event_move,
    z_loaned_link_event_t, z_owned_link_event_t, ConnValue,
};
#[cfg(feature = "link-event-cause")]
use crate::result::{ZResult, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};

/// Why a link went, as C reads and writes it, sized by the program (`crate::sized`,
/// `crate::sized_in`). 16 bytes on a 64-bit target, 12 on a 32-bit one.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_link_cause_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// A `ZEXT_LINK_CAUSE_*` kind.
    pub kind: zext_link_cause_kind_t,
    /// Zero.
    pub reserved: [u8; 3],
    /// The stack's own number (`errno`, a Winsock code, the program's own); 0 for none.
    pub native: i32,
}

/// Why something failed, by its kind: `ZEXT_LINK_CAUSE_*` of a link or an endpoint, `ZEXT_CAUSE_*` of
/// a call.
pub type zext_cause_kind_t = u8;
/// The name the kind of a link's cause had first.
pub type zext_link_cause_kind_t = zext_cause_kind_t;
/// No cause told.
pub const ZEXT_LINK_CAUSE_UNSTATED: zext_link_cause_kind_t = LinkCauseKind::Unstated as u8;
/// The far end refused the connection.
pub const ZEXT_LINK_CAUSE_REFUSED: zext_link_cause_kind_t = LinkCauseKind::Refused as u8;
/// The connection was reset or aborted.
pub const ZEXT_LINK_CAUSE_RESET: zext_link_cause_kind_t = LinkCauseKind::Reset as u8;
/// The link timed out.
pub const ZEXT_LINK_CAUSE_TIMEOUT: zext_link_cause_kind_t = LinkCauseKind::Timeout as u8;
/// The network or the host was not reachable.
pub const ZEXT_LINK_CAUSE_UNREACHABLE: zext_link_cause_kind_t = LinkCauseKind::Unreachable as u8;
/// The peer ended the link in order.
pub const ZEXT_LINK_CAUSE_CLOSED_BY_PEER: zext_link_cause_kind_t =
    LinkCauseKind::ClosedByPeer as u8;
/// The session ended the link to tell its peer its declarations again, over the next link: a
/// change of them the link had no room for was made by a sender that could not wait for it.
pub const ZEXT_LINK_CAUSE_RESYNC: zext_link_cause_kind_t = LinkCauseKind::Resync as u8;
/// The session closed the link in order, or gave up waiting for that close to end.
pub const ZEXT_LINK_CAUSE_CLOSED_HERE: zext_link_cause_kind_t = LinkCauseKind::ClosedHere as u8;
/// A transport the program supplies said it wrote more bytes than the place it was lent holds, or
/// sent more than it was offered: this side ended the link.
pub const ZEXT_LINK_CAUSE_OVERREAD: zext_cause_kind_t = LinkCauseKind::Overread as u8;
/// The stream ended inside a unit of its framing: some of the unit's bytes were read and not all.
/// One that ends between two units is `ZEXT_LINK_CAUSE_CLOSED_BY_PEER`.
pub const ZEXT_LINK_CAUSE_MID_FRAME: zext_cause_kind_t = LinkCauseKind::MidFrame as u8;
/// This side found its own record of the link in disagreement and ended the link: a defect of
/// this side's, no act of the peer's.
pub const ZEXT_LINK_CAUSE_BROKEN_STATE: zext_cause_kind_t = LinkCauseKind::BrokenState as u8;
/// The host name stands for no address, or the build has no resolver.
pub const ZEXT_LINK_CAUSE_NAME_NOT_FOUND: zext_cause_kind_t = LinkCauseKind::NameNotFound as u8;
/// The secure channel was not agreed: a certificate, an expired one among them, a name or a key one
/// side did not take. Or it failed on a link that stood.
pub const ZEXT_LINK_CAUSE_SECURE: zext_cause_kind_t = LinkCauseKind::Secure as u8;
/// The peer closed the handshake, holding as many sessions or links as it may.
pub const ZEXT_LINK_CAUSE_PEER_FULL: zext_cause_kind_t = LinkCauseKind::PeerFull as u8;
/// The peer closed the handshake for another reason, which the number names.
pub const ZEXT_LINK_CAUSE_PEER_REFUSED: zext_cause_kind_t = LinkCauseKind::PeerRefused as u8;
/// This side refused what the peer answered the handshake with.
pub const ZEXT_LINK_CAUSE_ANSWER_REFUSED: zext_cause_kind_t = LinkCauseKind::AnswerRefused as u8;
/// The endpoint is none this build dials, listens on or joins.
pub const ZEXT_LINK_CAUSE_ENDPOINT: zext_cause_kind_t = LinkCauseKind::Endpoint as u8;
/// The host gave no socket, port or memory for the link, or another socket holds its port, or the
/// link of a group joined did not open.
pub const ZEXT_LINK_CAUSE_NO_SOCKET: zext_cause_kind_t = LinkCauseKind::NoSocket as u8;
/// The session ended a link that stood over what its peer sent: a message that does not read, one
/// longer than its room, one or a priority the session did not agree to, or a missing number of the
/// reliable channel.
pub const ZEXT_LINK_CAUSE_PROTOCOL: zext_cause_kind_t = LinkCauseKind::Protocol as u8;
/// The peer opened and its last answer to the handshake did not come.
pub const ZEXT_LINK_CAUSE_ANSWER_LOST: zext_cause_kind_t = LinkCauseKind::AnswerLost as u8;
/// The peer held a session of a node before this one at this node's address.
pub const ZEXT_LINK_CAUSE_OLD_SESSION: zext_cause_kind_t = LinkCauseKind::OldSession as u8;
/// The system or the memory provided had no room.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_NO_MEMORY: zext_cause_kind_t = LinkCauseKind::NoMemory as u8;
/// A link or a group that stands had no room to send within the wait.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_SEND_ROOM: zext_cause_kind_t = LinkCauseKind::SendRoom as u8;
/// As many gets wait for their end as the session holds.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_PENDING_LIMIT: zext_cause_kind_t = LinkCauseKind::PendingLimit as u8;
/// As many entities of the kind are declared as the session holds.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_ENTITY_LIMIT: zext_cause_kind_t = LinkCauseKind::EntityLimit as u8;
/// The session or the object is in a state the call cannot take.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_WRONG_STATE: zext_cause_kind_t = LinkCauseKind::WrongState as u8;
/// The handle names an entity undeclared before.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_STALE_HANDLE: zext_cause_kind_t = LinkCauseKind::StaleHandle as u8;
/// The system gave no thread.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_NO_THREAD: zext_cause_kind_t = LinkCauseKind::NoThread as u8;
/// What the call states is longer than the library carries: a key past what the session holds, or
/// bytes past what a message does.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_TOO_LONG: zext_cause_kind_t = LinkCauseKind::TooLong as u8;
/// No random bytes were given to open the session or a link with.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_NO_ENTROPY: zext_cause_kind_t = LinkCauseKind::NoEntropy as u8;
/// What the program stated, in its config, the config's document or the options of a call, is none this
/// build or the open takes; the number is the document's line, where one is told.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_CONFIG: zext_cause_kind_t = LinkCauseKind::Config as u8;
/// A file the program named could not be read, the system's number for it told, or is empty where it
/// may not be, with no number.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_FILE: zext_cause_kind_t = LinkCauseKind::File as u8;
/// The storage or the region the program gave the call has fewer bytes than what the call lays in it;
/// the number is how many fewer.
#[cfg(feature = "call-cause")]
pub const ZEXT_CAUSE_SHORT_STORAGE: zext_cause_kind_t = LinkCauseKind::ShortStorage as u8;
/// Another failure; its number says which.
pub const ZEXT_LINK_CAUSE_OTHER: zext_link_cause_kind_t = LinkCauseKind::Other as u8;

impl zext_link_cause_t {
    /// `cause` in a struct of this build's size.
    #[cfg(feature = "link-event-cause")]
    pub(crate) fn of(cause: LinkCause) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            kind: cause.kind.code(),
            reserved: [0; 3],
            native: cause.native,
        }
    }

    /// The cause the struct states of a link; `None` for a kind the program's stack states of none
    /// (`LinkCauseKind::stated`).
    #[cfg(feature = "app-transport")]
    pub(crate) fn cause(&self) -> Option<LinkCause> {
        wz_session_core::link::LinkCauseKind::stated(self.kind)
            .map(|kind| LinkCause::new(kind, self.native))
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are an unstated cause.
#[cfg(feature = "app-transport")]
unsafe impl crate::sized_in::SizedIn for zext_link_cause_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
#[cfg(feature = "link-event-cause")]
unsafe impl crate::sized::SizedOut for zext_link_cause_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// wz's link event: pico's event, which the value owns, and why its link left, unstated for a
/// link that came. A loaned event points at one; an owned event holds one on the heap.
#[cfg(feature = "link-event-cause")]
pub(crate) struct LinkEventWithCause {
    event: z_owned_link_event_t,
    cause: zext_link_cause_t,
}

/// An event the program owns: null, or a clone of a lent event on the heap
/// (`zext_link_event_with_cause_clone`), released by `zext_link_event_with_cause_drop`.
#[cfg(feature = "link-event-cause")]
#[repr(C)]
pub struct zext_owned_link_event_with_cause_t {
    /// The clone, or null.
    pub _handle: *mut c_void,
}

/// An owned event moved into a door that takes it.
#[cfg(feature = "link-event-cause")]
#[repr(C)]
pub struct zext_moved_link_event_with_cause_t {
    /// The event moved.
    pub _this: zext_owned_link_event_with_cause_t,
}

/// The value a loaned event points at; `None` for a null pointer.
///
/// # Safety
/// `event` is null or a loaned event of this library, standing for `'a`.
#[cfg(feature = "link-event-cause")]
unsafe fn value_of<'a>(
    event: *const zext_loaned_link_event_with_cause_t,
) -> Option<&'a LinkEventWithCause> {
    // SAFETY: the caller's: a loaned event points at a value of this library.
    unsafe { event.cast::<LinkEventWithCause>().as_ref() }
}

/// wz's event lent to one call of a listener: pico's event moved in, and handed back after.
#[cfg(feature = "link-event-cause")]
pub(crate) struct Lent(LinkEventWithCause);

#[cfg(feature = "link-event-cause")]
impl Lent {
    /// Lend `link`, moved out and left null, with `cause`, kept in `slot` for the call: the
    /// address the callback is handed, a loaned event.
    pub(crate) fn lend(
        slot: &mut Option<Lent>,
        link: &mut z_loaned_link_event_t,
        cause: LinkCause,
    ) -> *mut c_void {
        let event = core::mem::replace(link, z_loaned_link_event_t::null());
        let lent = slot.insert(Lent(LinkEventWithCause {
            event: z_owned_link_event_t { _val: event },
            cause: zext_link_cause_t::of(cause),
        }));
        core::ptr::from_mut(&mut lent.0).cast()
    }

    /// Hand pico's event back to `link`, which releases it.
    pub(crate) fn give_back(self, link: &mut z_loaned_link_event_t) {
        *link = self.0.event._val;
    }
}

/// Why the link of `event` left, written to `out` (no further than its `struct_size`):
/// the cause the session was told, unstated for a link that came or a session told none.
///
/// Z_OK; Z_ERR_NULL for a NULL `event` or `out`; Z_EINVAL for a `struct_size` of `out` short
/// of its struct, nothing written.
///
/// # Safety
/// `event` is null or a loaned event of this library; `out` is null or holds `struct_size`
/// writable bytes.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_link_event_get_cause(
    event: *const zext_loaned_link_event_with_cause_t,
    out: *mut zext_link_cause_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let out = match unsafe { crate::sized::Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        // SAFETY: the caller's.
        let Some(value) = (unsafe { value_of(event) }) else {
            return Z_ERR_NULL;
        };
        out.put(&value.cause);
        Z_OK
    })
}

/// pico's event of `event`, read with pico's doors, standing as long as `event` does; null for a
/// NULL `event`.
///
/// # Safety
/// `event` is null or a loaned event of this library.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_link_event_get_event(
    event: *const zext_loaned_link_event_with_cause_t,
) -> *const z_loaned_link_event_t {
    // SAFETY: the caller's.
    match unsafe { value_of(event) } {
        Some(value) => z_link_event_loan(&value.event),
        None => core::ptr::null(),
    }
}

/// Clone `src` into `dst`, an event the program owns: pico's event cloned with
/// `z_link_event_clone` and the cause with it. `dst` is left null before anything else, and what
/// it held is not released.
///
/// Z_OK; Z_ERR_NULL for a NULL `dst` or `src`; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no
/// room for the clone; pico's clone's code when it refuses; `dst` null on each.
///
/// # Safety
/// `dst` is null or a writable owned event; `src` is null or a loaned event of this library.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_link_event_with_cause_clone(
    dst: *mut zext_owned_link_event_with_cause_t,
    src: *const zext_loaned_link_event_with_cause_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let Some(dst) = (unsafe { dst.as_mut() }) else {
            return Z_ERR_NULL;
        };
        dst._handle = core::ptr::null_mut();
        // SAFETY: the caller's.
        let Some(value) = (unsafe { value_of(src) }) else {
            return Z_ERR_NULL;
        };
        let layout = core::alloc::Layout::new::<LinkEventWithCause>();
        let Some(block) = crate::object::take(layout) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        let at = block.cast::<LinkEventWithCause>().as_ptr();
        let mut event = z_owned_link_event_t {
            _val: z_loaned_link_event_t::null(),
        };
        // SAFETY: `event` is this frame's, writable; the source is the live value's.
        let code = unsafe { z_link_event_clone(&mut event, z_link_event_loan(&value.event)) };
        if code != Z_OK {
            // SAFETY: taken just above for `layout`, holding no value.
            unsafe { crate::object::give(block, layout) };
            return code;
        }
        // SAFETY: `at` is valid and aligned for one value, holding none; a `Box` of it is
        // released by `zext_link_event_with_cause_drop`, as the global allocator's `layout`.
        unsafe {
            at.write(LinkEventWithCause {
                event,
                cause: value.cause,
            })
        };
        dst._handle = at.cast();
        Z_OK
    })
}

/// The loaned form of an owned event; null for a NULL or null event.
///
/// # Safety
/// `this_` is null or an owned event of this library.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_link_event_with_cause_loan(
    this_: *const zext_owned_link_event_with_cause_t,
) -> *const zext_loaned_link_event_with_cause_t {
    // SAFETY: the caller's.
    match unsafe { this_.as_ref() } {
        Some(owned) => owned._handle.cast_const().cast(),
        None => core::ptr::null(),
    }
}

/// The moved form of an owned event: the same address.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub extern "C" fn zext_link_event_with_cause_move(
    this_: *mut zext_owned_link_event_with_cause_t,
) -> *mut zext_moved_link_event_with_cause_t {
    this_.cast()
}

/// Release what an owned event holds and leave it null: pico's event dropped, the clone freed.
/// NULL and a null event are left alone. Not for the event a listener is lent, which the library
/// releases.
///
/// # Safety
/// `this_` is null or a moved owned event of this library.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_link_event_with_cause_drop(
    this_: *mut zext_moved_link_event_with_cause_t,
) {
    crate::abi::owned_row!(drop zext_owned_link_event_with_cause_t, zext_link_event_with_cause_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_link_event_with_cause_t>::facts());
}

/// Let go of the clone a live handle holds, its pico event with it.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
#[cfg(feature = "link-event-cause")]
unsafe fn free_with_cause(handle: *mut c_void) {
    // SAFETY: a live handle is a clone `zext_link_event_with_cause_clone` allocated with the
    // global allocator's layout of the value, written whole.
    let mut value = unsafe { alloc::boxed::Box::from_raw(handle.cast::<LinkEventWithCause>()) };
    // SAFETY: the clone's pico event is its own.
    unsafe { z_link_event_drop(z_link_event_move(&mut value.event)) };
}

#[cfg(feature = "link-event-cause")]
crate::abi::impl_type_facts!(
    zext_owned_link_event_with_cause_t,
    Some(free_with_cause as unsafe fn(*mut c_void))
);

/// Leave an owned event null, releasing nothing.
///
/// # Safety
/// `this_` is null or a writable owned event.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_internal_link_event_with_cause_null(
    this_: *mut zext_owned_link_event_with_cause_t,
) {
    crate::abi::owned_row!(
        null zext_owned_link_event_with_cause_t,
        zext_internal_link_event_with_cause_null,
    );
    // SAFETY: the caller's.
    if let Some(owned) = unsafe { this_.as_mut() } {
        owned._handle = core::ptr::null_mut();
    }
}

/// Whether an owned event holds a clone; false for NULL.
///
/// # Safety
/// `this_` is null or an owned event.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_internal_link_event_with_cause_check(
    this_: *const zext_owned_link_event_with_cause_t,
) -> bool {
    crate::abi::owned_row!(
        check zext_owned_link_event_with_cause_t,
        zext_internal_link_event_with_cause_check,
    );
    // SAFETY: the caller's.
    unsafe { this_.as_ref() }.is_some_and(|owned| !owned._handle.is_null())
}

#[cfg(all(test, feature = "link-event-cause"))]
mod tests {
    use super::*;
    use wz_session_core::link::LinkCauseKind;

    /// The struct is laid out as the header states it: the size, the kind, three reserved bytes,
    /// the number; an owned event is one word, its moved form the same word. Turned red by a
    /// field moved on one side alone.
    #[test]
    fn the_structs_are_laid_out_as_the_header_states() {
        let word = core::mem::size_of::<usize>();
        assert_eq!(core::mem::offset_of!(zext_link_cause_t, struct_size), 0);
        assert_eq!(core::mem::offset_of!(zext_link_cause_t, kind), word);
        assert_eq!(core::mem::offset_of!(zext_link_cause_t, native), word + 4);
        assert_eq!(core::mem::size_of::<zext_link_cause_t>(), word + 8);
        assert_eq!(
            core::mem::size_of::<zext_owned_link_event_with_cause_t>(),
            word
        );
        assert_eq!(
            core::mem::size_of::<zext_moved_link_event_with_cause_t>(),
            word
        );
    }

    /// The kinds' numbers are the table's, which the C header names. Turned red by a kind
    /// renumbered on one side alone.
    #[test]
    fn the_kinds_numbers_are_the_tables() {
        for (code, kind) in [
            (ZEXT_LINK_CAUSE_UNSTATED, LinkCauseKind::Unstated),
            (ZEXT_LINK_CAUSE_REFUSED, LinkCauseKind::Refused),
            (ZEXT_LINK_CAUSE_RESET, LinkCauseKind::Reset),
            (ZEXT_LINK_CAUSE_TIMEOUT, LinkCauseKind::Timeout),
            (ZEXT_LINK_CAUSE_UNREACHABLE, LinkCauseKind::Unreachable),
            (ZEXT_LINK_CAUSE_CLOSED_BY_PEER, LinkCauseKind::ClosedByPeer),
            (ZEXT_LINK_CAUSE_RESYNC, LinkCauseKind::Resync),
            (ZEXT_LINK_CAUSE_CLOSED_HERE, LinkCauseKind::ClosedHere),
            (ZEXT_LINK_CAUSE_OVERREAD, LinkCauseKind::Overread),
            (ZEXT_LINK_CAUSE_MID_FRAME, LinkCauseKind::MidFrame),
            (ZEXT_LINK_CAUSE_BROKEN_STATE, LinkCauseKind::BrokenState),
            (ZEXT_LINK_CAUSE_NAME_NOT_FOUND, LinkCauseKind::NameNotFound),
            (ZEXT_LINK_CAUSE_SECURE, LinkCauseKind::Secure),
            (ZEXT_LINK_CAUSE_PEER_FULL, LinkCauseKind::PeerFull),
            (ZEXT_LINK_CAUSE_PEER_REFUSED, LinkCauseKind::PeerRefused),
            (ZEXT_LINK_CAUSE_ANSWER_REFUSED, LinkCauseKind::AnswerRefused),
            (ZEXT_LINK_CAUSE_ENDPOINT, LinkCauseKind::Endpoint),
            (ZEXT_LINK_CAUSE_NO_SOCKET, LinkCauseKind::NoSocket),
            (ZEXT_LINK_CAUSE_PROTOCOL, LinkCauseKind::Protocol),
            (ZEXT_LINK_CAUSE_ANSWER_LOST, LinkCauseKind::AnswerLost),
            (ZEXT_LINK_CAUSE_OLD_SESSION, LinkCauseKind::OldSession),
            (ZEXT_LINK_CAUSE_OTHER, LinkCauseKind::Other),
        ] {
            assert_eq!(kind.code(), code);
        }
    }

    /// The kinds of a call's cause are the table's too. Turned red by a kind renumbered on one side
    /// alone.
    #[cfg(feature = "call-cause")]
    #[test]
    fn the_numbers_of_a_calls_kinds_are_the_tables() {
        for (code, kind) in [
            (ZEXT_CAUSE_NO_MEMORY, LinkCauseKind::NoMemory),
            (ZEXT_CAUSE_SEND_ROOM, LinkCauseKind::SendRoom),
            (ZEXT_CAUSE_PENDING_LIMIT, LinkCauseKind::PendingLimit),
            (ZEXT_CAUSE_ENTITY_LIMIT, LinkCauseKind::EntityLimit),
            (ZEXT_CAUSE_WRONG_STATE, LinkCauseKind::WrongState),
            (ZEXT_CAUSE_STALE_HANDLE, LinkCauseKind::StaleHandle),
            (ZEXT_CAUSE_NO_THREAD, LinkCauseKind::NoThread),
            (ZEXT_CAUSE_TOO_LONG, LinkCauseKind::TooLong),
            (ZEXT_CAUSE_NO_ENTROPY, LinkCauseKind::NoEntropy),
            (ZEXT_CAUSE_CONFIG, LinkCauseKind::Config),
            (ZEXT_CAUSE_FILE, LinkCauseKind::File),
            (ZEXT_CAUSE_SHORT_STORAGE, LinkCauseKind::ShortStorage),
        ] {
            assert_eq!(kind.code(), code);
        }
    }

    /// The handle's forms on a null event and on NULL: loan answers null, check false, null and
    /// drop leave it alone. Turned red by a drop that frees a null handle or a loan that reads
    /// through NULL.
    #[test]
    fn a_null_event_and_null_are_left_alone() {
        let mut owned = zext_owned_link_event_with_cause_t {
            _handle: core::ptr::null_mut(),
        };
        // SAFETY: every pointer is null or the test's own event.
        unsafe {
            assert!(zext_link_event_with_cause_loan(&owned).is_null());
            assert!(zext_link_event_with_cause_loan(core::ptr::null()).is_null());
            assert!(!zext_internal_link_event_with_cause_check(&owned));
            assert!(!zext_internal_link_event_with_cause_check(core::ptr::null()));
            zext_link_event_with_cause_drop(zext_link_event_with_cause_move(&mut owned));
            zext_link_event_with_cause_drop(core::ptr::null_mut());
            zext_internal_link_event_with_cause_null(core::ptr::null_mut());
            assert!(zext_link_event_get_event(core::ptr::null()).is_null());
        }
        assert!(owned._handle.is_null());
        assert_eq!(
            zext_link_event_with_cause_move(&mut owned) as usize,
            &mut owned as *mut _ as usize,
            "move hands back the event itself"
        );
    }
}
