// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Instance keys through the `zext_instance_keyer_*` doors, driven as a C program drives them: a
//! keyer made over the descriptor set `protoc` compiled the program's `.proto` file into (and,
//! with `proto-text`, over the file's text) and a description, payloads indexed, the last value
//! of each instance copied back out of the program's storage, and, with the end-to-end doors, a
//! frame judged and a payload protected in the stream of its instance.
//!
//! What the model tests of `wz-app-frame` cannot show is the part a C program relies on: that a
//! refusal is a code and a reason and leaves the gravestone, that the storage the program hands
//! over is where the last values are, that a dropped sample moves no state of the receiver, and
//! that a receiver kept per sender is refused by the judging door. Every payload is laid by hand
//! and the schema, the values and the profile are synthetic.

#![cfg(feature = "instance-key")]

use std::ffi::{c_void, CString};

use crate::short_storage::lies_in_what_it_was_told;
use wz_capi_pico::instance_key::*;
#[cfg(feature = "proto-text")]
use wz_capi_pico::proto_file::zext_proto_file_t;
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_ERR_OVERFLOW,
    Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK, Z_RES_CHANNEL_NODATA,
};
use wz_capi_pico::{
    z_internal_string_check, z_owned_string_t, z_string_data, z_string_drop, z_string_len,
    z_string_loan, z_string_move,
};
use wz_host_test_support::program_storage::ProgramStorage;

/// The schema of these tests, as the program writes it in `door.proto`.
#[cfg(feature = "proto-text")]
const SCHEMA: &str = r#"
syntax = "proto3";
package syn.door;
message Reading {
  optional uint32 bay = 1;
  sint32 tilt = 2;
  bytes body = 3;
}
"#;

/// `SCHEMA` as `protoc --include_imports -o` compiles it from `door.proto`: the
/// `FileDescriptorSet` a program builds into itself.
const SCHEMA_SET: &[u8] = &[
    0x0a, 0x70, 0x0a, 0x0a, 0x64, 0x6f, 0x6f, 0x72, 0x2e, 0x70, 0x72, 0x6f, 0x74, 0x6f, 0x12, 0x08,
    0x73, 0x79, 0x6e, 0x2e, 0x64, 0x6f, 0x6f, 0x72, 0x22, 0x50, 0x0a, 0x07, 0x52, 0x65, 0x61, 0x64,
    0x69, 0x6e, 0x67, 0x12, 0x15, 0x0a, 0x03, 0x62, 0x61, 0x79, 0x18, 0x01, 0x20, 0x01, 0x28, 0x0d,
    0x48, 0x00, 0x52, 0x03, 0x62, 0x61, 0x79, 0x88, 0x01, 0x01, 0x12, 0x12, 0x0a, 0x04, 0x74, 0x69,
    0x6c, 0x74, 0x18, 0x02, 0x20, 0x01, 0x28, 0x11, 0x52, 0x04, 0x74, 0x69, 0x6c, 0x74, 0x12, 0x12,
    0x0a, 0x04, 0x62, 0x6f, 0x64, 0x79, 0x18, 0x03, 0x20, 0x01, 0x28, 0x0c, 0x52, 0x04, 0x62, 0x6f,
    0x64, 0x79, 0x42, 0x06, 0x0a, 0x04, 0x5f, 0x62, 0x61, 0x79, 0x62, 0x06, 0x70, 0x72, 0x6f, 0x74,
    0x6f, 0x33,
];

/// Three bays and two tilts: six instances, the tilt varying fastest.
const DESCRIPTION: &str = r#"{
  "message": "syn.door.Reading",
  "fields": [
    {"path": "bay", "values": [12, 30, 44]},
    {"path": "tilt", "values": [-3, 5]}
  ],
  "report_interval_ms": 1000
}"#;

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

/// The text of a refusal slot a door wrote, which is then dropped; empty for the null state.
unsafe fn take(out: &mut z_owned_string_t) -> String {
    if !z_internal_string_check(out) {
        return String::new();
    }
    let loaned = z_string_loan(out);
    let len = z_string_len(loaned);
    let text = if len == 0 {
        String::new()
    } else {
        let bytes = std::slice::from_raw_parts(z_string_data(loaned).cast::<u8>(), len);
        String::from_utf8_lossy(bytes).into_owned()
    };
    z_string_drop(z_string_move(out));
    text
}

