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
//! Before this file the publisher half answered `Z_OK` after a close (measured by reading:
//! `z_close` dropped every face and kept the session, and the put path asked nothing about
//! it), which is what open-debt item 916 recorded and asked to be measured first.

// A closed session's publisher and querier, over a listening session.
#![cfg(all(feature = "peer", feature = "query"))]

#[cfg(feature = "link-tcp")]
use std::ffi::{c_void, CString};
#[cfg(feature = "link-tcp")]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(feature = "link-tcp")]
use std::sync::{mpsc, Arc};
#[cfg(feature = "link-tcp")]
use std::thread::JoinHandle;
#[cfg(feature = "link-tcp")]
use std::time::Duration;

#[cfg(all(feature = "link-tcp", not(feature = "multi-thread")))]
use wz_capi_pico::session::{
    zp_read, zp_read_options_default, zp_read_options_t, zp_send_join,
    zp_send_join_options_default, zp_send_join_options_t, zp_send_keep_alive,
    zp_send_keep_alive_options_default, zp_send_keep_alive_options_t, zp_spin_once,
};
#[cfg(feature = "link-tcp")]
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_reply, z_closure_reply_move,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_publisher, z_declare_querier,
    z_delete, z_loaned_reply_t, z_open, z_owned_bytes_t, z_owned_closure_reply_t, z_owned_config_t,
    z_owned_publisher_t, z_owned_querier_t, z_owned_session_t, z_publisher_delete,
    z_publisher_drop, z_publisher_loan, z_publisher_move, z_publisher_put, z_put, z_querier_drop,
    z_querier_get, z_querier_loan, z_querier_move, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_capi_pico::{zp_batch_flush, zp_batch_start, zp_batch_stop};
#[cfg(feature = "link-tcp")]
use wz_host_test_support::free_port;

/// pico `_Z_ERR_SESSION_CLOSED` (`utils/result.h`).
const SESSION_CLOSED: i8 = -73;
/// pico `_Z_ERR_TRANSPORT_NOT_AVAILABLE` (`utils/result.h`).
#[cfg(all(feature = "link-tcp", not(feature = "multi-thread")))]
const TRANSPORT_NOT_AVAILABLE: i8 = -103;
/// pico `_Z_ERR_TRANSPORT_RX_FAILED` (`utils/result.h`).
#[cfg(all(feature = "link-tcp", not(feature = "multi-thread")))]
const TRANSPORT_RX_FAILED: i8 = -99;
/// pico `_Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES` (`utils/result.h`).
#[cfg(all(feature = "link-tcp", not(feature = "multi-thread")))]
const TRANSPORT_NOT_ENOUGH_BYTES: i8 = -97;
/// pico `_Z_NO_DATA_PROCESSED` (`utils/result.h`).
#[cfg(all(feature = "link-tcp", not(feature = "multi-thread")))]
const NO_DATA_PROCESSED: i8 = 3;
/// pico `_Z_ERR_TRANSPORT_TX_FAILED` (`utils/result.h`).
#[cfg(feature = "link-tcp")]
const TRANSPORT_TX_FAILED: i8 = -100;

#[cfg(feature = "link-tcp")]
unsafe fn open_role(port: u16, key: u8) -> z_owned_session_t {
    open_role_on("tcp", port, key)
}

/// [`open_role`] on the loopback over the link `scheme` names.
#[cfg(feature = "link-tcp")]
unsafe fn open_role_on(scheme: &str, port: u16, key: u8) -> z_owned_session_t {
    let endpoint = CString::new(format!("{scheme}/127.0.0.1:{port}")).unwrap();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    session
}

/// A session listening on `port` on a thread of its own, until dropped.
///
/// A peer that dials it is answered only while the listener is advanced. zenoh-pico accepts a
/// connection in a task of its executor (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
/// `_z_fut_fn_result_t _zp_unicast_accept_task_fn(`), which its single-threaded arm runs only
/// when the program spins the session (`vendor/zenoh-pico/src/api/api.c` @
/// `bool zp_spin_once(`), so a
/// listener and a dialler on one thread never finish the dialler's handshake there either. Here
/// the thread spins the listener with `zp_spin_once` in that arm, as zenoh-pico's would be; the
/// read task steps it in the other.
#[cfg(feature = "link-tcp")]
struct Listening {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

#[cfg(feature = "link-tcp")]
impl Listening {
    fn on(port: u16) -> Self {
        Self::on_link("tcp", port)
    }

