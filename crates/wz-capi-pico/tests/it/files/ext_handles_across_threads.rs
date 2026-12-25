// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The handles of the additional doors used from several threads at once, as their documentation
//! allows: an end-to-end sender and receiver whose streams each belong to one thread, an instance
//! keyer whose instances each belong to one thread, a message catalog any number of threads read,
//! and a payload schema shared by the payloads each thread makes from it.
//!
//! Each thread's results are its own and so are asserted exactly; what the interleaving adds is
//! what the race detector of Layer Vtsan reads (`docs/verification.md`): every one of these
//! handles holds its state behind its own lock, and a handle whose lock let two threads at its
//! state would be a report there, and a wrong count here. A library of the single-threaded arm
//! (`single-thread`) keeps the same promise, whose own locks are flags that keep no thread out: a
//! debug build of it panics on a flag two threads take at once. The profile, the schemas, the
//! description and the catalog are the synthetic ones of the doors' own tests.

#![cfg(all(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-catalog",
    feature = "message-payload"
))]

use std::ffi::{CStr, CString};

#[cfg(feature = "model")]
use wz_app_frame::e2e_stream_sender::SendError;
use wz_capi_pico::e2e_receiver::*;
use wz_capi_pico::e2e_sender::*;
use wz_capi_pico::e2e_verdict::*;
use wz_capi_pico::instance_key::*;
use wz_capi_pico::message_catalog::*;
use wz_capi_pico::message_payload::*;
#[cfg(feature = "model")]
use wz_capi_pico::result::Z_EINVAL;
use wz_capi_pico::result::{Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_OVERFLOW, Z_OK};
#[cfg(feature = "model")]
use wz_capi_pico::z_string_data;
use wz_capi_pico::{z_owned_string_t, z_string_drop, z_string_len, z_string_loan, z_string_move};

/// How many threads share each handle, and how many calls each makes.
const THREADS: usize = 4;
/// Many times what starting a thread takes, so the threads' rounds overlap with no wait for one
/// another: a lock of the host's is one the model checker, which searches a test of this file, does
/// not see.
const ROUNDS: usize = 1024;

/// The profile of the end-to-end doors' own tests: a 16-bit counter, a 16-bit CRC, an identifier
/// split in two and judged, and a message cell whose sender is derived from the address. Synthetic.
pub(super) const PROFILE: &str = r#"{
  "name": "door-demo",
  "fields": [
    {"name": "length", "bytes": 2},
    {"name": "ident", "bytes": 3, "xor": "0x3C3C3C",
     "split": [{"name": "app", "lsb": 12, "width": 12}, {"name": "msg", "lsb": 0, "width": 12}]},
    {"name": "crc", "bytes": 2},
    {"name": "cell", "bytes": 4,
     "split": [{"name": "kind", "lsb": 28, "width": 4},
               {"name": "sender", "lsb": 0, "width": 28,
                "derive": {"from": "address", "mask": "0x0F00FF00", "xor": "0x77"}}]},
    {"name": "counter", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 16, "poly": "0x1021", "init": "0xFFFF",
          "refin": false, "refout": false, "xorout": "0x0000",
          "cover": ["length", "ident", "cell", "@payload", "counter"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 50},
  "judge": {"ident": "ident", "length": true},
  "cell": {"field": "cell", "kind": "kind", "sender": "sender"}
}"#;
pub(super) const VALUES: &str =
    r#"{"ident": {"app": 801, "msg": 99}, "cell": {"kind": 5}, "@address": 201986612}"#;

/// The keyed message's schema, `thread.proto`, as `protoc --include_imports -o` compiles it:
///
/// ```text
/// syntax = "proto3";
/// package syn.thread;
/// message Reading {
///   optional uint32 bay = 1;
///   sint32 tilt = 2;
///   bytes body = 3;
/// }
/// ```
const KEYED_SET: &[u8] = &[
    0x0a, 0x74, 0x0a, 0x0c, 0x74, 0x68, 0x72, 0x65, 0x61, 0x64, 0x2e, 0x70, 0x72, 0x6f, 0x74, 0x6f,
    0x12, 0x0a, 0x73, 0x79, 0x6e, 0x2e, 0x74, 0x68, 0x72, 0x65, 0x61, 0x64, 0x22, 0x50, 0x0a, 0x07,
    0x52, 0x65, 0x61, 0x64, 0x69, 0x6e, 0x67, 0x12, 0x15, 0x0a, 0x03, 0x62, 0x61, 0x79, 0x18, 0x01,
    0x20, 0x01, 0x28, 0x0d, 0x48, 0x00, 0x52, 0x03, 0x62, 0x61, 0x79, 0x88, 0x01, 0x01, 0x12, 0x12,
    0x0a, 0x04, 0x74, 0x69, 0x6c, 0x74, 0x18, 0x02, 0x20, 0x01, 0x28, 0x11, 0x52, 0x04, 0x74, 0x69,
    0x6c, 0x74, 0x12, 0x12, 0x0a, 0x04, 0x62, 0x6f, 0x64, 0x79, 0x18, 0x03, 0x20, 0x01, 0x28, 0x0c,
    0x52, 0x04, 0x62, 0x6f, 0x64, 0x79, 0x42, 0x06, 0x0a, 0x04, 0x5f, 0x62, 0x61, 0x79, 0x62, 0x06,
    0x70, 0x72, 0x6f, 0x74, 0x6f, 0x33,
];
/// Two bays and two tilts: four instances, one a thread.
const KEYED_DESCRIPTION: &str = r#"{
  "message": "syn.thread.Reading",
  "fields": [
    {"path": "bay", "values": [12, 30]},
    {"path": "tilt", "values": [-3, 5]}
  ],
  "report_interval_ms": 1000
}"#;

