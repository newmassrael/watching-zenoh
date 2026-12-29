// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What came of one endpoint of a session, read with no callback (`zext_session_get_endpoint`): how
//! often the session tried it, how many of its last tries came to no link, why the last of them did
//! not, and whether it is up. A link's own event tells of a link that came up; this tells of the
//! endpoint none came up to. The capability `call-cause`, off by default; written into a struct the
//! program sized (`crate::sized`).

use crate::link_cause::zext_cause_kind_t;
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_ERR_NULL, Z_ERR_SESSION_CLOSED};
use crate::session::{engine_ref, session_handle, z_loaned_session_t};
use crate::sized::{Out, SizedOut};

/// What came of one endpoint of a session (`zext_session_get_endpoint`). Sized by the program: a
/// later build appends its fields at the end, and the door writes no further than `struct_size`.
/// 24 bytes on every target.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_endpoint_facts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - size_of::<usize>()],
    /// How often the session tried it since it opened, saturating.
    pub tries: u32,
    /// How many tries in a row came to no link, the last one among them: 0 while it is up.
    pub failed: u32,
    /// The number `kind` goes with, 0 for none.
    pub native: i32,
    /// Why the last try that came to no link did not (`ZEXT_LINK_CAUSE_*`).
    pub kind: zext_cause_kind_t,
    /// A link to it is up, or the port or the group stands.
    pub up: bool,
    /// Zero.
    pub reserved: [u8; 2],
}

// The layout `zext.h` declares, the same on every target.
const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(zext_endpoint_facts_t, tries) == 8);
    assert!(offset_of!(zext_endpoint_facts_t, failed) == 12);
    assert!(offset_of!(zext_endpoint_facts_t, native) == 16);
    assert!(offset_of!(zext_endpoint_facts_t, kind) == 20);
    assert!(offset_of!(zext_endpoint_facts_t, up) == 21);
    assert!(size_of::<zext_endpoint_facts_t>() == 24);
};

// SAFETY: `#[repr(C)]`, `struct_size` first. The base is the whole struct: no program was sized
// before any of its fields.
unsafe impl SizedOut for zext_endpoint_facts_t {
    const BASE: usize = size_of::<Self>();
}

/// Write what came of the endpoint of `session` that `slot` numbers the links of into `out`, as it
/// stands now, with no callback: nothing is sent and nothing waits.
///
/// `Z_ERR_NULL` for a NULL `session` or `out`; `Z_EINVAL` for a `struct_size` short of the struct;
/// `Z_ERR_SESSION_CLOSED` for a closed session; `ZEXT_ERR_UNSUPPORTED` for an engine that keeps no
/// record of its endpoints, which every one is so far. `out` is written only with `Z_OK`.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_endpoint(
    session: *const z_loaned_session_t,
    slot: u8,
    out: *mut zext_endpoint_facts_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        if let Err(code) = Out::of(out) {
            return code;
        }
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        if handle.drive.is_closed() {
            return crate::session::shut_or(engine_ref(handle), Z_ERR_SESSION_CLOSED);
        }
        let _ = slot;
        ZEXT_ERR_UNSUPPORTED
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_EINVAL;
    use crate::sized::a_short_struct_is_refused_untouched;

    /// A struct short of its base is refused before the session is looked at, untouched, and a NULL
    /// struct or session as NULL. Turned red by a door that reads the session before the struct, or
    /// writes before it reads the size.
    #[test]
    fn the_door_refuses_a_short_struct_and_a_null_argument_untouched() {
        a_short_struct_is_refused_untouched(
            // SAFETY: a null session and the helper's struct.
            |out| unsafe { zext_session_get_endpoint(core::ptr::null(), 0, out) },
            Z_EINVAL,
        );
        let before = zext_endpoint_facts_t {
            struct_size: size_of::<zext_endpoint_facts_t>(),
            reserved_size: [0; 8 - size_of::<usize>()],
            tries: 1,
            failed: 2,
            native: 3,
            kind: 4,
            up: true,
            reserved: [5; 2],
        };
        let mut out = before;
        // SAFETY: each pointer is null or to a live local.
        unsafe {
            assert_eq!(
                zext_session_get_endpoint(core::ptr::null(), 0, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_session_get_endpoint(core::ptr::null(), 0, &mut out),
                Z_ERR_NULL
            );
        }
        assert_eq!(out, before, "nothing written");
    }
}
