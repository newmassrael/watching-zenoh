// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that make an object for the program on the heap, met by a full heap: each answers
//! `_Z_ERR_SYSTEM_OUT_OF_MEMORY` as zenoh-pico answers its failed `malloc` (a door with no result
//! leaves its output null) and the program goes on, where a box made by `Box::new` would end it.
//! Each door is called once with the heap giving first, so a pool it reserves on its first call is
//! reserved, and then with every allocation of the thread refused ([`crate::test_heap::refused`]).

use core::ffi::{c_char, c_void, CStr};
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::bytes::{
    z_internal_slice_check, z_internal_string_check, z_slice_copy_from_buf, z_slice_drop,
    z_slice_empty, z_slice_move, z_string_copy_from_str, z_string_data, z_string_drop,
    z_string_empty, z_string_from_str, z_string_loan, z_string_move,
};
use crate::encoding::z_encoding_to_string;
use crate::handlers::{_z_fifo_mt_t, _z_rc_decrease_strong, _z_rc_init};
use crate::keyexpr::{
    z_internal_keyexpr_check, z_keyexpr_clone, z_keyexpr_drop, z_keyexpr_from_substr,
    z_keyexpr_loan, z_keyexpr_move,
};
use crate::result::{Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};
use crate::serde::{
    z_bytes_writer_drop, z_bytes_writer_empty, z_bytes_writer_move, z_internal_bytes_writer_check,
    ze_internal_serializer_check, ze_serializer_drop, ze_serializer_empty, ze_serializer_move,
};
use crate::test_heap::{each_refused, refused, refused_at};

/// How many times [`count_release`] ran.
static RELEASED: AtomicUsize = AtomicUsize::new(0);

/// A deleter that counts its runs and frees nothing: the bytes are the test's own.
unsafe extern "C" fn count_release(_value: *mut c_void, _context: *mut c_void) {
    RELEASED.fetch_add(1, Ordering::SeqCst);
}

/// A string and a slice lie in the words of the program's own struct and their bytes in the payload
/// arena, so a full heap does not refuse them: each door answers `Z_OK` with every
/// allocation refused, the struct a value of the bytes given, and a string that describes the
/// caller's bytes hands them back to the caller's deleter once, at its drop. Turned red by a string
/// or a slice whose state is boxed on the heap, which the full heap answers with
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and a null struct.
#[test]
fn a_full_heap_does_not_refuse_the_string_and_slice_doors() {
    let text = c"demo/text";
    // SAFETY: each output is the test's own, and each pointer handed is a live text or buffer.
    unsafe {
        let mut string = crate::abi::z_owned_string_t::null_value();
        assert_eq!(z_string_copy_from_str(&mut string, text.as_ptr()), Z_OK);
        z_string_drop(z_string_move(&mut string));
        let copied = refused(|| z_string_copy_from_str(&mut string, text.as_ptr()));
        assert_eq!(copied, Z_OK);
        assert_eq!(
            CStr::from_ptr(z_string_data(z_string_loan(&string))),
            text,
            "a string is made"
        );
        z_string_drop(z_string_move(&mut string));
        refused(|| z_string_empty(&mut string));
        assert!(z_internal_string_check(&string), "an empty string is made");
        z_string_drop(z_string_move(&mut string));
        let mut owned = *b"demo/owned\0";
        let before = RELEASED.load(Ordering::SeqCst);
        let adopted = refused(|| {
            z_string_from_str(
                &mut string,
                owned.as_mut_ptr().cast::<c_char>(),
                Some(count_release),
                core::ptr::null_mut(),
            )
        });
        assert_eq!(adopted, Z_OK);
        assert_eq!(
            z_string_data(z_string_loan(&string)),
            owned.as_ptr().cast::<c_char>(),
            "the string describes the caller's bytes"
        );
        assert_eq!(
            RELEASED.load(Ordering::SeqCst),
            before,
            "nothing handed back yet"
        );
        z_string_drop(z_string_move(&mut string));
        assert_eq!(
            RELEASED.load(Ordering::SeqCst),
            before + 1,
            "the caller's bytes handed back once, at the drop"
        );
        let mut slice = crate::abi::z_owned_slice_t::null_value();
        let bytes = *b"\x01\x02\x03";
        assert_eq!(
            z_slice_copy_from_buf(&mut slice, bytes.as_ptr(), bytes.len()),
            Z_OK
        );
        z_slice_drop(z_slice_move(&mut slice));
        let sliced = refused(|| z_slice_copy_from_buf(&mut slice, bytes.as_ptr(), bytes.len()));
        assert_eq!(sliced, Z_OK);
        assert!(z_internal_slice_check(&slice), "a slice is made");
        z_slice_drop(z_slice_move(&mut slice));
        refused(|| z_slice_empty(&mut slice));
        assert!(z_internal_slice_check(&slice), "an empty slice is made");
        z_slice_drop(z_slice_move(&mut slice));
    }
}

