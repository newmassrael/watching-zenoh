// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_session_get_memory` and `zext_session_get_memory_row`: the most memory a session holds,
//! part by part, read off the layout its open reserved by.
//!
//! # The rows
//!
//! The session's rows are the engine's (`wz_capi_coop::Session::memory_rows`): the parts of the one
//! block its open took, which add up to the bytes it asked for, and, where the block's memory gives
//! each link over a program's transport its queues as the link takes its row, those. A session
//! whose tables take their memory on use states its block as one row, and for each table, each
//! link's buffers and each place of this ABI's the most it takes under the counts its open resolved.
//! This module prices nothing of a session's: a row of its own reckoning would state a layout no
//! open reserved.
//!
//! Then the machines the process holds apart from any session, each counted once, from the rows
//! the process's runtime limits lend them (`wz_session_core::process_limits`), in a build with each:
//!
//! - the process's supervisor of checkpoints, whose storage is the build's
//!   `SUPERVISION_CHECKPOINTS` checkpoints however many of them the runtime has it watch;
//! - one message catalog: as many messages as the runtime's `MESSAGE_CATALOG_ENTRIES` lends it,
//!   each the reader's own row, whose texts are beside it and not counted, so the row is not
//!   enforced;
//! - one reception supervisor: the rows of the program's storage it may use, as many as the
//!   runtime's `E2E_SUPERVISED_STREAMS` lends it. The storage is the program's, so this is the
//!   bound of what is used of it;
//! - one receiving judge's sender slots, as many as the runtime's `E2E_SENDER_SLOTS` lends it, in a
//!   build with `e2e-sender-demux`, each slot its judge;
//! - one instance keyer: its key fields, as many as the runtime's `INSTANCE_KEY_FIELDS` lends it,
//!   each the keyer's own row, whose listed values are beside it and not counted, so the row is not
//!   enforced; and its instances, as many as the runtime's `INSTANCES_PER_MESSAGE` lends it, each the
//!   length of the instance's last value, which is kept in the program's storage.
//!
//! # What lies outside the rows
//!
//! What a program's closure captures, the threads, the pools of the objects behind the handles a
//! program holds (`zext_object_pool_get_kind`), and, where the tables take their memory on use,
//! what a peer's declarations take. Whether the build refuses past every row is
//! `zext_session_memory_t::enforced`.

use core::ffi::c_char;

use wz_session_core::process_limits::ProcessRows;
use wz_session_core::session_memory::{MemoryRow, MemoryTotal};

use crate::ffi::guarded;
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::session::{session_handle, z_loaned_session_t, PicoSessionHandle};
use crate::sized::{Out, SizedOut};

/// The most memory a session holds, as `zext_session_get_memory` reports it, into a struct the
/// program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_session_memory_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The sum of the rows: the most the session holds when `bounded` is true.
    pub total_bytes: usize,
    /// How many rows `zext_session_get_memory_row` reports.
    pub rows: usize,
    /// True when every row and their sum are within the address space, so that `total_bytes` is
    /// the session's worst case.
    pub bounded: bool,
    /// True when, besides, the build refuses past every row's count and entry size.
    pub enforced: bool,
    pub reserved: [u8; 6],
    /// The bytes of `total_bytes` the session has committed: all of them but the rows of its tables
    /// past the count its open guaranteed that it has not reached yet (`commit-rows`). 0 when
    /// `bounded` is false.
    pub committed_bytes: usize,
}

/// One part of what a session holds, as `zext_session_get_memory_row` reports it, into a struct the
/// program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_session_memory_row_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// What holds the bytes: a static string of the library.
    pub part: *const c_char,
    /// The limit, or the build's value, whose number sizes the row: a static string of the
    /// library, empty for a part every session has once.
    pub basis: *const c_char,
    /// How many items the row counts; 0 when `bounded` is false.
    pub count: usize,
    /// The bytes of one item.
    pub entry_bytes: usize,
    /// `count` times `entry_bytes`; 0 when `bounded` is false.
    pub total_bytes: usize,
    /// True when the row has a count.
    pub bounded: bool,
    /// True when the build refuses past the row's count and entry size.
    pub enforced: bool,
    pub reserved: [u8; 6],
}

/// Hand `each` every row of `handle`'s report, in the order the doors count them: the engine's of
/// the session, then those of the machines of the process under the rows its runtime lends them.
fn each_row(handle: &PicoSessionHandle, each: &mut dyn FnMut(MemoryRow)) {
    handle.drive.engine_ref().memory_rows(each);
    process_rows(&wz_session_core::process_limits::snapshot::held(), each);
}

