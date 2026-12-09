// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a get through a querier moves in, measured over TCP between two sessions: the payload,
//! the attachment and an encoding with a schema reach the peer's queryable as the program wrote
//! them, the program's slots are left empty, and the reply closure's context is the program's
//! alone: handed back to its drop once, and never let go by the library.
//!
//! zenoh-pico steals the moved encoding and drops the moved bytes at every exit
//! (`vendor/zenoh-pico/src/api/api.c` @ `encoding = _z_encoding_steal(&opt.encoding->_this._val);`),
//! and calls the closure's drop with its context, which it never frees. The context here is a
//! `static`, so a library that let it go as if it were its own aborts the process, and one that
//! wrote over it hands the drop another pointer.

// These ask with a querier and answer with a queryable, so they need both ends.
#![cfg(all(feature = "peer", feature = "query", feature = "queryable"))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use wz_capi_pico::matching::z_matching_status_t;
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close,
    z_closure_query, z_closure_reply, z_config_default, z_config_loan_mut, z_config_move,
    z_declare_querier, z_declare_queryable, z_encoding_from_str, z_encoding_move,
    z_encoding_to_string, z_internal_bytes_check, z_internal_encoding_check, z_loaned_bytes_t,
    z_loaned_query_t, z_loaned_reply_t, z_open, z_owned_bytes_t, z_owned_config_t,
    z_owned_encoding_t, z_owned_querier_t, z_owned_queryable_t, z_owned_session_t, z_owned_slice_t,
    z_querier_get, z_querier_get_matching_status, z_querier_get_options_default,
    z_querier_get_options_t, z_querier_loan, z_querier_move, z_query_attachment, z_query_encoding,
    z_query_payload, z_query_reply, z_session_drop, z_session_loan, z_session_loan_mut,
    z_session_move, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move,
    z_undeclare_querier, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_host_test_support::free_port;

const KEY: &std::ffi::CStr = c"demo/moved/parts";
const BODY: &[u8] = b"query\0body";
const ATTACHMENT: &[u8] = b"req-att";
const ENCODING: &std::ffi::CStr = c"application/octet-stream;demo.moved.request";

/// What the queryable read of one query: its payload, its attachment and its encoding rendered as
/// `z_encoding_to_string` renders it, `None` for a part the query did not carry; an encoding the
/// query did not carry reads as the default.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Read {
    payload: Option<Vec<u8>>,
    attachment: Option<Vec<u8>>,
    encoding: Option<String>,
}

static READ: Mutex<Vec<Read>> = Mutex::new(Vec::new());

/// The reply closure's context: a `static`, which no allocator handed out, so freeing it aborts.
struct GetState {
    drops: AtomicU32,
    /// The context the last drop was handed.
    dropped_with: AtomicPtr<c_void>,
}

static GET_STATE: GetState = GetState {
    drops: AtomicU32::new(0),
    dropped_with: AtomicPtr::new(std::ptr::null_mut()),
};

fn state_context() -> *mut c_void {
    std::ptr::addr_of!(GET_STATE).cast_mut().cast()
}

/// The bytes of `bytes`, `None` for none or for no bytes: a query that carries no value or no
/// attachment reads as one whose part is empty, as zenoh-pico's does.
unsafe fn bytes_of(bytes: *const z_loaned_bytes_t) -> Option<Vec<u8>> {
    if bytes.is_null() {
        return None;
    }
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(bytes, &mut slice) != Z_OK {
        return None;
    }
    let loaned = z_slice_loan(&slice);
    let data = z_slice_data(loaned);
    let out = if data.is_null() {
        Vec::new()
    } else {
        std::slice::from_raw_parts(data, z_slice_len(loaned)).to_vec()
    };
    z_slice_drop(z_slice_move(&mut slice));
    (!out.is_empty()).then_some(out)
}

unsafe extern "C" fn on_query(query: *const z_loaned_query_t, _ctx: *mut c_void) {
    let encoding = z_query_encoding(query);
    let encoding = if encoding.is_null() {
        None
    } else {
        let mut out: wz_capi_pico::z_owned_string_t = std::mem::zeroed();
        assert_eq!(z_encoding_to_string(encoding, &mut out), Z_OK);
        let loaned = wz_capi_pico::z_string_loan(&out);
        let text = String::from_utf8_lossy(std::slice::from_raw_parts(
            wz_capi_pico::z_string_data(loaned).cast::<u8>(),
            wz_capi_pico::z_string_len(loaned),
        ))
        .into_owned();
        wz_capi_pico::z_string_drop(wz_capi_pico::z_string_move(&mut out));
        Some(text)
    };
    READ.lock().unwrap().push(Read {
        payload: bytes_of(z_query_payload(query)),
        attachment: bytes_of(z_query_attachment(query)),
        encoding,
    });
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, KEY.as_ptr()), Z_OK);
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"ack".as_ptr()), Z_OK);
    z_query_reply(
        query,
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut payload),
        std::ptr::null(),
    );
}

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {}

/// The closure's drop: the get's end. Records the context it was handed and writes through it, as
/// a program's drop does.
unsafe extern "C" fn on_reply_drop(ctx: *mut c_void) {
    GET_STATE.dropped_with.store(ctx, Ordering::SeqCst);
    if let Some(state) = ctx.cast::<GetState>().as_ref() {
        state.drops.fetch_add(1, Ordering::SeqCst);
    }
}

