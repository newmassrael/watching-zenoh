// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why a link went, across the C ABI (`zext_link_cause_t`): what a program's transport states of a
//! link it ends (`zext_transport_failed`), and what a link events listener reads of a link that
//! left (`zext_link_event_cause`). The kinds' numbers are `wz_link_cause`'s, the one table every
//! engine reads a socket's failure through.
//!
//! zenoh-pico's link event has a layout of its own, with no room for a cause, so the cause of a
//! link that left is kept beside the event while its callback runs: in a table of the process of
//! [`CAUSES_IN_FLIGHT`] rows, each the address of an event a callback is handed and its cause,
//! written before the call and cleared after it. A callback asks by the address it was handed; a
//! copy of the event, or a call past the callback, reads no cause. Nothing is allocated.

use wz_session_core::link::{LinkCause, LinkCauseKind};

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
        LinkCauseKind::from_code(self.kind).map(|kind| LinkCause::new(kind, self.native))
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

/// How many link events' callbacks can read their cause at once across the process: one row each,
/// taken for the call. A callback that finds every row taken reads no cause. The header states it
/// as `ZEXT_LINK_CAUSES_IN_FLIGHT`.
#[cfg(feature = "connectivity")]
pub const CAUSES_IN_FLIGHT: usize = 8;

#[cfg(feature = "connectivity")]
pub(crate) use in_flight::{cause_of, InFlight};

#[cfg(feature = "connectivity")]
mod in_flight {
    use core::sync::atomic::{AtomicI32, AtomicU8, AtomicUsize, Ordering};

    use super::{LinkCause, LinkCauseKind, CAUSES_IN_FLIGHT};

    /// One row: the address of the event a callback is handed (0 for a free row, 1 while it is
    /// written), and its cause.
    struct Row {
        at: AtomicUsize,
        kind: AtomicU8,
        native: AtomicI32,
    }

    /// The row being written: its address is no event's.
    const WRITING: usize = 1;

    static ROWS: [Row; CAUSES_IN_FLIGHT] = [const {
        Row {
            at: AtomicUsize::new(0),
            kind: AtomicU8::new(0),
            native: AtomicI32::new(0),
        }
    }; CAUSES_IN_FLIGHT];

    /// The cause of the event at `at` kept for the length of its call, the row given back when
    /// this goes.
    pub(crate) struct InFlight(Option<&'static Row>);

    impl InFlight {
        /// Keep `cause` for the event at `at` while its callback runs; nothing kept for an
        /// unstated cause, or when every row is taken.
        pub(crate) fn keep(at: *const core::ffi::c_void, cause: LinkCause) -> Self {
            let at = at as usize;
            if !cause.is_stated() || at <= WRITING {
                return Self(None);
            }
            let row = ROWS.iter().find(|row| {
                row.at
                    .compare_exchange(0, WRITING, Ordering::Acquire, Ordering::Relaxed)
                    .is_ok()
            });
            if let Some(row) = row {
                row.kind.store(cause.kind.code(), Ordering::Relaxed);
                row.native.store(cause.native, Ordering::Relaxed);
                row.at.store(at, Ordering::Release);
            }
            Self(row)
        }
    }

    impl Drop for InFlight {
        fn drop(&mut self) {
            if let Some(row) = self.0 {
                row.at.store(0, Ordering::Release);
            }
        }
    }

    /// The cause kept for the event at `at`, while its callback runs.
    pub(crate) fn cause_of(at: *const core::ffi::c_void) -> Option<LinkCause> {
        let at = at as usize;
        let row = ROWS
            .iter()
            .find(|row| at > WRITING && row.at.load(Ordering::Acquire) == at)?;
        let kind = LinkCauseKind::from_code(row.kind.load(Ordering::Relaxed))?;
        Some(LinkCause::new(kind, row.native.load(Ordering::Relaxed)))
    }
}

/// Why the link of `event` left, written to `out` (no further than its `struct_size`): asked
/// from inside a link events listener's callback of a `DELETE` event, the cause the session was
/// told; unstated for a `PUT`, for a link whose session was told no cause, for a copy of the
/// event, and past the callback.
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
        let cause = cause_of(event.cast()).unwrap_or(LinkCause::UNSTATED);
        out.put(&zext_link_cause_t::of(cause));
        crate::result::Z_OK
    })
}