/// The payload's schema, `syn/thread.proto`, as `protoc --include_imports -o` compiles it:
///
/// ```text
/// syntax = "proto3";
/// package syn.thread;
/// message Pose {
///   uint32 serial = 1;
///   string label = 5;
/// }
/// ```
const PAYLOAD_SET: &[u8] = &[
    0x0a, 0x5c, 0x0a, 0x10, 0x73, 0x79, 0x6e, 0x2f, 0x74, 0x68, 0x72, 0x65, 0x61, 0x64, 0x2e, 0x70,
    0x72, 0x6f, 0x74, 0x6f, 0x12, 0x0a, 0x73, 0x79, 0x6e, 0x2e, 0x74, 0x68, 0x72, 0x65, 0x61, 0x64,
    0x22, 0x34, 0x0a, 0x04, 0x50, 0x6f, 0x73, 0x65, 0x12, 0x16, 0x0a, 0x06, 0x73, 0x65, 0x72, 0x69,
    0x61, 0x6c, 0x18, 0x01, 0x20, 0x01, 0x28, 0x0d, 0x52, 0x06, 0x73, 0x65, 0x72, 0x69, 0x61, 0x6c,
    0x12, 0x14, 0x0a, 0x05, 0x6c, 0x61, 0x62, 0x65, 0x6c, 0x18, 0x05, 0x20, 0x01, 0x28, 0x09, 0x52,
    0x05, 0x6c, 0x61, 0x62, 0x65, 0x6c, 0x62, 0x06, 0x70, 0x72, 0x6f, 0x74, 0x6f, 0x33,
];

const CATALOG: &str = include_str!("../../../../wz-app-frame/catalog/synthetic.json5");

/// A handle's address, handed to the threads that share it: the handle types hold raw pointers
/// and so are neither `Send` nor `Sync`, as a C program's handles are plain words.
#[derive(Clone, Copy)]
struct Shared(usize);

impl Shared {
    fn of<T>(handle: &T) -> Self {
        Self(handle as *const T as usize)
    }

    fn get<T>(self) -> *const T {
        self.0 as *const T
    }
}

fn varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// A reading of `bay` and `tilt` (zigzag-encoded, as `sint32` is), with a body of `body`.
fn reading(bay: u64, tilt: i32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    varint(1 << 3, &mut out);
    varint(bay, &mut out);
    varint(2 << 3, &mut out);
    varint(u64::from(((tilt << 1) ^ (tilt >> 31)) as u32), &mut out);
    varint((3 << 3) | 2, &mut out);
    varint(body.len() as u64, &mut out);
    out.extend_from_slice(body);
    out
}

