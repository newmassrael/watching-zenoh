// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A sample that carried no attachment reads as an empty attachment, measured over TCP between two
//! sessions, right after one that carried an attachment.
//!
//! zenoh-pico's sample holds its attachment by value, the empty bytes when the message carried
//! none, and `z_sample_attachment` answers its address
//! (`vendor/zenoh-pico/src/api/api.c` @ `z_sample_attachment(const z_loaned_sample_t *sample) { return &sample->attachment; }`):
//! never NULL. Its own attachment examples hand the answer to the bytes calls without a check for
//! NULL (`vendor/zenoh-pico/examples/unix/c11/z_sub_attachment.c` @ `ze_deserializer_from_bytes(attachment);`).

#![cfg(feature = "peer")]

use std::ffi::c_void;
use std::sync::Mutex;
use std::time::Duration;

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_len, z_bytes_move, z_bytes_to_string, z_close, z_closure_sample,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber, z_loaned_bytes_t,
    z_loaned_sample_t, z_open, z_owned_config_t, z_owned_session_t, z_owned_string_t,
    z_owned_subscriber_t, z_put, z_put_options_default, z_put_options_t, z_sample_attachment,
    z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_string_data,
    z_string_drop, z_string_len, z_string_loan, z_string_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_host_test_support::free_port;

const PUT_KEY: &std::ffi::CStr = c"demo/attachment/absent";
const CARRIED: &std::ffi::CStr = c"carried";

/// How a sample's attachment read: whether the accessor answered NULL, its length, and its text
/// when `z_bytes_to_string` converted it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    null: bool,
    len: usize,
    text: Option<String>,
}

/// How the attachment a sample's accessor answered reads, through the calls a program makes.
unsafe fn seen(attachment: *const z_loaned_bytes_t) -> Seen {
    let mut out: z_owned_string_t = std::mem::zeroed();
    let text = (z_bytes_to_string(attachment, &mut out) == Z_OK).then(|| {
        let loaned = z_string_loan(&out);
        let text = String::from_utf8_lossy(std::slice::from_raw_parts(
            z_string_data(loaned).cast::<u8>(),
            z_string_len(loaned),
        ))
        .into_owned();
        z_string_drop(z_string_move(&mut out));
        text
    });
    Seen {
        null: attachment.is_null(),
        len: z_bytes_len(attachment),
        text,
    }
}

static SAMPLES: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, _ctx: *mut c_void) {
    let read = seen(z_sample_attachment(sample));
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

/// A put on `key` through `session`, with `attachment` moved in when one is given.
unsafe fn put(
    session: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    attachment: Option<&std::ffi::CStr>,
) {
    let mut payload = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, c"sample".as_ptr()),
        Z_OK
    );
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    let mut owned = std::mem::zeroed();
    if let Some(attachment) = attachment {
        assert_eq!(z_bytes_copy_from_str(&mut owned, attachment.as_ptr()), Z_OK);
        options.attachment = z_bytes_move(&mut owned);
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

/// A subscriber's sample that carried no attachment, after one that carried an attachment, reads
/// as an empty attachment: not NULL, of length 0, converted to an empty string. Turned red by an
/// accessor that answers NULL for an attachment the sample did not carry, or one that reads the
/// attachment an earlier sample carried.
#[test]
fn a_sample_with_no_attachment_after_one_with_an_attachment_reads_as_empty() {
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
        // Put with the attachment until the subscriber's declaration has reached the publisher.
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

        let carried = Seen {
            null: false,
            len: CARRIED.to_bytes().len(),
            text: Some(CARRIED.to_str().unwrap().to_owned()),
        };
        let empty = Seen {
            null: false,
            len: 0,
            text: Some(String::new()),
        };
        let samples = SAMPLES.lock().unwrap().clone();
        assert!(
            samples[..before].iter().all(|read| *read == carried),
            "every sample put with the attachment reads it: {samples:?}"
        );
        assert_eq!(
            samples.last(),
            Some(&empty),
            "the sample put with none reads an empty attachment: {samples:?}"
        );

        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        z_close(z_session_loan_mut(&mut publisher), std::ptr::null());
        z_close(z_session_loan_mut(&mut listener), std::ptr::null());
        z_session_drop(z_session_move(&mut publisher));
        z_session_drop(z_session_move(&mut listener));
    }
}
