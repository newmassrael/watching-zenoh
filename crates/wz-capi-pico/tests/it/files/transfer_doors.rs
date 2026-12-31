// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A message larger than one frame through the `zext_transfer_*` doors, driven as a C program
//! drives them: the sender cuts it into segments and protects each as a frame of its own, and the
//! receiver judges each frame and joins the segments back into the message.
//!
//! Each side is made from its own door over a protection made from the end-to-end door, so what a
//! unit test of either side cannot show is shown here: that the frames one side hands out are the
//! frames the other joins, over the C structs alone, and, between two sessions, that the put door
//! puts each frame on a real publisher as one sample, in order. The profiles are synthetic.
//!
//! The two sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

#![cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]

use std::ffi::{c_void, CString};

use wz_capi_pico::e2e_receiver::{
    zext_e2e_receiver_move, zext_e2e_receiver_new, zext_owned_e2e_receiver_t,
};
use wz_capi_pico::e2e_sender::{
    zext_e2e_sender_move, zext_e2e_sender_new, zext_owned_e2e_sender_t,
};
use wz_capi_pico::result::{ZResult, Z_OK};
use wz_capi_pico::transfer_receiver::{
    zext_owned_transfer_receiver_t, zext_transfer_receipt_t, zext_transfer_receiver_drop,
    zext_transfer_receiver_loan, zext_transfer_receiver_move, zext_transfer_receiver_new_in,
    zext_transfer_receiver_receive, zext_transfer_receiver_storage_size, zext_transfer_shape_t,
    ZEXT_TRANSFER_CLOSING, ZEXT_TRANSFER_WHOLE,
};
use wz_capi_pico::transfer_sender::{
    zext_owned_transfer_sender_t, zext_transfer_result_t, zext_transfer_sender_drop,
    zext_transfer_sender_loan, zext_transfer_sender_move, zext_transfer_sender_new,
    zext_transfer_sender_options_t, zext_transfer_sender_split,
};

/// A CRC-16 over a one-byte counter, a two-byte length and the payload.
const PROTECTION: &str = r#"{
  "name": "syn-transfer",
  "fields": [
    {"name": "crc", "bytes": 2},
    {"name": "counter", "bytes": 1},
    {"name": "length", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 16, "poly": "0x8005", "init": "0x0000",
          "refin": true, "refout": true, "xorout": "0x0000",
          "cover": ["counter", "length", "@payload"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 0}
}"#;

/// A mark, a one-byte number, a two-byte size and an offset in segments of 4 bytes, and a last
/// flag.
const SEGMENTS: &str = concat!(
    r#"{"name":"t","segments":{"fields":["#,
    r#"{"name":"mark","bytes":1,"equals":"0x5A"},"#,
    r#"{"name":"number","bytes":1},"#,
    r#"{"name":"size","bytes":2},"#,
    r#"{"name":"at","bytes":2},"#,
    r#"{"name":"end","bytes":1}],"#,
    r#""transfer":"number","total":"size","offset":"at","last":"end","#,
    r#""offset_unit":"segments","segment_bytes":4,"total_max":64}}"#
);

/// The bytes of each segment but a message's last.
const SEGMENT_BYTES: usize = 4;

fn message(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 + 3) as u8).collect()
}

