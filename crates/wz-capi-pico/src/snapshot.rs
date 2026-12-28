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

use wz_node_time::observation::snapshot;
use wz_node_time::observation::Refusal;
use wz_platform::os::StaticMutex;

use crate::ffi::SendPtr;
use crate::result::{ZResult, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK};
use crate::session::{session_handle, z_loaned_session_t};

/// The parts of a reading a source answers, the `ZEXT_SNAPSHOT_HAS_*` bits below.
pub type zext_snapshot_parts_t = u8;

/// The source answers the CPU use.
pub const ZEXT_SNAPSHOT_HAS_CPU: zext_snapshot_parts_t = snapshot::AVAILABLE_CPU;
/// The source answers the heap.
pub const ZEXT_SNAPSHOT_HAS_HEAP: zext_snapshot_parts_t = snapshot::AVAILABLE_HEAP;
/// The source answers the task count.
pub const ZEXT_SNAPSHOT_HAS_TASKS: zext_snapshot_parts_t = snapshot::AVAILABLE_TASKS;

/// What a source writes: the readings it has, and which of them it has. 32 bytes on every target,
/// `struct_size` taking 8 on each.
///
/// `available` is the bits [`ZEXT_SNAPSHOT_HAS_CPU`], `_HAS_HEAP` and `_HAS_TASKS`; a field whose
/// bit is clear is not read, whatever the source left in it. The library hands the source this
/// struct with `struct_size` set to its bytes and every field zeroed, and the source writes no
/// byte past `struct_size`: a field is only ever added at the end, so a source compiled before it
/// leaves it unanswered.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_resource_reading_t {
    /// The bytes of the struct the library hands the source.
    pub struct_size: usize,
    /// Zero, and no bytes on a 64-bit target: the rest of the struct lies where it does on every
    /// target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// Which of the readings the source answers.
    pub available: zext_snapshot_parts_t,
    /// Zero.
    pub reserved: u8,
    /// How much of the time the CPU was busy since the last reading, in thousandths.
    pub cpu_permille: u16,
    /// How many tasks the node runs.
    pub tasks: u16,
    /// Zero.
    pub reserved2: u16,
    /// Bytes on the heap in use now.
    pub heap_in_use: u64,
    /// The most bytes there have been in use.
    pub heap_high_water: u64,
}

impl Default for zext_resource_reading_t {
    /// Nothing answered, sized as this build's struct.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            available: 0,
            reserved: 0,
            cpu_permille: 0,
            tasks: 0,
            reserved2: 0,
            heap_in_use: 0,
            heap_high_water: 0,
        }
    }
}

/// The program's resource source: fills `out` and answers `Z_OK`, or answers any other code
/// when it cannot answer at all, which takes the snapshot with no part available.
pub type zext_snapshot_source_fn =
    unsafe extern "C" fn(out: *mut zext_resource_reading_t, context: *mut c_void) -> ZResult;

/// The source the program set, in this ABI's form; the sampler reads it through [`read_source`].
#[derive(Clone, Copy)]
struct Source {
    read: zext_snapshot_source_fn,
    context: SendPtr,
}

static SOURCE: StaticMutex<Option<Source>> = StaticMutex::new(None);

