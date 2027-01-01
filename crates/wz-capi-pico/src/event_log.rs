// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_event_emit`, `zext_event_read`, `zext_event_advance` and `zext_event_get_dropped`: the
//! node's event log, written and read from C (the event ring of the observation plane).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers), and part of the unstable surface: a
//! build without `unstable-api` carries none of it.
//!
//! An event is a level, a source and up to `EVENT_RECORD_ARGS` integers. It carries no text: the
//! format it is read with is a constant the reader holds, keyed by the source, so a record costs a
//! few words and nothing is formatted on the node. The log is one ring for the process; what a full
//! one gives up is the build's `event-ring-full` policy.
//!
//! A reader keeps its own cursor, a sequence number, so any number of programs read the same log
//! and none of them takes an event from another. The cursor starts at 0: a log that has wrapped
//! tells the reader how many events it missed before it hands it the oldest one left. Under
//! `drop-newest` nothing is freed by reading; the program says how far it is done with
//! (`zext_event_advance`), and that is what makes room.
//!
//! What the log does is [`wz_node_time::observation::events`]'s, which the zenoh-c ABI's doors act
//! on too; this file is the pico ABI's names and result codes for it.
//!
//! The log is the process's instruments' (`wz_node_time::instruments`): the program's first object
//! opens them over the block it reserves (`crate::process_pool`), and `zext_object_pool_release`
//! lets them go with it. A door before the one is refused with `ZEXT_ERR_PROCESS_NOT_OPEN`, and
//! after the other, until a next first object opens them, with `ZEXT_ERR_PROCESS_RELEASED`.

use crate::result::{
    ZResult, ZEXT_ERR_PROCESS_NOT_OPEN, ZEXT_ERR_PROCESS_RELEASED, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK,
};
use crate::sized::Out;
use wz_node_time::observation::events::{self, LogRefusal, Read};

/// The code of a refusal of the log: its state's by name, a full log's `Z_ERR_OVERFLOW`.
fn refused(refusal: LogRefusal) -> ZResult {
    match refusal {
        LogRefusal::NotOpen => ZEXT_ERR_PROCESS_NOT_OPEN,
        LogRefusal::Released => ZEXT_ERR_PROCESS_RELEASED,
        LogRefusal::Full => Z_ERR_OVERFLOW,
    }
}

/// What a read found, one of the `ZEXT_EVENT_*` kinds below.
pub type zext_event_kind_t = u8;

/// What a read found: an event.
pub const ZEXT_EVENT_RECORD: zext_event_kind_t = 0;
/// What a read found: nothing newer than the cursor.
pub const ZEXT_EVENT_EMPTY: zext_event_kind_t = 1;
/// What a read found: events were overwritten before they were read; `sequence` is how many.
pub const ZEXT_EVENT_LOST: zext_event_kind_t = 2;

/// The level of every event the library writes (a program's own levels are its own).
pub const ZEXT_EVENT_LEVEL_LIBRARY: u8 = events::LEVEL_LIBRARY;
/// What wrote an event: a number of the program's own, or a `ZEXT_EVENT_SOURCE_*` of the library's.
pub type zext_event_source_t = u16;
/// The first source number the library uses; a program's sources are below it.
pub const ZEXT_EVENT_SOURCE_LIBRARY: zext_event_source_t = events::SOURCE_LIBRARY;
/// A supervised checkpoint missed its deadline. One integer: the checkpoint's number.
pub const ZEXT_EVENT_SOURCE_SUPERVISION_EXPIRED: zext_event_source_t =
    events::SOURCE_SUPERVISION_EXPIRED;
/// A host's secure-channel listener ended a connection without a stream. Two integers: why
/// (`ZEXT_EVENT_TLS_DROP_*`) and the channel's own code.
pub const ZEXT_EVENT_SOURCE_TLS_HANDSHAKE_DROPPED: zext_event_source_t =
    events::SOURCE_TLS_HANDSHAKE_DROPPED;
/// The first integer of a dropped handshake: a peer that stalled past the accept budget.
pub const ZEXT_EVENT_TLS_DROP_STALLED: u64 = events::TLS_DROP_STALLED;
/// The first integer of a dropped handshake: the arena or the key store had no room.
pub const ZEXT_EVENT_TLS_DROP_NO_ROOM: u64 = events::TLS_DROP_NO_ROOM;
/// The first integer of a dropped handshake: any other failure, or a peer the policy refused.
pub const ZEXT_EVENT_TLS_DROP_OTHER: u64 = events::TLS_DROP_OTHER;
/// An instance key reported the samples it dropped (`zext_instance_keyer_*`). Three integers:
/// why the latest of them was dropped (`ZEXT_EVENT_INSTANCE_KEY_*`), which key field, and how
/// many were dropped since the last report.
pub const ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED: zext_event_source_t =
    events::SOURCE_INSTANCE_KEY_DROPPED;
