// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reception supervisor of periodic streams (`zext_stream_supervisor_*`), stepped as a C
//! program steps it: a table in the program's storage, a model time base the program gives it, streams
//! added, received with payloads, their senders marked absent and present, the condition turned,
//! and polls at times the fuzzer moves the clock to.
//!
//! Input: the rows of the table (one byte, modulo 9, so 0 is met and refused), the bytes of each
//! value cell (one byte, modulo 17), the start delay (two bytes, little-endian, in milliseconds),
//! then the operations, each a unit behind its two-byte little-endian length whose first byte
//! chooses it and whose rest are its arguments:
//!
//! | op % 10 | operation |
//! |---------|-----------|
//! | 0       | add a stream: period (two bytes), factor (one), sender (one, modulo 4), awaited (one, bit 0) |
//! | 1       | receive stream `arg` (one byte, modulo one past the streams added) carrying the rest |
//! | 2       | the condition holds or not (bit 0 of the next byte) |
//! | 3       | sender `arg` (modulo 5) present or absent (bit 0 of the byte after) |
//! | 4       | the clock moves on by the next two bytes of milliseconds |
//! | 5       | the clock moves on by the next four bytes of milliseconds |
//! | 6       | poll |
//! | 7       | read stream `arg`'s error count |
//! | 8       | read the node's error count, the phase and the notification |
//! | 9       | set the loss callback, or clear it (bit 0 of the next byte) |
//!
//! Held beside not crashing: each door answers a code its documentation states, and the one its
//! arguments call for where the documentation names one (a stream that was not added, a sender no
//! stream was added with, a payload past the value cell); a stream's number is below the table's
//! rows and given once; the phase and the notification are values the header names; every loss
//! the callback is told is of a stream that was added, with the sender it was added with, the
//! struct's size, a value no longer than a cell (none under `status-only`) and error counts of
//! one at least; within a poll the node's count rises by one a loss until it stops at 255; a poll
//! reports as many losses as the callback was told; after the poll, a stream's error count and
//! the node's are the counts its last loss carried; a dropped supervisor answers like a null one
//! and drops again without harm.

#![no_main]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;

use libfuzzer_sys::fuzz_target;
use wz_capi_pico::closures::{
    zext_closure_stream_loss, zext_closure_stream_loss_move, zext_owned_closure_stream_loss_t,
    zext_stream_loss_t as LossEvent,
};
use wz_capi_pico::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK};
use wz_capi_pico::stream_supervision::*;
use wz_capi_pico::time_base::{
    zext_owned_time_base_t, zext_time_base_drop, zext_time_base_loan, zext_time_base_move,
    zext_time_base_new_in, zext_time_base_storage_size, zext_time_base_t,
};
use wz_fuzz_pico_ext::{stated, Reader};
use wz_host_test_support::fed_input::units;
use wz_host_test_support::program_storage::ProgramStorage;

/// The program's model clock: the milliseconds it sets, which its time base hands the library
/// as nanoseconds.
struct ModelClock {
    now: Cell<u64>,
}

unsafe extern "C" fn read_ns(context: *mut c_void) -> u64 {
    let clock = &*(context as *const ModelClock);
    clock.now.get().wrapping_mul(1_000_000)
}

/// One loss as the callback was told it.
#[derive(Clone, Copy)]
struct Told {
    stream: u32,
    sender: u32,
    errors: u8,
    node_errors: u8,
}

/// What the callback checks a loss against, and what it was told.
struct Watch {
    /// The sender each stream was added with, by its number.
    senders: RefCell<HashMap<u32, u32>>,
    cell: usize,
    last_value: Cell<bool>,
    told: RefCell<Vec<Told>>,
}

unsafe extern "C" fn on_loss(loss: *const LossEvent, context: *mut c_void) {
    let watch = &*(context as *const Watch);
    assert!(!loss.is_null(), "the callback was told a null loss");
    let loss = &*loss.cast::<zext_stream_loss_t>();
    assert_eq!(
        loss.struct_size,
        core::mem::size_of::<zext_stream_loss_t>(),
        "a loss states a size other than its struct's"
    );
    let added = watch.senders.borrow().get(&loss.stream).copied();
    assert_eq!(
        added,
        Some(loss.sender),
        "a loss of stream {} names sender {}, not the one the stream was added with",
        loss.stream,
        loss.sender
    );
    assert!(loss.errors >= 1, "a loss counts no error of its stream");
    assert!(loss.node_errors >= 1, "a loss counts no error of the node");
    assert!(
        loss.reserved.iter().all(|&byte| byte == 0),
        "a loss's reserved bytes are not zero"
    );
    if loss.value.is_null() {
        assert_eq!(loss.value_len, 0, "a loss with no value states a length");
    } else {
        assert!(
            watch.last_value.get(),
            "a loss under status-only hands a value back"
        );
        assert!(
            loss.value_len <= watch.cell,
            "a loss hands back {} bytes, more than a cell of {}",
            loss.value_len,
            watch.cell
        );
        // The value is read whole, so a span past what the supervisor holds is found here.
        let value = core::slice::from_raw_parts(loss.value, loss.value_len);
        std::hint::black_box(value.iter().fold(0u8, |a, b| a ^ b));
    }
    watch.told.borrow_mut().push(Told {
        stream: loss.stream,
        sender: loss.sender,
        errors: loss.errors,
        node_errors: loss.node_errors,
    });
}