unsafe fn open_with(key: u8, endpoint: &std::ffi::CStr) -> Option<z_owned_session_t> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    (z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK).then_some(session)
}

/// One get through `querier` with `options`, its closure's context the `static` state; returns
/// once the drop has run, or panics past the get's own timeout.
unsafe fn get(querier: &z_owned_querier_t, options: &mut z_querier_get_options_t) {
    let before = GET_STATE.drops.load(Ordering::SeqCst);
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_reply_drop),
            state_context()
        ),
        Z_OK
    );
    assert_eq!(
        z_querier_get(
            z_querier_loan(querier),
            std::ptr::null(),
            wz_capi_pico::z_closure_reply_move(&mut closure),
            options,
        ),
        Z_OK
    );
    for _ in 0..1500 {
        if GET_STATE.drops.load(Ordering::SeqCst) > before {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("a get did not end within 15 s, past its own timeout");
}

/// A get whose options move a payload, an attachment and an encoding with a schema sends the three
/// as the program wrote them, empties the program's slots, and hands its closure's `static`
/// context to the drop once, unchanged; a plain get on the same querier carries none of them.
/// Turned red by an encoding sent without its id or schema, a part read from another slot of the
/// options, a moved slot left holding its value, or a context the library frees or overwrites.
#[test]
fn a_querier_get_sends_what_its_options_move_and_leaves_the_context_to_the_program() {
    let _program = crate::programs::admit();
    let port = free_port();
    let endpoint = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();

    unsafe {
        let mut responder = open_with(Z_CONFIG_LISTEN_KEY, &endpoint).expect("listener z_open");
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        let mut qclosure = std::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut qclosure, Some(on_query), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut qke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut qke, KEY.as_ptr()), Z_OK);
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&responder),
                &mut queryable,
                z_view_keyexpr_loan(&qke),
                wz_capi_pico::z_closure_query_move(&mut qclosure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let mut getter = None;
        for _ in 0..250 {
            if let Some(session) = open_with(Z_CONFIG_CONNECT_KEY, &endpoint) {
                getter = Some(session);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut getter = getter.expect("getter z_open never succeeded");
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, KEY.as_ptr()), Z_OK);
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                z_session_loan(&getter),
                &mut querier,
                z_view_keyexpr_loan(&ke),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        // The queryable's declaration has reached the querier once its write filter matches.
        let mut status = z_matching_status_t { matching: false };
        for _ in 0..500 {
            assert_eq!(
                z_querier_get_matching_status(z_querier_loan(&querier), &mut status),
                Z_OK
            );
            if status.matching {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(status.matching, "the queryable never matched the querier");

        // The get with every part moved in.
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        let mut attachment: z_owned_bytes_t = std::mem::zeroed();
        let mut encoding: z_owned_encoding_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut payload, BODY.as_ptr(), BODY.len()),
            Z_OK
        );
        assert_eq!(
            z_bytes_copy_from_buf(&mut attachment, ATTACHMENT.as_ptr(), ATTACHMENT.len()),
            Z_OK
        );
        assert_eq!(z_encoding_from_str(&mut encoding, ENCODING.as_ptr()), Z_OK);
        let mut options: z_querier_get_options_t = std::mem::zeroed();
        z_querier_get_options_default(&mut options);
        options.payload = z_bytes_move(&mut payload);
        options.attachment = z_bytes_move(&mut attachment);
        options.encoding = z_encoding_move(&mut encoding).cast();
        get(&querier, &mut options);
        assert!(!z_internal_bytes_check(&payload), "the payload is moved in");
        assert!(
            !z_internal_bytes_check(&attachment),
            "the attachment is moved in"
        );
        assert!(
            !z_internal_encoding_check(&encoding),
            "the encoding is moved in"
        );

        // The plain get: nothing moved.
        let mut plain: z_querier_get_options_t = std::mem::zeroed();
        z_querier_get_options_default(&mut plain);
        get(&querier, &mut plain);

        assert_eq!(
            GET_STATE.drops.load(Ordering::SeqCst),
            2,
            "one drop per get"
        );
        assert_eq!(
            GET_STATE.dropped_with.load(Ordering::SeqCst),
            state_context(),
            "the drop is handed the program's context as it gave it"
        );
        let read = READ.lock().unwrap().clone();
        assert_eq!(
            read,
            vec![
                Read {
                    payload: Some(BODY.to_vec()),
                    attachment: Some(ATTACHMENT.to_vec()),
                    encoding: Some(ENCODING.to_str().unwrap().to_owned()),
                },
                Read {
                    payload: None,
                    attachment: None,
                    encoding: Some("zenoh/bytes".to_owned()),
                },
            ],
            "the queryable reads each part as the program moved it, and none of a plain get"
        );

        z_undeclare_querier(z_querier_move(&mut querier));
        wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(&mut queryable));
        z_close(z_session_loan_mut(&mut getter), std::ptr::null());
        z_close(z_session_loan_mut(&mut responder), std::ptr::null());
        z_session_drop(z_session_move(&mut getter));
        z_session_drop(z_session_move(&mut responder));
    }
}
