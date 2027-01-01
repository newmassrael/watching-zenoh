// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The node's event log, written and read through the C doors (the event ring of the observation
//! plane).
//!
//! One test, in a process of its own, because the log is the process's: the arms run in order
//! against it, and a second test in this binary would read what the first wrote. The log is the
//! process's instruments', which the first object opens over the block it reserves and
//! `zext_object_pool_release` lets go with it: the doors are refused by name before the one and
//! after the other.
//!
//! In a build that reads a document of the runtime limits the log's slots are stated below the
//! build's value before the first object, and the ring is seen to hold that many.
//!
//! The build here keeps the default policy, `overwrite-oldest`, so the arms that need a full log
//! to refuse (`drop-newest`) are the unit tests of `wz-node-time`, which name that policy.

#![cfg(feature = "event-ring")]

use wz_test_panics as _;

use wz_capi_pico::event_log::{
    zext_event_advance, zext_event_emit, zext_event_get_dropped, zext_event_read, zext_event_t,
    ZEXT_EVENT_EMPTY, ZEXT_EVENT_LOST, ZEXT_EVENT_RECORD,
};
use wz_capi_pico::result::{ZEXT_ERR_PROCESS_NOT_OPEN, Z_ERR_NULL, Z_OK};
use wz_capi_pico::{z_config_default, z_config_drop, z_config_move, z_owned_config_t};
use wz_session_core::caps::EVENT_RING_SLOTS;

/// The slots the log is opened with: the runtime limits lower them where the build reads a
/// document of them, so the opening is seen to take the stated value and not the build's.
fn slots() -> usize {
    if cfg!(feature = "config-document") {
        STATED_SLOTS
    } else {
        EVENT_RING_SLOTS
    }
}

/// What the runtime limits state, below the build's value.
const STATED_SLOTS: usize = 8;
const _: () = assert!(STATED_SLOTS < EVENT_RING_SLOTS);

/// State the log's slots in the runtime limits before the first object, and see the first object
/// take them: a statement after it is refused.
#[cfg(feature = "config-document")]
unsafe fn state_the_slots() {
    use wz_capi_pico::config_policy::zext_runtime_limits_apply_document;
    use wz_capi_pico::result::Z_EINVAL;

    let document = format!("{{ zext: {{ limits: {{ EVENT_RING_SLOTS: {STATED_SLOTS} }} }} }}");
    let document = std::ffi::CString::new(document).unwrap();
    assert_eq!(zext_runtime_limits_apply_document(document.as_ptr()), Z_OK);
    first_object();
    assert_eq!(
        zext_runtime_limits_apply_document(document.as_ptr()),
        Z_EINVAL,
        "the first object took the limits"
    );
}

/// A build that reads no document of the limits opens the log at the build's value.
#[cfg(not(feature = "config-document"))]
unsafe fn state_the_slots() {
    first_object();
}

/// Make a config and drop it: the process's first object, which reserves the process's block and
/// opens the instruments over it, and leaves no object held.
unsafe fn first_object() {
    let mut config = std::mem::MaybeUninit::<z_owned_config_t>::uninit();
    assert_eq!(z_config_default(config.as_mut_ptr()), Z_OK);
    let mut config = config.assume_init();
    z_config_drop(z_config_move(&mut config));
}

/// Each door answers `code` and moves nothing, as it does with no log to reach.
unsafe fn every_door_answers(code: i8) {
    let args = [1u64];
    assert_eq!(zext_event_emit(1, 1, args.as_ptr(), 1), code);
    let mut cursor = 0u64;
    let mut out = zext_event_t::default();
    assert_eq!(
        zext_event_read(&mut cursor, &mut out, std::ptr::null_mut(), 0),
        code
    );
    assert_eq!(cursor, 0, "the cursor did not move");
    assert_eq!(zext_event_advance(1), code);
    let mut dropped = 5u64;
    assert_eq!(zext_event_get_dropped(&mut dropped), code);
    assert_eq!(dropped, 0, "a refused read writes zero");
}

unsafe fn read(cursor: &mut u64, args: &mut [u64]) -> zext_event_t {
    let mut out = zext_event_t::default();
    let args_ptr = if args.is_empty() {
        std::ptr::null_mut()
    } else {
        args.as_mut_ptr()
    };
    assert_eq!(
        zext_event_read(cursor, &mut out, args_ptr, args.len()),
        Z_OK
    );
    out
}

