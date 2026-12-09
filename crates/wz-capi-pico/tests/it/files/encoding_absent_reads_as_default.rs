// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A sample that carried no encoding reads as the default encoding, measured over TCP between two
//! sessions, right after one that carried an encoding with a schema: a get's second reply, and a
//! subscriber's second sample.
//!
//! zenoh-pico's sample holds its encoding by value, the null encoding when the message carried
//! none, and `z_sample_encoding` answers its address
//! (`vendor/zenoh-pico/src/api/api.c` @ `z_sample_encoding(const z_loaned_sample_t *sample) { return &sample->encoding; }`):
//! never NULL, and equal to `z_encoding_loan_default()`. A program compares it without a check
//! for NULL.

// These ask with a querier, answer with a queryable and publish to a subscriber.
#![cfg(all(feature = "peer", feature = "query", feature = "queryable"))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use wz_capi_pico::matching::z_matching_status_t;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_query, z_closure_reply,
    z_closure_sample, z_config_default, z_config_loan_mut, z_config_move, z_declare_querier,
    z_declare_queryable, z_declare_subscriber, z_encoding_equals, z_encoding_from_str,
    z_encoding_loan_default, z_encoding_move, z_encoding_to_string, z_loaned_encoding_t,
    z_loaned_query_t, z_loaned_reply_t, z_loaned_sample_t, z_open, z_owned_config_t,
    z_owned_encoding_t, z_owned_querier_t, z_owned_queryable_t, z_owned_session_t,
    z_owned_subscriber_t, z_put, z_put_options_default, z_put_options_t, z_querier_get,
    z_querier_get_matching_status, z_querier_get_options_default, z_querier_get_options_t,
    z_querier_loan, z_querier_move, z_query_reply, z_query_reply_options_default,
    z_query_reply_options_t, z_reply_is_ok, z_reply_ok, z_sample_encoding, z_session_drop,
    z_session_loan, z_session_loan_mut, z_session_move, z_undeclare_querier,
    z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_host_test_support::free_port;

const QUERY_KEY: &std::ffi::CStr = c"demo/encoding/absent/query";
const PUT_KEY: &std::ffi::CStr = c"demo/encoding/absent/put";
const CARRIED: &std::ffi::CStr = c"text/plain;demo.encoding.carried";

/// How a sample's encoding read: whether the accessor answered NULL, whether it equals the
/// default encoding, and its rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    null: bool,
    default: bool,
    rendered: String,
}

/// How the encoding a sample's accessor answered reads.
unsafe fn seen(encoding: *const z_loaned_encoding_t) -> Seen {
    let mut out: wz_capi_pico::z_owned_string_t = std::mem::zeroed();
    assert_eq!(z_encoding_to_string(encoding, &mut out), Z_OK);
    let loaned = wz_capi_pico::z_string_loan(&out);
    let rendered = String::from_utf8_lossy(std::slice::from_raw_parts(
        wz_capi_pico::z_string_data(loaned).cast::<u8>(),
        wz_capi_pico::z_string_len(loaned),
    ))
    .into_owned();
    wz_capi_pico::z_string_drop(wz_capi_pico::z_string_move(&mut out));
    Seen {
        null: encoding.is_null(),
        default: !encoding.is_null() && z_encoding_equals(encoding, z_encoding_loan_default()),
        rendered,
    }
}

/// What the default encoding reads as.
fn default_seen() -> Seen {
    Seen {
        null: false,
        default: true,
        rendered: "zenoh/bytes".to_owned(),
    }
}

/// What the carried encoding reads as.
fn carried_seen() -> Seen {
    Seen {
        null: false,
        default: false,
        rendered: CARRIED.to_str().unwrap().to_owned(),
    }
}

static REPLIES: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
static SAMPLES: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
static QUERIES: AtomicU32 = AtomicU32::new(0);
static GETS_ENDED: AtomicU32 = AtomicU32::new(0);

/// The queryable: the first query is answered with the carried encoding, every later one with
/// none.
unsafe extern "C" fn on_query(query: *const z_loaned_query_t, _ctx: *mut c_void) {
    let first = QUERIES.fetch_add(1, Ordering::SeqCst) == 0;
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, QUERY_KEY.as_ptr()), Z_OK);
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"reply".as_ptr()), Z_OK);
    let mut options: z_query_reply_options_t = std::mem::zeroed();
    z_query_reply_options_default(&mut options);
    let mut encoding: z_owned_encoding_t = std::mem::zeroed();
    if first {
        assert_eq!(z_encoding_from_str(&mut encoding, CARRIED.as_ptr()), Z_OK);
        options.encoding = z_encoding_move(&mut encoding);
    }
    assert_eq!(
        z_query_reply(
            query,
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut payload),
            &options,
        ),
        Z_OK
    );
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {
    if z_reply_is_ok(reply) {
        let read = seen(z_sample_encoding(z_reply_ok(reply)));
        REPLIES.lock().unwrap().push(read);
    }
}

