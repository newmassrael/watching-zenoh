// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! pico's session check (`Z_FEATURE_SESSION_CHECK`, on by default) and the single-threaded
//! entry points, on the drop-in.
//!
//! An entity that outlives its session's `z_close` (a publisher, a querier) is refused with
//! `_Z_ERR_SESSION_CLOSED` rather than answering success into a session that sends nothing,
//! and the batch calls answer a null session the same way. In a build of the single-threaded
//! arm (without `multi-thread`), `zp_read`, `zp_send_keep_alive` and `zp_send_join` answer by
//! the session's transport as zenoh-pico's do: a listener's with no peer, a dialler's that
//! read all it was sent, and none at all once the session is closed; `zp_spin_once` answers
//! `true` on an open session and `false` on a closed one.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the program's
//! transport (`crate::streams`), in either threading arm.

// A closed session's publisher and querier, over a listening session.
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[cfg(not(feature = "multi-thread"))]
use wz_capi_pico::session::{
    zp_read, zp_read_options_default, zp_read_options_t, zp_send_join,
    zp_send_join_options_default, zp_send_join_options_t, zp_send_keep_alive,
    zp_send_keep_alive_options_default, zp_send_keep_alive_options_t, zp_spin_once,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_reply, z_closure_reply_move, z_config_default,
    z_config_loan_mut, z_declare_publisher, z_declare_querier, z_delete, z_loaned_reply_t,
    z_owned_bytes_t, z_owned_closure_reply_t, z_owned_config_t, z_owned_publisher_t,
    z_owned_querier_t, z_owned_session_t, z_publisher_delete, z_publisher_drop, z_publisher_loan,
    z_publisher_move, z_publisher_put, z_put, z_querier_drop, z_querier_get, z_querier_loan,
    z_querier_move, z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_batch_flush, zp_batch_start, zp_batch_stop, zp_config_insert, ZResult, Z_CONFIG_MODE_KEY,
    Z_OK,
};
#[cfg(not(feature = "multi-thread"))]
use wz_capi_pico::{
    z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_loaned_sample_t,
    z_owned_closure_sample_t, z_owned_subscriber_t, z_subscriber_move, z_undeclare_subscriber,
};
#[cfg(all(
    feature = "link-udp",
    feature = "udp-listen",
    not(feature = "multi-thread")
))]
use wz_capi_pico::{Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};

use crate::streams::Streams;
use crate::world::{Node, World};

/// pico `_Z_ERR_NULL` (`utils/result.h`).
const NULL: i8 = -127;

/// pico `_Z_ERR_SESSION_CLOSED` (`utils/result.h`).
const SESSION_CLOSED: i8 = -73;
/// pico `_Z_ERR_TRANSPORT_NOT_AVAILABLE` (`utils/result.h`).
#[cfg(not(feature = "multi-thread"))]
const TRANSPORT_NOT_AVAILABLE: i8 = -103;
/// pico `_Z_ERR_TRANSPORT_RX_FAILED` (`utils/result.h`).
#[cfg(not(feature = "multi-thread"))]
const TRANSPORT_RX_FAILED: i8 = -99;
/// pico `_Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES` (`utils/result.h`).
#[cfg(not(feature = "multi-thread"))]
const TRANSPORT_NOT_ENOUGH_BYTES: i8 = -97;
/// pico `_Z_NO_DATA_PROCESSED` (`utils/result.h`).
#[cfg(not(feature = "multi-thread"))]
const NO_DATA_PROCESSED: i8 = 3;

/// A session listening on the streams' locator and one that dialled it, its link up at both ends.
unsafe fn listening_and_dialling(world: &World, streams: &Arc<Streams>) -> (Node, Node) {
    let listener = listening(world, streams);
    let mut config: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    let dialer = streams.open_dialling(world, &mut config);
    linked(world, &listener, &dialer);
    (listener, dialer)
}

/// A session listening on the streams' locator.
unsafe fn listening(world: &World, streams: &Arc<Streams>) -> Node {
    let mut config: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    streams.open_listening(world, &mut config)
}