#[test]
fn an_event_written_through_the_door_is_read_back_whole_by_any_number_of_readers() {
    unsafe {
        // ARM 0: no first object yet, so no log: every door is refused by name.
        every_door_answers(ZEXT_ERR_PROCESS_NOT_OPEN);
        state_the_slots();

        // ARM 1: nothing written yet.
        let mut cursor = 0u64;
        assert_eq!(read(&mut cursor, &mut []).kind, ZEXT_EVENT_EMPTY);
        assert_eq!(cursor, 0, "nothing read, nothing moved");

        // ARM 2: three events, each with its own integers.
        for index in 0..3u64 {
            let args = [index, index * 10, u64::MAX - index];
            assert_eq!(
                zext_event_emit(index as u8 + 1, 0x4200 + index as u16, args.as_ptr(), 3),
                Z_OK
            );
        }
        let mut buffer = [0u64; 4];
        for index in 0..3u64 {
            let event = read(&mut cursor, &mut buffer);
            assert_eq!(event.kind, ZEXT_EVENT_RECORD);
            assert_eq!(event.sequence, index);
            assert_eq!(event.level, index as u8 + 1);
            assert_eq!(event.source, 0x4200 + index as u16);
            assert_eq!(event.arg_count, 3);
            assert_eq!(&buffer[..3], &[index, index * 10, u64::MAX - index]);
            assert!(event.timestamp >> 32 > 1_700_000_000, "the clock's now");
            assert_eq!(cursor, index + 1);
        }
        assert_eq!(read(&mut cursor, &mut buffer).kind, ZEXT_EVENT_EMPTY);

        // ARM 3: a second reader with a cursor of its own reads the same three.
        let mut other = 0u64;
        assert_eq!(read(&mut other, &mut buffer).sequence, 0);
        assert_eq!(cursor, 3, "the first reader's cursor is its own");

        // ARM 4: a buffer smaller than the event gets only what fits.
        let mut small = [0u64; 1];
        let mut again = 1u64;
        let event = read(&mut again, &mut small);
        assert_eq!((event.arg_count, small[0]), (3, 1));

        // ARM 5: more events than the ring holds. A reader at the start is told how many are
        // gone, and then reads the oldest that are left.
        let total = slots() as u64 + 10;
        for _ in 3..total {
            assert_eq!(zext_event_emit(0, 1, std::ptr::null(), 0), Z_OK);
        }
        let mut late = 0u64;
        let lost = read(&mut late, &mut buffer);
        assert_eq!(lost.kind, ZEXT_EVENT_LOST);
        assert_eq!(
            lost.sequence,
            total - slots() as u64,
            "how many are gone: the ring holds the slots the first object took"
        );
        let first_left = read(&mut late, &mut buffer);
        assert_eq!(first_left.kind, ZEXT_EVENT_RECORD);
        assert_eq!(first_left.sequence, lost.sequence);

        // ARM 6: nothing was refused, and releasing changes nothing a reader sees.
        let mut dropped = 5u64;
        assert_eq!(zext_event_get_dropped(&mut dropped), Z_OK);
        assert_eq!(dropped, 0);
        assert_eq!(zext_event_get_dropped(std::ptr::null_mut()), Z_ERR_NULL);
        assert_eq!(zext_event_advance(total), Z_OK);
        let mut reread = total - 1;
        assert_eq!(read(&mut reread, &mut buffer).sequence, total - 1);

        // ARM 7: the door refuses what it cannot use.
        assert_eq!(
            zext_event_emit(0, 0, std::ptr::null(), 2),
            Z_ERR_NULL,
            "a count with no integers"
        );
        let mut out = zext_event_t::default();
        assert_eq!(
            zext_event_read(std::ptr::null_mut(), &mut out, std::ptr::null_mut(), 0),
            Z_ERR_NULL
        );

        released_and_opened_again();
    }
}

/// ARM 8: giving the process's block back lets the log go with it, and every door is refused as
/// released; ARM 9: the next first object opens a new log over the block it reserves, which
/// starts from the first sequence number.
#[cfg(feature = "object-pool")]
unsafe fn released_and_opened_again() {
    use wz_capi_pico::object_pool::zext_object_pool_release;
    use wz_capi_pico::result::ZEXT_ERR_PROCESS_RELEASED;

    assert_eq!(zext_object_pool_release(), Z_OK, "no object is held");
    every_door_answers(ZEXT_ERR_PROCESS_RELEASED);

    first_object();
    let args = [5u64];
    assert_eq!(zext_event_emit(2, 9, args.as_ptr(), 1), Z_OK);
    let mut cursor = 0u64;
    let mut buffer = [0u64; 1];
    let event = read(&mut cursor, &mut buffer);
    assert_eq!(
        (event.kind, event.sequence, event.source, buffer[0]),
        (ZEXT_EVENT_RECORD, 0, 9, 5),
        "a new log, holding only what was written since"
    );
}

/// A build without the doors that give the block back keeps the log open to the end.
#[cfg(not(feature = "object-pool"))]
unsafe fn released_and_opened_again() {}