/// The options of a keyer that keeps last values of up to `room` bytes.
fn keeping(room: usize) -> zext_instance_keyer_options_t {
    // SAFETY: a struct of this frame, all zero but its size.
    unsafe {
        let mut options: zext_instance_keyer_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_instance_keyer_options_t>();
        zext_instance_keyer_options_default(&mut options);
        options.value_capacity = room;
        options
    }
}

/// What a keyer of `DESCRIPTION`'s six instances keeps last values of four bytes in.
unsafe extern "C" fn six_of_four(out: *mut usize) -> ZResult {
    // SAFETY: the storage's own count.
    unsafe { zext_instance_keyer_storage_size(6, &keeping(4), out) }
}

/// A keyer over the descriptor set `set` and `description`, with last values of up to the room beside
/// the storage they are kept in, or none.
unsafe fn keyer(
    set: &[u8],
    description: &str,
    last: Option<((*mut c_void, usize), usize)>,
) -> Result<zext_owned_instance_keyer_t, (ZResult, String)> {
    let description = CString::new(description).unwrap();
    let mut this: zext_owned_instance_keyer_t = std::mem::zeroed();
    let mut refusal: z_owned_string_t = std::mem::zeroed();
    let options = last.map(|(_, room)| keeping(room));
    let (at, len) = last.map_or((std::ptr::null_mut(), 0), |(lent, _)| lent);
    let rc = zext_instance_keyer_from_descriptor_set_in(
        &mut this,
        at,
        len,
        set.as_ptr(),
        set.len(),
        description.as_ptr(),
        options
            .as_ref()
            .map_or(std::ptr::null(), std::ptr::from_ref),
        &mut refusal,
    );
    made_keyer(this, rc, &mut refusal)
}

/// A keyer over the text `schema` of `door.proto` and `description`, with no last values.
#[cfg(feature = "proto-text")]
unsafe fn keyer_text(
    schema: &str,
    description: &str,
) -> Result<zext_owned_instance_keyer_t, (ZResult, String)> {
    let name = CString::new("door.proto").unwrap();
    let text = CString::new(schema).unwrap();
    let files = [zext_proto_file_t {
        name: name.as_ptr(),
        text: text.as_ptr(),
    }];
    let description = CString::new(description).unwrap();
    let mut this: zext_owned_instance_keyer_t = std::mem::zeroed();
    let mut refusal: z_owned_string_t = std::mem::zeroed();
    let rc = zext_instance_keyer_new_in(
        &mut this,
        std::ptr::null_mut(),
        0,
        files.as_ptr(),
        files.len(),
        description.as_ptr(),
        std::ptr::null(),
        &mut refusal,
    );
    made_keyer(this, rc, &mut refusal)
}

/// The keyer a door wrote with `rc`, held to the door's contract: a keyer and no refusal, or the
/// gravestone and the code with its reason.
unsafe fn made_keyer(
    this: zext_owned_instance_keyer_t,
    rc: ZResult,
    refusal: &mut z_owned_string_t,
) -> Result<zext_owned_instance_keyer_t, (ZResult, String)> {
    let reason = take(refusal);
    if rc == Z_OK {
        assert!(
            reason.is_empty(),
            "a made keyer leaves no refusal: {reason}"
        );
        assert!(zext_internal_instance_keyer_check(&this));
        Ok(this)
    } else {
        assert!(
            !zext_internal_instance_keyer_check(&this),
            "a refused keyer leaves the null state"
        );
        Err((rc, reason))
    }
}

unsafe fn index(k: &zext_owned_instance_keyer_t, payload: &[u8], now: u64) -> zext_instance_key_t {
    let mut out = zext_instance_key_t::default();
    let rc = zext_instance_keyer_index(
        zext_instance_keyer_loan(k),
        payload.as_ptr(),
        payload.len(),
        now,
        &mut out,
    );
    assert_eq!(rc, Z_OK);
    out
}

unsafe fn last(
    k: &zext_owned_instance_keyer_t,
    instance: usize,
    capacity: usize,
) -> (ZResult, Vec<u8>) {
    let mut out = vec![0u8; capacity];
    let mut len = usize::MAX;
    let rc = zext_instance_keyer_get_last(
        zext_instance_keyer_loan(k),
        instance,
        out.as_mut_ptr(),
        capacity,
        &mut len,
    );
    out.truncate(len.min(capacity));
    (rc, out)
}

unsafe fn drop_keyer(mut k: zext_owned_instance_keyer_t) {
    zext_instance_keyer_drop(zext_instance_keyer_move(&mut k));
    assert!(!zext_internal_instance_keyer_check(&k));
    zext_instance_keyer_drop(zext_instance_keyer_move(&mut k));
}