/// Turn `world` until the link between the two is up at both ends.
fn linked(world: &World, listener: &Node, dialer: &Node) {
    world.until("the link", || {
        world.faces_up(listener) == 1 && world.faces_up(dialer) == 1
    });
}

unsafe fn payload(text: &CStr) -> z_owned_bytes_t {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, text.as_ptr()), Z_OK);
    bytes
}

/// The key every test here puts on.
unsafe fn demo_key() -> z_view_keyexpr_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    let named = z_view_keyexpr_from_str(&mut ke, c"demo/check".as_ptr());
    assert_eq!(named, Z_OK);
    ke
}

/// Put `text` from `session`: what the put answered.
unsafe fn put(session: &z_owned_session_t, text: &CStr) -> ZResult {
    let mut bytes = payload(text);
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&demo_key()),
        z_bytes_move(&mut bytes),
        std::ptr::null(),
    )
}

unsafe extern "C" fn ignore_reply(_reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {}

unsafe extern "C" fn count_drop(ctx: *mut c_void) {
    (*(ctx as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

#[test]
fn a_closed_session_refuses_its_publisher_and_querier() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let (listener, mut dialer) = listening_and_dialling(&world, &streams);
        let ke = demo_key();
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*dialer),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
            ),
            Z_OK
        );
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                z_session_loan(&*dialer),
                &mut querier,
                z_view_keyexpr_loan(&ke),
                std::ptr::null_mut(),
            ),
            Z_OK
        );

        // The control: before the close, the same put succeeds.
        let mut bytes = payload(c"before");
        assert_eq!(
            z_publisher_put(
                z_publisher_loan(&publisher),
                z_bytes_move(&mut bytes),
                std::ptr::null()
            ),
            Z_OK,
            "a put on an open session must succeed, or the refusal below proves nothing"
        );

        assert_eq!(world.close_keeping(&mut dialer), Z_OK);

        let mut bytes = payload(c"after");
        assert_eq!(
            z_publisher_put(
                z_publisher_loan(&publisher),
                z_bytes_move(&mut bytes),
                std::ptr::null()
            ),
            SESSION_CLOSED,
            "a put through a publisher whose session was closed"
        );
        assert_eq!(
            z_publisher_delete(z_publisher_loan(&publisher), std::ptr::null()),
            SESSION_CLOSED,
            "a delete through a publisher whose session was closed"
        );

        // The querier refuses and still runs the closure's drop, as pico's does.
        let drops = Box::leak(Box::new(AtomicUsize::new(0)));
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(ignore_reply),
                Some(count_drop),
                drops as *const AtomicUsize as *mut c_void,
            ),
            Z_OK
        );
        assert_eq!(
            z_querier_get(
                z_querier_loan(&querier),
                std::ptr::null(),
                z_closure_reply_move(&mut closure),
                std::ptr::null_mut(),
            ),
            SESSION_CLOSED,
            "a get through a querier whose session was closed"
        );
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "the refused get must drop its closure"
        );

        z_publisher_drop(z_publisher_move(&mut publisher));
        z_querier_drop(z_querier_move(&mut querier));
        World::release(dialer);
        world.close(listener);
    }
}

/// A put and a delete on a session that was closed answer that it has no transport, as
/// zenoh-pico's `_z_write` answers on the transport its close cleared, rather than success into a
/// session that sends nothing. CONTROL: the same put before the close answers `Z_OK`.
#[test]
fn a_closed_sessions_put_and_delete_answer_that_it_has_no_transport() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let (listener, mut dialer) = listening_and_dialling(&world, &streams);
        assert_eq!(
            put(&dialer, c"before"),
            Z_OK,
            "CONTROL: a put on an open session succeeds"
        );

        assert_eq!(world.close_keeping(&mut dialer), Z_OK);

        assert_eq!(
            put(&dialer, c"after"),
            SESSION_CLOSED,
            "a put on a closed session"
        );
        assert_eq!(
            z_delete(
                z_session_loan(&*dialer),
                z_view_keyexpr_loan(&demo_key()),
                std::ptr::null()
            ),
            SESSION_CLOSED,
            "a delete on a closed session"
        );

        World::release(dialer);
        world.close(listener);
    }
}