unsafe extern "C" fn on_reply_drop(_ctx: *mut c_void) {
    GETS_ENDED.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, _ctx: *mut c_void) {
    let read = seen(z_sample_encoding(sample));
    SAMPLES.lock().unwrap().push(read);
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

/// A session dialling `endpoint`, retried while the listener comes up.
unsafe fn dial(endpoint: &std::ffi::CStr) -> z_owned_session_t {
    for _ in 0..250 {
        if let Some(session) = open_with(Z_CONFIG_CONNECT_KEY, endpoint) {
            return session;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the dialling z_open never succeeded");
}

/// One plain get through `querier`; returns once its closure's drop has run.
unsafe fn get(querier: &z_owned_querier_t) {
    let before = GETS_ENDED.load(Ordering::SeqCst);
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_reply_drop),
            std::ptr::null_mut()
        ),
        Z_OK
    );
    let mut options: z_querier_get_options_t = std::mem::zeroed();
    z_querier_get_options_default(&mut options);
    assert_eq!(
        z_querier_get(
            z_querier_loan(querier),
            std::ptr::null(),
            wz_capi_pico::z_closure_reply_move(&mut closure),
            &mut options,
        ),
        Z_OK
    );
    for _ in 0..1500 {
        if GETS_ENDED.load(Ordering::SeqCst) > before {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("a get did not end within 15 s, past its own timeout");
}

/// A get's reply that carried no encoding, after one of the same querier that carried an encoding
/// with a schema, reads as the default encoding: not NULL, equal to `z_encoding_loan_default()`,
/// rendered `zenoh/bytes`. Turned red by an accessor that answers NULL for an encoding the reply
/// did not carry, or one that reads the encoding an earlier reply carried.
#[test]
fn a_reply_with_no_encoding_after_one_with_an_encoding_reads_as_the_default() {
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
        assert_eq!(z_view_keyexpr_from_str(&mut qke, QUERY_KEY.as_ptr()), Z_OK);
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

        let mut getter = dial(&endpoint);
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, QUERY_KEY.as_ptr()), Z_OK);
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

        get(&querier);
        get(&querier);

        assert_eq!(
            REPLIES.lock().unwrap().clone(),
            vec![carried_seen(), default_seen()],
            "the first reply reads the encoding it carried, the second the default"
        );

        z_undeclare_querier(z_querier_move(&mut querier));
        wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(&mut queryable));
        z_close(z_session_loan_mut(&mut getter), std::ptr::null());
        z_close(z_session_loan_mut(&mut responder), std::ptr::null());
        z_session_drop(z_session_move(&mut getter));
        z_session_drop(z_session_move(&mut responder));
    }
}

/// A put of `payload` on `key` through `session`, with `encoding` moved in when one is given.
unsafe fn put(
    session: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    encoding: Option<&std::ffi::CStr>,
) {
    let mut payload = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, c"sample".as_ptr()),
        Z_OK
    );
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    let mut owned: z_owned_encoding_t = std::mem::zeroed();
    if let Some(encoding) = encoding {
        assert_eq!(z_encoding_from_str(&mut owned, encoding.as_ptr()), Z_OK);
        options.encoding = z_encoding_move(&mut owned).cast();
    }
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(key),
            z_bytes_move(&mut payload),
            &options,
        ),
        Z_OK
    );
}

/// Wait until the subscriber has more than `count` samples.
fn samples_past(count: usize) -> bool {
    for _ in 0..500 {
        if SAMPLES.lock().unwrap().len() > count {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// A subscriber's sample that carried no encoding, after one that carried an encoding with a
/// schema, reads as the default encoding. Turned red as the get's reply above is.
#[test]
fn a_sample_with_no_encoding_after_one_with_an_encoding_reads_as_the_default() {
    let _program = crate::programs::admit();
    let port = free_port();
    let endpoint = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();

    unsafe {
        let mut listener = open_with(Z_CONFIG_LISTEN_KEY, &endpoint).expect("listener z_open");
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut ske: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ske, PUT_KEY.as_ptr()), Z_OK);
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&listener),
                &mut subscriber,
                z_view_keyexpr_loan(&ske),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let mut publisher = dial(&endpoint);
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, PUT_KEY.as_ptr()), Z_OK);
        // Put with the encoding until the subscriber's declaration has reached the publisher.
        let mut reached = false;
        for _ in 0..250 {
            put(&publisher, &ke, Some(CARRIED));
            if samples_past(0) {
                reached = true;
                break;
            }
        }
        assert!(reached, "the subscriber never received a sample");
        let before = SAMPLES.lock().unwrap().len();
        put(&publisher, &ke, None);
        assert!(samples_past(before), "the plain sample never arrived");

        let samples = SAMPLES.lock().unwrap().clone();
        assert!(
            samples[..before].iter().all(|read| *read == carried_seen()),
            "every sample put with the encoding reads it: {samples:?}"
        );
        assert_eq!(
            samples.last(),
            Some(&default_seen()),
            "the sample put with none reads the default: {samples:?}"
        );

        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        z_close(z_session_loan_mut(&mut publisher), std::ptr::null());
        z_close(z_session_loan_mut(&mut listener), std::ptr::null());
        z_session_drop(z_session_move(&mut publisher));
        z_session_drop(z_session_move(&mut listener));
    }
}
