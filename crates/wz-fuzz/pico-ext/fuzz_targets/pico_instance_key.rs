// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The instance keys of the pico C ABI (`zext_instance_keyer_*`): a keyer made from a schema's
//! `FileDescriptorSet` and a description the fuzzer writes, then handed payloads to index, last
//! values to set and read back, reports to flush, frames to judge in the stream of their instance
//! and payloads to protect on it, with an end-to-end receiver and sender of [`PROFILE`] that keep
//! a stream for each instance.
//!
//! Input: a byte of choices, the descriptor set behind its two-byte little-endian length, the
//! description (to a NUL), then the operations, each a unit behind its two-byte little-endian
//! length whose first byte chooses it:
//!
//! | op % 6 | operation |
//! |--------|-----------|
//! | 0      | the rest of the unit is a payload to index |
//! | 1      | the drops held since the last report are flushed |
//! | 2      | the rest is set as the last value of instance `op / 6` |
//! | 3      | the last value of instance `op / 6` is read into a buffer of the rest's first byte |
//! | 4      | the rest is a frame to judge |
//! | 5      | the rest after its first byte is a payload to protect, into a buffer short of the frame when that byte is odd |
//!
//! Instance numbers run one past the keyer's last. Bit 0 of the choices keeps last values, bits 1
//! to 3 choose the room each has (`ROOMS`); the clock moves by the operation's low bits.
//!
//! Held beside not crashing: each door answers a code its documentation states; a refused making
//! leaves the gravestone and a made one leaves no refusal; an indexed payload names an instance of
//! the keyer, a dropped one none; the last value of an instance is exactly what was last recorded
//! or set for it (a judged frame's payload, where the receiver passed the frame, and a protected
//! payload among them), a value longer than the room is refused and leaves the one before, and a
//! buffer too small is told the length; a judged frame's verdict is the receiver's for an instance
//! and zero for a drop, and its payload lies in the frame; a protected payload's frame fits the
//! buffer, a buffer short of it is refused with nothing counted, and a payload of no instance is
//! refused and counted; a report carries at least one drop, and the reports never carry
//! more drops than were made; the counts by reason are the drops made; a dropped keyer answers
//! like a null one and drops again without harm.

#![no_main]

use std::ffi::{CStr, CString};

use libfuzzer_sys::fuzz_target;
use wz_capi_pico::e2e_receiver::*;
use wz_capi_pico::e2e_sender::*;
use wz_capi_pico::e2e_verdict::*;
use wz_capi_pico::instance_key::*;
use wz_capi_pico::result::{
    ZEXT_ERR_NOT_FOUND, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK,
    Z_RES_CHANNEL_NODATA,
};
use wz_fuzz_pico_ext::{empty_string, stated, take_string, Reader};
use wz_host_test_support::fed_input::units;
use wz_host_test_support::program_storage::ProgramStorage;

/// The room each instance's last value has, chosen by bits 1 to 3 of the choices.
const ROOMS: [usize; 8] = [1, 2, 4, 8, 16, 32, 64, 128];

/// The end-to-end profile frames are judged and payloads protected by, and the values the sender
/// writes into its header: a two-byte CRC first, the length, a cell that names a sender and a
/// one-byte counter last, seven bytes of header. Synthetic, as the crate's own tests of these doors
/// write it (\`crates/wz-capi-pico/tests/it/files/instance_key_doors.rs\`).
const PROFILE: &CStr = cr#"{
  "name": "fuzz-keyed",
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
const VALUES: &CStr = cr#"{"cell": {"sender": 737}}"#;
/// The bytes of [`PROFILE`]'s header.
const HEADER: usize = 7;

/// The room past a payload a protected frame is written into: more than [`HEADER`].
const FRAME_ROOM: usize = 64;

/// What the target has done to the keyer, to hold its answers to.
struct Model {
    instances: usize,
    /// Each instance's last value, when last values are kept.
    last: Option<Vec<Option<Vec<u8>>>>,
    room: usize,
    /// The drops made, by reason: undecodable, absent, not listed.
    drops: [u64; 3],
    /// The drops the reports carried.
    reported: u64,
}

