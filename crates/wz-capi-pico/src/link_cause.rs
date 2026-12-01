// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why a link went, across the C ABI (`zext_link_cause_t`): what a program's transport states of a
//! link it ends (`zext_transport_failed`), and what a link events listener reads of a link that
//! left (`zext_link_event_cause`). The kinds' numbers are `wz_link_cause`'s, the one table every
//! engine reads a socket's failure through.
//!
//! zenoh-pico's link event has a layout of its own, which a program allocates by pico's header,
//! so the cause travels in the event where that layout leaves room: the two words of the link's
//! source text that pico frees a text through and wz's texts do not use
//! (`crate::connectivity::z_loaned_link_event_t::carry_cause`). The door reads the event it is
//! handed, so a copy, a clone or a taken event tells the cause as the original does.

use wz_session_core::link::LinkCause;

/// Why a link went, as C reads and writes it, sized by the program (`crate::sized`,
/// `crate::sized_in`). 16 bytes on a 64-bit target, 12 on a 32-bit one.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_link_cause_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// A `ZEXT_LINK_CAUSE_*` kind.
    pub kind: u8,
    /// Zero.
    pub reserved: [u8; 3],
    /// The stack's own number (`errno`, a Winsock code, the program's own); 0 for none.
    pub native: i32,
}

/// No cause told.
pub const ZEXT_LINK_CAUSE_UNSTATED: u8 = 0;
/// The far end refused the connection.
pub const ZEXT_LINK_CAUSE_REFUSED: u8 = 1;
/// The connection was reset or aborted.
pub const ZEXT_LINK_CAUSE_RESET: u8 = 2;
/// The link timed out.
pub const ZEXT_LINK_CAUSE_TIMEOUT: u8 = 3;
/// The network or the host was not reachable.
pub const ZEXT_LINK_CAUSE_UNREACHABLE: u8 = 4;
/// The peer ended the link in order.
pub const ZEXT_LINK_CAUSE_CLOSED_BY_PEER: u8 = 5;
/// Another failure; its number says which.
pub const ZEXT_LINK_CAUSE_OTHER: u8 = 255;

impl zext_link_cause_t {
    /// `cause` in a struct of this build's size.
    #[cfg(feature = "connectivity")]
    pub(crate) fn of(cause: LinkCause) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            kind: cause.kind.code(),
            reserved: [0; 3],
            native: cause.native,
        }
    }

    /// The cause the struct names; `None` for a kind no cause has.
    #[cfg(feature = "app-transport")]
    pub(crate) fn cause(&self) -> Option<LinkCause> {
        wz_session_core::link::LinkCauseKind::from_code(self.kind)
            .map(|kind| LinkCause::new(kind, self.native))
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are an unstated cause.
#[cfg(feature = "app-transport")]
unsafe impl crate::sized_in::SizedIn for zext_link_cause_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
#[cfg(feature = "connectivity")]
unsafe impl crate::sized::SizedOut for zext_link_cause_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// Why the link of `event` left, written to `out` (no further than its `struct_size`): for a
/// `DELETE` event, the cause the session was told, carried in the event, in its copies and in its
/// clones; unstated for a `PUT` and for a link whose session was told no cause.
///
/// Z_OK; Z_ERR_NULL for a NULL `event` or `out`; Z_EINVAL for a `struct_size` short of the
/// struct, nothing written.
///
/// # Safety
/// `event` is null or a link event; `out` is null or holds `struct_size` writable bytes.
#[cfg(feature = "connectivity")]
#[no_mangle]
pub unsafe extern "C" fn zext_link_event_cause(
    event: *const crate::connectivity::z_loaned_link_event_t,
    out: *mut zext_link_cause_t,
) -> crate::result::ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let out = match unsafe { crate::sized::Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        if event.is_null() {
            out.put(&zext_link_cause_t::of(LinkCause::UNSTATED));
            return crate::result::Z_ERR_NULL;
        }
        // SAFETY: the caller's: a non-null `event` is a link event.
        let cause = unsafe { &*event }.cause();
        out.put(&zext_link_cause_t::of(cause));
        crate::result::Z_OK
    })
}

