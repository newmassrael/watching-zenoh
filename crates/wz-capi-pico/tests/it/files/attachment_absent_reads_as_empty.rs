// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A sample that carried no attachment reads as an empty attachment, measured between two
//! sessions of the simulated world (`support/program_world.rs`) over the program's transport,
//! right after one that carried an attachment.
//!
//! zenoh-pico's sample holds its attachment by value, the empty bytes when the message carried
//! none, and `z_sample_attachment` answers its address
//! (`vendor/zenoh-pico/src/api/api.c` @ `z_sample_attachment(const z_loaned_sample_t *sample) { return &sample->attachment; }`):
//! never NULL. Its own attachment examples hand the answer to the bytes calls without a check for
//! NULL (`vendor/zenoh-pico/examples/unix/c11/z_sub_attachment.c` @ `ze_deserializer_from_bytes(attachment);`).

// The two sessions run in the simulated world: driven by the program on its own time, linked by
// its transport.
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::c_void;
use std::sync::Mutex;

use wz_capi_pico::matching::{z_matching_status_t, z_publisher_get_matching_status};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_len, z_bytes_move, z_bytes_to_string, z_closure_sample,
    z_config_default, z_declare_publisher, z_declare_subscriber, z_loaned_bytes_t,
    z_loaned_sample_t, z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_owned_string_t,
    z_owned_subscriber_t, z_publisher_drop, z_publisher_loan, z_publisher_move, z_put,
    z_put_options_default, z_put_options_t, z_sample_attachment, z_session_loan, z_string_data,
    z_string_drop, z_string_len, z_string_loan, z_string_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
};

use crate::streams::Streams;
use crate::world::World;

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

/// A config at its defaults, which the world's streams give a locator and a transport.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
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

/// How many samples the subscriber has read.
fn samples() -> usize {
    SAMPLES.lock().unwrap().len()
}

/// Whether `publisher` counts a peer's subscriber on its key: the subscriber's declaration has
/// reached the publisher's session, so a put of that session on the key is sent to it.
unsafe fn matching(publisher: &z_owned_publisher_t) -> bool {
    let mut status = z_matching_status_t { matching: false };
    assert_eq!(
        z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status),
        Z_OK
    );
    status.matching
}

/// A subscriber's sample that carried no attachment, after one that carried an attachment, reads
/// as an empty attachment: not NULL, of length 0, converted to an empty string. Turned red by an
/// accessor that answers NULL for an attachment the sample did not carry, or one that reads the
/// attachment an earlier sample carried.
#[test]
fn a_sample_with_no_attachment_after_one_with_an_attachment_reads_as_empty() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    unsafe {
        let listener = streams.open_listening(&world, &mut config());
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
                z_session_loan(&*listener),
                &mut subscriber,
                z_view_keyexpr_loan(&ske),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let publisher = streams.open_dialling(&world, &mut config());
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, PUT_KEY.as_ptr()), Z_OK);
        let mut probe: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*publisher),
                &mut probe,
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
            ),
            Z_OK
        );
        world.until(
            "the subscriber's declaration to reach the publisher",
            || matching(&probe),
        );

        put(&publisher, &ke, Some(CARRIED));
        world.until("the sample put with the attachment", || samples() > 0);
        put(&publisher, &ke, None);
        world.until("the sample put with none", || samples() > 1);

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
        assert_eq!(
            SAMPLES.lock().unwrap().clone(),
            vec![carried, empty],
            "the sample put with the attachment reads it, the one put with none reads it empty"
        );

        z_publisher_drop(z_publisher_move(&mut probe));
        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        world.close(publisher);
        world.close(listener);
    }
}