fuzz_target!(|data: &[u8]| {
    let mut r = Reader::new(data);
    let rows = usize::from(r.u8() % 9);
    let cell = usize::from(r.u8() % 17);
    let start_delay_ms = u32::from(r.u16());
    let ops = r.rest();

    let clock = Box::new(ModelClock {
        now: Cell::new(0xFFFF_F000),
    });
    let watch = Box::new(Watch {
        senders: RefCell::new(HashMap::new()),
        cell,
        last_value: Cell::new(false),
        told: RefCell::new(Vec::new()),
    });
    let mut bytes = usize::MAX;
    // SAFETY: a writable count.
    let sized = unsafe { zext_stream_supervisor_storage_size(rows, cell, &mut bytes) };
    stated("stream_supervisor_storage_size", sized, &[Z_OK, Z_EINVAL]);
    assert_eq!(sized == Z_OK, bytes != 0, "stream_supervisor_storage_size");
    // The program's storage, anything in it: the supervisor writes it before it reads it.
    let table = ProgramStorage::holding(bytes, 1);

    let calls = zext_time_base_t {
        struct_size: core::mem::size_of::<zext_time_base_t>(),
        context: &*clock as *const ModelClock as *mut c_void,
        now_ns: Some(read_ns),
        drop: None,
    };
    // Every input lets go of its time base before it returns, and the storage after it.
    let storage = ProgramStorage::of(zext_time_base_storage_size);
    let mut time_base: zext_owned_time_base_t = unsafe { core::mem::zeroed() };
    // SAFETY: a local owned time base the door fills, over a clock that outlives it, in a storage
    // freed after its last holder went.
    let made =
        unsafe { zext_time_base_new_in(&mut time_base, storage.at(), storage.bytes(), &calls) };
    assert_eq!(made, Z_OK, "time_base_new");
    let mut owned: zext_owned_stream_supervisor_t = unsafe { core::mem::zeroed() };
    // SAFETY: the storage and the clock outlive the supervisor, which is dropped below; the
    // supervisor holds the time base it is lent, so the program's is let go after.
    let rc = unsafe {
        let rc = zext_stream_supervisor_new_in(
            &mut owned,
            table.at(),
            table.bytes(),
            rows,
            cell,
            start_delay_ms,
            zext_time_base_loan(&time_base),
        );
        zext_time_base_drop(zext_time_base_move(&mut time_base));
        rc
    };
    stated("stream_supervisor_new", rc, &[Z_OK, Z_EINVAL]);
    assert_eq!(rc, sized, "the size and the supervisor are refused alike");
    let held = unsafe { zext_internal_stream_supervisor_check(&owned) };
    assert_eq!(
        held,
        rc == Z_OK,
        "stream_supervisor_new: {rc} and a supervisor held: {held}"
    );
    if rows == 0 {
        assert_eq!(
            rc, Z_EINVAL,
            "stream_supervisor_new: a table of no row was taken"
        );
    }
    if rc != Z_OK {
        // Under `status-only` the cell is not read, so only a cell of 0 under `last-value`
        // is a refusal besides the rows; which policy the build has is read from a made one.
        assert!(
            rows == 0 || cell == 0,
            "stream_supervisor_new: refused a table of {rows} rows and cells of {cell} bytes"
        );
        return;
    }
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    let mut notify = 99;
    // SAFETY: `this` is a live loaned supervisor; `notify` is writable.
    let rc = unsafe { zext_stream_supervisor_get_notify(this, &mut notify) };
    assert_eq!(rc, Z_OK, "stream_supervisor_get_notify");
    assert!(
        notify == ZEXT_STREAM_NOTIFY_STATUS_ONLY || notify == ZEXT_STREAM_NOTIFY_LAST_VALUE,
        "stream_supervisor_notify: {notify} is no notification the header names"
    );
    watch
        .last_value
        .set(notify == ZEXT_STREAM_NOTIFY_LAST_VALUE);
    set_callback(this, &watch, true);
    let mut called = true;

    for unit in units(ops) {
        let Some((&op, rest)) = unit.split_first() else {
            continue;
        };
        let mut a = Reader::new(rest);
        match op % 10 {
            0 => add(this, &watch, rows, &mut a),
            1 => {
                let streams = watch.senders.borrow().len() as u32;
                let stream = u32::from(a.u8()) % (streams + 1);
                let payload = a.rest();
                // SAFETY: a live supervisor; `payload` is readable for its length.
                let rc = unsafe {
                    zext_stream_supervisor_received(this, stream, payload.as_ptr(), payload.len())
                };
                stated(
                    "stream_supervisor_received",
                    rc,
                    &[Z_OK, Z_EINVAL, Z_ERR_OVERFLOW],
                );
                let known = watch.senders.borrow().contains_key(&stream);
                let overflows = watch.last_value.get() && payload.len() > cell;
                let wanted = if !known {
                    Z_EINVAL
                } else if overflows {
                    Z_ERR_OVERFLOW
                } else {
                    Z_OK
                };
                assert_eq!(
                    rc,
                    wanted,
                    "stream_supervisor_received: stream {stream} (added: {known}) with {} bytes",
                    payload.len()
                );
            }
            2 => {
                let rc = unsafe { zext_stream_supervisor_set_condition(this, a.u8() & 1 == 1) };
                assert_eq!(rc, Z_OK, "stream_supervisor_set_condition");
            }
            3 => {
                let sender = u32::from(a.u8() % 5);
                let present = a.u8() & 1 == 1;
                let rc =
                    unsafe { zext_stream_supervisor_set_sender_present(this, sender, present) };
                let known = watch.senders.borrow().values().any(|&s| s == sender);
                assert_eq!(
                    rc,
                    if known { Z_OK } else { Z_EINVAL },
                    "stream_supervisor_set_sender_present: sender {sender} (a stream added with it: {known})"
                );
            }
            4 => clock
                .now
                .set(clock.now.get().wrapping_add(u64::from(a.u16()))),
            5 => clock
                .now
                .set(clock.now.get().wrapping_add(u64::from(a.u32()))),
            6 => poll(this, &watch, called),
            7 => {
                let streams = watch.senders.borrow().len() as u32;
                let stream = u32::from(a.u8()) % (streams + 1);
                let mut errors = 0u8;
                let rc =
                    unsafe { zext_stream_supervisor_get_stream_errors(this, stream, &mut errors) };
                let known = watch.senders.borrow().contains_key(&stream);
                assert_eq!(
                    rc,
                    if known { Z_OK } else { Z_EINVAL },
                    "stream_supervisor_stream_errors: stream {stream} (added: {known})"
                );
            }
            8 => {
                let (mut errors, mut phase, mut still) = (0u8, 99, 99);
                // SAFETY: `this` is a live loaned supervisor; the outs are writable.
                let codes = unsafe {
                    [
                        zext_stream_supervisor_get_node_errors(this, &mut errors),
                        zext_stream_supervisor_get_phase(this, &mut phase),
                        zext_stream_supervisor_get_notify(this, &mut still),
                    ]
                };
                assert_eq!(codes, [Z_OK; 3], "the reads of a live supervisor");
                assert!(
                    matches!(
                        phase,
                        ZEXT_STREAM_UNCLOCKED
                            | ZEXT_STREAM_DELAYING
                            | ZEXT_STREAM_INACTIVE
                            | ZEXT_STREAM_ACTIVE
                    ),
                    "stream_supervisor_phase: {phase} is no phase the header names"
                );
                assert_eq!(
                    still, notify,
                    "stream_supervisor_notify: the notification changed after the making"
                );
            }
            _ => {
                called = a.u8() & 1 == 0;
                set_callback(this, &watch, called);
            }
        }
    }

    // SAFETY: the owned supervisor, dropped twice; the storage is the program's again after.
    unsafe {
        zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut owned));
        assert!(
            !zext_internal_stream_supervisor_check(&owned),
            "stream_supervisor_drop left a supervisor held"
        );
        let gone = zext_stream_supervisor_loan(&owned);
        let mut phase = 99;
        assert_eq!(
            (zext_stream_supervisor_get_phase(gone, &mut phase), phase),
            (Z_ERR_NULL, 0)
        );
        assert_eq!(
            zext_stream_supervisor_poll(gone, core::ptr::null_mut()),
            Z_ERR_NULL
        );
        zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut owned));
    }
    drop(watch);
    drop(clock);
    drop(storage);
});

