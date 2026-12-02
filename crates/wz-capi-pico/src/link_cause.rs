// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why a link went, across the C ABI (`zext_link_cause_t`): what a program's transport states of a
//! link it ends (`zext_transport_failed`), and what wz's link events listener tells of a link that
//! left (`zext_link_event_with_cause_t`). The kinds' numbers are `wz_link_cause`'s, the one table every
//! engine reads a socket's failure through.
//!
//! zenoh-pico's link event has a layout of its own, which a program allocates by pico's header and
//! which has no room for a cause, so pico's listener is handed pico's event as it is. The cause is
//! wz's: a listener declared through wz's door (`zext_declare_link_events_listener`) is handed wz's
//! event, which holds pico's event and the cause beside it, sized by the program as every zext
//! struct is.

#[cfg(feature = "link-event-cause")]
use core::ffi::c_void;
#[cfg(feature = "link-event-cause")]
use core::ptr::{addr_of, addr_of_mut};
use wz_session_core::link::LinkCause;

#[cfg(feature = "link-event-cause")]
use crate::connectivity::{
    z_link_event_clone, z_link_event_drop, z_link_event_loan, z_link_event_move,
    z_loaned_link_event_t, z_owned_link_event_t, ConnValue,
};
#[cfg(feature = "link-event-cause")]
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};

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
    #[cfg(feature = "link-event-cause")]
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
#[cfg(feature = "link-event-cause")]
unsafe impl crate::sized::SizedOut for zext_link_cause_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// A link event as wz's link events listener is handed it: pico's event, which the value
/// owns, and why its link left, unstated for a link that came. Sized by the program:
/// `struct_size` first, every field read and written only within it.
#[cfg(feature = "link-event-cause")]
#[repr(C)]
pub struct zext_link_event_with_cause_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// pico's event, read with pico's doors through `z_link_event_loan`.
    pub event: z_owned_link_event_t,
    /// Why the link left.
    pub cause: zext_link_cause_t,
}

/// What wz's link events listener calls: `call` with each event, lent for the call;
/// `drop(context)` once the listener is gone. Sized by the program, read no further than
/// its `struct_size`.
#[cfg(feature = "link-event-cause")]
#[repr(C)]
pub struct zext_link_event_with_cause_callback_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Called with each event and `context`.
    pub call: Option<unsafe extern "C" fn(*const zext_link_event_with_cause_t, *mut c_void)>,
    /// Called with `context` once, after the last call; may be NULL.
    pub drop: Option<unsafe extern "C" fn(*mut c_void)>,
    /// The program's, handed to both.
    pub context: *mut c_void,
}

#[cfg(feature = "link-event-cause")]
// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are no call, no drop and no
// context.
unsafe impl crate::sized_in::SizedIn for zext_link_event_with_cause_callback_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The bytes of a whole event of this build, the least a door reads or writes.
#[cfg(feature = "link-event-cause")]
const EVENT_BYTES: usize = core::mem::size_of::<zext_link_event_with_cause_t>();

/// Whether the struct at `at` states a size that holds this build's event.
///
/// # Safety
/// `at` is not null and its first word is readable.
#[cfg(feature = "link-event-cause")]
unsafe fn whole(at: *const zext_link_event_with_cause_t) -> bool {
    // SAFETY: the caller's; no alignment is assumed.
    unsafe { at.cast::<usize>().read_unaligned() >= EVENT_BYTES }
}

/// wz's event lent to one call of a listener: pico's event moved in, and handed back after.
#[cfg(feature = "link-event-cause")]
pub(crate) struct Lent(zext_link_event_with_cause_t);