    /// [`Self::on`] over the link `scheme` names.
    fn on_link(scheme: &'static str, port: u16) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel();
        let stopped = Arc::clone(&stop);
        let thread = std::thread::spawn(move || unsafe {
            let mut session = open_role_on(scheme, port, Z_CONFIG_LISTEN_KEY);
            let _ = ready_tx.send(());
            while !stopped.load(Ordering::Acquire) {
                #[cfg(not(feature = "multi-thread"))]
                assert!(
                    zp_spin_once(z_session_loan(&session)),
                    "the listener is open"
                );
                #[cfg(feature = "multi-thread")]
                std::thread::sleep(Duration::from_millis(5));
            }
            z_session_drop(z_session_move(&mut session));
        });
        ready_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the listener opens");
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

#[cfg(feature = "link-tcp")]
impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let joined = thread.join();
            // A test already failing keeps its own message rather than the listener's.
            if !std::thread::panicking() {
                joined.expect("the listener's thread ends without a failure");
            }
        }
    }
}

#[cfg(feature = "link-tcp")]
unsafe fn payload(text: &std::ffi::CStr) -> z_owned_bytes_t {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, text.as_ptr()), Z_OK);
    bytes
}

#[cfg(feature = "link-tcp")]
unsafe extern "C" fn ignore_reply(_reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {}

#[cfg(feature = "link-tcp")]
unsafe extern "C" fn count_drop(ctx: *mut c_void) {
    (*(ctx as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

#[test]
#[cfg(feature = "link-tcp")]
fn a_closed_session_refuses_its_publisher_and_querier() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let _listener = Listening::on(port);
        let mut dialer = open_role(port, Z_CONFIG_CONNECT_KEY);

        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"demo/check".as_ptr()),
            Z_OK
        );
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&dialer),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
            ),
            Z_OK
        );
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                z_session_loan(&dialer),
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

        assert_eq!(
            z_close(z_session_loan_mut(&mut dialer), std::ptr::null()),
            Z_OK
        );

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
        z_session_drop(z_session_move(&mut dialer));
    }
}