fuzz_target!(|data: &[u8]| {
    let mut r = Reader::new(data);
    let choices = r.u8();
    let set = r.sized();
    let description = r.c_field();
    let ops = r.rest();
    let keep = choices & 1 != 0;
    let room = ROOMS[usize::from((choices >> 1) & 7)];

    // The instances are known once a keyer is made, and the storage of the last values is sized
    // from them, so a keyer that keeps them is the second one made from the same text.
    let mut storage = ProgramStorage::holding(0, 0);
    let mut probe = new_keyer(set, &description, &storage, None);
    if !unsafe { zext_internal_instance_keyer_check(&probe) } {
        return;
    }
    let mut instances = usize::MAX;
    // SAFETY: `probe` is a live owned keyer; `instances` is writable.
    let rc = unsafe {
        zext_instance_keyer_get_instances(zext_instance_keyer_loan(&probe), &mut instances)
    };
    assert_eq!(
        rc, Z_OK,
        "instance_keyer_get_instances: a live keyer answered {rc}"
    );

    let mut keyer = if keep {
        drop_keyer(&mut probe);
        let mut options: zext_instance_keyer_options_t = unsafe { core::mem::zeroed() };
        options.struct_size = core::mem::size_of::<zext_instance_keyer_options_t>();
        // SAFETY: `options` is writable.
        unsafe { zext_instance_keyer_options_default(&mut options) };
        options.value_capacity = room;
        let mut size = 0;
        // SAFETY: both are this frame's.
        let sized = unsafe { zext_instance_keyer_storage_size(instances, &options, &mut size) };
        assert_eq!((sized, size), (Z_OK, instances * room));
        storage = ProgramStorage::holding(size, 1);
        let keyer = new_keyer(set, &description, &storage, Some(&options));
        assert!(
            unsafe { zext_internal_instance_keyer_check(&keyer) },
            "instance_keyer_new: a schema it made a keyer of is refused with room for each instance"
        );
        keyer
    } else {
        probe
    };

    let mut model = Model {
        instances,
        last: keep.then(|| vec![None; instances]),
        room,
        drops: [0; 3],
        reported: 0,
    };
    let (mut tx, mut rx) = ends(instances.max(1));
    let mut now_ms = 0u64;
    for unit in units(ops) {
        let Some((&op, rest)) = unit.split_first() else {
            continue;
        };
        now_ms += u64::from(op & 3) * 250;
        let instance = usize::from(op / 6) % (instances + 1);
        match op % 6 {
            0 => index(&keyer, &mut model, rest, now_ms),
            1 => flush(&keyer, &mut model, now_ms),
            2 => set_last(&mut keyer, &mut model, instance, rest),
            3 => last(
                &keyer,
                &model,
                instance,
                usize::from(rest.first().copied().unwrap_or(0)),
            ),
            4 => judge(&keyer, &rx, &mut model, rest, now_ms),
            _ => protect(&keyer, &tx, &mut model, rest, now_ms),
        }
    }
    drop_ends(&mut tx, &mut rx);

    let mut counts = zext_instance_keyer_counts_t {
        undecodable: u64::MAX,
        absent: u64::MAX,
        not_listed: u64::MAX,
        ..zext_instance_keyer_counts_t::default()
    };
    // SAFETY: `keyer` is a live owned keyer; `counts` is writable.
    let rc =
        unsafe { zext_instance_keyer_get_counts(zext_instance_keyer_loan(&keyer), &mut counts) };
    assert_eq!(
        rc, Z_OK,
        "instance_keyer_get_counts: a live keyer answered {rc}"
    );
    assert_eq!(
        [counts.undecodable, counts.absent, counts.not_listed],
        model.drops,
        "instance_keyer_get_counts: the counts are not the drops made"
    );
    assert!(
        model.reported <= model.drops.iter().sum::<u64>(),
        "the reports carried {} drops of {} made",
        model.reported,
        model.drops.iter().sum::<u64>()
    );

    drop_keyer(&mut keyer);
    let mut out = zext_instance_key_t::default();
    // SAFETY: `keyer` holds the gravestone; `out` is writable.
    let rc = unsafe {
        zext_instance_keyer_index(
            zext_instance_keyer_loan(&keyer),
            b"x".as_ptr(),
            1,
            now_ms,
            &mut out,
        )
    };
    assert_eq!(
        rc, Z_ERR_NULL,
        "instance_keyer_index: a dropped keyer answered {rc}"
    );
    // The program's storage outlives the keyer that wrote into it.
    drop(storage);
});

