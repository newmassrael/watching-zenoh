// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_capi_c_event_emit`, `wz_capi_c_event_read`, `wz_capi_c_event_advance` and
//! `wz_capi_c_event_get_dropped`: the node's event log, written and read from C (the event ring of
//! the observation plane).
//!
//! A door wz has and zenoh-c has not, so each carries the `wz_capi_c_` prefix and is declared in
//! `wz_capi_c.h`. An event is a level, a source and up to `EVENT_RECORD_ARGS` integers. It carries
//! no text: the format it is read with is a constant the reader holds, keyed by the source, so a
//! record costs a few words and nothing is formatted on the node. The log is one ring for the
//! process; what a full one gives up is the build's `event-ring-full` policy. It is the process's
//! instruments' (`wz_node_time::instruments`), which the program's first config opens: a door
//! before it is refused with `WZ_CAPI_C_E_NOT_OPEN`, and one after the pico ABI of the same process
//! let them go, until a next config opens them again, with `WZ_CAPI_C_E_RELEASED`.
//!
//! A reader keeps its own cursor, a sequence number, so any number of programs read the same log
//! and none of them takes an event from another. The cursor starts at 0: a log that has wrapped
//! tells the reader how many events it missed before it hands it the oldest one left. Under
//! `drop-newest` nothing is freed by reading; the program says how far it is done with
//! (`wz_capi_c_event_advance`), and that is what makes room.
//!
//! What the log does is [`wz_node_time::observation::events`]'s, which the pico ABI's
//! `zext_event_*` doors act on too; this file is this ABI's names and result codes for it.

use wz_node_time::observation::events::{self, LogRefusal, Read};

use crate::ffi::{guarded, value_into};
use crate::result::{
    ZResult, WZ_CAPI_C_E_FULL, WZ_CAPI_C_E_NOT_OPEN, WZ_CAPI_C_E_RELEASED, Z_ENULL, Z_OK,
};
use crate::sized::Out;

/// The code of a refusal of the log: its state's by name, a full log's `WZ_CAPI_C_E_FULL`.
fn refused(refusal: LogRefusal) -> ZResult {
    match refusal {
        LogRefusal::NotOpen => WZ_CAPI_C_E_NOT_OPEN,
        LogRefusal::Released => WZ_CAPI_C_E_RELEASED,
        LogRefusal::Full => WZ_CAPI_C_E_FULL,
    }
}

/// What a read of the log found (`WZ_CAPI_C_EVENT_RECORD` and the two after it).
#[allow(non_camel_case_types)]
pub type wz_capi_c_event_kind_t = u8;
/// What a read found: an event.
pub const WZ_CAPI_C_EVENT_RECORD: wz_capi_c_event_kind_t = 0;
/// What a read found: nothing newer than the cursor.
pub const WZ_CAPI_C_EVENT_EMPTY: wz_capi_c_event_kind_t = 1;
/// What a read found: events were overwritten before they were read; `sequence` is how many.
pub const WZ_CAPI_C_EVENT_LOST: wz_capi_c_event_kind_t = 2;

/// The level of every event the library writes (a program's own levels are its own).
pub const WZ_CAPI_C_EVENT_LEVEL_LIBRARY: u8 = events::LEVEL_LIBRARY;
/// What said an event: a number of the program's own, or a `WZ_CAPI_C_EVENT_SOURCE_*`.
#[allow(non_camel_case_types)]
pub type wz_capi_c_event_source_t = u16;
/// The first source number the library uses; a program's sources are below it.
pub const WZ_CAPI_C_EVENT_SOURCE_LIBRARY: wz_capi_c_event_source_t = events::SOURCE_LIBRARY;
/// A supervised checkpoint missed its deadline. One integer: the checkpoint's number.
pub const WZ_CAPI_C_EVENT_SOURCE_SUPERVISION_EXPIRED: wz_capi_c_event_source_t =
    events::SOURCE_SUPERVISION_EXPIRED;

/// One event, as `wz_capi_c_event_read` gives it, sized by the program (`crate::sized`).
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct wz_capi_c_event_t {
    /// The bytes of the struct the program was compiled with; what a read wrote of it after.
    pub struct_size: usize,
    /// Zero, and no bytes on a 64-bit target: the rest of the struct lies where it does on every
    /// target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The event's number in the log; for a `WZ_CAPI_C_EVENT_LOST` read, how many events are gone.
    pub sequence: u64,
    /// When, as an NTP64 word, or `0` where the clock did not know the date.
    pub timestamp: u64,
    /// What said it, in the program's own numbering.
    pub source: wz_capi_c_event_source_t,
    /// `WZ_CAPI_C_EVENT_RECORD`, `WZ_CAPI_C_EVENT_EMPTY` or `WZ_CAPI_C_EVENT_LOST`.
    pub kind: wz_capi_c_event_kind_t,
    /// How serious it is, in the program's own scale.
    pub level: u8,
    /// How many integers the event carries (the ones written into the program's buffer are the
    /// smaller of this and the buffer's size).
    pub arg_count: u8,
    /// Zero.
    pub reserved: [u8; 3],
}

