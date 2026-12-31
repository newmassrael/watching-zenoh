// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that take memory for what they make, met by a heap that refuses: each allocation of a
//! door refused alone ([`refused_at`]), the door answers its code, leaves its output the gravestone
//! and has let go once of what the program moved into it, and the program goes on. The call no
//! refusal reaches makes the value. Each test is turned red by an allocation that ends the program
//! where the heap has no room for it, which ends the test executable.

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use wz_host_test_support::heap_count::refused_at;

use crate::abi::{
    z_loaned_bytes_t, z_moved_bytes_t, z_moved_bytes_writer_t, z_moved_slice_t, z_moved_string_t,
    z_owned_bytes_t, z_owned_bytes_writer_t, z_owned_slice_t, ze_moved_serializer_t,
    ze_owned_serializer_t,
};
use crate::bytes::{
    z_bytes_clone, z_bytes_copy_from_buf, z_bytes_copy_from_slice, z_bytes_copy_from_str,
    z_bytes_copy_from_string, z_bytes_drop, z_bytes_empty, z_bytes_from_buf, z_bytes_from_slice,
    z_bytes_from_static_buf, z_bytes_from_static_str, z_bytes_from_str, z_bytes_from_string,
    z_bytes_loan, z_bytes_to_slice, z_bytes_writer_append, z_bytes_writer_drop,
    z_bytes_writer_empty, z_bytes_writer_finish, z_bytes_writer_loan_mut, z_bytes_writer_write_all,
    z_internal_bytes_check, z_internal_bytes_writer_check,
};
use crate::result::{ZResult, Z_EINVAL, Z_EIO, Z_OK};
use crate::serde::{
    ze_deserializer_deserialize_slice, ze_deserializer_from_bytes, ze_deserializer_is_done,
    ze_internal_serializer_check, ze_serialize_buf, ze_serialize_slice, ze_serialize_str,
    ze_serialize_string, ze_serializer_drop, ze_serializer_empty, ze_serializer_finish,
    ze_serializer_loan_mut, ze_serializer_serialize_str,
};
use crate::slice::{
    z_internal_slice_check, z_slice_clone, z_slice_copy_from_buf, z_slice_drop, z_slice_empty,
    z_slice_from_buf, z_slice_loan,
};
use crate::string::{z_string_copy_from_str, z_string_drop, z_string_loan};

/// A `drop(context)` or a deleter that counts itself in the counter its context names.
unsafe extern "C" fn count_in_context(context: *mut c_void) {
    // SAFETY: the context is the counter of the test, which outlives what counts in it.
    unsafe { &*context.cast_const().cast::<AtomicUsize>() }.fetch_add(1, SeqCst);
}

/// The deleter of a buffer the test keeps, counted as [`count_in_context`] counts.
unsafe extern "C" fn count_release(_data: *mut c_void, context: *mut c_void) {
    // SAFETY: as `count_in_context`.
    unsafe { count_in_context(context) };
}

/// `counter` as a C context.
fn context_of(counter: &AtomicUsize) -> *mut c_void {
    (counter as *const AtomicUsize).cast_mut().cast()
}

/// How many allocations a door asks for: `attempt` is called with each one refused in turn, and
/// answers whether its call asked for that many.
pub(crate) fn each_refused(mut attempt: impl FnMut(usize) -> bool) -> usize {
    let mut given = 0;
    while attempt(given) {
        given += 1;
    }
    given
}

/// The bytes a payload holds.
///
/// # Safety
/// `payload` is a live payload.
unsafe fn read(payload: &z_owned_bytes_t) -> Vec<u8> {
    // SAFETY: the caller's.
    unsafe { crate::bytes::bytes_slice(z_bytes_loan(payload)) }
        .expect("a live payload")
        .to_vec()
}

/// Let go of a payload, and of the box its thread keeps for the next one, so that the next payload
/// asks the heap for its own.
///
/// # Safety
/// `payload` is the gravestone or a live payload.
unsafe fn drop_payload(payload: z_owned_bytes_t) {
    // SAFETY: the caller's.
    unsafe { z_bytes_drop(&mut z_moved_bytes_t { _this: payload }) };
    crate::bytes::forget_spare_state();
}