#[test]
fn every_combination_is_its_place_in_the_product_and_its_last_value_is_the_programs() {
    let _program = crate::programs::admit();
    unsafe {
        let mut storage = [0u8; 6 * 16];
        let lent = (storage.as_mut_ptr().cast(), storage.len());
        let k = keyer(SCHEMA_SET, DESCRIPTION, Some((lent, 16))).expect("made");
        let mut instances = 0usize;
        assert_eq!(
            zext_instance_keyer_get_instances(zext_instance_keyer_loan(&k), &mut instances),
            Z_OK
        );
        assert_eq!(instances, 6);
        assert_eq!(
            last(&k, 0, 16).0,
            Z_RES_CHANNEL_NODATA,
            "no value before the first"
        );
        for (bi, bay) in [12u64, 30, 44].into_iter().enumerate() {
            for (ti, tilt) in [-3i32, 5].into_iter().enumerate() {
                let payload = reading(bay, tilt, &[bi as u8, ti as u8]);
                let key = index(&k, &payload, 0);
                assert_eq!(key.status, ZEXT_INSTANCE_KEY_INDEXED, "{bay} {tilt}");
                assert_eq!(key.instance, bi * 2 + ti, "{bay} {tilt}");
                assert_eq!(key.last, ZEXT_INSTANCE_KEY_LAST_RECORDED);
                assert!(!key.reported);
                let (rc, value) = last(&k, key.instance, 16);
                assert_eq!(rc, Z_OK);
                assert_eq!(value, payload);
                // The value is in the program's storage, at the instance's room.
                let room = key.instance * 16;
                assert_eq!(&storage[room..room + payload.len()], &payload[..]);
            }
        }
        // A copy into too little room says how long the value is and copies nothing.
        let mut tiny = [0xAAu8; 2];
        let mut len = 0usize;
        assert_eq!(
            zext_instance_keyer_get_last(
                zext_instance_keyer_loan(&k),
                0,
                tiny.as_mut_ptr(),
                2,
                &mut len
            ),
            Z_ERR_OVERFLOW
        );
        assert_eq!((len, tiny), (reading(12, -3, &[0, 0]).len(), [0xAA, 0xAA]));
        assert_eq!(last(&k, 6, 16).0, Z_EINVAL, "an instance the keyer has not");
        drop_keyer(k);
    }
}

#[test]
fn a_sample_of_no_instance_is_dropped_counted_and_reported_once_per_interval() {
    let _program = crate::programs::admit();
    unsafe {
        let k = keyer(SCHEMA_SET, DESCRIPTION, None).expect("made");
        let outside = index(&k, &reading(30, 4, b""), 5_000);
        assert_eq!(outside.status, ZEXT_INSTANCE_KEY_NOT_LISTED);
        assert_eq!(outside.field, 1, "the tilt");
        assert_eq!(
            (outside.reported, outside.dropped),
            (true, 1),
            "the first is reported"
        );
        let held = index(&k, &reading(31, 5, b""), 5_100);
        assert_eq!((held.status, held.field), (ZEXT_INSTANCE_KEY_NOT_LISTED, 0));
        assert!(!held.reported, "within the interval it is held");
        let mut no_bay = Vec::new();
        varint(2 << 3, &mut no_bay);
        varint(10, &mut no_bay);
        let absent = index(&k, &no_bay, 5_200);
        assert_eq!((absent.status, absent.field), (ZEXT_INSTANCE_KEY_ABSENT, 0));
        let broken = index(&k, &[0x08], 5_300);
        assert_eq!(broken.status, ZEXT_INSTANCE_KEY_UNDECODABLE);
        // An indexed sample keeps no last value: the keyer was made without storage.
        let kept = index(&k, &reading(44, 5, b""), 5_400);
        assert_eq!((kept.status, kept.instance), (ZEXT_INSTANCE_KEY_INDEXED, 5));
        assert_eq!(kept.last, ZEXT_INSTANCE_KEY_LAST_NOT_KEPT);

        let mut report = zext_instance_key_t::default();
        assert_eq!(
            zext_instance_keyer_flush_report(zext_instance_keyer_loan(&k), 5_999, &mut report),
            ZEXT_ERR_NOT_FOUND,
            "a millisecond short of the interval"
        );
        assert_eq!(
            zext_instance_keyer_flush_report(std::ptr::null(), 6_000, &mut report),
            Z_ERR_NULL
        );
        assert_eq!(
            zext_instance_keyer_flush_report(zext_instance_keyer_loan(&k), 6_000, &mut report),
            Z_OK
        );
        assert_eq!(
            (report.status, report.reported, report.dropped),
            (ZEXT_INSTANCE_KEY_UNDECODABLE, true, 3),
            "the latest drop's reason and the three held"
        );
        let mut counts = zext_instance_keyer_counts_t::default();
        assert_eq!(
            zext_instance_keyer_get_counts(zext_instance_keyer_loan(&k), &mut counts),
            Z_OK
        );
        assert_eq!(
            (counts.undecodable, counts.absent, counts.not_listed),
            (1, 1, 2)
        );
        assert_eq!(
            zext_instance_keyer_get_counts(zext_instance_keyer_loan(&k), std::ptr::null_mut()),
            Z_ERR_NULL,
            "a null out is refused"
        );
        drop_keyer(k);
    }
}

