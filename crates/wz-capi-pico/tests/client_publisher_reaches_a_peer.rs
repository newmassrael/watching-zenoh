// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A declared publisher's puts reach the peer its session dials, through the exported `z_*`
//! symbols over loopback TCP: a peer listens and declares a subscriber, a session dials it,
//! declares a publisher and puts through it. The session's own `z_put` on the same link is the
//! control: where it is heard and the publisher's put is not, the put was lost between the
//! publisher and the link, though the call answered `Z_OK`.

#![cfg(all(feature = "peer", feature = "multi-thread"))]

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_publisher, z_declare_subscriber,
    z_keyexpr_as_view_string, z_loaned_sample_t, z_open, z_owned_config_t, z_owned_publisher_t,
    z_owned_session_t, z_owned_subscriber_t, z_publisher_loan, z_publisher_move, z_publisher_put,
    z_put, z_sample_keyexpr, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    z_string_data, z_string_len, z_subscriber_move, z_undeclare_publisher, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan,
    z_view_string_t, zp_config_insert, ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};

/// What the listener's subscriber heard: the session's puts and the publisher's.
#[derive(Default)]
struct Heard {
    put: AtomicUsize,
    published: AtomicUsize,
}

/// Count a sample by its key: `demo/rx/put` or `demo/rx/pub`.
unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let heard = &*(ctx as *const Heard);
    let mut view: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) != Z_OK {
        return;
    }
    let string = z_view_string_loan(&view);
    let (data, len) = (z_string_data(string), z_string_len(string));
    if data.is_null() {
        return;
    }
    match std::slice::from_raw_parts(data as *const u8, len) {
        b"demo/rx/put" => heard.put.fetch_add(1, Ordering::SeqCst),
        b"demo/rx/pub" => heard.published.fetch_add(1, Ordering::SeqCst),
        _ => 0,
    };
}

/// The context is the test's, which outlives the subscriber.
unsafe extern "C" fn on_drop(_ctx: *mut c_void) {}

/// A port of the loopback no socket holds now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .expect("a port of the loopback")
        .port()
}

/// `put` on `key` through `send` every 20 ms until `count` moves past 0 or 5 s pass: whether it
/// moved. Every call must answer `Z_OK`.
fn until_heard(count: &AtomicUsize, send: impl Fn() -> ZResult) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if count.load(Ordering::SeqCst) > 0 {
            return true;
        }
        assert_eq!(send(), Z_OK, "the put is answered Z_OK");
        std::thread::sleep(Duration::from_millis(20));
    }
    count.load(Ordering::SeqCst) > 0
}

/// A payload of one byte.
unsafe fn payload() -> wz_capi_pico::z_owned_bytes_t {
    let mut bytes = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()), Z_OK);
    bytes
}

/// A peer listens on loopback and declares a subscriber on `demo/rx/*`; a session of `mode`
/// dials it, puts on `demo/rx/put` until the peer hears it, then declares a publisher on
/// `demo/rx/pub` and puts through it. Whether the session's put was heard, and whether the
/// publisher's was.
fn heard_from_a_dialler_of(mode: &CStr) -> (bool, bool) {
    let at = CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
    let heard = Arc::new(Heard::default());
    let (ready_tx, ready_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let listen = at.clone();
    let counted = Arc::clone(&heard);
    let listener = std::thread::spawn(move || unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                listen.as_ptr()
            ),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK,
            "the listener opens"
        );
        let mut closure = std::mem::zeroed();
        let ctx = Arc::as_ptr(&counted) as *mut c_void;
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), Some(on_drop), ctx),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"demo/rx/*".as_ptr()),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        let _ = ready_tx.send(());
        let _ = done_rx.recv_timeout(Duration::from_secs(30));
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    });
    ready_rx
        .recv()
        .expect("the listener declared its subscriber");
    // SAFETY: a fresh config, session and publisher, all released before the function returns.
    let (put, published) = unsafe {
        let mut session: z_owned_session_t = std::mem::zeroed();
        let mut opened = false;
        for _ in 0..250 {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_MODE_KEY,
                    mode.as_ptr()
                ),
                Z_OK
            );
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_CONNECT_KEY,
                    at.as_ptr()
                ),
                Z_OK
            );
            if z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(opened, "the dialler opens");
        let mut put_key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut put_key, c"demo/rx/put".as_ptr()),
            Z_OK
        );
        let put = until_heard(&heard.put, || {
            let mut bytes = payload();
            z_put(
                z_session_loan(&session),
                z_view_keyexpr_loan(&put_key),
                z_bytes_move(&mut bytes),
                std::ptr::null(),
            )
        });
        let mut pub_key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut pub_key, c"demo/rx/pub".as_ptr()),
            Z_OK
        );
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&session),
                &mut publisher,
                z_view_keyexpr_loan(&pub_key),
                std::ptr::null_mut()
            ),
            Z_OK,
            "the publisher is declared"
        );
        let published = until_heard(&heard.published, || {
            let mut bytes = payload();
            z_publisher_put(
                z_publisher_loan(&publisher),
                z_bytes_move(&mut bytes),
                std::ptr::null(),
            )
        });
        z_undeclare_publisher(z_publisher_move(&mut publisher));
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
        (put, published)
    };
    let _ = done_tx.send(());
    listener.join().expect("the listener ends");
    (put, published)
}

/// A client, pico's default mode: its declared publisher's puts reach the peer it dials as its
/// session's puts do. CONTROL: the session's `z_put` heard. Turned red by a client's publisher
/// whose puts the session answers `Z_OK` and never writes to its link.
#[test]
fn a_clients_publisher_reaches_the_peer_it_dials() {
    let (put, published) = heard_from_a_dialler_of(c"client");
    assert!(put, "CONTROL: the client's z_put heard by the peer");
    assert!(published, "the client's publisher's put heard by the peer");
}

/// A peer that dials: the same, the mode the failing measurement passes in.
#[test]
fn a_dialling_peers_publisher_reaches_the_peer_it_dials() {
    let (put, published) = heard_from_a_dialler_of(c"peer");
    assert!(put, "CONTROL: the dialler's z_put heard by the peer");
    assert!(published, "the dialler's publisher's put heard by the peer");
}