/// Hold `door`, which makes a payload that reads as `reads`, to the module's contract.
fn holds_payload(name: &str, reads: &[u8], door: impl Fn(&mut z_owned_bytes_t) -> ZResult) {
    let asked = each_refused(|given| {
        crate::bytes::forget_spare_state();
        let mut made = z_owned_bytes_t::null_value();
        let (code, reached) = refused_at(given, || door(&mut made));
        // SAFETY: the test's own payload.
        unsafe {
            assert_eq!(
                (code, z_internal_bytes_check(&made)),
                if reached {
                    (Z_EINVAL, false)
                } else {
                    (Z_OK, true)
                },
                "{name}: allocation {given}"
            );
            if !reached {
                assert_eq!(read(&made), reads, "{name}");
            }
            drop_payload(made);
        }
        reached
    });
    assert!(asked > 0, "{name}: a payload made of no memory");
}

/// The code of a door that answers nothing: whether it made the value is what its caller reads.
///
/// # Safety
/// `made` is the gravestone or a live payload.
unsafe fn made_or_not(made: &z_owned_bytes_t) -> ZResult {
    // SAFETY: the caller's.
    if unsafe { z_internal_bytes_check(made) } {
        Z_OK
    } else {
        Z_EINVAL
    }
}

/// The doors that make a payload by copying.
#[test]
fn a_full_heap_is_answered_by_the_doors_that_copy_a_payload() {
    let text = c"demo";
    let at = text.as_ptr();
    let bytes: *const u8 = at.cast();
    // SAFETY: every output is the test's own, and every input a live text, buffer or value.
    unsafe {
        holds_payload("from_static_str", b"demo", |made| {
            z_bytes_from_static_str(made, at)
        });
        holds_payload("copy_from_str", b"demo", |made| {
            z_bytes_copy_from_str(made, at)
        });
        holds_payload("copy_from_buf", b"demo", |made| {
            z_bytes_copy_from_buf(made, bytes, 4)
        });
        holds_payload("from_static_buf", b"demo", |made| {
            z_bytes_from_static_buf(made, bytes.cast_mut(), 4)
        });
        holds_payload("empty", b"", |made| {
            z_bytes_empty(made);
            made_or_not(made)
        });
        let mut slice = crate::slice::null_slice();
        assert_eq!(z_slice_copy_from_buf(&mut slice, bytes, 4), Z_OK);
        holds_payload("copy_from_slice", b"demo", |made| {
            z_bytes_copy_from_slice(made, z_slice_loan(&slice));
            made_or_not(made)
        });
        z_slice_drop(&mut z_moved_slice_t { _this: slice });
        let mut string = crate::string::null_string();
        assert_eq!(z_string_copy_from_str(&mut string, at), Z_OK);
        holds_payload("copy_from_string", b"demo", |made| {
            z_bytes_copy_from_string(made, z_string_loan(&string));
            made_or_not(made)
        });
        z_string_drop(&mut z_moved_string_t { _this: string });
    }
}

/// The doors that take a slice or a string in: its bytes are the payload's or gone, and its slot is
/// the gravestone either way.
#[test]
fn a_full_heap_is_answered_by_the_doors_that_take_a_payload_in() {
    let text = c"demo";
    // SAFETY: every output is the test's own, and every value moved in a local one.
    unsafe {
        for text_in in [false, true] {
            let asked = each_refused(|given| {
                crate::bytes::forget_spare_state();
                let mut slice = z_moved_slice_t {
                    _this: crate::slice::null_slice(),
                };
                let mut string = z_moved_string_t {
                    _this: crate::string::null_string(),
                };
                if text_in {
                    assert_eq!(
                        z_string_copy_from_str(&mut string._this, text.as_ptr()),
                        Z_OK
                    );
                } else {
                    let bytes = text.as_ptr().cast();
                    assert_eq!(z_slice_copy_from_buf(&mut slice._this, bytes, 4), Z_OK);
                }
                let mut made = z_owned_bytes_t::null_value();
                let ((), reached) = refused_at(given, || {
                    if text_in {
                        z_bytes_from_string(&mut made, &mut string);
                    } else {
                        z_bytes_from_slice(&mut made, &mut slice);
                    }
                });
                assert_eq!(
                    z_internal_bytes_check(&made),
                    !reached,
                    "allocation {given}"
                );
                assert!(string._this.ptr.is_null() && slice._this.ptr.is_null());
                if !reached {
                    assert_eq!(read(&made), b"demo");
                }
                drop_payload(made);
                reached
            });
            assert!(asked > 0, "a payload made of no memory");
        }
    }
}