#[test]
fn the_batch_calls_refuse_a_null_session() {
    let _program = crate::programs::admit();
    unsafe {
        assert_eq!(zp_batch_start(std::ptr::null()), NULL);
        assert_eq!(zp_batch_flush(std::ptr::null()), NULL);
        assert_eq!(zp_batch_stop(std::ptr::null()), NULL);
    }
}

/// A listener that no peer dialled reads nothing and answers `_Z_ERR_TRANSPORT_RX_FAILED`, a single
/// read too, the code of zenoh-pico's guard against no peer
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `_Z_ERROR_RETURN(_Z_ERR_TRANSPORT_RX_FAILED);`), which upstream never reaches
/// (`zp_read`'s own doc). Its KeepAlive, which has no node to go to, answers `Z_OK`. Turned red by
/// a read that answers `Z_OK` for a transport with no peer, or by a KeepAlive that fails for want
/// of one.
#[cfg(not(feature = "multi-thread"))]
#[test]
fn the_single_threaded_entry_points_answer_an_open_session() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let listener = listening(&world, &streams);
        let session = z_session_loan(&*listener);

        let mut read = zp_read_options_t { single_read: true };
        zp_read_options_default(&mut read);
        assert!(!read.single_read, "pico's default reads the whole buffer");
        let single = zp_read_options_t { single_read: true };
        assert_eq!(
            zp_read(session, &single),
            TRANSPORT_RX_FAILED,
            "a single read"
        );
        assert_eq!(zp_read(session, &read), TRANSPORT_RX_FAILED, "a read");

        let mut keep_alive = zp_send_keep_alive_options_t { __dummy: 7 };
        zp_send_keep_alive_options_default(&mut keep_alive);
        assert_eq!(keep_alive.__dummy, 0);
        assert_eq!(
            zp_send_keep_alive(session, &keep_alive),
            Z_OK,
            "a listener's KeepAlive"
        );

        let mut join = zp_send_join_options_t { __dummy: 7 };
        zp_send_join_options_default(&mut join);
        assert_eq!(join.__dummy, 0);
        // zenoh-pico sends a Join on a multicast or raw-ethernet transport alone
        // (`vendor/zenoh-pico/src/transport/common/lease.c` @
        // `// Join task only applies to multicast transports`).
        assert_eq!(
            zp_send_join(session, &join),
            TRANSPORT_NOT_AVAILABLE,
            "a session that joined no group"
        );
        assert!(zp_spin_once(session), "an open session spins");

        // A null session is a closed one to all four.
        assert_eq!(zp_read(std::ptr::null(), std::ptr::null()), SESSION_CLOSED);
        assert_eq!(
            zp_send_keep_alive(std::ptr::null(), std::ptr::null()),
            SESSION_CLOSED
        );
        assert_eq!(
            zp_send_join(std::ptr::null(), std::ptr::null()),
            SESSION_CLOSED
        );
        assert!(!zp_spin_once(std::ptr::null()));

        world.close(listener);
    }
}

#[cfg(not(feature = "multi-thread"))]
#[test]
fn the_single_threaded_entry_points_answer_a_closed_session() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let mut listener = listening(&world, &streams);
        assert_eq!(world.close_keeping(&mut listener), Z_OK);
        let session = z_session_loan(&*listener);
        // Its close let its links go, as zenoh-pico's transport is cleared once its link is lost:
        // a read and a KeepAlive find no transport
        // (`vendor/zenoh-pico/src/transport/common/read.c` @
        // `z_result_t _z_read(_z_transport_t *zt, bool single_read) {`).
        assert_eq!(
            zp_read(session, std::ptr::null()),
            TRANSPORT_NOT_AVAILABLE,
            "a read"
        );
        assert_eq!(
            zp_send_keep_alive(session, std::ptr::null()),
            TRANSPORT_NOT_AVAILABLE,
            "a KeepAlive"
        );
        assert_eq!(
            zp_send_join(session, std::ptr::null()),
            TRANSPORT_NOT_AVAILABLE,
            "a closed session, whose close let its links go, joined no group"
        );
        assert!(
            !zp_spin_once(session),
            "upstream answers false for a closed session (`!z_session_is_closed`)"
        );
        World::release(listener);
    }
}