fn new_keyer(
    set: &[u8],
    description: &CString,
    storage: &ProgramStorage,
    options: Option<&zext_instance_keyer_options_t>,
) -> zext_owned_instance_keyer_t {
    let mut this: zext_owned_instance_keyer_t = unsafe { core::mem::zeroed() };
    let mut refusal = empty_string();
    let options = options.map_or(core::ptr::null(), |o| o as *const _);
    // SAFETY: every argument is valid for the call; the storage outlives the keyer.
    let rc = unsafe {
        zext_instance_keyer_from_descriptor_set_in(
            &mut this,
            storage.at(),
            storage.bytes(),
            set.as_ptr(),
            set.len(),
            description.as_ptr(),
            options,
            &mut refusal,
        )
    };
    let why = unsafe { take_string("instance_keyer_new", &mut refusal) };
    stated(
        "instance_keyer_new",
        rc,
        &[Z_OK, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE],
    );
    let holds = unsafe { zext_internal_instance_keyer_check(&this) };
    assert_eq!(
        holds,
        rc == Z_OK,
        "instance_keyer_new: {rc} and a keyer held: {holds}"
    );
    if rc == Z_OK {
        assert!(
            why.is_empty(),
            "instance_keyer_new: a made keyer left a refusal: {why}"
        );
    }
    if rc == Z_ERR_CONFIG_INVALID_VALUE {
        assert!(
            !why.is_empty(),
            "instance_keyer_new: refused with no reason"
        );
    }
    this
}

fn index(keyer: &zext_owned_instance_keyer_t, model: &mut Model, payload: &[u8], now_ms: u64) {
    let mut out = zext_instance_key_t::default();
    // SAFETY: \`keyer\` is a live owned keyer; \`payload\` is readable; \`out\` is writable.
    let rc = unsafe {
        zext_instance_keyer_index(
            zext_instance_keyer_loan(keyer),
            payload.as_ptr(),
            payload.len(),
            now_ms,
            &mut out,
        )
    };
    assert_eq!(rc, Z_OK, "instance_keyer_index: a live keyer answered {rc}");
    keyed("instance_keyer_index", model, &out, payload, true);
}

/// Hold the key a door wrote for \`payload\` and move the model as it says: an indexed payload
/// names an instance of the keyer and becomes its last value where the keyer keeps them, it fits
/// and \`intact\` (the receiver passed the frame it came in); a dropped one names none and is
/// counted, with the report it carries.
fn keyed(door: &str, model: &mut Model, out: &zext_instance_key_t, payload: &[u8], intact: bool) {
    // The door writes the flag as a byte: anything but 0 or 1 is no `bool` a C program can read.
    // SAFETY: `out.reported` is one byte of a live struct.
    let flag = unsafe { core::ptr::addr_of!(out.reported).cast::<u8>().read() };
    assert!(flag <= 1, "{door}: a report flag of {flag}");
    match out.status {
        ZEXT_INSTANCE_KEY_INDEXED => {
            assert!(
                out.instance < model.instances,
                "{door}: instance {} of {}",
                out.instance,
                model.instances
            );
            assert!(!out.reported, "{door}: an indexed payload carries a report");
            match &mut model.last {
                None => assert_eq!(
                    out.last, ZEXT_INSTANCE_KEY_LAST_NOT_KEPT,
                    "{door}: a last value kept by a keyer that keeps none"
                ),
                Some(last) => match out.last {
                    ZEXT_INSTANCE_KEY_LAST_RECORDED => {
                        assert!(
                            intact,
                            "{door}: the payload of a frame not passed was recorded"
                        );
                        assert!(
                            payload.len() <= model.room,
                            "{door}: a value of {} bytes recorded in a room of {}",
                            payload.len(),
                            model.room
                        );
                        last[out.instance] = Some(payload.to_vec());
                    }
                    ZEXT_INSTANCE_KEY_LAST_TOO_LONG => assert!(
                        payload.len() > model.room,
                        "{door}: a value of {} bytes refused from a room of {}",
                        payload.len(),
                        model.room
                    ),
                    ZEXT_INSTANCE_KEY_LAST_NOT_INTACT => {
                        assert!(!intact, "{door}: a passed payload said not intact")
                    }
                    other => panic!("{door}: an indexed payload's last value is {other}"),
                },
            }
        }
        ZEXT_INSTANCE_KEY_UNDECODABLE | ZEXT_INSTANCE_KEY_ABSENT | ZEXT_INSTANCE_KEY_NOT_LISTED => {
            model.drops[usize::from(out.status - 1)] += 1;
            assert_eq!(
                out.instance, 0,
                "{door}: a dropped payload names instance {}",
                out.instance
            );
            assert_eq!(
                out.last, ZEXT_INSTANCE_KEY_LAST_NOT_KEPT,
                "{door}: a dropped payload's last value is {}",
                out.last
            );
            if out.reported {
                assert!(out.dropped >= 1, "{door}: a report of no drop");
                model.reported += out.dropped;
            } else {
                assert_eq!(out.dropped, 0, "{door}: a drop count without a report");
            }
        }
        other => panic!("{door}: a status of no name: {other}"),
    }
}