/// The doors that keep the program's buffer where it is run its deleter once: at the refusal, or
/// when the payload goes.
#[test]
fn a_full_heap_hands_the_programs_buffer_back_once() {
    let mut text = *b"demo\0";
    let at = text.as_mut_ptr();
    // SAFETY: every output is the test's own, and the buffer outlives every payload over it.
    unsafe {
        for text_in in [false, true] {
            let asked = each_refused(|given| {
                crate::bytes::forget_spare_state();
                let released = AtomicUsize::new(0);
                let context = context_of(&released);
                let mut made = z_owned_bytes_t::null_value();
                let (code, reached) = refused_at(given, || {
                    if text_in {
                        let at = at.cast::<c_char>();
                        z_bytes_from_str(&mut made, at, Some(count_release), context)
                    } else {
                        z_bytes_from_buf(&mut made, at, 4, Some(count_release), context)
                    }
                });
                assert_eq!(
                    (code, z_internal_bytes_check(&made), released.load(SeqCst)),
                    if reached {
                        (Z_EINVAL, false, 1)
                    } else {
                        (Z_OK, true, 0)
                    },
                    "allocation {given}"
                );
                drop_payload(made);
                assert_eq!(released.load(SeqCst), 1, "handed back once");
                reached
            });
            assert!(asked > 0, "a payload made of no memory");
        }
    }
}

/// A clone of a payload of its own bytes, of a clone, and of the program's buffer: the source reads
/// as it did after every refusal.
#[test]
fn a_full_heap_is_answered_by_the_clone_of_a_payload() {
    // SAFETY: every payload is the test's own.
    unsafe {
        let source = || {
            let mut source = z_owned_bytes_t::null_value();
            let made = z_bytes_copy_from_buf(&mut source, b"demo".as_ptr(), 4);
            assert_eq!(made, Z_OK);
            source
        };
        let clone_of = |source: &z_owned_bytes_t, given: usize| {
            crate::bytes::forget_spare_state();
            let mut clone = z_owned_bytes_t::null_value();
            let at: *const z_loaned_bytes_t = z_bytes_loan(source);
            let ((), reached) = refused_at(given, || z_bytes_clone(&mut clone, at));
            assert_eq!(
                z_internal_bytes_check(&clone),
                !reached,
                "allocation {given}"
            );
            assert_eq!(read(source), b"demo", "the source after allocation {given}");
            if !reached {
                assert_eq!(read(&clone), b"demo");
            }
            (clone, reached)
        };
        // A payload of its own keeps what its first clone shares, so each round is a new one.
        let asked = each_refused(|given| {
            let of = source();
            let (clone, reached) = clone_of(&of, given);
            drop_payload(clone);
            drop_payload(of);
            reached
        });
        assert!(asked > 1, "the shared bytes and the handle: {asked}");
        let of = source();
        let (first, _) = clone_of(&of, usize::MAX);
        let asked = each_refused(|given| {
            let (clone, reached) = clone_of(&first, given);
            drop_payload(clone);
            reached
        });
        assert_eq!(asked, 1, "a clone of a clone asks for its handle alone");
        drop_payload(first);
        drop_payload(of);
    }
}