#[test]
fn a_keyer_is_refused_by_a_code_and_a_reason() {
    let _program = crate::programs::admit();
    unsafe {
        let (rc, reason) = keyer(&[0xFF, 0xFE], DESCRIPTION, None).unwrap_err();
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert!(reason.starts_with("schema"), "{reason}");
        let (rc, reason) =
            keyer(&SCHEMA_SET[..SCHEMA_SET.len() - 1], DESCRIPTION, None).unwrap_err();
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE, "a descriptor set cut short");
        assert!(reason.starts_with("schema"), "{reason}");

        let (rc, reason) = keyer(
            SCHEMA_SET,
            r#"{"message": "syn.door.Nothing", "fields": []}"#,
            None,
        )
        .unwrap_err();
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert!(reason.starts_with("description: /message"), "{reason}");

        let (rc, reason) = keyer(
            SCHEMA_SET,
            r#"{"message": "syn.door.Reading", "fields": [{"path": "body", "values": [1]}]}"#,
            None,
        )
        .unwrap_err();
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert!(
            reason.starts_with("description: /fields/0/path"),
            "{reason}"
        );

        let storage = ProgramStorage::of(six_of_four);
        let null = (std::ptr::null_mut(), storage.bytes());
        let (rc, reason) = keyer(SCHEMA_SET, DESCRIPTION, Some((null, 4))).unwrap_err();
        assert_eq!((rc, reason.as_str()), (Z_ERR_NULL, ""));
        // A room whose product no storage has.
        for past in [usize::MAX, isize::MAX as usize] {
            let lent = (storage.at(), storage.bytes());
            let (rc, reason) = keyer(SCHEMA_SET, DESCRIPTION, Some((lent, past))).unwrap_err();
            assert_eq!((rc, reason.as_str()), (Z_EINVAL, ""));
        }

        let mut this: zext_owned_instance_keyer_t = std::mem::zeroed();
        let description = CString::new(DESCRIPTION).unwrap();
        assert_eq!(
            zext_instance_keyer_from_descriptor_set_in(
                &mut this,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
                1,
                description.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut()
            ),
            Z_ERR_NULL,
            "null bytes with a length"
        );
        assert_eq!(
            zext_instance_keyer_from_descriptor_set_in(
                &mut this,
                std::ptr::null_mut(),
                0,
                SCHEMA_SET.as_ptr(),
                SCHEMA_SET.len(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut()
            ),
            Z_ERR_NULL,
            "no description"
        );
        let bad = [0xFFu8, 0];
        assert_eq!(
            zext_instance_keyer_from_descriptor_set_in(
                &mut this,
                std::ptr::null_mut(),
                0,
                SCHEMA_SET.as_ptr(),
                SCHEMA_SET.len(),
                bad.as_ptr().cast(),
                std::ptr::null(),
                std::ptr::null_mut()
            ),
            Z_EINVAL,
            "a description that is not UTF-8"
        );
        assert!(!zext_internal_instance_keyer_check(&this));

        // The doors of the gravestone refuse it.
        let mut instances = 0usize;
        assert_eq!(
            zext_instance_keyer_get_instances(zext_instance_keyer_loan(&this), &mut instances),
            Z_ERR_NULL
        );
        let mut out = zext_instance_key_t::default();
        assert_eq!(
            zext_instance_keyer_index(zext_instance_keyer_loan(&this), [].as_ptr(), 0, 0, &mut out),
            Z_ERR_NULL
        );
    }
}