#[cfg(all(test, feature = "connectivity"))]
mod tests {
    use super::*;
    use wz_session_core::link::LinkCauseKind;

    /// The door writes the cause the event it is handed carries, and a clone of the event carries
    /// it too; an event with none reads unstated; a null event or struct is refused, and a short
    /// struct is left untouched. Turned red by a cause the clone drops, or a door that reads
    /// anything but the event.
    #[test]
    fn the_door_writes_the_cause_the_event_carries() {
        use crate::connectivity::{
            z_link_event_clone, z_link_event_drop, z_link_event_loan, z_link_event_move,
            z_loaned_link_event_t, z_loaned_link_t, z_owned_link_event_t, ConnValue,
        };
        use crate::result::{Z_ERR_NULL, Z_OK};
        let cause = LinkCause::new(LinkCauseKind::Refused, -111);
        let mut event = z_loaned_link_event_t {
            kind: crate::Z_SAMPLE_KIND_DELETE,
            link: z_loaned_link_t::null(),
        };
        let mut out = zext_link_cause_t::of(LinkCause::UNSTATED);
        // SAFETY: `event` and `out` are live and of their sizes.
        assert_eq!(unsafe { zext_link_event_cause(&event, &mut out) }, Z_OK);
        assert_eq!(
            out.kind, ZEXT_LINK_CAUSE_UNSTATED,
            "CONTROL: nothing carried"
        );
        event.carry_cause(cause);
        // SAFETY: as above.
        assert_eq!(unsafe { zext_link_event_cause(&event, &mut out) }, Z_OK);
        assert_eq!(out, zext_link_cause_t::of(cause));
        let mut copy = core::mem::MaybeUninit::<z_owned_link_event_t>::uninit();
        let mut original = core::mem::MaybeUninit::<z_owned_link_event_t>::uninit();
        // SAFETY: an owned event's place holds its loaned value; `event` is moved into it and no
        // longer used, and both are dropped once.
        unsafe {
            original
                .as_mut_ptr()
                .cast::<z_loaned_link_event_t>()
                .write(event);
            assert_eq!(
                z_link_event_clone(copy.as_mut_ptr(), z_link_event_loan(original.as_ptr())),
                Z_OK
            );
            z_link_event_drop(z_link_event_move(original.as_mut_ptr()));
            let mut read = zext_link_cause_t::of(LinkCause::UNSTATED);
            assert_eq!(
                zext_link_event_cause(z_link_event_loan(copy.as_ptr()), &mut read),
                Z_OK
            );
            assert_eq!(read, zext_link_cause_t::of(cause), "the clone carries it");
            assert_eq!(
                zext_link_event_cause(core::ptr::null(), &mut read),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_link_event_cause(z_link_event_loan(copy.as_ptr()), core::ptr::null_mut()),
                Z_ERR_NULL
            );
            crate::sized::a_short_struct_is_refused_untouched::<zext_link_cause_t, _>(
                |short| zext_link_event_cause(z_link_event_loan(copy.as_ptr()), short),
                crate::result::Z_EINVAL,
            );
            z_link_event_drop(z_link_event_move(copy.as_mut_ptr()));
        }
    }

    /// The struct is laid out as the header states it: the size, the kind, three reserved bytes,
    /// the number. Turned red by a field moved on one side alone.
    #[test]
    fn the_struct_is_laid_out_as_the_header_states() {
        let word = core::mem::size_of::<usize>();
        assert_eq!(core::mem::offset_of!(zext_link_cause_t, struct_size), 0);
        assert_eq!(core::mem::offset_of!(zext_link_cause_t, kind), word);
        assert_eq!(core::mem::offset_of!(zext_link_cause_t, native), word + 4);
        assert_eq!(core::mem::size_of::<zext_link_cause_t>(), word + 8);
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
            (ZEXT_LINK_CAUSE_OTHER, LinkCauseKind::Other),
        ] {
            assert_eq!(kind.code(), code);
        }
    }
}