/// The writer's doors: what a writer holds after a refused write is what it held before it, and a
/// refused finish leaves no payload.
#[test]
fn a_full_heap_is_answered_by_the_writers_doors() {
    // SAFETY: every writer and payload is the test's own.
    unsafe {
        let asked = each_refused(|given| {
            let mut writer = z_owned_bytes_writer_t::null_value();
            let (code, reached) = refused_at(given, || z_bytes_writer_empty(&mut writer));
            assert_eq!(
                (code, z_internal_bytes_writer_check(&writer)),
                if reached {
                    (Z_EIO, false)
                } else {
                    (Z_OK, true)
                },
                "allocation {given}"
            );
            z_bytes_writer_drop(&mut z_moved_bytes_writer_t { _this: writer });
            reached
        });
        assert!(asked > 0, "a writer made of no memory");

        /// The three calls that write into a writer that holds `head`.
        #[derive(Clone, Copy, PartialEq)]
        enum Call {
            Write,
            Append,
            Finish,
        }
        let written = |given: usize, call: Call| {
            crate::bytes::forget_spare_state();
            let mut writer = z_owned_bytes_writer_t::null_value();
            assert_eq!(z_bytes_writer_empty(&mut writer), Z_OK);
            let at = z_bytes_writer_loan_mut(&mut writer);
            assert_eq!(z_bytes_writer_write_all(at, b"head".as_ptr(), 4), Z_OK);
            let mut tail = z_owned_bytes_t::null_value();
            let body = [7u8; 64];
            assert_eq!(
                z_bytes_copy_from_buf(&mut tail, body.as_ptr(), body.len()),
                Z_OK
            );
            let mut tail = z_moved_bytes_t { _this: tail };
            let mut payload = z_owned_bytes_t::null_value();
            let mut moved = z_moved_bytes_writer_t { _this: writer };
            let mut finish = |given: usize| {
                crate::bytes::forget_spare_state();
                refused_at(given, || z_bytes_writer_finish(&mut moved, &mut payload)).1
            };
            let (code, reached) = match call {
                Call::Write => refused_at(given, || {
                    z_bytes_writer_write_all(at, body.as_ptr(), body.len())
                }),
                Call::Append => refused_at(given, || z_bytes_writer_append(at, &mut tail)),
                Call::Finish => (Z_OK, finish(given)),
            };
            if call != Call::Finish {
                finish(usize::MAX);
            }
            drop_payload(tail._this);
            let made = if z_internal_bytes_check(&payload) {
                Some(read(&payload))
            } else {
                None
            };
            drop_payload(payload);
            (code, reached, made)
        };
        let whole = [b"head".as_slice(), &[7u8; 64]].concat();
        for call in [Call::Write, Call::Append] {
            let asked = each_refused(|given| {
                let (code, reached, made) = written(given, call);
                let expected = if reached {
                    (Z_EIO, Some(b"head".to_vec()))
                } else {
                    (Z_OK, Some(whole.clone()))
                };
                assert_eq!((code, made), expected, "allocation {given}");
                reached
            });
            assert!(asked > 0, "a write that asks for nothing");
        }
        let asked = each_refused(|given| {
            let (_, reached, made) = written(given, Call::Finish);
            assert_eq!(
                made,
                (!reached).then(|| b"head".to_vec()),
                "allocation {given}"
            );
            reached
        });
        assert!(asked > 0, "a payload made of no memory");
    }
}

/// The serializer's doors, and the doors that serialize one value.
#[test]
fn a_full_heap_is_answered_by_the_serializers_doors() {
    let text = c"demo";
    // SAFETY: every serializer, payload, string and slice is the test's own.
    unsafe {
        let asked = each_refused(|given| {
            let mut made = ze_owned_serializer_t::null_value();
            let (code, reached) = refused_at(given, || ze_serializer_empty(&mut made));
            assert_eq!(
                (code, ze_internal_serializer_check(&made)),
                if reached {
                    (Z_EIO, false)
                } else {
                    (Z_OK, true)
                },
                "allocation {given}"
            );
            ze_serializer_drop(&mut ze_moved_serializer_t { _this: made });
            reached
        });
        assert!(asked > 0, "a serializer made of no memory");

        // A refused value leaves neither its length nor its bytes behind.
        let asked = each_refused(|given| {
            crate::bytes::forget_spare_state();
            let mut serializer = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut serializer), Z_OK);
            let at = ze_serializer_loan_mut(&mut serializer);
            assert_eq!(ze_serializer_serialize_str(at, c"a".as_ptr()), Z_OK);
            let (code, reached) = refused_at(given, || {
                ze_serializer_serialize_str(at, c"a text longer than the first".as_ptr())
            });
            let mut payload = z_owned_bytes_t::null_value();
            let mut moved = ze_moved_serializer_t { _this: serializer };
            ze_serializer_finish(&mut moved, &mut payload);
            let made = read(&payload);
            drop_payload(payload);
            if reached {
                assert_eq!((code, made.as_slice()), (Z_EIO, b"\x01a".as_slice()));
            } else {
                assert_eq!((code, made.len()), (Z_OK, 31));
            }
            reached
        });
        assert!(asked > 0, "a value that asks for nothing");

        let mut slice = crate::slice::null_slice();
        assert_eq!(
            z_slice_copy_from_buf(&mut slice, text.as_ptr().cast(), 4),
            Z_OK
        );
        let mut string = crate::string::null_string();
        assert_eq!(z_string_copy_from_str(&mut string, text.as_ptr()), Z_OK);
        type Door<'a> = &'a dyn Fn(&mut z_owned_bytes_t) -> ZResult;
        let doors: [Door<'_>; 4] = [
            &|made| ze_serialize_str(made, text.as_ptr()),
            &|made| ze_serialize_buf(made, text.as_ptr().cast(), 4),
            &|made| ze_serialize_string(made, z_string_loan(&string)),
            &|made| ze_serialize_slice(made, z_slice_loan(&slice)),
        ];
        for (at, door) in doors.into_iter().enumerate() {
            let asked = each_refused(|given| {
                crate::bytes::forget_spare_state();
                let mut made = z_owned_bytes_t::null_value();
                let (code, reached) = refused_at(given, || door(&mut made));
                assert_eq!(
                    (code == Z_OK, z_internal_bytes_check(&made)),
                    (!reached, !reached),
                    "door {at}: allocation {given}: {code}"
                );
                if !reached {
                    assert_eq!(read(&made), b"\x04demo");
                }
                drop_payload(made);
                reached
            });
            assert!(asked > 0, "door {at}: a payload made of no memory");
        }
        z_slice_drop(&mut z_moved_slice_t { _this: slice });
        z_string_drop(&mut z_moved_string_t { _this: string });
    }
}