#[test]
fn the_last_value_of_an_instance_is_set_by_the_program() {
    let _program = crate::programs::admit();
    unsafe {
        let mut storage = [0u8; 6 * 4];
        let lent = (storage.as_mut_ptr().cast(), storage.len());
        let mut k = keyer(SCHEMA_SET, DESCRIPTION, Some((lent, 4))).expect("made");
        let loan = zext_instance_keyer_loan_mut(&mut k);
        assert_eq!(
            zext_instance_keyer_set_last(loan, 0, b"dflt".as_ptr(), 4),
            Z_OK
        );
        assert_eq!(last(&k, 0, 4), (Z_OK, b"dflt".to_vec()));
        assert_eq!(
            zext_instance_keyer_set_last(loan, 0, b"toolong".as_ptr(), 7),
            Z_ERR_OVERFLOW
        );
        assert_eq!(
            last(&k, 0, 4),
            (Z_OK, b"dflt".to_vec()),
            "the value before is kept"
        );
        assert_eq!(
            zext_instance_keyer_set_last(loan, 6, b"x".as_ptr(), 1),
            Z_EINVAL
        );
        drop_keyer(k);

        let mut without = keyer(SCHEMA_SET, DESCRIPTION, None).expect("made");
        assert_eq!(
            zext_instance_keyer_set_last(
                zext_instance_keyer_loan_mut(&mut without),
                0,
                b"x".as_ptr(),
                1
            ),
            Z_EINVAL,
            "a keyer that keeps no last values"
        );
        assert_eq!(last(&without, 0, 4).0, Z_EINVAL);
        drop_keyer(without);
    }
}

#[cfg(feature = "event-ring")]
#[test]
fn a_report_of_drops_is_an_event_of_the_nodes_log() {
    let _program = crate::programs::admit();
    use wz_capi_pico::event_log::*;
    unsafe {
        // The log is the process's instruments', which the first object opens.
        let mut first: wz_capi_pico::z_owned_config_t = std::mem::zeroed();
        assert_eq!(wz_capi_pico::z_config_default(&mut first), Z_OK);
        wz_capi_pico::z_config_drop(wz_capi_pico::z_config_move(&mut first));
        let k = keyer(SCHEMA_SET, DESCRIPTION, None).expect("made");
        // A tilt in no list, reported at once as the first drop.
        let key = index(&k, &reading(12, 9, b""), 0);
        assert!(key.reported);
        let mut cursor = 0u64;
        let mut found = false;
        for _ in 0..4096 {
            let mut event = zext_event_t::default();
            let mut args = [0u64; 4];
            assert_eq!(
                zext_event_read(&mut cursor, &mut event, args.as_mut_ptr(), args.len()),
                Z_OK
            );
            if event.kind == ZEXT_EVENT_EMPTY {
                break;
            }
            if event.kind == ZEXT_EVENT_RECORD
                && event.source == ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED
                && args[..3] == [ZEXT_EVENT_INSTANCE_KEY_NOT_LISTED, 1, 1]
            {
                assert_eq!(event.level, ZEXT_EVENT_LEVEL_LIBRARY);
                assert_eq!(event.arg_count, 3);
                found = true;
            }
        }
        assert!(found, "the report is in the log");
        drop_keyer(k);
    }
}

/// The end-to-end doors, with a profile whose message cell names a sender so a receiver can be
/// keyed by sender: a two-byte CRC first, the length, the cell and a one-byte counter last.
#[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
mod streams {
    use super::*;
    use wz_capi_pico::e2e_receiver::*;
    use wz_capi_pico::e2e_sender::*;
    use wz_capi_pico::e2e_verdict::*;