/// A put and a delete on a session that was closed, whose close let its links go, answer a failed
/// send, as zenoh-pico's `_z_write` answers a send that found no transport
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &msg, reliability, cong_ctrl, NULL) != _Z_RES_OK) {`), rather than
/// success into a session that sends nothing. CONTROL: the same put before the close answers
/// `Z_OK`.
#[test]
#[cfg(feature = "link-tcp")]
fn a_closed_sessions_put_and_delete_answer_a_failed_send() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let _listener = Listening::on(port);
        let mut dialer = open_role(port, Z_CONFIG_CONNECT_KEY);

        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"demo/check".as_ptr()),
            Z_OK
        );
        let mut bytes = payload(c"before");
        assert_eq!(
            z_put(
                z_session_loan(&dialer),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut bytes),
                std::ptr::null()
            ),
            Z_OK,
            "CONTROL: a put on an open session succeeds"
        );

        assert_eq!(
            z_close(z_session_loan_mut(&mut dialer), std::ptr::null()),
            Z_OK
        );

        let mut bytes = payload(c"after");
        assert_eq!(
            z_put(
                z_session_loan(&dialer),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut bytes),
                std::ptr::null()
            ),
            TRANSPORT_TX_FAILED,
            "a put on a closed session"
        );
        assert_eq!(
            z_delete(
                z_session_loan(&dialer),
                z_view_keyexpr_loan(&ke),
                std::ptr::null()
            ),
            TRANSPORT_TX_FAILED,
            "a delete on a closed session"
        );

        z_session_drop(z_session_move(&mut dialer));
    }
}

#[test]
fn the_batch_calls_answer_a_null_session_as_a_closed_one() {
    let _program = crate::programs::admit();
    unsafe {
        assert_eq!(zp_batch_start(std::ptr::null()), SESSION_CLOSED);
        assert_eq!(zp_batch_flush(std::ptr::null()), SESSION_CLOSED);
        assert_eq!(zp_batch_stop(std::ptr::null()), SESSION_CLOSED);
    }
}

/// A listener that no peer dialled reads nothing and answers `_Z_ERR_TRANSPORT_RX_FAILED`, a single
/// read too, the code of zenoh-pico's guard against no peer
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `_Z_ERROR_RETURN(_Z_ERR_TRANSPORT_RX_FAILED);`), which upstream never reaches
/// (`zp_read`'s own doc). Its KeepAlive answers `_Z_ERR_TRANSPORT_TX_FAILED`, as zenoh-pico's
/// written on its listening socket does. Turned red by a read that answers `Z_OK` for a transport
/// with no peer, or by a listener's KeepAlive that answers `Z_OK`.
#[cfg(not(feature = "multi-thread"))]
#[test]
#[cfg(feature = "link-tcp")]
fn the_single_threaded_entry_points_answer_an_open_session() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let mut listener = open_role(port, Z_CONFIG_LISTEN_KEY);
        let session = z_session_loan(&listener);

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
            TRANSPORT_TX_FAILED,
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

        z_session_drop(z_session_move(&mut listener));
    }
}

#[cfg(not(feature = "multi-thread"))]
#[test]
#[cfg(feature = "link-tcp")]
fn the_single_threaded_entry_points_answer_a_closed_session() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let mut listener = open_role(port, Z_CONFIG_LISTEN_KEY);
        assert_eq!(
            z_close(z_session_loan_mut(&mut listener), std::ptr::null()),
            Z_OK
        );
        let session = z_session_loan(&listener);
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
        z_session_drop(z_session_move(&mut listener));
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
#[cfg(feature = "link-tcp")]
fn a_diallers_reads_answer_whether_they_took_anything() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let _listener = Listening::on(port);
        let mut dialer = open_role(port, Z_CONFIG_CONNECT_KEY);
        let session = z_session_loan(&dialer);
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
        z_session_drop(z_session_move(&mut dialer));
    }
}

/// A dialler's single read on a link of datagrams, whose receive found none, answers
/// `_Z_ERR_TRANSPORT_RX_FAILED`, as zenoh-pico's datagram receive does
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `ret = _Z_ERR_TRANSPORT_RX_FAILED;`), where a
/// stream's answers `_Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES`
/// ([`a_diallers_reads_answer_whether_they_took_anything`]); a whole read still answers
/// `_Z_NO_DATA_PROCESSED`. Turned red by a single read that answers by the stream's code on
/// every link.
// The listener is the library's own, which listens on a `udp/` endpoint with `udp-listen`.
#[cfg(not(feature = "multi-thread"))]
#[test]
#[cfg(all(feature = "link-tcp", feature = "link-udp", feature = "udp-listen"))]
fn a_datagram_diallers_single_read_answers_a_failed_receive() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let _listener = Listening::on_link("udp", port);
        let mut dialer = open_role_on("udp", port, Z_CONFIG_CONNECT_KEY);
        let session = z_session_loan(&dialer);
        let drained = |options: *const zp_read_options_t| {
            (0..80)
                .map(|_| zp_read(session, options))
                .find(|&answered| answered != Z_OK)
        };
        let single = zp_read_options_t { single_read: true };
        assert_eq!(drained(&single), Some(TRANSPORT_RX_FAILED), "a single read");
        assert_eq!(drained(std::ptr::null()), Some(NO_DATA_PROCESSED), "a read");
        z_session_drop(z_session_move(&mut dialer));
    }
}

/// A peer whose only peer closed its link, on a build with a read task to see the loss.
#[cfg(all(feature = "link-tcp", feature = "multi-thread"))]
mod peer_loss {
    use std::ffi::{c_void, CStr, CString};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use wz_capi_pico::zid::{z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid};
    use wz_capi_pico::{
        z_bytes_move, z_close, z_config_default, z_config_loan_mut, z_config_move, z_open,
        z_owned_config_t, z_owned_session_t, z_put, z_session_drop, z_session_loan,
        z_session_loan_mut, z_session_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t, zp_batch_flush, zp_batch_start, zp_batch_stop, zp_config_insert,
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
    };
    use wz_host_test_support::free_port;

    /// How long a link is waited for to come up, or to go.
    const WITHIN: Duration = Duration::from_secs(10);

    /// A session of the config `entries` state.
    unsafe fn open_with(entries: &[(u8, &CStr)]) -> z_owned_session_t {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in entries {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr()),
                Z_OK
            );
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );
        session
    }

    unsafe extern "C" fn count_peer(_id: *const z_id_t, context: *mut c_void) {
        (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
    }

    /// How many peers `session` lists (`z_info_peers_zid`).
    fn peers(session: &z_owned_session_t) -> usize {
        let peers = AtomicUsize::new(0);
        // SAFETY: a live session, and a closure whose context outlives the call that runs it.
        unsafe {
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_zid(
                    &mut closure,
                    Some(count_peer),
                    None,
                    &peers as *const AtomicUsize as *mut c_void,
                ),
                Z_OK
            );
            let _ = z_info_peers_zid(z_session_loan(session), z_closure_zid_move(&mut closure));
        }
        peers.load(Ordering::SeqCst)
    }

    /// Whether `until` holds before [`WITHIN`] has passed.
    fn within(until: impl Fn() -> bool) -> bool {
        let started = Instant::now();
        while started.elapsed() < WITHIN {
            if until() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        until()
    }

    /// The three batch calls on `session`, in order, and what each answered.
    unsafe fn batch(session: &z_owned_session_t) -> [i8; 3] {
        let session = z_session_loan(session);
        [
            zp_batch_start(session),
            zp_batch_flush(session),
            zp_batch_stop(session),
        ]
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
        unsafe {
            let endpoint = CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
            let mut listener = open_with(&[
                (Z_CONFIG_LISTEN_KEY, &endpoint),
                (Z_CONFIG_MODE_KEY, c"peer"),
            ]);
            let mut dialer = open_with(&[
                (Z_CONFIG_CONNECT_KEY, &endpoint),
                (Z_CONFIG_MODE_KEY, c"peer"),
            ]);
            assert!(
                within(|| peers(&dialer) == 1),
                "CONTROL: the dialer lists the listener"
            );
            assert_eq!(
                batch(&dialer),
                [Z_OK; 3],
                "CONTROL: the batch calls with the link up"
            );

            assert_eq!(
                z_close(z_session_loan_mut(&mut listener), std::ptr::null()),
                Z_OK
            );
            z_session_drop(z_session_move(&mut listener));
            assert!(
                within(|| peers(&dialer) == 0),
                "the dialer's only peer goes"
            );

            assert_eq!(
                batch(&dialer),
                [Z_OK; 3],
                "the batch calls of a peer with no peer left"
            );
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"demo/check".as_ptr()),
                Z_OK
            );
            let mut bytes = super::payload(c"alone");
            assert_eq!(
                z_put(
                    z_session_loan(&dialer),
                    z_view_keyexpr_loan(&ke),
                    z_bytes_move(&mut bytes),
                    std::ptr::null()
                ),
                Z_OK,
                "a put of a peer with no peer left"
            );
            z_session_drop(z_session_move(&mut dialer));
        }
    }
}

/// A write a callback makes while another thread's close of its session waits for that callback's
/// return: the close has begun, the session is not closed yet, and its link is still up.
#[cfg(all(feature = "link-tcp", feature = "multi-thread"))]
mod closing {
    use std::ffi::{c_void, CString};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
        z_config_default, z_config_loan_mut, z_config_move, z_declare_publisher,
        z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_config_t, z_owned_publisher_t,
        z_owned_session_t, z_owned_subscriber_t, z_publisher_drop, z_publisher_loan,
        z_publisher_move, z_publisher_put, z_put, z_session_drop, z_session_loan,
        z_session_loan_mut, z_session_move, z_subscriber_drop, z_subscriber_move,
        z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
    };
    use wz_host_test_support::free_port;

    use super::{SESSION_CLOSED, TRANSPORT_TX_FAILED};

    /// How long the callback waits for the close to begin, and for a write to be refused.
    const WITHIN: Duration = Duration::from_secs(10);

    /// What the dialler's subscriber shares with the test.
    #[derive(Default)]
    struct Shared {
        /// The dialler's loaned session and its publisher, as the C program's pointers.
        session: AtomicUsize,
        publisher: AtomicUsize,
        /// The first sample's call has begun, and the close is about to.
        entered: AtomicBool,
        closing: AtomicBool,
        /// Whether a call already wrote, so later samples write nothing.
        written: AtomicBool,
        /// The codes of the session's put and the publisher's put the call made.
        codes: Mutex<Option<(i8, i8)>>,
    }

    unsafe fn open_role(port: u16, key: u8) -> z_owned_session_t {
        let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );
        session
    }

    unsafe fn put_on(session: *const wz_capi_pico::z_loaned_session_t, key: &std::ffi::CStr) -> i8 {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut bytes = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, c"w".as_ptr()), Z_OK);
        z_put(
            session,
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut bytes),
            std::ptr::null(),
        )
    }

    /// The first sample's call waits until the close is about to begin on another thread, puts
    /// until a put is refused or the wait is spent, then puts through the publisher once.
    unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
        let shared = &*(ctx as *const Shared);
        if shared.written.swap(true, Ordering::SeqCst) {
            return;
        }
        shared.entered.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + WITHIN;
        while !shared.closing.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::yield_now();
        }
        let session = shared.session.load(Ordering::SeqCst) as *const _;
        let mut put = put_on(session, c"closing/w");
        while put == Z_OK && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
            put = put_on(session, c"closing/w");
        }
        let publisher = shared.publisher.load(Ordering::SeqCst) as *const _;
        let mut bytes = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, c"p".as_ptr()), Z_OK);
        let published = z_publisher_put(publisher, z_bytes_move(&mut bytes), std::ptr::null());
        *shared.codes.lock().unwrap() = Some((put, published));
    }

    unsafe extern "C" fn on_drop(ctx: *mut c_void) {
        drop(Arc::from_raw(ctx as *const Shared));
    }

    /// A session's put and a publisher's put made once the session's close has begun are refused
    /// as on the closed session, no transport and the closed session, though the close still waits
    /// for the read task, whose callback makes them, before it marks the session closed. The
    /// CONTROL is the session's put before the close, sent. Turned red by a door that reads the
    /// session closed only once its close has ended (`life_refusal` reading `Session::is_closed`),
    /// which sends a callback's put on the link the close has not ended.
    #[test]
    fn a_write_made_once_the_close_has_begun_is_refused_as_on_a_closed_session() {
        let _program = crate::programs::admit();
        // SAFETY: each call is handed what the C API asks of it, as a C program hands it; the
        // closing thread is joined before the sessions drop.
        unsafe {
            let port = free_port();
            let mut listener = open_role(port, Z_CONFIG_LISTEN_KEY);
            let mut dialler = open_role(port, Z_CONFIG_CONNECT_KEY);
            let shared = Arc::new(Shared::default());
            shared
                .session
                .store(z_session_loan(&dialler) as usize, Ordering::SeqCst);

            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"closing/p".as_ptr()),
                Z_OK
            );
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&dialler),
                    &mut publisher,
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null(),
                ),
                Z_OK
            );
            shared
                .publisher
                .store(z_publisher_loan(&publisher) as usize, Ordering::SeqCst);

            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    Some(on_sample),
                    Some(on_drop),
                    Arc::into_raw(shared.clone()) as *mut c_void
                ),
                Z_OK
            );
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"closing/a".as_ptr()),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&dialler),
                    &mut subscriber,
                    z_view_keyexpr_loan(&ke),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            assert_eq!(
                put_on(z_session_loan(&dialler), c"closing/w"),
                Z_OK,
                "CONTROL: a put before the close"
            );

            let deadline = Instant::now() + WITHIN;
            while !shared.entered.load(Ordering::SeqCst) {
                assert!(
                    Instant::now() < deadline,
                    "the dialler's callback was not called"
                );
                let _ = put_on(z_session_loan(&listener), c"closing/a");
                std::thread::sleep(Duration::from_millis(20));
            }
            let dialler_at = z_session_loan_mut(&mut dialler) as usize;
            let closer = {
                let shared = shared.clone();
                std::thread::spawn(move || {
                    shared.closing.store(true, Ordering::SeqCst);
                    z_close(dialler_at as *mut _, std::ptr::null())
                })
            };
            assert_eq!(closer.join().expect("the close returned"), Z_OK);
            assert_eq!(
                *shared.codes.lock().unwrap(),
                Some((TRANSPORT_TX_FAILED, SESSION_CLOSED)),
                "the session's put and the publisher's put once the close began"
            );

            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            z_publisher_drop(z_publisher_move(&mut publisher));
            z_session_drop(z_session_move(&mut dialler));
            z_close(z_session_loan_mut(&mut listener), std::ptr::null());
            z_session_drop(z_session_move(&mut listener));
        }
    }
}