/// What the doors read of a session.
struct Report {
    /// The sum of its rows.
    total: MemoryTotal,
    /// The row asked for, `None` past the last.
    row: Option<MemoryRow>,
    /// The bytes of the sum the session has not committed yet.
    waiting: usize,
}

/// The report of `session` with its row `index`, rows counted from 0: the one walk of the rows, out
/// of line, so the library carries it once for both doors. `None` for a null session or one with no
/// handle.
///
/// # Safety
/// `session` is null or a loaned session of this library.
#[inline(never)]
unsafe fn report(session: *const z_loaned_session_t, index: usize) -> Option<Report> {
    // SAFETY: the caller's.
    let handle = unsafe { session_handle(session) }?;
    let mut total = MemoryTotal::NONE;
    let mut found = None;
    each_row(handle, &mut |row| {
        if total.rows == index {
            found = Some(row);
        }
        total.add(&row);
    });
    Some(Report {
        total,
        row: found,
        waiting: handle.drive.engine_ref().waiting_bytes(),
    })
}

/// Hand `each` the rows of the machines the process holds apart from any session, `process` the
/// rows its runtime limits lend them (the module docs): one for each machine the build has.
// A build without some of the machines leaves `each` or `process` unread.
#[allow(unused_variables)]
fn process_rows(process: &ProcessRows, each: &mut dyn FnMut(MemoryRow)) {
    #[cfg(feature = "supervision")]
    each(MemoryRow {
        part: c"process supervisor",
        basis: c"SUPERVISION_CHECKPOINTS",
        count: 1,
        entry_bytes: core::mem::size_of::<wz_session_core::supervisor::BuildSupervisor>(),
        enforced: true,
    });
    #[cfg(feature = "message-catalog")]
    each(MemoryRow {
        part: c"message catalog entries",
        basis: c"MESSAGE_CATALOG_ENTRIES",
        count: process.message_catalog_entries,
        entry_bytes: core::mem::size_of::<wz_app_frame::message_catalog::Message>(),
        enforced: false,
    });
    #[cfg(feature = "e2e-supervision")]
    each(MemoryRow {
        part: c"stream supervisor rows",
        basis: c"E2E_SUPERVISED_STREAMS",
        count: process.e2e_supervised_streams,
        entry_bytes: core::mem::size_of::<wz_session_core::stream_supervisor::StreamSlot>(),
        enforced: true,
    });
    #[cfg(feature = "e2e-sender-demux")]
    each(MemoryRow {
        part: c"e2e receiver sender slots",
        basis: c"E2E_SENDER_SLOTS",
        count: process.e2e_sender_slots(),
        entry_bytes: wz_app_frame::e2e_receiver::SLOT_BYTES,
        enforced: true,
    });
    #[cfg(feature = "instance-key")]
    each(MemoryRow {
        part: c"instance keyer fields",
        basis: c"INSTANCE_KEY_FIELDS",
        count: process.instance_key_fields(),
        entry_bytes: wz_app_frame::instance_key::KEY_FIELD_BYTES,
        enforced: false,
    });
    #[cfg(feature = "instance-key")]
    each(MemoryRow {
        part: c"instance keyer instances",
        basis: c"INSTANCES_PER_MESSAGE",
        count: process.instances_per_message(),
        entry_bytes: wz_app_frame::instance_key::INSTANCE_BYTES,
        enforced: true,
    });
}

impl Default for zext_session_memory_t {
    /// Nothing reported, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            total_bytes: 0,
            rows: 0,
            bounded: false,
            enforced: false,
            reserved: [0; 6],
            committed_bytes: 0,
        }
    }
}