/// An end-to-end sender and receiver of [\`PROFILE\`], each keeping \`streams\` streams.
fn ends(streams: usize) -> (zext_owned_e2e_sender_t, zext_owned_e2e_receiver_t) {
    let mut sender_options: zext_e2e_sender_options_t = unsafe { core::mem::zeroed() };
    sender_options.struct_size = core::mem::size_of::<zext_e2e_sender_options_t>();
    // SAFETY: \`sender_options\` is writable.
    unsafe { zext_e2e_sender_options_default(&mut sender_options) };
    sender_options.streams = streams;
    sender_options.rollover = ZEXT_E2E_ROLLOVER_WRAP;
    let mut tx: zext_owned_e2e_sender_t = unsafe { core::mem::zeroed() };
    let mut refusal = empty_string();
    // SAFETY: every argument is valid for the call.
    let rc = unsafe {
        zext_e2e_sender_new(
            &mut tx,
            PROFILE.as_ptr(),
            VALUES.as_ptr(),
            &sender_options,
            &mut refusal,
        )
    };
    let why = unsafe { take_string("e2e_sender_new", &mut refusal) };
    assert_eq!(
        rc, Z_OK,
        "e2e_sender_new of the target's own profile: {why}"
    );

    let mut receiver_options: zext_e2e_receiver_options_t = unsafe { core::mem::zeroed() };
    receiver_options.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
    // SAFETY: \`receiver_options\` is writable.
    unsafe { zext_e2e_receiver_options_default(&mut receiver_options) };
    receiver_options.streams = streams;
    let mut rx: zext_owned_e2e_receiver_t = unsafe { core::mem::zeroed() };
    let mut refusal = empty_string();
    // SAFETY: every argument is valid for the call.
    let rc = unsafe {
        zext_e2e_receiver_new(
            &mut rx,
            PROFILE.as_ptr(),
            core::ptr::null(),
            &receiver_options,
            &mut refusal,
        )
    };
    let why = unsafe { take_string("e2e_receiver_new", &mut refusal) };
    assert_eq!(
        rc, Z_OK,
        "e2e_receiver_new of the target's own profile: {why}"
    );
    (tx, rx)
}

fn drop_ends(tx: &mut zext_owned_e2e_sender_t, rx: &mut zext_owned_e2e_receiver_t) {
    // SAFETY: the owned sender and receiver \`ends\` made, each dropped once.
    unsafe {
        zext_e2e_sender_drop(zext_e2e_sender_move(tx));
        zext_e2e_receiver_drop(zext_e2e_receiver_move(rx));
    }
}

fn judge(
    keyer: &zext_owned_instance_keyer_t,
    rx: &zext_owned_e2e_receiver_t,
    model: &mut Model,
    frame: &[u8],
    now_ms: u64,
) {
    let mut out = zext_instance_key_t::default();
    let mut verdict = zext_e2e_verdict_t::default();
    // SAFETY: live keyer and receiver; \`frame\` is readable; the outs are writable.
    let rc = unsafe {
        zext_instance_keyer_judge(
            zext_instance_keyer_loan(keyer),
            zext_e2e_receiver_loan(rx),
            frame.as_ptr(),
            frame.len(),
            now_ms,
            &mut out,
            &mut verdict,
        )
    };
    stated("instance_keyer_judge", rc, &[Z_OK, Z_EINVAL]);
    if rc != Z_OK {
        return;
    }
    if out.status != ZEXT_INSTANCE_KEY_INDEXED {
        assert_eq!(
            verdict,
            zext_e2e_verdict_t::default(),
            "instance_keyer_judge: a dropped frame has a verdict"
        );
        keyed("instance_keyer_judge", model, &out, &[], false);
        return;
    }
    let end = verdict.payload_offset.checked_add(verdict.payload_len);
    assert!(
        end.is_some_and(|end| end <= frame.len()),
        "instance_keyer_judge: a payload of {} bytes at {} in a frame of {}",
        verdict.payload_len,
        verdict.payload_offset,
        frame.len()
    );
    assert!(
        frame.len() >= HEADER,
        "instance_keyer_judge: a frame shorter than its header has an instance"
    );
    // The value recorded is everything past the header, as the instance was read from it.
    let intact = verdict.status != ZEXT_E2E_INTEGRITY;
    keyed(
        "instance_keyer_judge",
        model,
        &out,
        &frame[HEADER..],
        intact,
    );
}