/// The source the sampler calls: the program's, handed this ABI's struct and its context last,
/// its answer copied into the sampler's reading.
unsafe extern "C" fn read_source(
    _context: *mut c_void,
    out: *mut snapshot::ResourceReadingC,
) -> i8 {
    let Some(source) = *SOURCE.get().lock() else {
        return Z_ERR_GENERIC;
    };
    let mut reading = zext_resource_reading_t::default();
    let code = (source.read)(&mut reading, source.context.0);
    if code != Z_OK {
        return code;
    }
    let out = &mut *out;
    out.available = reading.available;
    out.cpu_permille = reading.cpu_permille;
    out.tasks = reading.tasks;
    out.heap_in_use = reading.heap_in_use;
    out.heap_high_water = reading.heap_high_water;
    Z_OK
}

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
/// # Safety
/// `read` must be safe to call from the thread that calls `zext_snapshot_poll` for as long as it
/// is set, and `context` must stay valid as long.
#[no_mangle]
pub unsafe extern "C" fn zext_snapshot_set_source(
    read: Option<zext_snapshot_source_fn>,
    context: *mut c_void,
) -> ZResult {
    crate::ffi::guarded(|| {
        let mut source = SOURCE.get().lock();
        *source = read.map(|read| Source {
            read,
            context: SendPtr(context),
        });
        let sampled: Option<snapshot::SourceFn> = if source.is_some() {
            Some(read_source)
        } else {
            None
        };
        // SAFETY: `read_source` reads its source from `SOURCE` alone and may run on any thread.
        snapshot::set_source(sampled, core::ptr::null_mut());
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
            return crate::result::Z_ERR_TRANSPORT_TX_FAILED;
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

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn the_reading_has_the_layout_the_header_declares() {
        assert_eq!(offset_of!(zext_resource_reading_t, struct_size), 0);
        assert_eq!(offset_of!(zext_resource_reading_t, available), 8);
        assert_eq!(offset_of!(zext_resource_reading_t, reserved), 9);
        assert_eq!(offset_of!(zext_resource_reading_t, cpu_permille), 10);
        assert_eq!(offset_of!(zext_resource_reading_t, tasks), 12);
        assert_eq!(offset_of!(zext_resource_reading_t, reserved2), 14);
        assert_eq!(offset_of!(zext_resource_reading_t, heap_in_use), 16);
        assert_eq!(offset_of!(zext_resource_reading_t, heap_high_water), 24);
        assert_eq!(size_of::<zext_resource_reading_t>(), 32);
    }

    /// What the test's platform answers, and the size it was handed.
    struct Answer {
        cpu: core::cell::Cell<Option<u16>>,
        handed: core::cell::Cell<usize>,
    }

    /// Answers what `*context` says, as a platform does: the CPU and the heap, or nothing at all
    /// when the context holds `None`. Records the size it was handed.
    unsafe extern "C" fn platform(
        out: *mut zext_resource_reading_t,
        context: *mut c_void,
    ) -> ZResult {
        let answer = &*context.cast::<Answer>();
        answer.handed.set((*out).struct_size);
        let Some(cpu) = answer.cpu.get() else {
            return Z_ERR_GENERIC;
        };
        (*out).available = ZEXT_SNAPSHOT_HAS_CPU | ZEXT_SNAPSHOT_HAS_HEAP;
        (*out).cpu_permille = cpu;
        (*out).heap_in_use = 4096;
        (*out).heap_high_water = 8192;
        Z_OK
    }

    /// The sampler reads the program's source through this ABI's struct, the context handed last:
    /// its answer is copied, its refusal passed on, and with no source nothing is answered.
    #[test]
    fn the_sampler_reads_the_program_s_source_through_its_own_struct() {
        let answer = Answer {
            cpu: core::cell::Cell::new(Some(250)),
            handed: core::cell::Cell::new(0),
        };
        *SOURCE.get().lock() = Some(Source {
            read: platform,
            context: SendPtr((&answer as *const Answer).cast_mut().cast()),
        });
        let mut out = snapshot::ResourceReadingC::default();
        // SAFETY: the sampler's struct, and a source whose context is the local above.
        assert_eq!(
            unsafe { read_source(core::ptr::null_mut(), &mut out) },
            Z_OK
        );
        assert_eq!(answer.handed.get(), size_of::<zext_resource_reading_t>());
        assert_eq!(
            (
                out.available,
                out.cpu_permille,
                out.tasks,
                out.heap_in_use,
                out.heap_high_water
            ),
            (
                ZEXT_SNAPSHOT_HAS_CPU | ZEXT_SNAPSHOT_HAS_HEAP,
                250,
                0,
                4096,
                8192
            )
        );
        assert_eq!(out.struct_size, size_of::<snapshot::ResourceReadingC>());

        answer.cpu.set(None);
        let mut out = snapshot::ResourceReadingC::default();
        // SAFETY: as above.
        assert_eq!(
            unsafe { read_source(core::ptr::null_mut(), &mut out) },
            Z_ERR_GENERIC
        );
        assert_eq!(out.available, 0, "a refusal answers nothing");

        *SOURCE.get().lock() = None;
        // SAFETY: as above.
        assert_eq!(
            unsafe { read_source(core::ptr::null_mut(), &mut out) },
            Z_ERR_GENERIC
        );
    }
}