fn set_callback(this: *mut zext_loaned_stream_supervisor_t, watch: &Watch, on: bool) {
    let mut closure = zext_owned_closure_stream_loss_t {
        context: core::ptr::null_mut(),
        call: None,
        drop: None,
    };
    // SAFETY: a live supervisor; `watch` outlives it; a null closure clears the callback.
    let rc = unsafe {
        if on {
            assert_eq!(
                zext_closure_stream_loss(
                    &mut closure,
                    Some(on_loss),
                    None,
                    watch as *const Watch as *mut c_void,
                ),
                Z_OK,
                "closure_stream_loss"
            );
            zext_stream_supervisor_set_callback(this, zext_closure_stream_loss_move(&mut closure))
        } else {
            zext_stream_supervisor_set_callback(this, core::ptr::null_mut())
        }
    };
    assert_eq!(rc, Z_OK, "stream_supervisor_set_callback");
}

fn add(this: *mut zext_loaned_stream_supervisor_t, watch: &Watch, rows: usize, a: &mut Reader) {
    let period = u32::from(a.u16());
    let factor = u16::from(a.u8());
    let sender = u32::from(a.u8() % 4);
    let awaited = a.u8() & 1 == 1;
    let mut stream = u32::MAX;
    // SAFETY: a live supervisor; `stream` is writable.
    let rc: ZResult =
        unsafe { zext_stream_supervisor_add(this, period, factor, sender, awaited, &mut stream) };
    stated(
        "stream_supervisor_add",
        rc,
        &[Z_OK, Z_EINVAL, Z_ERR_OVERFLOW],
    );
    if period == 0 || factor == 0 {
        assert_eq!(
            rc, Z_EINVAL,
            "stream_supervisor_add: a period or a factor of 0 was taken"
        );
    }
    let added = watch.senders.borrow().len();
    if rc == Z_ERR_OVERFLOW {
        assert!(
            added > 0,
            "stream_supervisor_add: an empty table of {rows} rows is full"
        );
    }
    if rc != Z_OK {
        return;
    }
    assert!(
        (stream as usize) < rows,
        "stream_supervisor_add: stream {stream} is past the table's {rows} rows"
    );
    let earlier = watch.senders.borrow_mut().insert(stream, sender);
    assert!(
        earlier.is_none(),
        "stream_supervisor_add: stream {stream} given twice"
    );
}