fn protect(
    keyer: &zext_owned_instance_keyer_t,
    tx: &zext_owned_e2e_sender_t,
    model: &mut Model,
    rest: &[u8],
    now_ms: u64,
) {
    let (tight, payload) = match rest.split_first() {
        Some((&choice, payload)) => (choice & 1 == 1, payload),
        None => (false, rest),
    };
    let capacity = if tight {
        payload.len()
    } else {
        payload.len() + FRAME_ROOM
    };
    let mut frame = vec![0u8; capacity];
    let mut written = usize::MAX;
    let mut counter = u64::MAX;
    let mut out = zext_instance_key_t::default();
    // SAFETY: live keyer and sender; \`payload\` is readable; \`frame\` is writable for \`capacity\`
    // bytes; the outs are writable.
    let rc = unsafe {
        zext_instance_keyer_protect(
            zext_instance_keyer_loan(keyer),
            zext_e2e_sender_loan(tx),
            payload.as_ptr(),
            payload.len(),
            now_ms,
            frame.as_mut_ptr(),
            capacity,
            &mut written,
            &mut counter,
            &mut out,
        )
    };
    stated(
        "instance_keyer_protect",
        rc,
        &[Z_OK, Z_EINVAL, Z_ERR_OVERFLOW],
    );
    match rc {
        Z_OK => {
            assert!(
                !tight,
                "instance_keyer_protect: a frame fit a buffer no longer than its payload"
            );
            assert!(
                written > payload.len() && written <= capacity,
                "instance_keyer_protect: a frame of {written} bytes for a payload of {} in {capacity}",
                payload.len()
            );
            assert_eq!(
                out.status, ZEXT_INSTANCE_KEY_INDEXED,
                "instance_keyer_protect: built a frame of no instance"
            );
            keyed("instance_keyer_protect", model, &out, payload, true);
        }
        Z_ERR_OVERFLOW => {
            assert!(tight, "instance_keyer_protect: a buffer of {FRAME_ROOM} bytes past the payload was too small");
            assert_eq!(
                written, 0,
                "instance_keyer_protect: refused and wrote a length"
            );
            assert_eq!(
                out,
                zext_instance_key_t::default(),
                "instance_keyer_protect: refused before judging and wrote a key"
            );
        }
        _ => {
            assert_eq!(
                written, 0,
                "instance_keyer_protect: refused and wrote a length"
            );
            // A payload of no instance is counted; a frame the sender refused leaves the key unsaid.
            if out != zext_instance_key_t::default() {
                assert_ne!(
                    out.status, ZEXT_INSTANCE_KEY_INDEXED,
                    "instance_keyer_protect: refused an indexed payload"
                );
                keyed("instance_keyer_protect", model, &out, payload, true);
            }
        }
    }
}

fn flush(keyer: &zext_owned_instance_keyer_t, model: &mut Model, now_ms: u64) {
    let mut out = zext_instance_key_t::default();
    // SAFETY: `keyer` is a live owned keyer; `out` is writable.
    let rc = unsafe {
        zext_instance_keyer_flush_report(zext_instance_keyer_loan(keyer), now_ms, &mut out)
    };
    stated("instance_keyer_flush", rc, &[Z_OK, ZEXT_ERR_NOT_FOUND]);
    if rc == ZEXT_ERR_NOT_FOUND {
        assert_eq!(
            out,
            zext_instance_key_t::default(),
            "no report due, and the out is written"
        );
        return;
    }
    assert!(out.reported, "a flushed report not marked as one");
    assert!(out.dropped >= 1, "a flushed report of no drop");
    assert!(
        matches!(
            out.status,
            ZEXT_INSTANCE_KEY_UNDECODABLE | ZEXT_INSTANCE_KEY_ABSENT | ZEXT_INSTANCE_KEY_NOT_LISTED
        ),
        "a report says no reason: {}",
        out.status
    );
    model.reported += out.dropped;
}