/// A dialler's reads answer whether they took anything, as zenoh-pico's do: once it read all its
/// peer sent, a read answers `_Z_NO_DATA_PROCESSED`
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `return _Z_NO_DATA_PROCESSED;`) and a
/// single read, whose message never came, `_Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES`
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `ret = _Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES;`).
/// Each is the first answer other than `Z_OK` of a run of reads, which take what the peer sent
/// first. The CONTROL is the KeepAlive, sent on the dialler's link. Turned red by a read that
/// answers `Z_OK` for one that took nothing.
#[cfg(not(feature = "multi-thread"))]
#[test]
fn a_diallers_reads_answer_whether_they_took_anything() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let (listener, dialer) = listening_and_dialling(&world, &streams);
        let session = z_session_loan(&*dialer);
        let drained = |options: *const zp_read_options_t| {
            (0..80)
                .map(|_| zp_read(session, options))
                .find(|&answered| answered != Z_OK)
        };
        let single = zp_read_options_t { single_read: true };
        assert_eq!(
            drained(&single),
            Some(TRANSPORT_NOT_ENOUGH_BYTES),
            "a single read"
        );
        assert_eq!(drained(std::ptr::null()), Some(NO_DATA_PROCESSED), "a read");
        assert_eq!(
            zp_send_keep_alive(session, std::ptr::null()),
            Z_OK,
            "CONTROL: a KeepAlive on the link"
        );
        world.close(dialer);
        world.close(listener);
    }
}

/// A listener's KeepAlive reaches the node that dialled it: that node's read, which had nothing
/// left to take, takes it. Turned red by a KeepAlive of a session that listens that sends nothing,
/// or that answers other than `Z_OK`.
#[cfg(not(feature = "multi-thread"))]
#[test]
fn a_listeners_keep_alive_reaches_the_node_that_dialled_it() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let (listener, dialer) = listening_and_dialling(&world, &streams);
        let read = || zp_read(z_session_loan(&*dialer), std::ptr::null());
        assert_eq!(
            (0..80).map(|_| read()).find(|&answered| answered != Z_OK),
            Some(NO_DATA_PROCESSED),
            "the dialler reads all its link held"
        );
        assert_eq!(read(), NO_DATA_PROCESSED, "CONTROL: nothing more comes");
        assert_eq!(
            zp_send_keep_alive(z_session_loan(&*listener), std::ptr::null()),
            Z_OK,
            "the listener's KeepAlive"
        );
        assert_eq!(read(), Z_OK, "the dialler takes it");
        assert_eq!(read(), NO_DATA_PROCESSED, "and it alone");
        world.close(dialer);
        world.close(listener);
    }
}

/// The samples a subscriber was handed, counted in `ctx`.
#[cfg(not(feature = "multi-thread"))]
unsafe extern "C" fn count_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    (*ctx.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
}

/// A single read hands out one message of three that came apart, as the options say it reads
/// ("Read a single packet instead of the whole buffer", `include/zenoh-pico/api/types.h` @
/// `} zp_read_options_t;`), and leaves the others to the reads after it. The CONTROL is the whole
/// read, which hands out all three. Turned red by a read that takes no more of `single_read` than
/// the code it answers.
#[cfg(not(feature = "multi-thread"))]
#[test]
fn a_single_read_hands_out_one_message_of_those_that_came() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let heard = AtomicUsize::new(0);
    unsafe {
        let (listener, dialer) = listening_and_dialling(&world, &streams);
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        assert_eq!(
            z_closure_sample(&mut closure, Some(count_sample), None, ctx),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*dialer),
                &mut subscriber,
                z_view_keyexpr_loan(&demo_key()),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        world.every_until(
            "the subscriber to hear",
            1,
            || assert_eq!(put(&listener, c"first"), Z_OK),
            || heard.load(Ordering::SeqCst) > 0,
        );
        let session = z_session_loan(&*dialer);
        let drain = || (0..80).any(|_| zp_read(session, std::ptr::null()) != Z_OK);
        assert!(drain(), "CONTROL: a whole read of nothing left");
        let single = zp_read_options_t { single_read: true };
        for (options, handed) in [
            (core::ptr::from_ref(&single), [1, 2, 3]),
            (std::ptr::null(), [3; 3]),
        ] {
            heard.store(0, Ordering::SeqCst);
            for _ in 0..3 {
                assert_eq!(put(&listener, c"apart"), Z_OK);
            }
            let after = [(); 3].map(|()| {
                let _ = zp_read(session, options);
                heard.load(Ordering::SeqCst)
            });
            assert_eq!(after, handed, "single: {}", !options.is_null());
            assert!(drain(), "nothing is left");
        }
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        world.close(dialer);
        world.close(listener);
    }
}