#[test]
fn a_sender_and_a_receiver_shared_by_threads_keep_each_streams_counter() {
    let _program = crate::programs::admit();
    let profile = CString::new(PROFILE).unwrap();
    let values = CString::new(VALUES).unwrap();
    unsafe {
        let mut options: zext_e2e_sender_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_e2e_sender_options_t>();
        zext_e2e_sender_options_default(&mut options);
        options.streams = THREADS;
        let mut tx: zext_owned_e2e_sender_t = std::mem::zeroed();
        let rc = zext_e2e_sender_new(
            &mut tx,
            profile.as_ptr(),
            values.as_ptr(),
            &options,
            std::ptr::null_mut(),
        );
        assert_eq!(rc, Z_OK, "the sender is made");
        let mut judge_options: zext_e2e_receiver_options_t = std::mem::zeroed();
        judge_options.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
        zext_e2e_receiver_options_default(&mut judge_options);
        judge_options.streams = THREADS;
        let mut rx: zext_owned_e2e_receiver_t = std::mem::zeroed();
        let rc = zext_e2e_receiver_new(
            &mut rx,
            profile.as_ptr(),
            values.as_ptr(),
            &judge_options,
            std::ptr::null_mut(),
        );
        assert_eq!(rc, Z_OK, "the receiver is made");

        let (tx_at, rx_at) = (Shared::of(&tx), Shared::of(&rx));
        std::thread::scope(|scope| {
            for stream in 0..THREADS {
                scope.spawn(move || {
                    let tx = zext_e2e_sender_loan(tx_at.get());
                    let rx = zext_e2e_receiver_loan(rx_at.get());
                    let payload = [stream as u8; 5];
                    for round in 0..ROUNDS {
                        let mut frame = [0u8; 64];
                        let (mut written, mut counter) = (0usize, 0u64);
                        let rc = zext_e2e_sender_protect(
                            tx,
                            stream,
                            payload.as_ptr(),
                            payload.len(),
                            frame.as_mut_ptr(),
                            frame.len(),
                            &mut written,
                            &mut counter,
                            std::ptr::null_mut(),
                        );
                        assert_eq!(rc, Z_OK, "stream {stream} round {round}");
                        assert_eq!(
                            counter, round as u64,
                            "stream {stream} keeps its own counter"
                        );
                        let mut verdict = zext_e2e_verdict_t::default();
                        let rc = zext_e2e_receiver_judge(
                            rx,
                            stream,
                            frame.as_ptr(),
                            written,
                            round as u64,
                            &mut verdict,
                        );
                        assert_eq!(rc, Z_OK);
                        let want = if round == 0 {
                            ZEXT_E2E_FIRST
                        } else {
                            ZEXT_E2E_OK
                        };
                        assert_eq!(
                            (verdict.status, verdict.failed, verdict.counter),
                            (want, 0, round as u64),
                            "stream {stream} round {round}"
                        );
                    }
                });
            }
        });

        for stream in 0..THREADS {
            let mut next = 0u64;
            assert!(zext_e2e_sender_get_next(
                zext_e2e_sender_loan(&tx),
                stream,
                &mut next
            ));
            assert_eq!(next, ROUNDS as u64, "stream {stream} moved once a frame");
        }
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
    }
}

/// Two threads refused by one sender at once, each for a rule of its own, read the reason of their
/// own call and drop it, and each one's next frame carries its own stream's counter, in every
/// schedule of the two that switches at most twice from a thread that could go on. The reason is a
/// sentence of the library's image, so neither thread reaches the process's pools. Turned red, in a
/// build of one thread, by a handle's lock that is the build's own, a flag whose take fails while
/// the other thread holds it, and by a refusal told in a block of the pools behind such a one.
#[cfg(feature = "model")]
#[test]
fn a_refusal_is_read_and_dropped_by_the_thread_it_was_told() {
    use wz_host_sync::model::{check_with, scope, Search, STUCK};

    let _program = crate::programs::admit();
    let runs = check_with(
        Search {
            preemptions: 2,
            runs: 100_000,
            stuck: STUCK,
            sampled: None,
            bounded: true,
        },
        || {
            let profile = CString::new(PROFILE).unwrap();
            let values = CString::new(VALUES).unwrap();
            // SAFETY: the sender and its options are this run's, and the threads end before its drop.
            unsafe {
                let mut options: zext_e2e_sender_options_t = std::mem::zeroed();
                options.struct_size = core::mem::size_of::<zext_e2e_sender_options_t>();
                zext_e2e_sender_options_default(&mut options);
                options.streams = 2;
                let mut tx: zext_owned_e2e_sender_t = std::mem::zeroed();
                let rc = zext_e2e_sender_new(
                    &mut tx,
                    profile.as_ptr(),
                    values.as_ptr(),
                    &options,
                    std::ptr::null_mut(),
                );
                assert_eq!(rc, Z_OK, "the sender is made");
                let at = Shared::of(&tx);
                scope(|threads| {
                    for stream in 0..2 {
                        threads.spawn(move || refused_then_sent(at, stream));
                    }
                });
                zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
            }
        },
    );
    assert!(runs > 1, "CONTROL: more than one schedule was run");
}