/// A sender made through its door, numbering from `first`.
unsafe fn sender(first: u64) -> zext_owned_transfer_sender_t {
    let profile = CString::new(PROTECTION).unwrap();
    let values = CString::new("{}").unwrap();
    let mut protection: zext_owned_e2e_sender_t = std::mem::zeroed();
    assert_eq!(
        zext_e2e_sender_new(
            &mut protection,
            profile.as_ptr(),
            values.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    let segments = CString::new(SEGMENTS).unwrap();
    let options = zext_transfer_sender_options_t {
        first_transfer: first,
        ..zext_transfer_sender_options_t::default()
    };
    let mut made: zext_owned_transfer_sender_t = std::mem::zeroed();
    assert_eq!(
        zext_transfer_sender_new(
            &mut made,
            zext_e2e_sender_move(&mut protection),
            segments.as_ptr(),
            values.as_ptr(),
            SEGMENT_BYTES,
            &options,
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    made
}

/// A receiver made through its door over `storage`, which it sizes, of one stream, on the library's
/// clock.
unsafe fn receiver(storage: &mut Vec<u8>) -> zext_owned_transfer_receiver_t {
    receiver_on(storage, std::ptr::null())
}

/// [`receiver`] on the program's time base `time_base`, null for the library's clock.
pub(super) unsafe fn receiver_on(
    storage: &mut Vec<u8>,
    time_base: *const c_void,
) -> zext_owned_transfer_receiver_t {
    let shape = zext_transfer_shape_t {
        total_max: 64,
        segment_bytes: SEGMENT_BYTES,
        streams: 1,
        ..zext_transfer_shape_t::default()
    };
    let mut bytes = 0usize;
    assert_eq!(
        zext_transfer_receiver_storage_size(&shape, &mut bytes),
        Z_OK
    );
    storage.resize(bytes, 0);
    let profile = CString::new(PROTECTION).unwrap();
    let mut judge: zext_owned_e2e_receiver_t = std::mem::zeroed();
    assert_eq!(
        zext_e2e_receiver_new(
            &mut judge,
            profile.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    let segments = CString::new(SEGMENTS).unwrap();
    let mut made: zext_owned_transfer_receiver_t = std::mem::zeroed();
    assert_eq!(
        zext_transfer_receiver_new_in(
            &mut made,
            storage.as_mut_ptr(),
            storage.len(),
            &shape,
            zext_e2e_receiver_move(&mut judge),
            segments.as_ptr(),
            time_base.cast(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    made
}

/// Each frame received in order; the message the last one completed, if one did.
unsafe fn joined(receiver: &zext_owned_transfer_receiver_t, frames: &[Vec<u8>]) -> Option<Vec<u8>> {
    let mut whole = None;
    for frame in frames {
        let mut receipt = zext_transfer_receipt_t::default();
        assert_eq!(
            zext_transfer_receiver_receive(
                zext_transfer_receiver_loan(receiver),
                0,
                frame.as_ptr(),
                frame.len(),
                &mut receipt,
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        whole = matches!(receipt.outcome, ZEXT_TRANSFER_CLOSING | ZEXT_TRANSFER_WHOLE)
            .then(|| std::slice::from_raw_parts(receipt.message, receipt.message_len).to_vec());
    }
    whole
}

unsafe extern "C" fn collect(frame: *const u8, len: usize, context: *mut c_void) -> ZResult {
    let frames = &mut *context.cast::<Vec<Vec<u8>>>();
    frames.push(std::slice::from_raw_parts(frame, len).to_vec());
    Z_OK
}

/// The frames one split through the door handed out, and its result.
unsafe fn split(
    sender: &zext_owned_transfer_sender_t,
    msg: &[u8],
) -> (Vec<Vec<u8>>, zext_transfer_result_t) {
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let mut result = zext_transfer_result_t::default();
    assert_eq!(
        zext_transfer_sender_split(
            zext_transfer_sender_loan(sender),
            msg.as_ptr(),
            msg.len(),
            Some(collect),
            std::ptr::from_mut(&mut frames).cast::<c_void>(),
            &mut result,
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    (frames, result)
}

#[test]
fn the_frames_one_door_hands_out_are_joined_by_the_other() {
    let _program = crate::programs::admit();
    // SAFETY: every handle is made by its door and dropped before the test returns, and the
    // receiver's storage outlives it.
    unsafe {
        let mut sending = sender(5);
        let mut storage = Vec::new();
        let mut receiving = receiver(&mut storage);

        let first = message(30);
        let (frames, result) = split(&sending, &first);
        assert_eq!((result.transfer, result.segments, result.sent), (5, 8, 8));
        assert_eq!(frames.len(), 8);
        assert_eq!(
            joined(&receiving, &frames).as_deref(),
            Some(first.as_slice())
        );

        // The next message carries the next number and is joined as a transfer of its own.
        let second = message(9);
        let (frames, result) = split(&sending, &second);
        assert_eq!((result.transfer, result.segments, result.sent), (6, 3, 3));
        assert_eq!(
            joined(&receiving, &frames).as_deref(),
            Some(second.as_slice())
        );

        // A message of one segment is one frame, joined whole by it.
        let small = message(3);
        let (frames, _) = split(&sending, &small);
        assert_eq!(frames.len(), 1);
        assert_eq!(
            joined(&receiving, &frames).as_deref(),
            Some(small.as_slice())
        );

        zext_transfer_sender_drop(zext_transfer_sender_move(&mut sending));
        zext_transfer_receiver_drop(zext_transfer_receiver_move(&mut receiving));
    }
}

// The sessions are driven by the program on its own time over the program's transport.
#[cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]
#[cfg(feature = "link-tcp")]
mod between_sessions {
    use std::ffi::{c_void, CStr};
    use std::sync::{Arc, Mutex};

    use wz_capi_pico::result::Z_OK;
    use wz_capi_pico::transfer_receiver::{
        zext_transfer_receiver_drop, zext_transfer_receiver_move,
    };
    use wz_capi_pico::transfer_sender::{
        zext_transfer_result_t, zext_transfer_sender_drop, zext_transfer_sender_loan,
        zext_transfer_sender_move, zext_transfer_sender_put,
    };
    use wz_capi_pico::{
        z_bytes_copy_from_buf, z_bytes_move, z_bytes_to_slice, z_closure_sample,
        z_closure_sample_move, z_config_default, z_declare_publisher, z_declare_subscriber,
        z_loaned_sample_t, z_owned_config_t, z_owned_publisher_t, z_owned_slice_t,
        z_owned_subscriber_t, z_publisher_loan, z_publisher_move, z_publisher_put,
        z_sample_payload, z_session_loan, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan,
        z_slice_move, z_subscriber_move, z_undeclare_publisher, z_undeclare_subscriber,
        z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    };

    use super::{joined, message, receiver, sender};
    use crate::streams::Streams;
    use crate::world::World;

    type Seen = Arc<Mutex<Vec<Vec<u8>>>>;

    unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let seen = &*context.cast::<Seen>();
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        if z_bytes_to_slice(z_sample_payload(sample), &mut slice) == Z_OK {
            let loaned = z_slice_loan(&slice);
            let (data, len) = (z_slice_data(loaned), z_slice_len(loaned));
            let bytes = if data.is_null() || len == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(data, len).to_vec()
            };
            seen.lock().unwrap().push(bytes);
            z_slice_drop(z_slice_move(&mut slice));
        }
    }

    unsafe extern "C" fn on_drop(context: *mut c_void) {
        drop(Box::from_raw(context.cast::<Seen>()));
    }

    /// A config at its defaults.
    unsafe fn config() -> z_owned_config_t {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        cfg
    }

    unsafe fn view(text: &CStr) -> z_view_keyexpr_t {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, text.as_ptr()), Z_OK);
        ke
    }

    unsafe fn plain_put(publisher: &z_owned_publisher_t, payload: &[u8]) {
        let mut bytes = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut bytes, payload.as_ptr(), payload.len()),
            Z_OK
        );
        assert_eq!(
            z_publisher_put(
                z_publisher_loan(publisher),
                z_bytes_move(&mut bytes),
                std::ptr::null()
            ),
            Z_OK
        );
    }

    /// Wait for `n` samples, and return them; fails, naming what arrived, when they do not.
    fn wait_for(world: &World, seen: &Seen, n: usize) -> Vec<Vec<u8>> {
        world.until("the samples", || seen.lock().unwrap().len() >= n);
        let got = seen.lock().unwrap().clone();
        assert_eq!(got.len(), n, "expected {n} samples, got {got:?}");
        got
    }

    #[test]
    fn a_put_reaches_a_subscriber_as_frames_the_receiver_joins() {
        let _program = crate::programs::admit();
        let world = World::new();
        let streams = Streams::new();
        // SAFETY: every session, entity and handle is made by its door and released before the
        // test returns; the subscriber's context is released by its drop callback.
        unsafe {
            let listener = streams.open_listening(&world, &mut config());
            let seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let context = Box::into_raw(Box::new(seen.clone())).cast::<c_void>();
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_sample), Some(on_drop), context),
                Z_OK
            );
            let sub_ke = view(c"demo/transfer/**");
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    z_view_keyexpr_loan(&sub_ke),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );

            let dialer = streams.open_dialling(&world, &mut config());
            // A put from a session with no link up is refused.
            world.until("the dialer's link to come up", || {
                world.faces_up(&dialer) > 0
            });
            let pub_ke = view(c"demo/transfer/one");
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&*dialer),
                    &mut publisher,
                    z_view_keyexpr_loan(&pub_ke),
                    std::ptr::null(),
                ),
                Z_OK
            );

            // Put a plain sample again every 20 ms of the program's time until one crosses, so
            // the subscriber's declaration has reached the dialer before a transfer number is
            // spent on a put; the warm-ups still on their way land before the record is cleared.
            world.every_until(
                "CALIBRATION: a sample crosses the link, or nothing below measures the put",
                20,
                || plain_put(&publisher, b"warm-up"),
                || !seen.lock().unwrap().is_empty(),
            );
            world.for_ms(300);
            seen.lock().unwrap().clear();

            let mut sending = sender(1);
            let mut storage = Vec::new();
            let mut receiving = receiver(&mut storage);
            let msg = message(30);
            let mut result = zext_transfer_result_t::default();
            let mut refusal: wz_capi_pico::z_owned_string_t = std::mem::zeroed();
            assert_eq!(
                zext_transfer_sender_put(
                    zext_transfer_sender_loan(&sending),
                    z_publisher_loan(&publisher),
                    msg.as_ptr(),
                    msg.len(),
                    &mut result,
                    &mut refusal,
                ),
                Z_OK
            );
            assert!(!wz_capi_pico::z_internal_string_check(&refusal));
            assert_eq!((result.transfer, result.segments, result.sent), (1, 8, 8));
            let got = wait_for(&world, &seen, 8);
            assert_eq!(joined(&receiving, &got).as_deref(), Some(msg.as_slice()));

            zext_transfer_sender_drop(zext_transfer_sender_move(&mut sending));
            zext_transfer_receiver_drop(zext_transfer_receiver_move(&mut receiving));
            z_undeclare_publisher(z_publisher_move(&mut publisher));
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            world.close(dialer);
            world.close(listener);
        }
    }
}
