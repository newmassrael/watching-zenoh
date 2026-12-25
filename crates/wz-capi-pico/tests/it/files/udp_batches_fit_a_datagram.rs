// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session that batches over a unicast `udp/` link sends each batch as one datagram of UDP's
//! link MTU at most, whatever batch size the two sessions negotiate, as zenoh-pico's does
//! (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//! `uint16_t mtu = (zl->_mtu < param->_batch_size) ? zl->_mtu : param->_batch_size;`), and its
//! link carries every put of a burst and the put after it.
//!
//! A listening session and a dialling one of the simulated world (`crate::world`) are joined by a
//! datagram pair of the program's transport (`crate::streams`), which records every datagram the
//! dialling session sends. The dialling session opens a batching window and puts a burst of samples,
//! more bytes than the largest batch, then closes the window and puts one more. Every sample
//! reaches the listening session's subscriber, no datagram is longer than `UDP_LINK_MTU`, and the
//! largest is within one message of it, so the burst filled its datagrams (the control: a window
//! that sent each put alone would pass the length check with nothing batched).
//!
//! A build that states zenoh-pico's host batch size (`WZ_LIMIT_PICO_UNICAST_BATCH_BYTES=65535`,
//! the all-doors library's) is where a batch sized to the negotiated batch alone failed: a full
//! batch of these samples is longer than the 65,507 bytes an IPv4 socket sends, the refused send
//! ended the link's writer, and the burst went nowhere. Under the build's default of 2,048 the
//! same sessions sent datagrams near 2,048 bytes, which the length check refuses.
#![cfg(all(feature = "link-tcp", feature = "link-udp", feature = "udp-listen"))]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_len, z_bytes_move, z_closure_sample, z_closure_sample_move,
    z_config_default, z_congestion_control_t, z_declare_subscriber, z_loaned_sample_t,
    z_owned_bytes_t, z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_put,
    z_put_options_default, z_put_options_t, z_sample_payload, z_session_loan, z_subscriber_move,
    z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_batch_start, zp_batch_stop, ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_session_core::link::UDP_LINK_MTU;

use crate::streams::Streams;
use crate::world::{Node, World};

/// Where the listening session listens for datagrams: synthetic.
const LOCATOR: &CStr = c"udp/192.0.2.1:7447";
const KEY: &CStr = c"udp/batch/burst";
/// The payload of the samples counted. On this key a message of it is 65 bytes, so a batch of
/// 65,535 holds 1,008 of them, 65,520 bytes, and with its frame's head of two to six bytes is
/// past the 65,507 an IPv4 socket sends whatever its sequence number: the case of a batch sized
/// to the negotiated batch alone. The length check holds a message of any size.
const SAMPLE: usize = 43;
/// The payload of the puts that find the route before the burst, which are not counted.
const PROBE: usize = 5;
/// The puts of the burst: about 80 kB of 65-byte samples, more than the largest batch a session
/// negotiates.
const BURST: usize = 1200;
/// How far below the MTU the largest datagram of the burst may stay: a batch leaves when the next
/// message does not fit, so what it leaves unused is less than one message.
const ONE_MESSAGE_AT_MOST: usize = 128;
/// The puts between two turns of the world, in which the listening session reads what came.
const PUTS_A_TURN: usize = 16;
/// zenoh-pico's `Z_CONGESTION_CONTROL_BLOCK`: a put waits for the link rather than being dropped,
/// so every sample counted was one the link was asked to carry.
const CONGESTION_BLOCK: z_congestion_control_t = 1;

/// What the listening session's subscriber heard: the probes and the samples, told apart by
/// their length.
#[derive(Default)]
struct Heard {
    probes: AtomicUsize,
    samples: AtomicUsize,
}

unsafe extern "C" fn count_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let heard = &*(ctx as *const Heard);
    if z_bytes_len(z_sample_payload(sample)) == SAMPLE {
        heard.samples.fetch_add(1, Ordering::SeqCst);
    } else {
        heard.probes.fetch_add(1, Ordering::SeqCst);
    }
}

unsafe extern "C" fn release_counter(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const Heard));
}

/// A session of `world` whose config states [`LOCATOR`] under `key` and nothing else.
unsafe fn open(world: &World, streams: &Arc<Streams>, key: u8) -> Node {
    let mut config: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    streams
        .open_with(world, &mut config, &[(key, LOCATOR)])
        .expect("the session opens")
}

unsafe fn put(session: &z_owned_session_t, len: usize) -> ZResult {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, KEY.as_ptr()), Z_OK);
    let bytes = vec![0x5Au8; len];
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len()),
        Z_OK
    );
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = CONGESTION_BLOCK;
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut payload),
        &options,
    )
}

unsafe fn subscribe(session: &z_owned_session_t, heard: &Arc<Heard>) -> z_owned_subscriber_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(count_sample),
            Some(release_counter),
            Arc::into_raw(heard.clone()) as *mut c_void,
        ),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, KEY.as_ptr()), Z_OK);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    subscriber
}

/// Turned red by a batch sized to the negotiated batch alone.
#[test]
fn a_batching_session_sends_datagrams_of_the_udp_mtu_and_keeps_its_link() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let heard = Arc::new(Heard::default());
    // SAFETY: the sessions, the subscriber and the counter are live for the calls that take them,
    // and each is let go of once.
    unsafe {
        let listener = open(&world, &streams, Z_CONFIG_LISTEN_KEY);
        let mut subscriber = subscribe(&listener, &heard);
        let from = streams.next_session();
        streams.record_next();
        let dialler = open(&world, &streams, Z_CONFIG_CONNECT_KEY);
        world.until("the dialler's link to come up", || {
            world.faces_up(&dialler) > 0
        });

        // The route first: a put before the subscriber's declaration arrived goes nowhere. The
        // probes are shorter than a sample, so none of them is counted as one.
        world.every_until(
            "a probe to cross the link",
            25,
            || assert_eq!(put(&dialler, PROBE), Z_OK),
            || heard.probes.load(Ordering::SeqCst) > 0,
        );

        let session = z_session_loan(&*dialler);
        assert_eq!(zp_batch_start(session), Z_OK);
        for n in 0..BURST {
            assert_eq!(put(&dialler, SAMPLE), Z_OK, "a put of the burst is taken");
            if n % PUTS_A_TURN == 0 {
                world.turn();
            }
        }
        // The listener's link holds one datagram of the MTU until it is read, and the program's one
        // thread reads it in a turn alone.
        world.turn();
        assert_eq!(zp_batch_stop(session), Z_OK);
        world.turn();
        assert_eq!(
            put(&dialler, SAMPLE),
            Z_OK,
            "the put after the burst is taken"
        );
        world.until("the burst and the put after it to arrive", || {
            heard.samples.load(Ordering::SeqCst) == BURST + 1
        });

        let sent = streams.sent_by(from);
        let largest = sent.iter().map(Vec::len).max().unwrap_or(0);
        assert!(
            largest <= UDP_LINK_MTU,
            "a datagram longer than the UDP link MTU of {UDP_LINK_MTU} bytes: {largest}"
        );
        assert!(
            largest + ONE_MESSAGE_AT_MOST >= UDP_LINK_MTU,
            "CONTROL: the burst filled no datagram near the MTU, its largest was {largest} of {} \
             datagrams",
            sent.len()
        );

        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        world.close(dialler);
        world.close(listener);
    }
}