/// One thread's calls of the sender at `at`: a frame refused for a rule that is this thread's alone,
/// whose reason is read and dropped, then the first frame of `stream`.
///
/// # Safety
/// `at` is a live sender of more than `stream` streams.
#[cfg(feature = "model")]
unsafe fn refused_then_sent(at: Shared, stream: usize) {
    let tx = zext_e2e_sender_loan(at.get());
    let payload = [stream as u8; 5];
    let mut frame = [0u8; 64];
    let (mut written, mut counter) = (0usize, u64::MAX);
    // A cell that states nothing, of a stream the sender has not; or one that states the part the
    // profile derives.
    let cell = zext_e2e_cell_t {
        states_sender: stream == 1,
        ..zext_e2e_cell_t::default()
    };
    let (asked, rule) = if stream == 1 {
        (stream, SendError::CellPartDerived { part: "sender" })
    } else {
        let (stream, streams) = (70, 2);
        (stream, SendError::NoSuchStream { stream, streams })
    };
    let mut reason: z_owned_string_t = std::mem::zeroed();
    let rc = zext_e2e_sender_protect_cell(
        tx,
        asked,
        &cell,
        payload.as_ptr(),
        payload.len(),
        frame.as_mut_ptr(),
        frame.len(),
        &mut written,
        &mut counter,
        &mut reason,
    );
    assert_eq!(rc, Z_EINVAL, "refused for {rule:?}");
    let text = z_string_loan(&reason);
    let read = std::slice::from_raw_parts(z_string_data(text).cast::<u8>(), z_string_len(text));
    assert_eq!(read, rule.sentence().to_bytes(), "its own reason");
    z_string_drop(z_string_move(&mut reason));
    let rc = zext_e2e_sender_protect(
        tx,
        stream,
        payload.as_ptr(),
        payload.len(),
        frame.as_mut_ptr(),
        frame.len(),
        &mut written,
        &mut counter,
        std::ptr::null_mut(),
    );
    assert_eq!((rc, counter), (Z_OK, 0), "stream {stream}'s first frame");
}

/// The library's calls come from one thread and then from another, in either arm: one thread's
/// sender is refused, the next reads and drops the reason and makes one, a third sends with it and
/// the test's own drops it. Turned red by a lock, a pool or a handle bound to the thread that took
/// it first.
#[test]
fn calls_made_in_turn_may_come_from_different_threads() {
    let _program = crate::programs::admit();
    let profile = CString::new(PROFILE).unwrap();
    let values = CString::new(VALUES).unwrap();
    // SAFETY: the slots are the test's own, outlive the threads and are reached by one of them at a
    // time, each ended before the next begins.
    unsafe {
        let mut tx: zext_owned_e2e_sender_t = std::mem::zeroed();
        let mut reason: z_owned_string_t = std::mem::zeroed();
        let handle = Shared(core::ptr::from_mut(&mut tx) as usize);
        let told = Shared(core::ptr::from_mut(&mut reason) as usize);
        let make = |values: &CStr| {
            zext_e2e_sender_new(
                handle.get::<zext_owned_e2e_sender_t>().cast_mut(),
                profile.as_ptr(),
                values.as_ptr(),
                std::ptr::null(),
                told.get::<z_owned_string_t>().cast_mut(),
            )
        };
        let refused = std::thread::scope(|threads| threads.spawn(|| make(c"{}")).join());
        assert_eq!(refused.ok(), Some(Z_ERR_CONFIG_INVALID_VALUE));
        let made = std::thread::scope(|threads| {
            let next = threads.spawn(|| {
                let reason = told.get::<z_owned_string_t>().cast_mut();
                assert!(z_string_len(z_string_loan(reason)) > 0, "a reason is told");
                z_string_drop(z_string_move(reason));
                make(&values)
            });
            next.join()
        });
        assert_eq!(made.ok(), Some(Z_OK));
        let sent = std::thread::scope(|threads| {
            let next = threads.spawn(|| {
                let mut frame = [0u8; 64];
                let (mut written, mut counter) = (0usize, u64::MAX);
                let rc = zext_e2e_sender_protect(
                    zext_e2e_sender_loan(handle.get()),
                    0,
                    b"turn".as_ptr(),
                    4,
                    frame.as_mut_ptr(),
                    frame.len(),
                    &mut written,
                    &mut counter,
                    std::ptr::null_mut(),
                );
                (rc, counter)
            });
            next.join()
        });
        assert_eq!(sent.ok(), Some((Z_OK, 0)), "its first frame");
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
    }
}

