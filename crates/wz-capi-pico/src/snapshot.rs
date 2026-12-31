// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_snapshot_*`: the node's resource snapshot, taken and read from C (the sampled snapshot
//! of the observation plane).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers), and part of the unstable surface: a
//! build without `unstable-api` carries none of it.
//!
//! A snapshot is a fixed-layout, versioned record (`wz_session_core::resource_snapshot`): the CPU
//! use, the heap and the tasks the platform reports, and how the messages the session received
//! were spaced. The platform is the program's: it registers a source
//! (`zext_snapshot_set_source`) that answers what it can, and a part it cannot answer is marked
//! unavailable in the record and not read as zero. The library holds no thread and no timer: the
//! program calls `zext_snapshot_poll` on its own cadence, which takes a snapshot when the
//! build's period (`SNAPSHOT_PERIOD_MS`) has passed since the last, and
//! `zext_snapshot_read` copies the latest out as bytes.
//!
//! The source runs on the thread that called `poll`, with no lock of the library held, so it may
//! call any of these doors. Time is microseconds on the monotonic clock since the first call,
//! counted in 32 bits that wrap, which the sampler's comparison is written to survive.
//!
//! What the sampler does is [`wz_node_time::observation::snapshot`]'s, which the zenoh-c ABI's
//! doors act on too; this file is the pico ABI's names and result codes for it, and the session
//! whose received messages the snapshot counts.

use core::ffi::c_void;

use wz_node_time::observation::snapshot::{self, SourceCall};
use wz_node_time::observation::Refusal;

use crate::pubsub::z_closure_drop_callback_t;
use crate::result::{ZResult, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK};
use crate::session::{session_handle, z_loaned_session_t};

/// The parts of a reading a source answers, the `ZEXT_SNAPSHOT_HAS_*` bits below.
pub type zext_snapshot_parts_t = u16;

/// The source answers the CPU use.
pub const ZEXT_SNAPSHOT_HAS_CPU: zext_snapshot_parts_t = snapshot::AVAILABLE_CPU;
/// The source answers the heap.
pub const ZEXT_SNAPSHOT_HAS_HEAP: zext_snapshot_parts_t = snapshot::AVAILABLE_HEAP;
/// The source answers the task count.
pub const ZEXT_SNAPSHOT_HAS_TASKS: zext_snapshot_parts_t = snapshot::AVAILABLE_TASKS;

/// What a source writes: the readings it has, and which of them it has. 32 bytes on every target,
/// `struct_size` taking 8 on each.
pub type zext_resource_reading_t = snapshot::SourceReading;

/// The program's resource source: fills `out` and answers `Z_OK`, or answers any other code
/// when it cannot answer at all, which takes the snapshot with no part available.
pub type zext_snapshot_source_fn = snapshot::SourceContextLastFn;

/// The latest snapshot as the admin space's JSON document, or `None` before the program has taken
/// the first one: the node does not sample on its own, so there is nothing to say until it is
/// asked to.
#[cfg(feature = "admin-space")]
pub(crate) fn latest_json() -> Option<crate::prelude::String> {
    snapshot::latest_json()
}

/// The pico code of a refusal of the snapshot doors.
fn code(refusal: Refusal) -> ZResult {
    match refusal {
        Refusal::Full => Z_ERR_OVERFLOW,
        Refusal::Invalid | Refusal::Unavailable => Z_ERR_GENERIC,
    }
}

/// Set the source `zext_snapshot_poll` asks for the platform's readings, or clear it with a null
/// `read`. With none set, a snapshot is still taken, with the message counts and no part of the
/// platform's available.
///
/// The library takes `read`, `drop` and `context` as one closure: `drop`, which may be null, runs
/// once with `context`, after the last read has returned, when another source takes its place or it
/// is cleared, or before this returns for a null `read`. It runs with no lock of the library held.
/// A source may set another, or clear itself, from inside its read.
///
/// # Safety
/// `read` and `drop` must be safe to call with `context` from any thread, and `context` valid,
/// until `drop` has run.
#[no_mangle]
pub unsafe extern "C" fn zext_snapshot_set_source(
    read: Option<zext_snapshot_source_fn>,
    drop: z_closure_drop_callback_t,
    context: *mut c_void,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { snapshot::set_source(read.map(SourceCall::ContextLast), drop, context) };
        Z_OK
    })
}

/// Take a snapshot if the build's period has passed since the last, of the session `session`'s
/// received messages and whatever the source answers. 1 when one was taken, 0 when none was due,
/// `Z_ERR_NULL` for a null or spent session. The first call takes one.
///
/// # Safety
/// `session` is a loaned session of this library, or null.
#[no_mangle]
pub unsafe extern "C" fn zext_snapshot_poll(session: *const z_loaned_session_t) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        // The counts are read under the session's lock, which the frames below a call of its own
        // transport may hold.
        if handle.drive.engine_ref().is_in_program_call() {
            return crate::session::refused_in_call();
        }
        ZResult::from(snapshot::poll(|| {
            wz_capi_port::SessionApi::message_reading(handle.drive.engine_ref())
        }))
    })
}

/// The most bytes `zext_snapshot_read` writes: the size of a snapshot of the build's
/// `SNAPSHOT_HISTOGRAM_BUCKETS`, which a record of fewer buckets stays under.
#[no_mangle]
pub extern "C" fn zext_snapshot_get_size() -> usize {
    snapshot::size()
}

/// Copy the latest snapshot into `out`, which has room for `capacity` bytes, and write its length
/// to `length`, the size its header states. The record is little-endian and starts with its own
/// layout version, size and bucket count, so a reader of an older build can tell a newer one, and
/// reads the count from there.
/// `Z_ERR_GENERIC` before the first snapshot, `Z_ERR_OVERFLOW` when `capacity` is less than
/// `zext_snapshot_get_size`, `Z_ERR_NULL` for a null `out` or `length`.
///
/// # Safety
/// `out` is writable for `capacity` bytes and `length` for one `size_t`.
#[no_mangle]
pub unsafe extern "C" fn zext_snapshot_read(
    out: *mut u8,
    capacity: usize,
    length: *mut usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        if out.is_null() || length.is_null() {
            return Z_ERR_NULL;
        }
        // SAFETY: `out` is writable for `capacity` bytes, the contract above.
        let buffer = unsafe { core::slice::from_raw_parts_mut(out, capacity) };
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