/// The first integer of an instance key's report: the payload is not a message of the schema.
pub const ZEXT_EVENT_INSTANCE_KEY_UNDECODABLE: u64 = events::INSTANCE_KEY_UNDECODABLE;
/// The first integer of an instance key's report: a key field with presence is absent.
pub const ZEXT_EVENT_INSTANCE_KEY_ABSENT: u64 = events::INSTANCE_KEY_ABSENT;
/// The first integer of an instance key's report: a key value is in no list.
pub const ZEXT_EVENT_INSTANCE_KEY_NOT_LISTED: u64 = events::INSTANCE_KEY_NOT_LISTED;

/// One event, as `zext_event_read` gives it, into a struct the program sized (`crate::sized`):
/// 32 bytes on every target, `struct_size` taking 8 on each.
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_event_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero, and no bytes on a 64-bit target: the rest of the struct lies where it does on every
    /// target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The event's number in the log; for a `ZEXT_EVENT_LOST` read, how many events are gone.
    pub sequence: u64,
    /// When, as an NTP64 word, or `0` where the clock did not know the date.
    pub timestamp: u64,
    /// What said it, in the program's own numbering.
    pub source: zext_event_source_t,
    /// `ZEXT_EVENT_RECORD`, `ZEXT_EVENT_EMPTY` or `ZEXT_EVENT_LOST`.
    pub kind: zext_event_kind_t,
    /// How serious it is, in the program's own scale.
    pub level: u8,
    /// How many integers the event carries (the ones written into the program's buffer are the
    /// smaller of this and the buffer's size).
    pub arg_count: u8,
    /// Zero.
    pub reserved: [u8; 3],
}

impl Default for zext_event_t {
    /// No event, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            kind: 0,
            level: 0,
            arg_count: 0,
            reserved: [0; 3],
            source: 0,
            sequence: 0,
            timestamp: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_event_t);

/// Write an event: `args` is `arg_count` integers (null when it is 0), of which the log keeps as
/// many as the build's `EVENT_RECORD_ARGS`. The time is the clock's now: the clocks the program
/// registered when `clock-source` is on, the system clock otherwise.
///
/// `Z_ERR_OVERFLOW` when a full log under `drop-newest` refused the event (it was counted);
/// `Z_ERR_NULL` for a null `args` with a count; `ZEXT_ERR_PROCESS_NOT_OPEN` or
/// `ZEXT_ERR_PROCESS_RELEASED` when there is no log to write.
///
/// # Safety
/// `args` must be null or point to `arg_count` readable integers.
#[no_mangle]
pub unsafe extern "C" fn zext_event_emit(
    level: u8,
    source: zext_event_source_t,
    args: *const u64,
    arg_count: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        if args.is_null() && arg_count > 0 {
            return Z_ERR_NULL;
        }
        let args: &[u64] = if arg_count == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(args, arg_count)
        };
        match events::emit(level, source, args) {
            Ok(()) => Z_OK,
            Err(refusal) => refused(refusal),
        }
    })
}