/// A dialler's single read on a link of datagrams, whose receive found none, answers
/// `_Z_ERR_TRANSPORT_RX_FAILED`, as zenoh-pico's datagram receive does
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `ret = _Z_ERR_TRANSPORT_RX_FAILED;`), where a
/// stream's answers `_Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES`
/// ([`a_diallers_reads_answer_whether_they_took_anything`]); a whole read still answers
/// `_Z_NO_DATA_PROCESSED`. Turned red by a single read that answers by the stream's code on
/// every link.
#[cfg(all(
    feature = "link-udp",
    feature = "udp-listen",
    not(feature = "multi-thread")
))]
#[test]
fn a_datagram_diallers_single_read_answers_a_failed_receive() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let [listener, dialer] = [Z_CONFIG_LISTEN_KEY, Z_CONFIG_CONNECT_KEY].map(|key| {
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            let endpoint = [(key, c"udp/192.0.2.1:7447")];
            let opened = streams.open_with(&world, &mut config, &endpoint);
            opened.expect("the session opens")
        });
        linked(&world, &listener, &dialer);
        let session = z_session_loan(&*dialer);
        let drained = |options: *const zp_read_options_t| {
            (0..80)
                .map(|_| zp_read(session, options))
                .find(|&answered| answered != Z_OK)
        };
        let single = zp_read_options_t { single_read: true };
        assert_eq!(drained(&single), Some(TRANSPORT_RX_FAILED), "a single read");
        assert_eq!(drained(std::ptr::null()), Some(NO_DATA_PROCESSED), "a read");
        world.close(dialer);
        world.close(listener);
    }
}

/// A peer whose only peer closed its link keeps its transport, as zenoh-pico's peer keeps its
/// unicast transport with no peer in it and its batch calls answer `Z_OK` there
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `z_result_t _z_send_n_batch(_z_session_t *zn, z_congestion_control_t cong_ctrl) {`, which passes over an empty list of peers;
/// `vendor/zenoh-pico/src/transport/transport.c` @
/// `z_result_t _z_transport_start_batching(_z_transport_t *zt) {`): the three batch calls
/// and a put answer `Z_OK`. The CONTROL is the same calls while the link is up. Turned red by
/// a batch call that reads the transport off the links up alone, which answers
/// `_Z_ERR_TRANSPORT_NOT_AVAILABLE` once the only link is gone.
#[test]
fn a_peer_whose_only_peer_closed_still_batches_and_puts() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let listener = listening(&world, &streams);
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        let mode = zp_config_insert(
            z_config_loan_mut(&mut config),
            Z_CONFIG_MODE_KEY,
            c"peer".as_ptr(),
        );
        assert_eq!(mode, Z_OK);
        let dialer = streams.open_dialling(&world, &mut config);
        linked(&world, &listener, &dialer);
        let batch = || {
            let session = z_session_loan(&*dialer);
            [
                zp_batch_start(session),
                zp_batch_flush(session),
                zp_batch_stop(session),
            ]
        };
        assert_eq!(
            batch(),
            [Z_OK; 3],
            "CONTROL: the batch calls with the link up"
        );

        world.close(listener);
        world.until("the dialer's only peer to go", || {
            world.faces_up(&dialer) == 0
        });

        assert_eq!(
            batch(),
            [Z_OK; 3],
            "the batch calls of a peer with no peer left"
        );
        assert_eq!(
            put(&dialer, c"alone"),
            Z_OK,
            "a put of a peer with no peer left"
        );
        world.close(dialer);
    }
}
