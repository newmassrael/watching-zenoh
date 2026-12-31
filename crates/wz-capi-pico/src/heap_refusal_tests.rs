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
        feature = "e2e-supervision",
        feature = "message-catalog",
        feature = "instance-key"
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
        for document in REFUSED {
            each_refused_of_a_refusal(&document, |reason| door(document, reason));
        }
    }

    /// The codes `door` answers what it refuses with, told as `what`, as
    /// [`each_refused_of_a_refused_document`]'s.
    #[cfg(any(
        feature = "e2e-sender",
        feature = "e2e-receiver",
        feature = "message-catalog",
        feature = "instance-key"
    ))]
    fn each_refused_of_a_refusal(
        what: &dyn core::fmt::Debug,
        door: impl Fn(*mut crate::abi::z_owned_string_t) -> crate::result::ZResult,
    ) {
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
        let mut given = 0;
        loop {
            let mut reason = crate::abi::z_owned_string_t::null_value();
            let (code, reached) = refused_at(given, || door(&mut reason));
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
            assert_eq!((code, told), answered, "allocation {given} of {what:?}");
            if !reached {
                break;
            }
            given += 1;
        }
        assert!(given > 0, "CONTROL: {what:?} is read into the heap");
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
        use wz_host_test_support::program_storage::ProgramStorage;
        // SAFETY: the storage outlives each supervisor made over it, which is dropped here.
        unsafe {
            let mut len = 0;
            assert_eq!(zext_stream_supervisor_storage_size(1, 8, &mut len), Z_OK);
            let storage = ProgramStorage::holding(len, 1);
            let made = each_refused(|given| {
                let mut this: zext_owned_stream_supervisor_t = core::mem::zeroed();
                let answer = refused_at(given, || {
                    zext_stream_supervisor_new_in(
                        &mut this,
                        storage.at(),
                        storage.bytes(),
                        1,
                        8,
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

    /// The catalog a program can start from: two nodes, one message protected and supervised, one
    /// with a replay depth and a segment profile.
    #[cfg(feature = "message-catalog")]
    const CATALOG: &str = include_str!("../../wz-app-frame/catalog/synthetic.json5");

    #[cfg(any(feature = "message-catalog", feature = "instance-key"))]
    fn c_text(text: &str) -> alloc::ffi::CString {
        alloc::ffi::CString::new(text).expect("no NUL")
    }

    /// The catalog of `text`, made with every allocation given.
    #[cfg(any(
        feature = "message-payload",
        all(
            feature = "message-catalog",
            feature = "e2e-sender",
            feature = "e2e-receiver",
            feature = "e2e-supervision"
        )
    ))]
    unsafe fn catalog_of(text: &str) -> crate::message_catalog::zext_owned_message_catalog_t {
        let text = c_text(text);
        let mut this = core::mem::zeroed();
        let null = core::ptr::null_mut();
        let made = crate::message_catalog::zext_message_catalog_new(&mut this, text.as_ptr(), null);
        assert_eq!(made, Z_OK);
        this
    }

    /// A catalog is refused each allocation of its reading by the code of a full heap and left
    /// null, and so is the reason a catalog is refused for, whatever rule refuses it. Turned red by
    /// an allocation of the reading that ends the program when it is refused.
    #[cfg(feature = "message-catalog")]
    #[test]
    fn a_full_heap_is_answered_by_the_catalogs_door() {
        use crate::message_catalog::*;
        let keyed = CATALOG.replace(
            "replay_depth: 6,",
            "replay_depth: 6,
             instance_key: [{field: 'zone', values: [1, 2]}, {field: 'side', values: ['l', 'r']}],",
        );
        let sent = CATALOG.replace(
            "supervision: {factor: 4},",
            "supervision: {factor: 4}, senders: [{node: 'north', id: '0x309'}],",
        );
        assert!(
            keyed != CATALOG && sent != CATALOG,
            "CONTROL: both are stated"
        );
        for text in [CATALOG, &keyed, &sent] {
            let text = c_text(text);
            let made = each_refused(|given| {
                // SAFETY: the text is a C string that outlives the call, and the catalog is this
                // frame's, dropped here.
                unsafe {
                    let mut this: zext_owned_message_catalog_t = core::mem::zeroed();
                    let answer = refused_at(given, || {
                        zext_message_catalog_new(&mut this, text.as_ptr(), core::ptr::null_mut())
                    });
                    assert_eq!(zext_internal_message_catalog_check(&this), answer.0 == Z_OK);
                    zext_message_catalog_drop(zext_message_catalog_move(&mut this));
                    answer
                }
            });
            assert!(made > 0, "CONTROL: a catalog is read into the heap");
        }
        for (from, to) in [
            // No document, and members no rule allows.
            ("nodes: [", "nodes: [["),
            ("nodes: [", "odd: 1, nodes: ["),
            ("start_delay_ms: 750", "start_delay_ms: 'soon'"),
            // One name or one number twice.
            ("name: 'south'", "name: 'north'"),
            ("id: 402", "id: 401"),
            // A name that is none of the catalog's.
            ("publishers: ['south']", "publishers: ['west']"),
            ("segment_profile: 'cat-pieces'", "segment_profile: 'nobody'"),
            // What a profile says of the values stated for it, and a profile that is refused.
            ("msg: 300}", "msg: 3000}"),
            ("width: 16,", "width: 17,"),
            ("transfer: 'seq',", "transfer: 'nowhere',"),
            // A key no session takes.
            ("demo/catalog/map", "demo//map"),
            ("replay_depth: 6", "replay_depth: 4294967295"),
        ] {
            let refused = CATALOG.replace(from, to);
            assert!(refused != CATALOG, "CONTROL: {from} is stated");
            let refused = c_text(&refused);
            each_refused_of_a_refusal(&to, |reason| {
                // SAFETY: as above; a refused catalog holds nothing.
                unsafe {
                    let mut this: zext_owned_message_catalog_t = core::mem::zeroed();
                    zext_message_catalog_new(&mut this, refused.as_ptr(), reason)
                }
            });
        }
    }

    /// The rows a catalog states for a message a node hears are counted, and the sender and the
    /// receiver it states made, or refused by the code of a full heap. Turned red by an allocation
    /// of either that ends the program when it is refused.
    #[cfg(all(
        feature = "message-catalog",
        feature = "e2e-sender",
        feature = "e2e-receiver",
        feature = "e2e-supervision"
    ))]
    #[test]
    fn a_full_heap_is_answered_by_the_doors_that_make_what_a_catalog_states() {
        use crate::{e2e_receiver::*, e2e_sender::*, message_catalog::*};
        const POSE: usize = 0;
        let null = core::ptr::null_mut();
        // SAFETY: every pointer is null or a local of this frame, and what is made is dropped here.
        unsafe {
            let mut catalog = catalog_of(CATALOG);
            let (north, south) = (0, 1);
            let loan = zext_message_catalog_loan(&catalog);
            each_refused(|given| {
                let mut rows = 0;
                refused_at(given, || {
                    zext_message_catalog_get_supervision_rows(loan, POSE, south, &mut rows, null)
                })
            });
            let sender = each_refused(|given| {
                let mut this: zext_owned_e2e_sender_t = core::mem::zeroed();
                let options = core::ptr::null();
                let answer = refused_at(given, || {
                    zext_e2e_sender_from_catalog(&mut this, loan, POSE, north, options, null)
                });
                zext_e2e_sender_drop(zext_e2e_sender_move(&mut this));
                answer
            });
            let receiver = each_refused(|given| {
                let mut this: zext_owned_e2e_receiver_t = core::mem::zeroed();
                let answer = refused_at(given, || {
                    zext_e2e_receiver_from_catalog(&mut this, loan, POSE, south, null)
                });
                zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut this));
                answer
            });
            assert!(
                sender > 0 && receiver > 0,
                "CONTROL: each is made on the heap"
            );
            zext_message_catalog_drop(zext_message_catalog_move(&mut catalog));
        }
    }

    /// The compiled descriptor of a schema laid by hand.
    #[cfg(any(feature = "message-payload", feature = "instance-key"))]
    mod compiled {
        use alloc::vec::Vec;

        /// The field `number` holding `body`.
        fn run(number: u8, body: &[u8]) -> Vec<u8> {
            let len = u8::try_from(body.len()).expect("a run of the schema is short");
            assert!(len < 0x80, "a length of one byte");
            [&[(number << 3) | 2, len], body].concat()
        }

        /// A field of a message: its name, its number, its label and its type.
        fn field(name: &str, number: u8, label: u8, ty: u8, rest: &[&[u8]]) -> Vec<u8> {
            let head = [
                run(1, name.as_bytes()),
                [3 << 3, number, 4 << 3, label, 5 << 3, ty].into(),
            ];
            run(2, &[head.concat(), rest.concat()].concat())
        }

        /// Two files: `syn.other`, which holds an enum, and `syn.door`, which imports it and holds a
        /// message with a nested one, a map, a oneof, a proto3 `optional` field and options.
        pub(super) fn set() -> Vec<u8> {
            let (optional, repeated) = (1, 3);
            let (message, choice, uint32, sint32, string) = (11, 14, 13, 17, 9);
            let tone = [
                run(1, b"Tone"),
                run(2, &[run(1, b"NONE"), [2 << 3, 0].into()].concat()),
                run(2, &[run(1, b"WARM"), [2 << 3, 1].into()].concat()),
            ];
            let other = [
                run(1, b"other.proto"),
                run(2, b"syn.other"),
                run(5, &tone.concat()),
                run(12, b"proto3"),
            ];
            let entry = [
                run(1, b"TagsEntry"),
                field("key", 1, optional, string, &[]),
                field("value", 2, optional, uint32, &[]),
                run(7, &[7 << 3, 1]),
            ];
            let point = [run(1, b"Point"), field("x", 1, optional, sint32, &[])];
            let name = |ty: &[u8]| run(6, ty);
            let reading = [
                [
                    run(1, b"Reading"),
                    field("bay", 1, optional, uint32, &[&[9 << 3, 1, 17 << 3, 1, 1]]),
                    field("tilt", 2, optional, sint32, &[&run(8, &[3 << 3, 1])]),
                ]
                .concat(),
                field("tone", 3, optional, choice, &[&name(b".syn.other.Tone")]),
                field(
                    "path",
                    4,
                    repeated,
                    message,
                    &[&name(b".syn.door.Reading.Point")],
                ),
                field(
                    "tags",
                    5,
                    repeated,
                    message,
                    &[&name(b".syn.door.Reading.TagsEntry")],
                ),
                field("left", 6, optional, uint32, &[&[9 << 3, 0]]),
                run(3, &point.concat()),
                run(3, &entry.concat()),
                run(8, &run(1, b"side")),
                run(8, &run(1, b"_bay")),
            ];
            // A run whose length takes two bytes, however short it is.
            let wide = |number: u8, body: &[u8]| {
                let len = u16::try_from(body.len()).expect("a file of the schema is short");
                let (low, high) = ((len & 0x7F) as u8 | 0x80, (len >> 7) as u8);
                [&[(number << 3) | 2, low, high], body].concat()
            };
            let door = [
                run(1, b"door.proto"),
                run(2, b"syn.door"),
                run(3, b"other.proto"),
                wide(4, &reading.concat()),
                run(12, b"proto3"),
            ];
            [wide(1, &other.concat()), wide(1, &door.concat())].concat()
        }
    }

    /// The text the schema of [`compiled::set`] could be written in, with what the text reader
    /// reads and the descriptor does not carry: comments, ranges, an extension and a service.
    #[cfg(all(
        feature = "proto-text",
        any(feature = "message-payload", feature = "instance-key")
    ))]
    const PROTO: [(&CStr, &str); 2] = [
        (
            c"other.proto",
            "syntax = \"proto3\"; package syn.other; option java_package = \"a\" \"b\";
             enum Tone { option allow_alias = true; NONE = 0; WARM = 1; HOT = 1; reserved 7, \"OLD\"; }",
        ),
        (
            c"door.proto",
            "// The file of the door.
             syntax = \"proto3\"; package syn.door; import public \"other.proto\";
             // Why a reading is taken.
             message Reading {
               option deprecated = true;
               reserved 10 to 12; reserved \"old\";
               message Point { sint32 x = 1; }
               optional uint32 bay = 1; // Which bay it is of.
               sint32 tilt = 2 [deprecated = true, (nanopb).max_size = 4, (a.b).c = { d: 1 }];
               syn.other.Tone tone = 3;
               repeated Point path = 4;
               map<string, uint32> tags = 5;
               oneof side { uint32 left = 6; string right = 7; }
             }
             service Asked { rpc Ask (Reading) returns (stream Reading) { option deprecated = true; } }",
        ),
    ];

    /// The texts of [`PROTO`] with `to` in place of `from`, as C strings.
    #[cfg(all(
        feature = "proto-text",
        any(feature = "message-payload", feature = "instance-key")
    ))]
    fn proto_text(from: &str, to: &str) -> [alloc::ffi::CString; 2] {
        PROTO.map(|(_, text)| c_text(&text.replace(from, to)))
    }

    /// The files of `texts`, under the names of [`PROTO`].
    #[cfg(all(
        feature = "proto-text",
        any(feature = "message-payload", feature = "instance-key")
    ))]
    fn proto_files_of(
        texts: &[alloc::ffi::CString; 2],
    ) -> [crate::proto_file::zext_proto_file_t; 2] {
        let [other, door] = texts;
        [(PROTO[0].0, other), (PROTO[1].0, door)].map(|(name, text)| {
            crate::proto_file::zext_proto_file_t {
                name: name.as_ptr(),
                text: text.as_ptr(),
            }
        })
    }

    /// Texts the reader refuses, each a text of [`PROTO`] changed at one place: at a character, in
    /// the grammar, in a declaration's own numbers, and at a name of another file.
    #[cfg(all(feature = "proto-text", feature = "message-payload"))]
    const PROTO_REFUSED: [(&str, &str); 6] = [
        ("tilt = 2", "tilt = \"2"),
        ("tilt = 2", "tilt 2"),
        ("tilt = 2", "tilt = 1"),
        ("syn.other.Tone tone", "syn.other.Hue tone"),
        ("public \"other.proto\"", "\"nowhere.proto\""),
        ("message Point", "message Reading"),
    ];

    /// A schema is refused each allocation of its reading, and of the reason it is refused for, by
    /// the code of a full heap, and left null, whether it is read from the compiled descriptor or
    /// from the text. Turned red by an allocation that ends the program when it is refused.
    #[cfg(feature = "message-payload")]
    #[test]
    fn a_full_heap_is_answered_by_the_schemas_doors() {
        use crate::message_payload::*;
        type Schema = zext_owned_payload_schema_t;
        let made = |door: &dyn Fn(&mut Schema) -> crate::result::ZResult| {
            let made = each_refused(|given| {
                // SAFETY: the schema is this frame's, null or what the door made, dropped here.
                unsafe {
                    let mut this: Schema = core::mem::zeroed();
                    let answer = refused_at(given, || door(&mut this));
                    assert_eq!(zext_internal_payload_schema_check(&this), answer.0 == Z_OK);
                    zext_payload_schema_drop(zext_payload_schema_move(&mut this));
                    answer
                }
            });
            assert!(made > 0, "CONTROL: a schema is read into the heap");
        };
        let null = core::ptr::null_mut();
        let read = |this: &mut Schema, set: &[u8], reason| {
            // SAFETY: the set is readable for its length, and the slot null or writable.
            unsafe {
                zext_payload_schema_from_descriptor_set(this, set.as_ptr(), set.len(), reason)
            }
        };
        let set = compiled::set();
        made(&|this| read(this, &set, null));
        // The bytes cut inside a message, a file with no import, and a number met twice.
        let short = set.len() - 1;
        let alone = &set[3 + usize::from(set[1] & 0x7F) + 128 * usize::from(set[2])..];
        let twice: alloc::vec::Vec<u8> = {
            let at = set
                .windows(4)
                .position(|w| w == b"tilt")
                .expect("CONTROL: the set names the field");
            let mut set = set.clone();
            set[at + 5] = 1;
            set
        };
        for (what, set) in [("cut", &set[..short]), ("alone", alone), ("twice", &twice)] {
            each_refused_of_a_refusal(&what, |reason| {
                // SAFETY: the zeroed schema is the gravestone.
                read(&mut unsafe { core::mem::zeroed() }, set, reason)
            });
        }
        #[cfg(feature = "proto-text")]
        {
            let read = |this: &mut Schema, texts: &[alloc::ffi::CString; 2], reason| {
                let files = proto_files_of(texts);
                // SAFETY: the files and their texts outlive the call.
                unsafe { zext_payload_schema_new(this, files.as_ptr(), files.len(), reason) }
            };
            let texts = proto_text("", "");
            made(&|this| read(this, &texts, null));
            for (from, to) in PROTO_REFUSED {
                let texts = proto_text(from, to);
                each_refused_of_a_refusal(&to, |reason| {
                    // SAFETY: the zeroed schema is the gravestone.
                    read(&mut unsafe { core::mem::zeroed() }, &texts, reason)
                });
            }
        }
    }

    /// A payload is refused each allocation of its making by the code of a full heap; once made, no
    /// door of it needs the heap, a refusal of one among them: each answers with every allocation
    /// refused what it answers with room. Turned red by an allocation that ends the program when it
    /// is refused.
    #[cfg(feature = "message-payload")]
    #[test]
    fn a_full_heap_does_not_refuse_the_doors_of_a_payload() {
        use crate::{message_catalog::*, message_payload::*};
        use wz_host_test_support::program_storage::ProgramStorage;
        let set = compiled::set();
        let null = core::ptr::null_mut();
        // SAFETY: every pointer is null, a C string or a local of this frame that outlives what is
        // made over it, which is dropped here.
        unsafe {
            let mut catalog = catalog_of(CATALOG);
            let mut schema: zext_owned_payload_schema_t = core::mem::zeroed();
            let read =
                zext_payload_schema_from_descriptor_set(&mut schema, set.as_ptr(), set.len(), null);
            assert_eq!(read, Z_OK);
            let mut len = 0;
            assert_eq!(zext_message_payload_storage_size(4, 32, &mut len), Z_OK);
            let storage = ProgramStorage::holding(len, 1);
            let options = zext_message_payload_options_t {
                fields: 4,
                bytes: 32,
                ..zext_message_payload_options_t::default()
            };
            let make = |this: &mut zext_owned_message_payload_t, message: &CStr| {
                zext_message_payload_new_in(
                    this,
                    storage.at(),
                    storage.bytes(),
                    zext_message_catalog_loan(&catalog),
                    0,
                    zext_payload_schema_loan(&schema),
                    message.as_ptr(),
                    &options,
                    null,
                )
            };
            let made = each_refused(|given| {
                let mut this: zext_owned_message_payload_t = core::mem::zeroed();
                let answer = refused_at(given, || make(&mut this, c"syn.door.Reading"));
                zext_message_payload_drop(zext_message_payload_move(&mut this));
                answer
            });
            assert!(made > 0, "CONTROL: a payload is made on the heap");
            let mut this: zext_owned_message_payload_t = core::mem::zeroed();
            // A message the schema has not is refused for that, heap or no heap.
            let missing = make(&mut this, c"syn.door.Nobody");
            let without = refused(|| {
                let key = make(&mut this, c"syn.door.Nobody");
                (key, make(&mut this, c"syn.other.Tone"))
            });
            assert!(missing != Z_OK && without.0 != Z_OK && without.1 != Z_OK);
            assert_eq!(make(&mut this, c"syn.door.Reading"), Z_OK);

            let payload = zext_message_payload_loan_mut(&mut this);
            let set = |path: &CStr, value: u64| {
                zext_message_payload_set_uint(payload, path.as_ptr(), value, null)
            };
            let get = |path: &CStr| {
                let mut value = 0;
                zext_message_payload_get_uint(payload, path.as_ptr(), &mut value, null)
            };
            let decode = |bytes: &[u8]| {
                zext_message_payload_decode(payload, bytes.as_ptr(), bytes.len(), null)
            };
            let doors: [(&str, &dyn Fn() -> crate::result::ZResult); 16] = [
                ("set", &|| set(c"bay", 7)),
                ("set in a oneof", &|| set(c"left", 7)),
                ("get", &|| get(c"bay")),
                ("no path", &|| set(c"bay..", 7)),
                ("no field", &|| set(c"path[0].z", 7)),
                ("no list", &|| get(c"bay[1]")),
                ("a gap in a list", &|| set(c"path[9].x", 7)),
                ("a map", &|| set(c"tags", 7)),
                ("a message", &|| get(c"path[0]")),
                ("another type", &|| set(c"right", 7)),
                ("a wide value", &|| set(c"bay", u64::MAX)),
                ("not set", &|| get(c"path[0].x")),
                ("cut bytes", &|| decode(b"\x22\x05\x08")),
                ("a wide tag", &|| decode(&[0xFF; 12])),
                ("a cut message", &|| decode(b"\x22\x02\x08\x80")),
                ("more than the storage holds", &|| {
                    decode(b"\x22\x00\x22\x00\x22\x00\x22\x00\x22\x00\x22\x00")
                }),
            ];
            for (what, door) in doors {
                let with_room = door();
                assert_eq!(refused(door), with_room, "{what}");
            }
            zext_message_payload_drop(zext_message_payload_move(&mut this));
            zext_payload_schema_drop(zext_payload_schema_move(&mut schema));
            zext_message_catalog_drop(zext_message_catalog_move(&mut catalog));
        }
    }

    /// A keyer is refused each allocation of its making, and of the reason it is refused for, by the
    /// code of a full heap; once made it answers a payload with none, whether it is one of the
    /// instances or no payload of the schema. Turned red by an allocation that ends the program when
    /// it is refused.
    #[cfg(feature = "instance-key")]
    #[test]
    fn a_full_heap_is_answered_by_the_keyers_doors() {
        use crate::instance_key::*;
        type Keyer = zext_owned_instance_keyer_t;
        const KEY: &CStr = cr#"{"message": "syn.door.Reading", "report_interval_ms": 1000,
            "fields": [{"path": "bay", "values": [12, 30]}, {"path": "tone", "values": [1, 0]}]}"#;
        let set = compiled::set();
        let null = core::ptr::null_mut();
        let mut kept = [0u8; 64];
        let options = zext_instance_keyer_options_t {
            storage: kept.as_mut_ptr(),
            storage_len: kept.len(),
            value_capacity: 16,
            ..zext_instance_keyer_options_t::default()
        };
        let short = zext_instance_keyer_options_t {
            value_capacity: 17,
            ..options
        };
        type Options = zext_instance_keyer_options_t;
        let make = |this: &mut Keyer, key: &CStr, options: &Options, reason| {
            // SAFETY: the set is readable for its length, the description a C string, the options'
            // storage longer-lived than the keyer, and the slot null or writable.
            unsafe {
                zext_instance_keyer_from_descriptor_set(
                    this,
                    set.as_ptr(),
                    set.len(),
                    key.as_ptr(),
                    options,
                    reason,
                )
            }
        };
        let made = |door: &dyn Fn(&mut Keyer) -> crate::result::ZResult| {
            let made = each_refused(|given| {
                // SAFETY: the keyer is this frame's, null or what the door made, dropped here.
                unsafe {
                    let mut this: Keyer = core::mem::zeroed();
                    let answer = refused_at(given, || door(&mut this));
                    assert_eq!(zext_internal_instance_keyer_check(&this), answer.0 == Z_OK);
                    zext_instance_keyer_drop(zext_instance_keyer_move(&mut this));
                    answer
                }
            });
            assert!(made > 0, "CONTROL: a keyer is made on the heap");
        };
        made(&|this| make(this, KEY, &options, null));
        #[cfg(feature = "proto-text")]
        {
            let texts = proto_text("", "");
            made(&|this| {
                let files = proto_files_of(&texts);
                // SAFETY: as above; the files and their texts outlive the call.
                unsafe {
                    zext_instance_keyer_new(
                        this,
                        files.as_ptr(),
                        files.len(),
                        KEY.as_ptr(),
                        &options,
                        null,
                    )
                }
            });
        }
        for key in [
            c"{\"message\": ",
            cr#"{"message": "syn.door.Nobody", "fields": [{"path": "bay", "values": [1]}]}"#,
            cr#"{"message": "syn.other.Tone", "fields": [{"path": "bay", "values": [1]}]}"#,
            cr#"{"message": "syn.door.Reading", "fields": []}"#,
            cr#"{"message": "syn.door.Reading", "fields": [{"path": "none", "values": [1]}]}"#,
            cr#"{"message": "syn.door.Reading", "fields": [{"path": "bay", "values": [1, 1]}]}"#,
            cr#"{"message": "syn.door.Reading", "fields": [{"path": "bay", "values": ["a"]}]}"#,
            cr#"{"message": "syn.door.Reading", "fields": [{"path": "bay.x", "values": [1]}]}"#,
        ] {
            each_refused_of_a_refusal(&key, |reason| {
                // SAFETY: the zeroed keyer is the gravestone.
                make(&mut unsafe { core::mem::zeroed() }, key, &options, reason)
            });
        }
        each_refused_of_a_refusal(&"a storage too short", |reason| {
            // SAFETY: as above.
            make(&mut unsafe { core::mem::zeroed() }, KEY, &short, reason)
        });

        // SAFETY: the keyer is this frame's, made over what outlives it and dropped here.
        unsafe {
            let mut this: Keyer = core::mem::zeroed();
            assert_eq!(make(&mut this, KEY, &options, null), Z_OK);
            for payload in [
                &b"\x08\x1e\x18\x00"[..],
                b"\x08\x05\x18\x00",
                b"\x10\x02",
                b"\x08",
                b"\x22\x05\x08",
            ] {
                let index = || {
                    let mut out = zext_instance_key_t::default();
                    let code = zext_instance_keyer_index(
                        zext_instance_keyer_loan(&this),
                        payload.as_ptr(),
                        payload.len(),
                        0,
                        &mut out,
                    );
                    (code, out.status, out.field, out.instance)
                };
                let with_room = index();
                assert_eq!(refused(index), with_room, "{payload:?}");
            }
            zext_instance_keyer_drop(zext_instance_keyer_move(&mut this));
        }
    }
}