#[test]
fn a_keyer_shared_by_threads_keeps_each_instances_last_value() {
    let _program = crate::programs::admit();
    let description = CString::new(KEYED_DESCRIPTION).unwrap();
    const ROOM: usize = 32;
    let mut storage = vec![0u8; THREADS * ROOM];
    unsafe {
        let mut options: zext_instance_keyer_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_instance_keyer_options_t>();
        zext_instance_keyer_options_default(&mut options);
        options.storage = storage.as_mut_ptr();
        options.storage_len = storage.len();
        options.value_capacity = ROOM;
        let mut keyer: zext_owned_instance_keyer_t = std::mem::zeroed();
        let rc = zext_instance_keyer_from_descriptor_set(
            &mut keyer,
            KEYED_SET.as_ptr(),
            KEYED_SET.len(),
            description.as_ptr(),
            &options,
            std::ptr::null_mut(),
        );
        assert_eq!(rc, Z_OK, "the keyer is made");

        let at = Shared::of(&keyer);
        std::thread::scope(|scope| {
            for instance in 0..THREADS {
                scope.spawn(move || {
                    let keyer = zext_instance_keyer_loan(at.get());
                    let bay = [12u64, 30][instance / 2];
                    let tilt = [-3i32, 5][instance % 2];
                    for round in 0..ROUNDS {
                        // An undecodable payload between each two, which every thread counts.
                        let mut key = zext_instance_key_t::default();
                        let garbage = [0xFFu8, 0xFF];
                        let rc = zext_instance_keyer_index(
                            keyer,
                            garbage.as_ptr(),
                            garbage.len(),
                            0,
                            &mut key,
                        );
                        assert_eq!((rc, key.status), (Z_OK, ZEXT_INSTANCE_KEY_UNDECODABLE));
                        let payload = reading(bay, tilt, &[instance as u8, round as u8]);
                        let rc = zext_instance_keyer_index(
                            keyer,
                            payload.as_ptr(),
                            payload.len(),
                            0,
                            &mut key,
                        );
                        assert_eq!(rc, Z_OK);
                        assert_eq!(
                            (key.status, key.instance, key.last),
                            (
                                ZEXT_INSTANCE_KEY_INDEXED,
                                instance,
                                ZEXT_INSTANCE_KEY_LAST_RECORDED
                            ),
                            "thread {instance} round {round}"
                        );
                        let mut out = [0u8; ROOM];
                        let mut len = 0usize;
                        let rc = zext_instance_keyer_get_last(
                            keyer,
                            instance,
                            out.as_mut_ptr(),
                            out.len(),
                            &mut len,
                        );
                        assert_eq!(rc, Z_OK);
                        assert_eq!(
                            &out[..len],
                            payload.as_slice(),
                            "the last value is this thread's"
                        );
                    }
                });
            }
        });

        let mut counts = zext_instance_keyer_counts_t::default();
        let rc = zext_instance_keyer_get_counts(zext_instance_keyer_loan(&keyer), &mut counts);
        assert_eq!(rc, Z_OK);
        assert_eq!(
            counts.undecodable,
            (THREADS * ROUNDS) as u64,
            "every drop of every thread is counted"
        );
        zext_instance_keyer_drop(zext_instance_keyer_move(&mut keyer));
    }
    drop(storage);
}