/// A writer and a serializer lie in the words of the program's own struct, so a full heap does
/// not refuse them: each door answers `Z_OK` with every allocation refused, the struct a writer.
/// Turned red by either boxed with `Box::new`, which the full heap answers with
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY` and a null struct.
#[test]
fn a_full_heap_is_answered_by_the_writer_doors() {
    // SAFETY: each output is the test's own.
    unsafe {
        let mut writer = crate::serde::z_owned_bytes_writer_t::null_value();
        let wrote = refused(|| z_bytes_writer_empty(&mut writer));
        assert_eq!(wrote, Z_OK);
        assert!(z_internal_bytes_writer_check(&writer), "a writer is made");
        z_bytes_writer_drop(z_bytes_writer_move(&mut writer));
        let mut serializer = crate::serde::ze_owned_serializer_t::null_value();
        let serialized = refused(|| ze_serializer_empty(&mut serializer));
        assert_eq!(serialized, Z_OK);
        assert!(
            ze_internal_serializer_check(&serializer),
            "a serializer is made"
        );
        ze_serializer_drop(ze_serializer_move(&mut serializer));
    }
}

/// A key the heap has no room for, made from a text or copied from a key, is refused and left
/// null. Turned red by a key's text or its box made with `Box::new`.
#[test]
fn a_full_heap_is_answered_by_the_keyexpr_doors() {
    let text = "demo/refused/key";
    // SAFETY: each output is the test's own, and the text is `text.len()` readable bytes.
    unsafe {
        let mut key = crate::abi::z_owned_keyexpr_t::null_value();
        let made =
            refused(|| z_keyexpr_from_substr(&mut key, text.as_ptr().cast::<c_char>(), text.len()));
        assert_eq!(made, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(!z_internal_keyexpr_check(&key));
        assert_eq!(
            z_keyexpr_from_substr(&mut key, text.as_ptr().cast::<c_char>(), text.len()),
            Z_OK
        );
        let mut copy = crate::abi::z_owned_keyexpr_t::null_value();
        let copied = refused(|| z_keyexpr_clone(&mut copy, z_keyexpr_loan(&key)));
        assert_eq!(copied, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(!z_internal_keyexpr_check(&copy));
        let refusals = each_refused(|given| {
            let answer = refused_at(given, || z_keyexpr_clone(&mut copy, z_keyexpr_loan(&key)));
            z_keyexpr_drop(z_keyexpr_move(&mut copy));
            answer
        });
        assert!(refusals > 0, "CONTROL: a copy asks the heap");
        z_keyexpr_drop(z_keyexpr_move(&mut key));
    }
}

/// A counter and a channel the heap has no room for are refused. Turned red by either boxed with
/// `Box::new`.
#[test]
fn a_full_heap_is_answered_by_the_handler_doors() {
    // SAFETY: the counter's place and the collection's bytes are the test's own; the counter made
    // is let go of by its one strong count.
    unsafe {
        let mut counter: *mut c_void = core::ptr::null_mut();
        assert_eq!(
            refused(|| _z_rc_init(&mut counter)),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert!(counter.is_null());
        assert_eq!(_z_rc_init(&mut counter), Z_OK);
        assert!(_z_rc_decrease_strong(&mut counter));
        let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::zeroed();
        let installed = refused(|| crate::handlers::_z_fifo_mt_init(fifo.as_mut_ptr(), 4));
        assert_eq!(installed, Z_ERR_SYSTEM_OUT_OF_MEMORY);
    }
}

/// An encoding rendered as a string takes nothing of the heap: rendered once with room, it is
/// rendered again with every allocation refused. Turned red by the rendering made with the encoding module's
/// `parts_to_bytes`, which ends the process on the refusal, or by a string boxed on the heap.
#[test]
fn a_full_heap_does_not_refuse_the_encoding_to_string_door() {
    // SAFETY: the string is the test's own, and the default encoding a constant.
    unsafe {
        let mut string = crate::abi::z_owned_string_t::null_value();
        let encoding = crate::encoding::z_encoding_loan_default();
        assert_eq!(z_encoding_to_string(encoding, &mut string), Z_OK);
        assert!(z_internal_string_check(&string));
        z_string_drop(z_string_move(&mut string));
        let rendered = refused(|| z_encoding_to_string(encoding, &mut string));
        assert_eq!(rendered, Z_OK);
        assert!(z_internal_string_check(&string));
        z_string_drop(z_string_move(&mut string));
    }
}

/// The doors of the additional features, which read a document the program wrote or keep a state of
/// their own on the heap.
#[cfg(all(
    not(wz_additional_apart),
    any(
        feature = "e2e-sender",
        feature = "e2e-receiver",
        feature = "e2e-supervision"
    )
))]
mod additional {
    use super::*;

    /// A split identifier with a constant over it, a message cell whose sender part is derived from
    /// the node's address, and every rule a judge has: synthetic.
    #[cfg(any(feature = "e2e-sender", feature = "e2e-receiver"))]
    const PROFILE: &CStr = cr#"{
      "name": "refused",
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
    #[cfg(any(feature = "e2e-sender", feature = "e2e-receiver"))]
    const VALUES: &CStr =
        cr#"{"ident": {"app": 801, "msg": 99}, "cell": {"kind": 5}, "@address": 202052148}"#;

    /// Documents each refused for a rule of its own, with the reason told where there is room: a text
    /// that is no document, a field with no width, and a rule that names a field the profile has not.
    #[cfg(any(feature = "e2e-sender", feature = "e2e-receiver"))]
    const REFUSED: [&CStr; 3] = [
        c"{\"name\": ",
        cr#"{"name": "refused", "fields": [{"name": "length"}]}"#,
        cr#"{"name": "refused", "fields": [{"name": "crc", "bytes": 2}],
             "crc": {"field": "nowhere", "width": 16, "poly": 1, "init": 0, "refin": false,
                     "refout": false, "xorout": 0, "cover": ["@payload"]}}"#,
    ];

    /// The codes a door answers a refused document with: that the heap has no room, with no reason,
    /// for each allocation refused alone, and that the document is refused, with the reason, where
    /// every one was given.
    #[cfg(any(feature = "e2e-sender", feature = "e2e-receiver"))]
    fn each_refused_of_a_refused_document(
        door: impl Fn(&CStr, *mut crate::abi::z_owned_string_t) -> crate::result::ZResult,
    ) {
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
        for document in REFUSED {
            let mut given = 0;
            loop {
                let mut reason = crate::abi::z_owned_string_t::null_value();
                let (code, reached) = refused_at(given, || door(document, &mut reason));
                // SAFETY: the slot is this frame's, a string or null.
                let told = unsafe {
                    let told = z_internal_string_check(&reason);
                    z_string_drop(z_string_move(&mut reason));
                    told
                };
                let answered = if reached {
                    (Z_ERR_SYSTEM_OUT_OF_MEMORY, false)
                } else {
                    (Z_ERR_CONFIG_INVALID_VALUE, true)
                };
                assert_eq!((code, told), answered, "allocation {given} of {document:?}");
                if !reached {
                    break;
                }
                given += 1;
            }
            assert!(given > 0, "CONTROL: {document:?} is read into the heap");
        }
    }

    /// A sender is refused each allocation of its making, and of the reason it is refused for, by the
    /// code of a full heap; the frame a sender keeps to answer an unchanged payload from is not
    /// owed, so a frame the heap has no room to keep is protected all the same and the next is the
    /// frame it would be. Turned red by an allocation that ends the program when it is refused.
    #[cfg(feature = "e2e-sender")]
    #[test]
    fn a_full_heap_is_answered_by_the_senders_doors() {
        use crate::e2e_sender::*;
        let options = zext_e2e_sender_options_t {
            streams: 2,
            crc_cache: true,
            ..zext_e2e_sender_options_t::default()
        };
        let null = core::ptr::null_mut();
        // SAFETY: every pointer is null, a C string or a local of this frame, and each sender made
        // is dropped here.
        unsafe {
            let make = |this: &mut zext_owned_e2e_sender_t, given| {
                refused_at(given, || {
                    zext_e2e_sender_new(this, PROFILE.as_ptr(), VALUES.as_ptr(), &options, null)
                })
            };
            let made = each_refused(|given| {
                let mut this: zext_owned_e2e_sender_t = core::mem::zeroed();
                let answer = make(&mut this, given);
                assert_eq!(zext_internal_e2e_sender_check(&this), answer.0 == Z_OK);
                zext_e2e_sender_drop(zext_e2e_sender_move(&mut this));
                answer
            });
            assert!(made > 0, "CONTROL: a sender is made on the heap");
            each_refused_of_a_refused_document(|document, reason| {
                let mut this: zext_owned_e2e_sender_t = core::mem::zeroed();
                zext_e2e_sender_new(
                    &mut this,
                    document.as_ptr(),
                    VALUES.as_ptr(),
                    &options,
                    reason,
                )
            });
            each_refused_of_a_refused_document(|document, reason| {
                let mut this: zext_owned_e2e_sender_t = core::mem::zeroed();
                zext_e2e_sender_new(
                    &mut this,
                    PROFILE.as_ptr(),
                    document.as_ptr(),
                    &options,
                    reason,
                )
            });

            let (mut full, mut roomy): (zext_owned_e2e_sender_t, zext_owned_e2e_sender_t) =
                (core::mem::zeroed(), core::mem::zeroed());
            assert_eq!(make(&mut full, usize::MAX), (Z_OK, false));
            assert_eq!(make(&mut roomy, usize::MAX), (Z_OK, false));
            // A longer payload than the frame kept takes a longer place, and the last is unchanged.
            for payload in [
                &b"first"[..],
                b"one longer than the first",
                b"one longer than the first",
            ] {
                let protect = |this: &zext_owned_e2e_sender_t| {
                    let (mut frame, mut written) = ([0u8; 64], 0);
                    let code = zext_e2e_sender_protect(
                        zext_e2e_sender_loan(this),
                        0,
                        payload.as_ptr(),
                        payload.len(),
                        frame.as_mut_ptr(),
                        frame.len(),
                        &mut written,
                        core::ptr::null_mut(),
                        null,
                    );
                    (code, written, frame)
                };
                let kept = protect(&roomy);
                assert_eq!(kept.0, Z_OK);
                assert_eq!(refused(|| protect(&full)), kept, "the same frame");
            }
            for this in [&mut full, &mut roomy] {
                zext_e2e_sender_drop(zext_e2e_sender_move(this));
            }
        }
    }

    /// A receiver, whichever way its streams are chosen, is refused each allocation of its making, and
    /// of the reason it is refused for, by the code of a full heap. Turned red by an allocation that
    /// ends the program when it is refused.
    #[cfg(feature = "e2e-receiver")]
    #[test]
    fn a_full_heap_is_answered_by_the_receivers_doors() {
        use crate::e2e_receiver::*;
        let null = core::ptr::null_mut();
        let senders = [0x0100_2277_u64, 0x0100_2377];
        let mut keyings = alloc::vec![(ZEXT_E2E_KEYING_INDEXED, 2, 0)];
        if cfg!(feature = "e2e-sender-demux") {
            keyings.push((ZEXT_E2E_KEYING_SENDERS_ARRIVAL, 2, 0));
            keyings.push((ZEXT_E2E_KEYING_SENDERS_BOUND, 2, senders.len()));
        }
        for (keying, streams, senders_len) in keyings {
            let options = zext_e2e_receiver_options_t {
                keying,
                streams,
                senders: senders.as_ptr(),
                senders_len,
                ..zext_e2e_receiver_options_t::default()
            };
            // SAFETY: every pointer is null, a C string or a local of this frame, and each receiver
            // made is dropped here.
            unsafe {
                let made = each_refused(|given| {
                    let mut this: zext_owned_e2e_receiver_t = core::mem::zeroed();
                    let answer = refused_at(given, || {
                        zext_e2e_receiver_new(
                            &mut this,
                            PROFILE.as_ptr(),
                            VALUES.as_ptr(),
                            &options,
                            null,
                        )
                    });
                    assert_eq!(zext_internal_e2e_receiver_check(&this), answer.0 == Z_OK);
                    zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut this));
                    answer
                });
                assert!(made > 0, "CONTROL: a receiver is made on the heap");
                each_refused_of_a_refused_document(|document, reason| {
                    let mut this: zext_owned_e2e_receiver_t = core::mem::zeroed();
                    zext_e2e_receiver_new(
                        &mut this,
                        document.as_ptr(),
                        VALUES.as_ptr(),
                        &options,
                        reason,
                    )
                });
            }
        }
    }

    /// A reception supervisor is refused each allocation of its making by the code of a full heap,
    /// and left null. Turned red by its state or its handle taken by an allocation that ends the
    /// program when it is refused.
    #[cfg(feature = "e2e-supervision")]
    #[test]
    fn a_full_heap_is_answered_by_the_supervisors_door() {
        use crate::stream_supervision::*;
        // SAFETY: the storage outlives each supervisor made over it, which is dropped here.
        unsafe {
            let mut slots: [zext_stream_slot_t; 1] = core::mem::zeroed();
            let mut values = [0u8; 8];
            let made = each_refused(|given| {
                let mut this: zext_owned_stream_supervisor_t = core::mem::zeroed();
                let answer = refused_at(given, || {
                    zext_stream_supervisor_new(
                        &mut this,
                        slots.as_mut_ptr(),
                        slots.len(),
                        values.as_mut_ptr(),
                        values.len(),
                        0,
                        core::ptr::null(),
                    )
                });
                assert_eq!(
                    zext_internal_stream_supervisor_check(&this),
                    answer.0 == Z_OK
                );
                zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut this));
                answer
            });
            assert!(made > 0, "CONTROL: a supervisor is made on the heap");
        }
    }
}