// The C header's layout, with no padding, on every target: a word of W bytes, 8 or 4, and the
// two truths and their reserved bytes a tail of 8, a whole number of words on both.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(W == 8 || W == 4);
    assert!(offset_of!(zext_session_memory_t, struct_size) == 0);
    assert!(offset_of!(zext_session_memory_t, total_bytes) == W);
    assert!(offset_of!(zext_session_memory_t, rows) == 2 * W);
    assert!(offset_of!(zext_session_memory_t, bounded) == 3 * W);
    assert!(offset_of!(zext_session_memory_t, enforced) == 3 * W + 1);
    assert!(offset_of!(zext_session_memory_t, reserved) == 3 * W + 2);
    assert!(offset_of!(zext_session_memory_t, committed_bytes) == 3 * W + 8);
    assert!(size_of::<zext_session_memory_t>() == 4 * W + 8);
    assert!(offset_of!(zext_session_memory_row_t, struct_size) == 0);
    assert!(offset_of!(zext_session_memory_row_t, part) == W);
    assert!(offset_of!(zext_session_memory_row_t, basis) == 2 * W);
    assert!(offset_of!(zext_session_memory_row_t, count) == 3 * W);
    assert!(offset_of!(zext_session_memory_row_t, entry_bytes) == 4 * W);
    assert!(offset_of!(zext_session_memory_row_t, total_bytes) == 5 * W);
    assert!(offset_of!(zext_session_memory_row_t, bounded) == 6 * W);
    assert!(offset_of!(zext_session_memory_row_t, enforced) == 6 * W + 1);
    assert!(offset_of!(zext_session_memory_row_t, reserved) == 6 * W + 2);
    assert!(size_of::<zext_session_memory_row_t>() == 6 * W + 8);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_session_memory_t {
    const BASE: usize = core::mem::offset_of!(Self, committed_bytes);
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_session_memory_row_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// `row` as the C door hands it over.
fn row_of(row: &MemoryRow) -> zext_session_memory_row_t {
    let total = row.total();
    zext_session_memory_row_t {
        struct_size: core::mem::size_of::<zext_session_memory_row_t>(),
        part: row.part.as_ptr(),
        basis: row.basis.as_ptr(),
        count: total.map_or(0, |_| row.count),
        entry_bytes: row.entry_bytes,
        total_bytes: total.unwrap_or(0),
        bounded: total.is_some(),
        enforced: total.is_some() && row.enforced,
        reserved: [0; 6],
    }
}

/// Write the most memory `session` holds into `*out`: the sum of its rows, how many there are,
/// whether the build refuses past every one, and how many of the bytes are committed now. A closed
/// session reports what it held while open.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`, a null session or one with no handle;
/// `Z_EINVAL` for a `struct_size` short of the struct, nothing written then.
///
/// # Safety
/// `session` is null or a loaned session of this library; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_memory(
    session: *const z_loaned_session_t,
    out: *mut zext_session_memory_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        // The sum is of every row, whichever one is asked for beside it.
        let Some(Report { total, waiting, .. }) = report(session, 0) else {
            return Z_ERR_NULL;
        };
        out.put(&zext_session_memory_t {
            struct_size: 0,
            total_bytes: total.bytes.unwrap_or(0),
            rows: total.rows,
            bounded: total.bytes.is_some(),
            enforced: total.bytes.is_some() && total.enforced,
            reserved: [0; 6],
            committed_bytes: total.bytes.map_or(0, |bytes| bytes.saturating_sub(waiting)),
        });
        Z_OK
    })
}