    const PROFILE: &str = r#"{
      "name": "door-keyed",
      "fields": [
        {"name": "crc", "bytes": 2},
        {"name": "length", "bytes": 2},
        {"name": "cell", "bytes": 2, "split": [{"name": "sender", "lsb": 0, "width": 16}]},
        {"name": "counter", "bytes": 1}
      ],
      "crc": {"field": "crc", "width": 16, "poly": "0x8BB7", "init": "0x0000",
              "refin": false, "refout": false, "xorout": "0x0000",
              "cover": ["length", "cell", "counter", "@payload"]},
      "length": {"field": "length", "counts": "frame"},
      "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 100},
      "cell": {"field": "cell", "sender": "sender"}
    }"#;

    const VALUES: &str = r#"{"cell": {"sender": 737}}"#;

    unsafe fn sender(streams: usize) -> zext_owned_e2e_sender_t {
        let mut options: zext_e2e_sender_options_t = std::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_e2e_sender_options_t>();
        zext_e2e_sender_options_default(&mut options);
        options.streams = streams;
        let profile = CString::new(PROFILE).unwrap();
        let values = CString::new(VALUES).unwrap();
        let mut this: zext_owned_e2e_sender_t = std::mem::zeroed();
        let rc = zext_e2e_sender_new(
            &mut this,
            profile.as_ptr(),
            values.as_ptr(),
            &options,
            std::ptr::null_mut(),
        );
        assert_eq!(rc, Z_OK);
        this
    }

    unsafe fn receiver(
        options: &zext_e2e_receiver_options_t,
    ) -> Result<zext_owned_e2e_receiver_t, ZResult> {
        let profile = CString::new(PROFILE).unwrap();
        let mut this: zext_owned_e2e_receiver_t = std::mem::zeroed();
        let rc = zext_e2e_receiver_new(
            &mut this,
            profile.as_ptr(),
            std::ptr::null(),
            options,
            std::ptr::null_mut(),
        );
        if rc == Z_OK {
            Ok(this)
        } else {
            Err(rc)
        }
    }

    fn indexed(streams: usize) -> zext_e2e_receiver_options_t {
        let mut options: zext_e2e_receiver_options_t = unsafe { std::mem::zeroed() };
        options.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
        unsafe { zext_e2e_receiver_options_default(&mut options) };
        options.streams = streams;
        options
    }

    /// Protect `payload` on the stream of its instance: the code, the frame and the key.
    unsafe fn protect(
        k: &zext_owned_instance_keyer_t,
        tx: &zext_owned_e2e_sender_t,
        payload: &[u8],
    ) -> (ZResult, Vec<u8>, u64, zext_instance_key_t) {
        let mut out = vec![0u8; 64];
        let mut written = usize::MAX;
        let mut counter = u64::MAX;
        let mut key = zext_instance_key_t::default();
        let rc = zext_instance_keyer_protect(
            zext_instance_keyer_loan(k),
            zext_e2e_sender_loan(tx),
            payload.as_ptr(),
            payload.len(),
            0,
            out.as_mut_ptr(),
            out.len(),
            &mut written,
            &mut counter,
            &mut key,
        );
        out.truncate(if rc == Z_OK { written } else { 0 });
        (rc, out, counter, key)
    }

    unsafe fn judge(
        k: &zext_owned_instance_keyer_t,
        rx: &zext_owned_e2e_receiver_t,
        frame: &[u8],
        now: u64,
    ) -> (ZResult, zext_instance_key_t, zext_e2e_verdict_t) {
        let mut key = zext_instance_key_t::default();
        let mut verdict = zext_e2e_verdict_t::default();
        let rc = zext_instance_keyer_judge(
            zext_instance_keyer_loan(k),
            zext_e2e_receiver_loan(rx),
            frame.as_ptr(),
            frame.len(),
            now,
            &mut key,
            &mut verdict,
        );
        (rc, key, verdict)
    }

    #[test]
    fn the_receiver_judges_two_instances_apart_through_the_stream_number() {
        let _program = crate::programs::admit();
        unsafe {
            let tx_keyer = keyer(SCHEMA_SET, DESCRIPTION, None).expect("made");
            let rx_keyer = keyer(SCHEMA_SET, DESCRIPTION, None).expect("made");
            let mut tx = sender(6);
            let mut rx = receiver(&indexed(6)).expect("made");
            let first = reading(12, -3, b"a");
            let other = reading(30, 5, b"b");
            let mut frames = Vec::new();
            for payload in [&first, &other, &first, &other] {
                let (rc, frame, _, key) = protect(&tx_keyer, &tx, payload);
                assert_eq!(rc, Z_OK);
                frames.push((frame, key.instance));
            }
            assert_eq!(frames[0].1, 0);
            assert_eq!(frames[1].1, 3);
            // Each instance's counter starts at 0: judged in one stream, the second instance's
            // first frame would repeat the first's.
            let want = [ZEXT_E2E_FIRST, ZEXT_E2E_FIRST, ZEXT_E2E_OK, ZEXT_E2E_OK];
            for (i, ((frame, instance), status)) in frames.iter().zip(want).enumerate() {
                let (rc, key, verdict) = judge(&rx_keyer, &rx, frame, i as u64);
                assert_eq!(rc, Z_OK);
                assert_eq!(
                    (key.status, key.instance),
                    (ZEXT_INSTANCE_KEY_INDEXED, *instance)
                );
                assert_eq!(verdict.status, status, "frame {i}");
                assert_eq!(verdict.has & ZEXT_E2E_HAS_STREAM, ZEXT_E2E_HAS_STREAM);
                assert_eq!(verdict.stream, *instance);
            }

            // A payload of no instance is refused by the protecting door and builds nothing;
            // sent anyway on a stream of the sender's own choosing, the judging door drops it
            // and the receiver does not see it.
            let stray = reading(12, 9, b"c");
            let (rc, frame, _, key) = protect(&tx_keyer, &tx, &stray);
            assert_eq!((rc, frame.len()), (Z_EINVAL, 0));
            assert_eq!((key.status, key.field), (ZEXT_INSTANCE_KEY_NOT_LISTED, 1));
            let mut out = vec![0u8; 64];
            let mut written = 0usize;
            assert_eq!(
                zext_e2e_sender_protect(
                    zext_e2e_sender_loan(&tx),
                    0,
                    stray.as_ptr(),
                    stray.len(),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut written,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            out.truncate(written);
            let (rc, key, verdict) = judge(&rx_keyer, &rx, &out, 10);
            assert_eq!(rc, Z_OK);
            assert_eq!(key.status, ZEXT_INSTANCE_KEY_NOT_LISTED);
            assert_eq!(
                verdict,
                zext_e2e_verdict_t::default(),
                "a dropped frame is not judged"
            );
            // The next frame of the first instance is still the next one.
            let (_, next, _, _) = protect(&tx_keyer, &tx, &first);
            let (_, _, verdict) = judge(&rx_keyer, &rx, &next, 11);
            assert_eq!(verdict.status, ZEXT_E2E_OK);

            let mut narrow = receiver(&indexed(2)).expect("made");
            let (rc, _, _) = judge(&rx_keyer, &narrow, &next, 12);
            assert_eq!(
                rc, Z_ERR_CONFIG_INVALID_VALUE,
                "fewer streams than instances"
            );

            zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut narrow));
            zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
            zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
            drop_keyer(tx_keyer);
            drop_keyer(rx_keyer);
        }
    }

    #[cfg(feature = "e2e-sender-demux")]
    #[test]
    fn a_receiver_kept_per_sender_is_refused_by_the_judging_door() {
        let _program = crate::programs::admit();
        unsafe {
            let k = keyer(SCHEMA_SET, DESCRIPTION, None).expect("made");
            let mut tx = sender(6);
            let (_, frame, _, _) = protect(&k, &tx, &reading(44, 5, b""));
            let mut options = indexed(6);
            options.keying = ZEXT_E2E_KEYING_SENDERS_ARRIVAL;
            let mut rx = receiver(&options).expect("made");
            let (rc, key, verdict) = judge(&k, &rx, &frame, 0);
            assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
            assert_eq!(key, zext_instance_key_t::default());
            assert_eq!(verdict, zext_e2e_verdict_t::default());
            let mut counts = zext_instance_keyer_counts_t::default();
            assert_eq!(
                zext_instance_keyer_get_counts(zext_instance_keyer_loan(&k), &mut counts),
                Z_OK
            );
            assert_eq!(
                (counts.undecodable, counts.absent, counts.not_listed),
                (0, 0, 0),
                "a refusal counts nothing"
            );
            zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
            zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
            drop_keyer(k);
        }
    }
}

