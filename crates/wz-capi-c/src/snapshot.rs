// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_capi_c_snapshot_*`: the node's resource snapshot, taken and read from C (the sampled
//! snapshot of the observation plane).
//!
//! A door wz has and zenoh-c has not, so each carries the `wz_capi_c_` prefix and is declared in
//! `wz_capi_c.h`. A snapshot is a fixed-layout, versioned record
//! (`wz_session_core::resource_snapshot`): the CPU use, the heap and the tasks the platform
//! reports, and how the messages the session received were spaced. The platform is the program's:
//! it registers a source (`wz_capi_c_snapshot_set_source`) that answers what it can, and a part
//! it cannot answer is marked unavailable in the record and not read as zero. The library holds no
//! thread and no timer: the program calls `wz_capi_c_snapshot_poll` on its own cadence, which
//! takes a snapshot when the build's period (`SNAPSHOT_PERIOD_MS`) has passed since the last, and
//! `wz_capi_c_snapshot_read` copies the latest out as bytes.
//!
//! The source runs on the thread that called `poll`, with no lock of the library held, so it may
//! call any of these doors. Time is microseconds on the monotonic clock since the first call,
//! counted in 32 bits that wrap, which the sampler's comparison is written to survive.
//!
//! A hosted node serves the same record as JSON at `zext/@/<zid>/snapshot` on its own; these doors
//! are for a program that wants the bytes, or that wants a node with no admin space to have them.
//!
//! What the sampler does is [`wz_node_time::observation::snapshot`]'s, which the pico ABI's
//! `zext_snapshot_*` doors act on too; this file is this ABI's names and result codes for it,
//! and the session whose received messages the snapshot counts.

use std::ffi::c_void;

use wz_node_time::observation::snapshot::{self, DropFn};
use wz_node_time::observation::Refusal;

use crate::abi::z_loaned_session_t;
use crate::ffi::guarded;
use crate::result::{ZResult, WZ_CAPI_C_E_FULL, Z_EGENERIC, Z_ENULL, Z_OK};
use crate::session::session_handle;

/// The parts of a reading a source answers, the `WZ_CAPI_C_SNAPSHOT_HAS_*` bits below.
#[allow(non_camel_case_types)]
pub type wz_capi_c_snapshot_parts_t = u16;

/// The source answers the CPU use.
pub const WZ_CAPI_C_SNAPSHOT_HAS_CPU: wz_capi_c_snapshot_parts_t = snapshot::AVAILABLE_CPU;
/// The source answers the heap.
pub const WZ_CAPI_C_SNAPSHOT_HAS_HEAP: wz_capi_c_snapshot_parts_t = snapshot::AVAILABLE_HEAP;
/// The source answers the task count.
pub const WZ_CAPI_C_SNAPSHOT_HAS_TASKS: wz_capi_c_snapshot_parts_t = snapshot::AVAILABLE_TASKS;

/// What a source writes: the readings it has, and which of them it has. A field whose bit of
/// `available` is clear is not read, whatever the source left in it.
#[allow(non_camel_case_types)]
pub type wz_capi_c_resource_reading_t = snapshot::SourceReading;

/// The program's resource source: fills `out` and returns `Z_OK`, or returns any other code when it
/// cannot answer at all, which takes the snapshot with no part available.
#[allow(non_camel_case_types)]
pub type wz_capi_c_snapshot_source_fn = snapshot::SourceFn;

/// This ABI's code for a refusal of the snapshot doors.
fn code(refusal: Refusal) -> ZResult {
    match refusal {
        Refusal::Full => WZ_CAPI_C_E_FULL,
        Refusal::Invalid | Refusal::Unavailable => Z_EGENERIC,
    }
}

/// Set the source `wz_capi_c_snapshot_poll` asks for the platform's readings, or clear it with a
/// null `read`. With none set, a snapshot is still taken, with the message counts and no part of
/// the platform's available.
///
/// The library takes `read`, `drop` and `context` as one closure: `drop`, which may be null, runs
/// once with `context`, after the last read has returned, when another source takes its place or it
/// is cleared, or before this returns for a null `read`. It runs with no lock of the library held.
/// A source may set another, or clear itself, from inside its read.
///
/// # Safety
/// `read` and `drop` must be safe to call with `context` from any thread, and `context` valid,
/// until `drop` has run; without one, until no read runs after the source was let go of.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_snapshot_set_source(
    read: Option<wz_capi_c_snapshot_source_fn>,
    drop: Option<DropFn>,
    context: *mut c_void,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { snapshot::set_source(read, drop, context) };
        Z_OK
    })
}