/// Write row `index` of what `session` holds into `*out`, rows counted from 0 in the order
/// `zext_session_get_memory` sums them.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`, a null session or one with no handle;
/// `Z_EINVAL` for an index past the last row, leaving `*out` as it was, and for a `struct_size`
/// short of the struct, nothing written then.
///
/// # Safety
/// `session` is null or a loaned session of this library; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_memory_row(
    session: *const z_loaned_session_t,
    index: usize,
    out: *mut zext_session_memory_row_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(report) = report(session, index) else {
            return Z_ERR_NULL;
        };
        let Some(row) = report.row else {
            return Z_EINVAL;
        };
        out.put(&row_of(&row));
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use core::ffi::CStr;

    use super::*;

    /// Both doors refuse, untouched, a struct a byte short of theirs, before the session is read.
    /// Turned red by a write before the size is read.
    #[test]
    fn a_report_short_of_its_struct_is_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_session_memory_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no session is named.
                unsafe { zext_session_get_memory(core::ptr::null(), out) }
            },
            Z_EINVAL,
        );
        crate::sized::a_short_struct_is_refused_untouched::<zext_session_memory_row_t, _>(
            |out| {
                // SAFETY: as above.
                unsafe { zext_session_get_memory_row(core::ptr::null(), 0, out) }
            },
            Z_EINVAL,
        );
    }

    /// A row past the address space is handed over as unbounded, with no count and no total, and
    /// never as enforced; any other carries its count, its entry and their product.
    #[test]
    fn a_row_is_handed_over_with_its_bound() {
        let unbounded = row_of(&MemoryRow {
            part: c"subscribers",
            basis: c"MAX_SUBSCRIPTIONS",
            count: usize::MAX,
            entry_bytes: 48,
            enforced: true,
        });
        assert_eq!(
            (
                unbounded.count,
                unbounded.total_bytes,
                unbounded.bounded,
                unbounded.enforced
            ),
            (0, 0, false, false)
        );
        assert_eq!(unbounded.entry_bytes, 48);
        let bounded = row_of(&MemoryRow {
            part: c"reassembly buffers",
            basis: c"REASSEMBLY_CHAINS",
            count: 2,
            entry_bytes: 4096,
            enforced: true,
        });
        assert_eq!(
            (
                bounded.count,
                bounded.total_bytes,
                bounded.bounded,
                bounded.enforced
            ),
            (2, 8192, true, true)
        );
        // SAFETY: the pointers are the static strings the row names.
        let (part, basis) =
            unsafe { (CStr::from_ptr(bounded.part), CStr::from_ptr(bounded.basis)) };
        assert_eq!((part, basis), (c"reassembly buffers", c"REASSEMBLY_CHAINS"));
    }

    /// The rows of the process's machines follow the rows its runtime lends them: a runtime that
    /// lends fewer catalog entries, stream rows, sender slots, key fields and instances reports
    /// fewer bytes for them, and the supervisor's storage, which the build's value sizes, stays as
    /// it was.
    #[test]
    fn the_process_rows_follow_what_the_runtime_lends() {
        let lowered = ProcessRows {
            supervision_checkpoints: 1,
            message_catalog_entries: 1,
            e2e_supervised_streams: 1,
            #[cfg(feature = "e2e-sender-demux")]
            e2e_sender_slots: 1,
            #[cfg(feature = "instance-key")]
            instance_key_fields: 1,
            #[cfg(feature = "instance-key")]
            instances_per_message: 1,
            ..ProcessRows::BUILD
        };
        let lent = |process: &ProcessRows| {
            let mut rows = std::vec::Vec::new();
            process_rows(process, &mut |row| rows.push(row));
            rows
        };
        let (build, low) = (lent(&ProcessRows::BUILD), lent(&lowered));
        let row = |rows: &[MemoryRow], part: &CStr| {
            rows.iter()
                .find(|row| row.part == part)
                .map(|row| (row.count, row.entry_bytes))
        };
        assert_eq!(
            row(&build, c"process supervisor"),
            row(&low, c"process supervisor")
        );
        #[cfg(feature = "message-catalog")]
        {
            let entry = core::mem::size_of::<wz_app_frame::message_catalog::Message>();
            assert_eq!(
                row(&build, c"message catalog entries"),
                Some((ProcessRows::BUILD.message_catalog_entries, entry))
            );
            assert_eq!(row(&low, c"message catalog entries"), Some((1, entry)));
        }
        #[cfg(feature = "e2e-supervision")]
        {
            let entry = core::mem::size_of::<wz_session_core::stream_supervisor::StreamSlot>();
            assert_eq!(
                row(&build, c"stream supervisor rows"),
                Some((ProcessRows::BUILD.e2e_supervised_streams, entry))
            );
            assert_eq!(row(&low, c"stream supervisor rows"), Some((1, entry)));
        }
        #[cfg(feature = "e2e-sender-demux")]
        {
            let entry = wz_app_frame::e2e_receiver::SLOT_BYTES;
            assert_eq!(
                row(&build, c"e2e receiver sender slots"),
                Some((ProcessRows::BUILD.e2e_sender_slots(), entry))
            );
            assert_eq!(row(&low, c"e2e receiver sender slots"), Some((1, entry)));
        }
        #[cfg(feature = "instance-key")]
        {
            use wz_app_frame::instance_key::{INSTANCE_BYTES, KEY_FIELD_BYTES};
            assert_eq!(
                row(&build, c"instance keyer fields"),
                Some((ProcessRows::BUILD.instance_key_fields(), KEY_FIELD_BYTES))
            );
            assert_eq!(
                row(&low, c"instance keyer fields"),
                Some((1, KEY_FIELD_BYTES))
            );
            assert_eq!(
                row(&build, c"instance keyer instances"),
                Some((ProcessRows::BUILD.instances_per_message(), INSTANCE_BYTES))
            );
            assert_eq!(
                row(&low, c"instance keyer instances"),
                Some((1, INSTANCE_BYTES))
            );
        }
        assert_eq!(
            low.len(),
            build.len(),
            "a machine's row is there whatever it is lent"
        );
    }
}