fn set_last(
    keyer: &mut zext_owned_instance_keyer_t,
    model: &mut Model,
    instance: usize,
    value: &[u8],
) {
    // SAFETY: `keyer` is a live owned keyer; `value` is readable.
    let rc = unsafe {
        zext_instance_keyer_set_last(
            zext_instance_keyer_loan_mut(keyer),
            instance,
            value.as_ptr(),
            value.len(),
        )
    };
    let Some(last) = &mut model.last else {
        assert_eq!(
            rc, Z_EINVAL,
            "instance_keyer_set_last: a keyer that keeps no last values answered {rc}"
        );
        return;
    };
    if instance >= model.instances {
        assert_eq!(
            rc, Z_EINVAL,
            "instance_keyer_set_last: instance {instance} of {} answered {rc}",
            model.instances
        );
    } else if value.len() > model.room {
        assert_eq!(
            rc,
            Z_ERR_OVERFLOW,
            "instance_keyer_set_last: {} bytes in a room of {} answered {rc}",
            value.len(),
            model.room
        );
    } else {
        assert_eq!(
            rc,
            Z_OK,
            "instance_keyer_set_last: {} bytes in a room of {} answered {rc}",
            value.len(),
            model.room
        );
        last[instance] = Some(value.to_vec());
    }
}

fn last(keyer: &zext_owned_instance_keyer_t, model: &Model, instance: usize, capacity: usize) {
    let mut out = vec![0u8; capacity];
    let mut len = usize::MAX;
    // SAFETY: `keyer` is a live owned keyer; `out` is writable for `capacity` bytes.
    let rc = unsafe {
        zext_instance_keyer_get_last(
            zext_instance_keyer_loan(keyer),
            instance,
            out.as_mut_ptr(),
            capacity,
            &mut len,
        )
    };
    stated(
        "instance_keyer_get_last",
        rc,
        &[Z_OK, Z_RES_CHANNEL_NODATA, Z_ERR_OVERFLOW, Z_EINVAL],
    );
    let Some(kept) = &model.last else {
        assert_eq!(
            rc, Z_EINVAL,
            "instance_keyer_get_last: a keyer that keeps no last values answered {rc}"
        );
        return;
    };
    if instance >= model.instances {
        assert_eq!(
            rc, Z_EINVAL,
            "instance_keyer_get_last: instance {instance} of {} answered {rc}",
            model.instances
        );
        return;
    }
    match &kept[instance] {
        None => {
            assert_eq!(
                rc, Z_RES_CHANNEL_NODATA,
                "instance_keyer_get_last: an instance with no value answered {rc}"
            );
            assert_eq!(
                len, 0,
                "instance_keyer_get_last: no value, and a length of {len}"
            );
        }
        Some(value) if value.len() > capacity => {
            assert_eq!(
                rc,
                Z_ERR_OVERFLOW,
                "instance_keyer_get_last: {} bytes into {capacity} answered {rc}",
                value.len()
            );
            assert_eq!(
                len,
                value.len(),
                "instance_keyer_get_last: a buffer too small is told {len}, not {}",
                value.len()
            );
        }
        Some(value) => {
            assert_eq!(
                rc,
                Z_OK,
                "instance_keyer_get_last: {} bytes into {capacity} answered {rc}",
                value.len()
            );
            assert_eq!(
                &out[..len],
                value.as_slice(),
                "instance_keyer_get_last: not the value last recorded or set"
            );
        }
    }
}

fn drop_keyer(keyer: &mut zext_owned_instance_keyer_t) {
    // SAFETY: an owned keyer slot, dropped twice; the second is a documented no-op.
    unsafe {
        zext_instance_keyer_drop(zext_instance_keyer_move(keyer));
        assert!(
            !zext_internal_instance_keyer_check(keyer),
            "a dropped keyer is still held"
        );
        zext_instance_keyer_drop(zext_instance_keyer_move(keyer));
    }
}
