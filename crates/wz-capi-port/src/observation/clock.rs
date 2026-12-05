// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The clock a program registers, and what it tells the library about whether that clock is
//! synchronised (the clock of the observation plane).
//!
//! A device often has a better clock than the system's, a disciplined hardware clock or a time
//! master on its bus. A program registers it as a read callback, and a timestamp is then stamped
//! with it. The rules for which source answers, and for a source that cannot say what time it is,
//! are those of [`wz_node_time::clock_registry`]; this is the C face of that registry and adds
//! none.
//!
//! The library cannot know whether the registered clock follows a reference. The program can, so
//! it reports it ([`report`]), and a build whose `clock-quality-stamping` policy is `trusted-only`
//! stamps no data until it has said so; a program that reads the clock is given its time whatever
//! its standing.

use core::ffi::c_void;

use wz_node_time::clock_registry::{ReadCallback, SourceId, GLOBAL};
pub use wz_node_time::clock_registry::{ReadContextLastFn, ReadFn};

use super::Refusal;

/// The clock follows a reference, for the first time or again after a loss.
pub const SYNC_ACQUIRED: u8 = 0;
/// The reference is gone.
pub const SYNC_LOST: u8 = 1;
/// The program's bound on running without a reference has passed.
pub const HOLDOVER_EXPIRED: u8 = 2;

/// Register a clock the library reads in place of the system clock, after those already
/// registered (the first that can say what time it is answers). The handle it returns is what
/// [`unregister`] takes. [`Refusal::Full`] when the build's `CLOCK_SOURCES` are all taken.
///
/// # Safety
/// `read` must be a function that is safe to call from any thread for as long as the source is
/// registered, and `context` must stay valid for as long.
pub unsafe fn register(read: ReadFn, context: *mut c_void) -> Result<u32, Refusal> {
    // SAFETY: the contract of this function is the callback's.
    held(ReadCallback::context_first(read, context))
}

/// [`register`], for a read that takes its context last.
///
/// # Safety
/// As [`register`].
pub unsafe fn register_context_last(
    read: ReadContextLastFn,
    context: *mut c_void,
) -> Result<u32, Refusal> {
    // SAFETY: as `register`.
    held(ReadCallback::context_last(read, context))
}

fn held(source: ReadCallback) -> Result<u32, Refusal> {
    GLOBAL
        .register(source)
        .map(SourceId::into_raw)
        .map_err(|_| Refusal::Full)
}

/// Remove a clock registered earlier. [`Refusal::Invalid`] for a handle that is not registered.
///
/// After it returns the library no longer calls the callback, and the program may release the
/// context. A call already running on another thread may still be inside the callback.
pub fn unregister(handle: u32) -> Result<(), Refusal> {
    if GLOBAL.unregister(SourceId::from_raw(handle)) {
        Ok(())
    } else {
        Err(Refusal::Invalid)
    }
}

/// Tell the library whether the registered clock follows a reference: one of [`SYNC_ACQUIRED`],
/// [`SYNC_LOST`] and [`HOLDOVER_EXPIRED`]. [`Refusal::Invalid`] for another value. Reporting what
/// is already so is not an error.
pub fn report(event: u8) -> Result<(), Refusal> {
    let standing = GLOBAL.standing();
    match event {
        SYNC_ACQUIRED => {
            standing.report_sync_acquired();
        }
        SYNC_LOST => {
            standing.report_sync_lost();
        }
        HOLDOVER_EXPIRED => {
            standing.report_holdover_expired();
        }
        _ => return Err(Refusal::Invalid),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_handle_and_event_are_invalid() {
        assert_eq!(unregister(u32::MAX), Err(Refusal::Invalid));
        assert_eq!(report(99), Err(Refusal::Invalid));
    }
}