fn poll(this: *const zext_loaned_stream_supervisor_t, watch: &Watch, called: bool) {
    watch.told.borrow_mut().clear();
    let mut told = usize::MAX;
    // SAFETY: a live supervisor; `told` is writable.
    let rc = unsafe { zext_stream_supervisor_poll(this, &mut told) };
    assert_eq!(rc, Z_OK, "stream_supervisor_poll");
    let losses = watch.told.borrow().clone();
    if !called {
        assert!(losses.is_empty(), "a loss was told with no callback set");
        return;
    }
    assert_eq!(
        told,
        losses.len(),
        "stream_supervisor_poll: reported {told} losses and told the callback {}",
        losses.len()
    );
    for pair in losses.windows(2) {
        assert_eq!(
            pair[1].node_errors,
            pair[0].node_errors.saturating_add(1),
            "the node's error count did not rise by one from one loss to the next"
        );
    }
    let Some(last) = losses.last() else {
        return;
    };
    let mut node_errors = 0u8;
    // SAFETY: `this` is a live loaned supervisor; `node_errors` is writable.
    let rc = unsafe { zext_stream_supervisor_get_node_errors(this, &mut node_errors) };
    assert_eq!(
        (rc, node_errors),
        (Z_OK, last.node_errors),
        "the node's error count after the poll is not the one its last loss carried"
    );
    for loss in &losses {
        let latest = losses
            .iter()
            .rev()
            .find(|l| l.stream == loss.stream)
            .expect("the loss itself");
        let mut errors = 0u8;
        let rc =
            unsafe { zext_stream_supervisor_get_stream_errors(this, loss.stream, &mut errors) };
        assert_eq!(
            rc, Z_OK,
            "stream_supervisor_stream_errors of a stream that lost"
        );
        assert_eq!(
            errors, latest.errors,
            "stream {} (sender {}): its error count after the poll is not its last loss's",
            loss.stream, loss.sender
        );
    }
}