#[cfg(all(test, feature = "connectivity"))]
mod tests {
    use super::*;

    /// A cause kept for an event is read by its address while it is kept, by no other address,
    /// and not after; an unstated cause keeps no row. Turned red by a row a kept cause does not
    /// give back, or a read by another address.
    #[test]
    fn a_cause_is_read_by_its_events_address_while_it_is_kept() {
        let (one, two) = (7u64, 9u64);
        let at = core::ptr::from_ref(&one).cast::<core::ffi::c_void>();
        let other = core::ptr::from_ref(&two).cast::<core::ffi::c_void>();
        let cause = LinkCause::new(LinkCauseKind::Reset, 104);
        {
            let _kept = InFlight::keep(at, cause);
            assert_eq!(cause_of(at), Some(cause));
            assert_eq!(cause_of(other), None);
        }
        assert_eq!(cause_of(at), None, "given back with the call");
        let _none = InFlight::keep(at, LinkCause::UNSTATED);
        assert_eq!(cause_of(at), None, "an unstated cause keeps no row");
    }

    /// Every row taken, a further event keeps no cause and reads none; once one row is given back
    /// the next is kept. Turned red by a row taken twice.
    #[test]
    fn a_full_table_keeps_no_further_cause() {
        let events = [0u64; CAUSES_IN_FLIGHT + 1];
        let cause = LinkCause::new(LinkCauseKind::Timeout, 0);
        let at = |i: usize| core::ptr::from_ref(&events[i]).cast::<core::ffi::c_void>();
        let mut kept: Vec<InFlight> = (0..CAUSES_IN_FLIGHT)
            .map(|i| InFlight::keep(at(i), cause))
            .collect();
        // Other tests may hold rows of the process's table; this one needs them all.
        if (0..CAUSES_IN_FLIGHT).any(|i| cause_of(at(i)).is_none()) {
            return;
        }
        let last = InFlight::keep(at(CAUSES_IN_FLIGHT), cause);
        assert_eq!(cause_of(at(CAUSES_IN_FLIGHT)), None);
        drop(last);
        drop(kept.pop());
        let again = InFlight::keep(at(CAUSES_IN_FLIGHT), cause);
        assert_eq!(cause_of(at(CAUSES_IN_FLIGHT)), Some(cause));
        drop(again);
    }

    /// The door writes the cause kept for the event it is handed, unstated for one with none, and
    /// refuses a null event or struct. Turned red by a door that reads another event's cause.
    #[test]
    fn the_door_writes_the_cause_of_the_event_it_is_handed() {
        use crate::result::{Z_ERR_NULL, Z_OK};
        let event = core::mem::MaybeUninit::<crate::connectivity::z_loaned_link_event_t>::uninit();
        let at = event.as_ptr();
        let cause = LinkCause::new(LinkCauseKind::Refused, 111);
        let mut out = zext_link_cause_t::of(LinkCause::UNSTATED);
        {
            let _kept = InFlight::keep(at.cast(), cause);
            // SAFETY: `out` is a live struct of its size; the event's address is all the door reads.
            assert_eq!(unsafe { zext_link_event_cause(at, &mut out) }, Z_OK);
        }
        assert_eq!(out, zext_link_cause_t::of(cause));
        // SAFETY: as above.
        assert_eq!(unsafe { zext_link_event_cause(at, &mut out) }, Z_OK);
        assert_eq!(out.kind, ZEXT_LINK_CAUSE_UNSTATED);
        // SAFETY: null arguments are the case under test.
        unsafe {
            assert_eq!(
                zext_link_event_cause(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            assert_eq!(zext_link_event_cause(at, core::ptr::null_mut()), Z_ERR_NULL);
        }
        crate::sized::a_short_struct_is_refused_untouched::<zext_link_cause_t, _>(
            // SAFETY: the check's struct is live and of its size.
            |short| unsafe { zext_link_event_cause(at, short) },
            crate::result::Z_EINVAL,
        );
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