#[cfg(feature = "link-event-cause")]
impl Lent {
    /// Lend `link`, moved out and left null, with `cause`, kept in `slot` for the call: the
    /// address the callback is handed.
    pub(crate) fn lend(
        slot: &mut Option<Lent>,
        link: &mut z_loaned_link_event_t,
        cause: LinkCause,
    ) -> *mut c_void {
        let event = core::mem::replace(link, z_loaned_link_event_t::null());
        let lent = slot.insert(Lent(zext_link_event_with_cause_t {
            struct_size: EVENT_BYTES,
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
/// Z_OK; Z_ERR_NULL for a NULL `event` or `out`; Z_EINVAL for a `struct_size` of either
/// short of its struct, nothing written.
///
/// # Safety
/// `event` is null or a wz link event of its `struct_size`; `out` is null or holds
/// `struct_size` writable bytes.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_link_event_cause(
    event: *const zext_link_event_with_cause_t,
    out: *mut zext_link_cause_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let out = match unsafe { crate::sized::Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        if event.is_null() {
            return Z_ERR_NULL;
        }
        // SAFETY: the caller's: a non-null `event` has its size first.
        if !unsafe { whole(event) } {
            return Z_EINVAL;
        }
        // SAFETY: as above: the event holds this build's fields.
        out.put(&unsafe { addr_of!((*event).cause).read_unaligned() });
        Z_OK
    })
}

/// Copy `src` into `dst`, pico's event cloned with `z_link_event_clone` and the cause with
/// it, as an event the program owns and drops with `zext_link_event_with_cause_drop`; `dst`'s
/// `struct_size` is kept and what it held is not released.
///
/// Z_OK; Z_ERR_NULL for a NULL `dst` or `src`; Z_EINVAL for a `struct_size` of either short
/// of the struct, nothing written.
///
/// # Safety
/// `src` is null or a wz link event of its `struct_size`; `dst` is null or holds its
/// `struct_size` writable bytes, aligned for the struct.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_link_event_with_cause_clone(
    dst: *mut zext_link_event_with_cause_t,
    src: *const zext_link_event_with_cause_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        if dst.is_null() || src.is_null() {
            return Z_ERR_NULL;
        }
        // SAFETY: the caller's: each has its size first.
        if !unsafe { whole(dst) && whole(src) } {
            return Z_EINVAL;
        }
        // SAFETY: the caller's: both hold this build's fields, `src` a live event and
        // `dst` room for one, aligned.
        unsafe {
            let code = z_link_event_clone(
                addr_of_mut!((*dst).event),
                z_link_event_loan(addr_of!((*src).event)),
            );
            if code != Z_OK {
                return code;
            }
            addr_of_mut!((*dst).cause).write(addr_of!((*src).cause).read());
        }
        Z_OK
    })
}

/// Release what an event the program owns holds (one `zext_link_event_with_cause_clone` wrote): pico's
/// event is dropped and the cause is left unstated. A NULL event, and one whose
/// `struct_size` is short of the struct, are left alone. Not for the event a listener is
/// lent, which the library releases.
///
/// # Safety
/// `event` is null or a wz link event the program owns, of its `struct_size`, aligned.
#[cfg(feature = "link-event-cause")]
#[no_mangle]
pub unsafe extern "C" fn zext_link_event_with_cause_drop(event: *mut zext_link_event_with_cause_t) {
    let _ = crate::ffi::guarded(|| {
        // SAFETY: the caller's: a non-null event has its size first.
        if event.is_null() || !unsafe { whole(event) } {
            return Z_OK;
        }
        // SAFETY: the caller's: the event is the program's own, of this build's fields.
        unsafe {
            z_link_event_drop(z_link_event_move(addr_of_mut!((*event).event)));
            addr_of_mut!((*event).cause).write(zext_link_cause_t::of(LinkCause::UNSTATED));
        }
        Z_OK
    });
}

#[cfg(all(test, feature = "link-event-cause"))]
mod tests {
    use super::*;
    use wz_session_core::link::LinkCauseKind;

    /// The struct is laid out as the header states it: the size, the kind, three reserved bytes,
    /// the number. Turned red by a field moved on one side alone.
    #[test]
    fn the_struct_is_laid_out_as_the_header_states() {
        let word = core::mem::size_of::<usize>();
        assert_eq!(core::mem::offset_of!(zext_link_cause_t, struct_size), 0);
        assert_eq!(core::mem::offset_of!(zext_link_cause_t, kind), word);
        assert_eq!(core::mem::offset_of!(zext_link_cause_t, native), word + 4);
        assert_eq!(core::mem::size_of::<zext_link_cause_t>(), word + 8);
        assert_eq!(
            core::mem::offset_of!(zext_link_event_with_cause_t, struct_size),
            0
        );
        assert_eq!(
            core::mem::offset_of!(zext_link_event_with_cause_t, event),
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
            (ZEXT_LINK_CAUSE_OTHER, LinkCauseKind::Other),
        ] {
            assert_eq!(kind.code(), code);
        }
    }
}