#[test]
fn a_catalog_and_a_schema_are_read_by_threads_at_once() {
    let _program = crate::programs::admit();
    let text = CString::new(CATALOG).unwrap();
    unsafe {
        let mut catalog: zext_owned_message_catalog_t = std::mem::zeroed();
        let rc = zext_message_catalog_new(&mut catalog, text.as_ptr(), std::ptr::null_mut());
        assert_eq!(rc, Z_OK, "the synthetic catalog is read");
        let mut schema: zext_owned_payload_schema_t = std::mem::zeroed();
        let rc = zext_payload_schema_from_descriptor_set(
            &mut schema,
            PAYLOAD_SET.as_ptr(),
            PAYLOAD_SET.len(),
            std::ptr::null_mut(),
        );
        assert_eq!(rc, Z_OK, "the schema is read");

        let (catalog_at, schema_at) = (Shared::of(&catalog), Shared::of(&schema));
        std::thread::scope(|scope| {
            for thread in 0..THREADS {
                scope.spawn(move || {
                    let catalog = zext_message_catalog_loan(catalog_at.get());
                    let schema = zext_payload_schema_loan(schema_at.get());
                    let message = CString::new("syn.thread.Pose").unwrap();
                    let path = CString::new("serial").unwrap();
                    // The thread's storage, which outlives its payload.
                    let (fields, bytes) = (8, 64);
                    let mut size = 0usize;
                    assert_eq!(
                        zext_message_payload_storage_size(fields, bytes, &mut size),
                        Z_OK
                    );
                    let mut storage = vec![0u8; size];
                    let options = zext_message_payload_options_t {
                        struct_size: core::mem::size_of::<zext_message_payload_options_t>(),
                        storage: storage.as_mut_ptr(),
                        storage_len: storage.len(),
                        fields,
                        bytes,
                    };
                    let mut payload: zext_owned_message_payload_t = std::mem::zeroed();
                    let rc = zext_message_payload_new(
                        &mut payload,
                        catalog,
                        thread % 2,
                        schema,
                        message.as_ptr(),
                        &options,
                        std::ptr::null_mut(),
                    );
                    assert_eq!(rc, Z_OK, "thread {thread}'s payload");
                    let mine = zext_message_payload_loan_mut(&mut payload);
                    for round in 0..ROUNDS {
                        let mut entry = zext_message_entry_t::default();
                        let index = round % 2;
                        let rc = zext_message_catalog_get_entry(catalog, index, &mut entry);
                        assert_eq!(rc, Z_OK);
                        let key = CStr::from_ptr(entry.key_expr);
                        let mut found = usize::MAX;
                        let rc = zext_message_catalog_find(catalog, key.as_ptr(), &mut found);
                        assert_eq!((rc, found), (Z_OK, index), "a key finds its own entry");

                        let serial = (thread * ROUNDS + round) as u64;
                        let rc = zext_message_payload_set_uint(
                            mine,
                            path.as_ptr(),
                            serial,
                            std::ptr::null_mut(),
                        );
                        assert_eq!(rc, Z_OK);
                        let mut size = 0usize;
                        let rc = zext_message_payload_encode(
                            mine,
                            std::ptr::null_mut(),
                            0,
                            &mut size,
                            std::ptr::null_mut(),
                        );
                        assert!(rc == Z_OK || rc == Z_ERR_OVERFLOW, "{rc}");
                        let mut bytes = vec![0u8; size];
                        let rc = zext_message_payload_encode(
                            mine,
                            bytes.as_mut_ptr(),
                            bytes.len(),
                            &mut size,
                            std::ptr::null_mut(),
                        );
                        assert_eq!(rc, Z_OK);
                        let rc = zext_message_payload_reset(mine);
                        assert_eq!(rc, Z_OK);
                        let rc = zext_message_payload_decode(
                            mine,
                            bytes.as_ptr(),
                            bytes.len(),
                            std::ptr::null_mut(),
                        );
                        assert_eq!(rc, Z_OK);
                        let mut back = u64::MAX;
                        let rc = zext_message_payload_get_uint(
                            mine,
                            path.as_ptr(),
                            &mut back,
                            std::ptr::null_mut(),
                        );
                        assert_eq!(
                            (rc, back),
                            (Z_OK, serial),
                            "thread {thread} reads its own value"
                        );
                    }
                    zext_message_payload_drop(zext_message_payload_move(&mut payload));
                });
            }
        });

        zext_payload_schema_drop(zext_payload_schema_move(&mut schema));
        zext_message_catalog_drop(zext_message_catalog_move(&mut catalog));
    }
}
