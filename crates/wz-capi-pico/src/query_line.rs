// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The word a kept query lends its one owner to line it up by, behind another of the owner's.
//!
//! A door compiled into this library keeps the queries it answers later in a line of the queries
//! themselves, so the line takes no memory of its own. A door of a library beside this one reads no
//! field of a kept query, and keeps no such line.

use core::ffi::c_void;
use core::ptr::NonNull;

use crate::query::QueryMarshal;

/// The word a kept query holds another by while both wait in a line of their one owner's, who hands
/// neither to anybody: the declared row of its key, which a query that came by a link names none of
/// ([`crate::abi::z_loaned_keyexpr_t::borrowed`]). It is null again before the query is read.
///
/// # Safety
/// `handle` is a kept query's.
pub(crate) unsafe fn next_in_line(handle: *mut c_void) -> *mut Option<NonNull<c_void>> {
    // SAFETY: the caller's; the two options are of pointers to sized types, laid out alike.
    unsafe {
        core::ptr::addr_of_mut!((*handle.cast::<QueryMarshal>()).loaned_keyexpr._handle).cast()
    }
}