impl Default for wz_capi_c_event_t {
    /// No event, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            sequence: 0,
            timestamp: 0,
            source: 0,
            kind: 0,
            level: 0,
            arg_count: 0,
            reserved: [0; 3],
        }
    }
}

crate::sized::sized_out!(unsafe wz_capi_c_event_t);

// The members lie where `wz_capi_c.h` lays them on every target, no byte of the struct is padding,
// and the base ends with a member.
const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(wz_capi_c_event_t, sequence) == 8);
    assert!(offset_of!(wz_capi_c_event_t, source) == 24);
    assert!(offset_of!(wz_capi_c_event_t, kind) == 26);
    assert!(offset_of!(wz_capi_c_event_t, reserved) + 3 == crate::struct_bases::wz_capi_c_event_t);
};

/// Write an event: `args` is `arg_count` integers (null when it is 0), of which the log keeps as
/// many as the build's `EVENT_RECORD_ARGS`. The time is the clock's now: the clocks the program
/// registered when `clock-source` is on, the system clock otherwise.
///
/// `WZ_CAPI_C_E_FULL` when a full log under `drop-newest` refused the event (it was counted);
/// `Z_ENULL` for a null `args` with a count; `WZ_CAPI_C_E_NOT_OPEN` or `WZ_CAPI_C_E_RELEASED`
/// when there is no log to write.
///
/// # Safety
/// `args` must be null or point to `arg_count` readable integers.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_event_emit(
    level: u8,
    source: u16,
    args: *const u64,
    arg_count: usize,
) -> ZResult {
    guarded(|| {
        if args.is_null() && arg_count > 0 {
            return Z_ENULL;
        }
        let args: &[u64] = if arg_count == 0 {
            &[]
        } else {
            // SAFETY: non-null and readable for `arg_count` integers, by the contract.
            unsafe { std::slice::from_raw_parts(args, arg_count) }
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
/// may be null when the capacity is 0). `Z_ENULL` for a null `cursor` or `out`, or a null `args`
/// with a capacity; `Z_EINVAL` for a `struct_size` short of the base; `WZ_CAPI_C_E_NOT_OPEN` or
/// `WZ_CAPI_C_E_RELEASED` when there is no log to read. Nothing is written on a refusal, and the
/// cursor stays where it was.
///
/// # Safety
/// `cursor` must be valid and writable, `out` a struct of `struct_size` writable bytes, and `args`
/// null or writable for `args_capacity` integers.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_event_read(
    cursor: *mut u64,
    out: *mut wz_capi_c_event_t,
    args: *mut u64,
    args_capacity: usize,
) -> ZResult {
    guarded(|| {
        if cursor.is_null() || out.is_null() || (args.is_null() && args_capacity > 0) {
            return Z_ENULL;
        }
        // SAFETY: `out` is a struct of its `struct_size` bytes, by the contract.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        let args: &mut [u64] = if args_capacity == 0 {
            &mut []
        } else {
            // SAFETY: non-null and writable for `args_capacity` integers, by the contract.
            unsafe { std::slice::from_raw_parts_mut(args, args_capacity) }
        };
        // SAFETY: `cursor` is non-null and writable, by the contract.
        let read = match events::read(unsafe { &mut *cursor }, args) {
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
            } => wz_capi_c_event_t {
                kind: WZ_CAPI_C_EVENT_RECORD,
                level,
                arg_count,
                source,
                sequence,
                timestamp,
                ..Default::default()
            },
            Read::Empty => wz_capi_c_event_t {
                kind: WZ_CAPI_C_EVENT_EMPTY,
                ..Default::default()
            },
            Read::Lost { missed } => wz_capi_c_event_t {
                kind: WZ_CAPI_C_EVENT_LOST,
                sequence: missed,
                ..Default::default()
            },
        });
        Z_OK
    })
}

/// Say that every event before sequence number `upto` has been read and may be overwritten. Only
/// forward; a number past the last event frees what there is. Under `overwrite-oldest` nothing
/// waits for it, and it changes nothing a reader sees. `WZ_CAPI_C_E_NOT_OPEN` or
/// `WZ_CAPI_C_E_RELEASED` when there is no log.
#[no_mangle]
pub extern "C" fn wz_capi_c_event_advance(upto: u64) -> ZResult {
    guarded(|| match events::release(upto) {
        Ok(()) => Z_OK,
        Err(refusal) => refused(refusal),
    })
}