/// Take a snapshot if the build's period has passed since the last, of the session `session`'s
/// received messages and whatever the source answers, and write to `out_taken`, which may be null,
/// whether one was. `Z_ENULL` for a null or closed session; false on every error. The first call
/// takes one.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `out_taken` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_snapshot_poll(
    session: *const z_loaned_session_t,
    out_taken: *mut bool,
) -> ZResult {
    guarded(|| {
        if !out_taken.is_null() {
            // SAFETY: checked non-null above.
            unsafe { *out_taken = false };
        }
        // SAFETY: the caller's contract.
        let Some(handle) = (unsafe { session_handle(session) }) else {
            return Z_ENULL;
        };
        // The counts are read under the session's lock, which the frames below a call of its own
        // transport may hold.
        if handle.engine_ref().is_in_program_call() {
            return crate::result::Z_EGENERIC;
        }
        // What the receive paths of the session's faces have counted, as its engine reads them.
        let taken = snapshot::poll(|| handle.message_reading());
        if !out_taken.is_null() {
            // SAFETY: checked non-null above.
            unsafe { *out_taken = taken };
        }
        Z_OK
    })
}

/// The most bytes `wz_capi_c_snapshot_read` writes: the size of a snapshot of the build's
/// `SNAPSHOT_HISTOGRAM_BUCKETS`, which a record of fewer buckets stays under.
#[no_mangle]
pub extern "C" fn wz_capi_c_snapshot_get_size() -> usize {
    snapshot::size()
}

/// Copy the latest snapshot into `out`, which has room for `capacity` bytes, and write its length
/// to `length`, the size its header states. The record is little-endian and starts with its own
/// layout version, size and bucket count, so a reader of an older build can tell a newer one, and
/// reads the count from there.
/// `Z_EGENERIC` before the first snapshot, `WZ_CAPI_C_E_FULL` when `capacity` is less than
/// `wz_capi_c_snapshot_get_size`, `Z_ENULL` for a null `out` or `length`.
///
/// # Safety
/// `out` is writable for `capacity` bytes and `length` for one `size_t`.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_snapshot_read(
    out: *mut u8,
    capacity: usize,
    length: *mut usize,
) -> ZResult {
    guarded(|| {
        if out.is_null() || length.is_null() {
            return Z_ENULL;
        }
        // SAFETY: `out` is writable for `capacity` bytes, the contract above.
        let buffer = unsafe { std::slice::from_raw_parts_mut(out, capacity) };
        match snapshot::read_latest(buffer) {
            Ok(written) => {
                // SAFETY: `length` is writable, the contract above.
                unsafe { *length = written };
                Z_OK
            }
            Err(refusal) => code(refusal),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A source is taken with its drop, which runs once as the next takes its place, and at once
    /// for one with no read. Turned red by a door that hands on no drop.
    #[test]
    fn a_source_is_dropped_as_it_leaves() {
        unsafe extern "C" fn answers_nothing(
            _out: *mut wz_capi_c_resource_reading_t,
            _context: *mut c_void,
        ) -> ZResult {
            Z_EGENERIC
        }
        unsafe extern "C" fn count_a_drop(context: *mut c_void) {
            // SAFETY: one of the test's locals.
            unsafe { *context.cast::<u32>() += 1 };
        }
        let (mut held, mut unread) = (0u32, 0u32);
        // SAFETY: a read and a drop safe from any thread, whose contexts are locals dropped before
        // the test returns.
        unsafe {
            let read: wz_capi_c_snapshot_source_fn = answers_nothing;
            let (held, unread) = (&raw mut held, &raw mut unread);
            let set = |read, context: *mut u32| {
                wz_capi_c_snapshot_set_source(read, Some(count_a_drop), context.cast())
            };
            assert_eq!(set(Some(read), held), Z_OK);
            assert_eq!(*held, 0, "CONTROL: held");
            assert_eq!(set(None, unread), Z_OK);
            assert_eq!((*held, *unread), (1, 1));
        }
    }

    #[test]
    fn a_null_session_and_null_outputs_are_refused_without_a_write() {
        // SAFETY: the nulls are what the doors refuse.
        unsafe {
            let mut taken = true;
            assert_eq!(
                wz_capi_c_snapshot_poll(std::ptr::null(), &mut taken),
                Z_ENULL
            );
            assert!(!taken, "a refused poll took none");
            assert_eq!(
                wz_capi_c_snapshot_poll(std::ptr::null(), std::ptr::null_mut()),
                Z_ENULL
            );
            let mut length = 5usize;
            assert_eq!(
                wz_capi_c_snapshot_read(std::ptr::null_mut(), 0, &mut length),
                Z_ENULL
            );
            let mut byte = 0u8;
            assert_eq!(
                wz_capi_c_snapshot_read(&mut byte, 1, std::ptr::null_mut()),
                Z_ENULL
            );
            assert_eq!(length, 5, "a refused read writes nothing");
        }
    }

    #[test]
    fn a_buffer_smaller_than_the_record_is_refused_with_the_full_code_or_nothing_was_taken() {
        let mut buffer = vec![0u8; 4];
        let mut length = 0usize;
        // SAFETY: a writable buffer of four bytes and a writable length.
        let rc = unsafe { wz_capi_c_snapshot_read(buffer.as_mut_ptr(), 4, &mut length) };
        // Before the first snapshot there is nothing to give, and after it a short buffer is full:
        // either way nothing was written.
        assert!(rc == Z_EGENERIC || rc == WZ_CAPI_C_E_FULL, "{rc}");
        assert_eq!(length, 0);
        assert!(wz_capi_c_snapshot_get_size() > 4);
    }
}