/// The doors that make a slice; the empty one asks for no memory.
#[test]
fn a_full_heap_is_answered_by_the_slice_doors() {
    let mut bytes = *b"\x04demo";
    let at = bytes.as_mut_ptr();
    // SAFETY: every slice and payload is the test's own, and the bytes outlive them.
    unsafe {
        let mut payload = z_owned_bytes_t::null_value();
        assert_eq!(z_bytes_copy_from_buf(&mut payload, at, bytes.len()), Z_OK);
        let mut source = crate::slice::null_slice();
        assert_eq!(z_slice_copy_from_buf(&mut source, at, bytes.len()), Z_OK);
        let released = AtomicUsize::new(0);
        let context = context_of(&released);
        type Door<'a> = &'a dyn Fn(&mut z_owned_slice_t) -> ZResult;
        let doors: [(Door<'_>, &[u8]); 5] = [
            (&|made| z_slice_copy_from_buf(made, at, 5), b"\x04demo"),
            (
                &|made| z_slice_from_buf(made, at, 5, Some(count_release), context),
                b"\x04demo",
            ),
            (
                &|made| z_bytes_to_slice(z_bytes_loan(&payload), made),
                b"\x04demo",
            ),
            (
                &|made| {
                    let mut from = ze_deserializer_from_bytes(z_bytes_loan(&payload));
                    let code = ze_deserializer_deserialize_slice(&mut from, made);
                    let read = ze_deserializer_is_done(&from);
                    assert_eq!(read, code == Z_OK, "a refused read leaves the cursor");
                    code
                },
                b"demo",
            ),
            (
                &|made| {
                    z_slice_clone(made, z_slice_loan(&source));
                    if z_internal_slice_check(made) {
                        Z_OK
                    } else {
                        Z_EINVAL
                    }
                },
                b"\x04demo",
            ),
        ];
        for (door_at, (door, reads)) in doors.into_iter().enumerate() {
            let before = released.load(SeqCst);
            let mut calls = 0;
            let asked = each_refused(|given| {
                calls += 1;
                let mut made = crate::slice::null_slice();
                let (code, reached) = refused_at(given, || door(&mut made));
                assert_eq!(
                    (code, z_internal_slice_check(&made)),
                    if reached {
                        (Z_EINVAL, false)
                    } else {
                        (Z_OK, true)
                    },
                    "door {door_at}: allocation {given}"
                );
                if !reached {
                    let made = crate::slice::loaned_slice_bytes(z_slice_loan(&made));
                    assert_eq!(made, Some(reads));
                }
                z_slice_drop(&mut z_moved_slice_t { _this: made });
                reached
            });
            assert!(asked > 0, "door {door_at}: a slice made of no memory");
            let released = released.load(SeqCst) - before;
            assert_eq!(released, if door_at == 1 { calls } else { 0 });
        }
        let mut empty = crate::slice::null_slice();
        let ((), reached) = refused_at(0, || z_slice_empty(&mut empty));
        assert!(!reached && z_internal_slice_check(&empty), "an empty slice");
        z_slice_drop(&mut z_moved_slice_t { _this: empty });
        z_slice_drop(&mut z_moved_slice_t { _this: source });
        drop_payload(payload);
    }
}

/// The doors that declare on a session. Each opens a peer with nothing to open, which only
/// `listen-in-background` starts.
#[cfg(all(feature = "peer", feature = "listen-in-background"))]
mod declared {
    use super::*;

    use crate::abi::{
        z_loaned_keyexpr_t, z_loaned_session_t, z_moved_closure_sample_t, z_owned_closure_sample_t,
        z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::result::Z_EUNAVAILABLE;
    use crate::session::quiet_peer::{close, open};
    use crate::session::z_session_loan;

    /// Run `with` on an open session and a key.
    fn on_a_session(with: impl FnOnce(*const z_loaned_session_t, *const z_loaned_keyexpr_t)) {
        // SAFETY: a session and a key view of the test's own, each live past the last use of them.
        unsafe {
            let session = open();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            let made = z_view_keyexpr_from_str(&mut view, c"wz/refused/key".as_ptr());
            assert_eq!(made, Z_OK);
            with(z_session_loan(&session), z_view_keyexpr_loan(&view));
            close(session);
        }
    }

    /// A sample closure whose `drop` counts in `dropped`.
    fn sample_closure(dropped: &AtomicUsize) -> z_moved_closure_sample_t {
        z_moved_closure_sample_t {
            _this: z_owned_closure_sample_t {
                context: context_of(dropped),
                call: None,
                drop: Some(count_in_context),
            },
        }
    }

    /// Hold `declare`, which takes the closure handed to it and answers its code and whether it left
    /// a handle, to the module's contract, `undeclare` letting go of what it made.
    fn holds_declaration(
        name: &str,
        mut declare: impl FnMut(&mut z_moved_closure_sample_t) -> (ZResult, bool),
        mut undeclare: impl FnMut(),
    ) {
        let asked = each_refused(|given| {
            let dropped = AtomicUsize::new(0);
            let mut closure = sample_closure(&dropped);
            let ((code, declared), reached) = refused_at(given, || declare(&mut closure));
            assert_eq!(
                (code, declared, dropped.load(SeqCst)),
                if reached {
                    (Z_EUNAVAILABLE, false, 1)
                } else {
                    (Z_OK, true, 0)
                },
                "{name}: allocation {given}"
            );
            undeclare();
            assert_eq!(dropped.load(SeqCst), 1, "{name}: let go of once");
            reached
        });
        assert!(asked > 0, "{name}: a declaration of no memory");
    }

    /// A liveliness subscriber and a token.
    #[cfg(feature = "liveliness")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_full_heap_is_answered_by_the_liveliness_declarations() {
        use crate::abi::{z_moved_liveliness_token_t, z_owned_liveliness_token_t};
        use crate::abi::{z_moved_subscriber_t, z_owned_subscriber_t};
        use crate::liveliness::{
            z_internal_liveliness_token_check, z_liveliness_declare_subscriber,
            z_liveliness_declare_token, z_liveliness_undeclare_token,
        };
        use crate::sub::{z_internal_subscriber_check, z_undeclare_subscriber};

        // SAFETY: the session and the key `on_a_session` lends, and handles of the test's own.
        on_a_session(|session, key| unsafe {
            let slot = core::cell::RefCell::new(z_owned_subscriber_t::null_value());
            holds_declaration(
                "z_liveliness_declare_subscriber",
                |closure| {
                    let mut made = slot.borrow_mut();
                    let code = z_liveliness_declare_subscriber(
                        session,
                        &mut *made,
                        key,
                        closure,
                        std::ptr::null_mut(),
                    );
                    (code, z_internal_subscriber_check(&*made))
                },
                || {
                    let made: *mut z_owned_subscriber_t = &mut *slot.borrow_mut();
                    z_undeclare_subscriber(made.cast::<z_moved_subscriber_t>());
                },
            );
            let asked = each_refused(|given| {
                let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
                let (code, reached) = refused_at(given, || {
                    z_liveliness_declare_token(session, &mut token, key, std::ptr::null())
                });
                assert_eq!(
                    (code, z_internal_liveliness_token_check(&token)),
                    if reached {
                        (Z_EUNAVAILABLE, false)
                    } else {
                        (Z_OK, true)
                    },
                    "allocation {given}"
                );
                let token: *mut z_owned_liveliness_token_t = &mut token;
                z_liveliness_undeclare_token(token.cast::<z_moved_liveliness_token_t>());
                reached
            });
            assert!(asked > 0, "a token of no memory");
        });
    }

    /// A get of data, with a selector, a value and an attachment another payload shares, and a get
    /// of the tokens, each of a session with nobody to ask, take none of the heap: what the program
    /// hands in is read where it lies (`crate::get::Carried`) and the closure lies in the callback
    /// (`crate::get::reply_callback`), so there is no allocation for a full heap to refuse, and the
    /// get is over within the call with its closure let go of once. Turned red by a get that copies
    /// its key, its selector or a value, or that boxes its closure.
    #[cfg(feature = "query")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_get_asks_a_full_heap_for_nothing() {
        use crate::abi::{z_moved_closure_reply_t, z_owned_closure_reply_t};
        use crate::get::{z_get, z_get_options_default, z_get_options_t};

        // SAFETY: the session and the key `on_a_session` lends, and values of the test's own.
        on_a_session(|session, key| unsafe {
            let mut source = z_owned_bytes_t::null_value();
            let made = z_bytes_copy_from_buf(&mut source, b"value".as_ptr(), 5);
            assert_eq!(made, Z_OK);
            let closure_in = |dropped: &AtomicUsize| z_moved_closure_reply_t {
                _this: z_owned_closure_reply_t {
                    context: context_of(dropped),
                    call: None,
                    drop: Some(count_in_context),
                },
            };
            let of_data = |dropped: &AtomicUsize| {
                let mut closure = closure_in(dropped);
                let shared = || {
                    let mut shared = z_owned_bytes_t::null_value();
                    z_bytes_clone(&mut shared, z_bytes_loan(&source));
                    z_moved_bytes_t { _this: shared }
                };
                let (mut value, mut attachment) = (shared(), shared());
                let mut options: z_get_options_t = std::mem::zeroed();
                z_get_options_default(&mut options);
                options.payload = &mut value;
                options.attachment = &mut attachment;
                options.timeout_ms = 1;
                let answer = refused_at(0, || {
                    z_get(session, key, c"a=1".as_ptr(), &mut closure, &mut options)
                });
                assert!(value._this.handle.is_null() && attachment._this.handle.is_null());
                answer
            };
            #[cfg(feature = "liveliness-get")]
            let of_tokens = |dropped: &AtomicUsize| {
                let mut closure = closure_in(dropped);
                refused_at(0, || {
                    crate::liveliness::z_liveliness_get(
                        session,
                        key,
                        &mut closure,
                        std::ptr::null_mut(),
                    )
                })
            };
            type Get<'a> = &'a dyn Fn(&AtomicUsize) -> (ZResult, bool);
            let gets: &[Get<'_>] = &[
                &of_data,
                #[cfg(feature = "liveliness-get")]
                &of_tokens,
            ];
            for (at, get) in gets.iter().enumerate() {
                let dropped = AtomicUsize::new(0);
                let (code, reached) = get(&dropped);
                assert!(!reached, "get {at}: a get that took memory");
                assert_eq!(code, Z_OK, "get {at}");
                assert_eq!(dropped.load(SeqCst), 1, "get {at}: over within the call");
            }
            drop_payload(source);
        });
    }

    /// An advanced subscriber, plain and with all it may be asked for, its miss listeners of both
    /// forms and its detection of publishers.
    #[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_full_heap_is_answered_by_the_advanced_subscribers_doors() {
        use crate::abi::{z_moved_subscriber_t, z_owned_subscriber_t};
        use crate::advanced::*;
        use crate::sub::{z_internal_subscriber_check, z_undeclare_subscriber};

        // SAFETY: the session and the key `on_a_session` lends, and handles of the test's own.
        on_a_session(|session, key| unsafe {
            for whole in [false, true] {
                let slot = core::cell::RefCell::new(ze_owned_advanced_subscriber_t::null_value());
                holds_declaration(
                    if whole {
                        "an advanced subscriber of all"
                    } else {
                        "an advanced subscriber"
                    },
                    |closure| {
                        let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
                        ze_advanced_subscriber_options_default(&mut options);
                        if whole {
                            ze_advanced_subscriber_history_options_default(&mut options.history);
                            options.recovery.is_enabled = true;
                            options.subscriber_detection = true;
                        }
                        let mut made = slot.borrow_mut();
                        let code = ze_declare_advanced_subscriber(
                            session,
                            &mut *made,
                            key,
                            closure,
                            &mut options,
                        );
                        (code, ze_internal_advanced_subscriber_check(&*made))
                    },
                    || {
                        let made: *mut ze_owned_advanced_subscriber_t = &mut *slot.borrow_mut();
                        ze_undeclare_advanced_subscriber(
                            made.cast::<ze_moved_advanced_subscriber_t>(),
                        );
                    },
                );
            }

            let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
            let dropped = AtomicUsize::new(0);
            let mut closure = sample_closure(&dropped);
            let declared = ze_declare_advanced_subscriber(
                session,
                &mut subscriber,
                key,
                &mut closure,
                std::ptr::null_mut(),
            );
            assert_eq!(declared, Z_OK);
            let on = ze_advanced_subscriber_loan(&subscriber);

            for owned in [true, false] {
                let asked = each_refused(|given| {
                    let dropped = AtomicUsize::new(0);
                    let mut closure = ze_moved_closure_miss_t {
                        _this: ze_owned_closure_miss_t {
                            context: context_of(&dropped),
                            call: None,
                            drop: Some(count_in_context),
                        },
                    };
                    let mut listener = ze_owned_sample_miss_listener_t::null_value();
                    let (code, reached) = refused_at(given, || {
                        if owned {
                            ze_advanced_subscriber_declare_sample_miss_listener(
                                on,
                                &mut listener,
                                &mut closure,
                            )
                        } else {
                            ze_advanced_subscriber_declare_background_sample_miss_listener(
                                on,
                                &mut closure,
                            )
                        }
                    });
                    assert_eq!(
                        (code, dropped.load(SeqCst)),
                        if reached {
                            (Z_EUNAVAILABLE, 1)
                        } else {
                            (Z_OK, 0)
                        },
                        "owned {owned}: allocation {given}"
                    );
                    assert_eq!(
                        ze_internal_sample_miss_listener_check(&listener),
                        owned && !reached
                    );
                    ze_undeclare_sample_miss_listener(&mut ze_moved_sample_miss_listener_t {
                        _this: listener,
                    });
                    reached
                });
                assert!(asked > 0, "a miss listener of no memory");
            }

            let slot = core::cell::RefCell::new(z_owned_subscriber_t::null_value());
            holds_declaration(
                "the detection of publishers",
                |closure| {
                    let mut made = slot.borrow_mut();
                    let code = ze_advanced_subscriber_detect_publishers(
                        on,
                        &mut *made,
                        closure,
                        std::ptr::null_mut(),
                    );
                    (code, z_internal_subscriber_check(&*made))
                },
                || {
                    let made: *mut z_owned_subscriber_t = &mut *slot.borrow_mut();
                    z_undeclare_subscriber(made.cast::<z_moved_subscriber_t>());
                },
            );
            ze_undeclare_advanced_subscriber(&mut ze_moved_advanced_subscriber_t {
                _this: subscriber,
            });
            assert_eq!(dropped.load(SeqCst), 1, "its closure goes with it");
        });
    }

    /// A subscriber whose callback runs on a thread of its own behind a lane of its own.
    #[cfg(feature = "rx-callback-offload")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_full_heap_is_answered_by_an_offloaded_subscribers_declaration() {
        use crate::abi::{z_moved_subscriber_t, z_owned_subscriber_t};
        use crate::offload::wz_capi_c_declare_subscriber_offloaded;
        use crate::sub::{z_internal_subscriber_check, z_undeclare_subscriber};

        // SAFETY: the session and the key `on_a_session` lends, and handles of the test's own.
        on_a_session(|session, key| unsafe {
            let slot = core::cell::RefCell::new(z_owned_subscriber_t::null_value());
            holds_declaration(
                "wz_capi_c_declare_subscriber_offloaded",
                |closure| {
                    let mut made = slot.borrow_mut();
                    let code = wz_capi_c_declare_subscriber_offloaded(
                        session,
                        &mut *made,
                        key,
                        closure,
                        std::ptr::null_mut(),
                        std::ptr::null(),
                    );
                    (code, z_internal_subscriber_check(&*made))
                },
                || {
                    let made: *mut z_owned_subscriber_t = &mut *slot.borrow_mut();
                    z_undeclare_subscriber(made.cast::<z_moved_subscriber_t>());
                },
            );
        });
    }
}