/// Write to `out` how many events a full log refused under `drop-newest`, which stops at
/// 4294967295; `0` under `overwrite-oldest`. `WZ_CAPI_C_E_NOT_OPEN` or `WZ_CAPI_C_E_RELEASED` when
/// there is no log, `Z_ENULL` for a null `out`; zeroed on every error.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_event_get_dropped(out: *mut u64) -> ZResult {
    guarded(|| {
        let dropped = events::dropped().map(u64::from).map_err(refused);
        // SAFETY: the caller's contract.
        unsafe { value_into(out, dropped) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An event written is read back from the cursor with its integers, and a reader that has
    /// caught up is told there is nothing newer. The log is the process's, so the test reads
    /// from the sequence number its own event was given and no earlier.
    /// Make a config and drop it: the first opens the process's instruments.
    fn a_config_is_made() {
        use crate::abi::z_owned_config_t;
        use crate::config::{z_config_default, z_config_drop};
        let mut config = std::mem::MaybeUninit::<z_owned_config_t>::uninit();
        // SAFETY: `config` is writable; made, it is dropped once.
        unsafe {
            assert_eq!(z_config_default(config.as_mut_ptr()), Z_OK);
            z_config_drop(config.as_mut_ptr().cast());
        }
    }

    /// Each refusal of the log has its code, the two states of no log each its own name. Turned
    /// red by a state answered as a full log, or the two answered alike.
    #[test]
    fn each_refusal_of_the_log_has_its_code() {
        assert_eq!(refused(LogRefusal::NotOpen), WZ_CAPI_C_E_NOT_OPEN);
        assert_eq!(refused(LogRefusal::Released), WZ_CAPI_C_E_RELEASED);
        assert_eq!(refused(LogRefusal::Full), WZ_CAPI_C_E_FULL);
        assert_ne!(WZ_CAPI_C_E_NOT_OPEN, WZ_CAPI_C_E_RELEASED);
    }

    /// A config opens the process's instruments over pages of the system, and a second leaves them
    /// as they are: the doors reach the log after both. Turned red by a config that opens nothing.
    #[test]
    fn a_config_opens_the_log() {
        a_config_is_made();
        a_config_is_made();
        assert_eq!(
            wz_node_time::instruments::standing(),
            wz_node_time::instruments::Standing::Open
        );
        assert_eq!(wz_capi_c_event_advance(0), Z_OK);
        let mut dropped = 5u64;
        // SAFETY: a writable count, and a null one, which is refused.
        unsafe {
            assert_eq!(wz_capi_c_event_get_dropped(&mut dropped), Z_OK);
            assert_eq!(wz_capi_c_event_get_dropped(std::ptr::null_mut()), Z_ENULL);
        }
        assert_eq!(dropped, 0, "the log refused nothing");
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's date (CLOCK_REALTIME), which the interpreter \
                  keeps from its run"
    )]
    fn an_event_written_is_read_back_with_its_integers() {
        a_config_is_made();
        let args = [11u64, 22, 33];
        // SAFETY: `args` is three readable integers.
        let rc = unsafe { wz_capi_c_event_emit(3, 7, args.as_ptr(), args.len()) };
        assert_eq!(rc, Z_OK);

        let mut cursor = 0u64;
        let mut found = None;
        let mut buffer = [0u64; 8];
        for _ in 0..4096 {
            let mut out = wz_capi_c_event_t::default();
            // SAFETY: valid writable cursor, event and buffer.
            let rc = unsafe {
                wz_capi_c_event_read(&mut cursor, &mut out, buffer.as_mut_ptr(), buffer.len())
            };
            assert_eq!(rc, Z_OK);
            match out.kind {
                WZ_CAPI_C_EVENT_RECORD if out.source == 7 && out.level == 3 => {
                    found = Some((out, buffer));
                    break;
                }
                WZ_CAPI_C_EVENT_EMPTY => break,
                _ => {}
            }
        }
        let (event, integers) = found.expect("the event written is in the log");
        assert_eq!(event.arg_count, 3);
        assert_eq!(&integers[..3], &args);
    }

    /// The event is written into a struct the program sized. Turned red by a read that writes this
    /// build's struct whatever the program's size, or that reads the log before it.
    #[test]
    fn an_event_is_written_no_further_than_the_programs_struct() {
        a_config_is_made();
        let mut cursor = 0u64;
        crate::sized::the_size_rule_holds::<wz_capi_c_event_t>(Z_OK, |out| {
            let before = cursor;
            // SAFETY: a writable cursor, and a struct of its `struct_size` bytes.
            let code = unsafe { wz_capi_c_event_read(&mut cursor, out, std::ptr::null_mut(), 0) };
            assert!(
                code == Z_OK || cursor == before,
                "a refused read moves nothing"
            );
            code
        });
    }

    #[test]
    fn a_null_pointer_is_refused_without_a_write() {
        // SAFETY: the nulls are what the doors refuse.
        unsafe {
            assert_eq!(wz_capi_c_event_emit(0, 0, std::ptr::null(), 1), Z_ENULL);
            let mut cursor = 0u64;
            assert_eq!(
                wz_capi_c_event_read(&mut cursor, std::ptr::null_mut(), std::ptr::null_mut(), 0),
                Z_ENULL
            );
            let mut out = wz_capi_c_event_t::default();
            assert_eq!(
                wz_capi_c_event_read(&mut cursor, &mut out, std::ptr::null_mut(), 2),
                Z_ENULL
            );
        }
    }
}