// The text door, in a build that links the text reader: a keyer over the file the descriptor set
// was compiled from, which makes the same instances, and the refusals of its text.
#[cfg(feature = "proto-text")]
#[test]
fn a_keyer_made_from_the_schemas_text_is_the_compiled_ones() {
    let _program = crate::programs::admit();
    unsafe {
        let k = keyer_text(SCHEMA, DESCRIPTION).expect("made");
        let mut instances = 0usize;
        assert_eq!(
            zext_instance_keyer_get_instances(zext_instance_keyer_loan(&k), &mut instances),
            Z_OK
        );
        assert_eq!(instances, 6);
        let key = index(&k, &reading(44, 5, b""), 0);
        assert_eq!((key.status, key.instance), (ZEXT_INSTANCE_KEY_INDEXED, 5));
        drop_keyer(k);

        let (rc, reason) = keyer_text("message {", DESCRIPTION).unwrap_err();
        assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
        assert!(reason.starts_with("schema"), "{reason}");

        let mut this: zext_owned_instance_keyer_t = std::mem::zeroed();
        let description = CString::new(DESCRIPTION).unwrap();
        assert_eq!(
            zext_instance_keyer_new_in(
                &mut this,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
                1,
                description.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut()
            ),
            Z_ERR_NULL,
            "a null file list with a count"
        );
        let bad = [0xFFu8, 0];
        let name = CString::new("door.proto").unwrap();
        let files = [zext_proto_file_t {
            name: name.as_ptr(),
            text: bad.as_ptr().cast(),
        }];
        assert_eq!(
            zext_instance_keyer_new_in(
                &mut this,
                std::ptr::null_mut(),
                0,
                files.as_ptr(),
                1,
                description.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut()
            ),
            Z_EINVAL,
            "a file that is not UTF-8"
        );
        assert!(!zext_internal_instance_keyer_check(&this));
    }
}