/// Read the event at `*cursor`, or say there is none. `*cursor` is the number the program reads
/// next, 0 at the start; it moves past the event read, or past the events that were lost. `out`
/// receives the result; the event's integers go to `args`, up to `args_capacity` of them (`args`
/// may be null when the capacity is 0). `Z_ERR_NULL` for a null `cursor` or `out`, or a null `args`
/// with a capacity; `Z_EINVAL` for a `struct_size` short of the base, nothing read or written
/// and the cursor where it was; `ZEXT_ERR_PROCESS_NOT_OPEN` or `ZEXT_ERR_PROCESS_RELEASED` when
/// there is no log to read, nothing written and the cursor where it was.
///
/// # Safety
/// `cursor` must be valid and writable, `out` a struct of `struct_size` writable bytes, and
/// `args` null or writable for `args_capacity` integers.
#[no_mangle]
pub unsafe extern "C" fn zext_event_read(
    cursor: *mut u64,
    out: *mut zext_event_t,
    args: *mut u64,
    args_capacity: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        if cursor.is_null() || out.is_null() || (args.is_null() && args_capacity > 0) {
            return Z_ERR_NULL;
        }
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let args: &mut [u64] = if args_capacity == 0 {
            &mut []
        } else {
            core::slice::from_raw_parts_mut(args, args_capacity)
        };
        let read = match events::read(&mut *cursor, args) {
            Ok(read) => read,
            Err(refusal) => return refused(refusal),
        };
        out.put(&match read {
            Read::Record {
                level,
                arg_count,
                source,
                sequence,
                timestamp,
            } => zext_event_t {
                kind: ZEXT_EVENT_RECORD,
                level,
                arg_count,
                source,
                sequence,
                timestamp,
                ..Default::default()
            },
            Read::Empty => zext_event_t {
                kind: ZEXT_EVENT_EMPTY,
                ..Default::default()
            },
            Read::Lost { missed } => zext_event_t {
                kind: ZEXT_EVENT_LOST,
                sequence: missed,
                ..Default::default()
            },
        });
        Z_OK
    })
}

/// Say that every event before sequence number `upto` has been read and may be overwritten. Only
/// forward; a number past the last event frees what there is. Under `overwrite-oldest` nothing
/// waits for it, and it changes nothing a reader sees. `ZEXT_ERR_PROCESS_NOT_OPEN` or
/// `ZEXT_ERR_PROCESS_RELEASED` when there is no log.
#[no_mangle]
pub extern "C" fn zext_event_advance(upto: u64) -> ZResult {
    crate::ffi::guarded(|| match events::release(upto) {
        Ok(()) => Z_OK,
        Err(refusal) => refused(refusal),
    })
}

/// Write to `out` how many events a full log refused under `drop-newest`, which stops at
/// 4294967295; `0` under `overwrite-oldest`. `ZEXT_ERR_PROCESS_NOT_OPEN` or
/// `ZEXT_ERR_PROCESS_RELEASED` when there is no log, `Z_ERR_NULL` for a null `out`; zeroed on every
/// error.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_event_get_dropped(out: *mut u64) -> ZResult {
    crate::ffi::guarded(|| {
        crate::ffi::value_into(out, events::dropped().map(u64::from).map_err(refused))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_event_has_the_layout_the_header_declares() {
        use core::mem::{offset_of, size_of};
        assert_eq!(offset_of!(zext_event_t, struct_size), 0);
        assert_eq!(offset_of!(zext_event_t, sequence), 8);
        assert_eq!(offset_of!(zext_event_t, timestamp), 16);
        assert_eq!(offset_of!(zext_event_t, source), 24);
        assert_eq!(offset_of!(zext_event_t, kind), 26);
        assert_eq!(offset_of!(zext_event_t, level), 27);
        assert_eq!(offset_of!(zext_event_t, arg_count), 28);
        assert_eq!(offset_of!(zext_event_t, reserved), 29);
        assert_eq!(size_of::<zext_event_t>(), 32);
    }

    /// Each refusal of the log has its code, the two states of no log each its own name in the
    /// instruments' band. Turned red by a state answered as a full log, or the two answered alike.
    #[test]
    fn each_refusal_of_the_log_has_its_code() {
        assert_eq!(refused(LogRefusal::NotOpen), ZEXT_ERR_PROCESS_NOT_OPEN);
        assert_eq!(refused(LogRefusal::Released), ZEXT_ERR_PROCESS_RELEASED);
        assert_eq!(refused(LogRefusal::Full), Z_ERR_OVERFLOW);
        assert_ne!(ZEXT_ERR_PROCESS_NOT_OPEN, ZEXT_ERR_PROCESS_RELEASED);
    }

    /// A read into a struct a byte short of the event's is refused untouched, and the cursor stays
    /// where it was. Turned red by a read before the size is checked.
    #[test]
    fn a_read_into_a_short_struct_is_refused_and_moves_nothing() {
        let mut cursor = 0u64;
        crate::sized::a_short_struct_is_refused_untouched::<zext_event_t, _>(
            |out| {
                // SAFETY: `cursor` and `out` are live; no integers are asked for.
                unsafe { zext_event_read(&mut cursor, out, core::ptr::null_mut(), 0) }
            },
            crate::result::Z_EINVAL,
        );
        assert_eq!(cursor, 0, "the cursor did not move");
    }
}