/// The words a keyer is refused in through the door, whole. Turned red by a word of one changed.
#[test]
fn a_keyers_refusals_are_said_in_these_words() {
    let _program = crate::programs::admit();
    unsafe {
        let said = vec![
            keyer(&[0xFF, 0xFE], DESCRIPTION, None).unwrap_err().1,
            keyer(&SCHEMA_SET[..SCHEMA_SET.len() - 1], DESCRIPTION, None)
                .unwrap_err()
                .1,
            keyer(
                SCHEMA_SET,
                r#"{"message": "syn.door.Nothing", "fields": []}"#,
                None,
            )
            .unwrap_err()
            .1,
            keyer(
                SCHEMA_SET,
                r#"{"message": "syn.door.Reading", "fields": [{"path": "body", "values": [1]}]}"#,
                None,
            )
            .unwrap_err()
            .1,
        ];
        assert_eq!(said, DOOR_WORDS);
    }
}

/// What `a_keyers_refusals_are_said_in_these_words` holds each refusal to, in its order.
const DOOR_WORDS: &[&str] = &[
    "schema: the bytes are not a FileDescriptorSet: byte 0: the bytes end inside a tag",
    "schema: the bytes are not a FileDescriptorSet: byte 1: a length of 112 byte(s) runs past the end of the message (111 left)",
    "description: /message: no declared schema file defines the message `syn.door.Nothing` (the name is the full name, package included)",
    "description: /fields/0/path: `body` is a bytes: a key field is an integer, an enumeration or a string",
];

/// The last values lie wherever the program's storage starts, and the storage is the program's again
/// from the keyer's drop. Turned red by a keyer that reads its storage after its drop or writes past
/// it, or one that takes a byte fewer than it said.
#[test]
fn a_keyers_last_values_start_anywhere_and_are_free_after_its_drop() {
    let _program = crate::programs::admit();
    let lay = |at, len| {
        // SAFETY: the keyer is dropped before this answers.
        unsafe {
            let mut k = match keyer(SCHEMA_SET, DESCRIPTION, Some(((at, len), 4))) {
                Ok(k) => k,
                Err((rc, reason)) => {
                    assert_eq!(reason, "", "the code says it");
                    return rc;
                }
            };
            for instance in 0..6 {
                let loan = zext_instance_keyer_loan_mut(&mut k);
                let set = zext_instance_keyer_set_last(loan, instance, b"last".as_ptr(), 4);
                assert_eq!(set, Z_OK);
                assert_eq!(last(&k, instance, 4), (Z_OK, b"last".to_vec()));
            }
            drop_keyer(k);
        }
        Z_OK
    };
    // SAFETY: nothing lies in the storage once `lay` answered.
    unsafe { lies_in_what_it_was_told(six_of_four, lay) };
}

/// A keyer's storage is each instance's room and nothing for one that keeps no last values. Turned
/// red by a size of a count left out, or one past the address space taken for a size.
#[test]
fn a_keyers_storage_is_the_room_of_each_instance() {
    let _program = crate::programs::admit();
    let told = |instances, options: *const zext_instance_keyer_options_t| {
        let mut size = 7;
        // SAFETY: the options are null or a local, and so is `size`.
        let answer = unsafe { zext_instance_keyer_storage_size(instances, options, &mut size) };
        (answer, size)
    };
    assert_eq!(told(6, &keeping(4)), (Z_OK, 24));
    assert_eq!(told(6, &keeping(0)), (Z_OK, 0));
    assert_eq!(told(6, std::ptr::null()), (Z_OK, 0));
    assert_eq!(told(0, &keeping(4)), (Z_EINVAL, 0));
    for (instances, room) in [(usize::MAX, 2), (2, isize::MAX as usize)] {
        assert_eq!(
            told(instances, &keeping(room)),
            (Z_ERR_SYSTEM_OUT_OF_MEMORY, 0)
        );
    }
    // SAFETY: no out is named.
    let none =
        unsafe { zext_instance_keyer_storage_size(6, std::ptr::null(), std::ptr::null_mut()) };
    assert_eq!(none, Z_ERR_NULL);
}
