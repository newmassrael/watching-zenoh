// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    target_os = "linux",
    feature = "tls-mbedtls",
    feature = "event-ring",
    feature = "time-base"
))]

//! A `tls/` listener on the cooperative engine tells the node's event log when it ends a
//! connection without a stream (`docs/capi-pico-on-coop-engine.md`, the L6 record): to the peer a
//! handshake the arena or the key store had no room for is a closed connection, and without this
//! the program sees nothing. Reached through the exported `z_*` and `zext_event_*` symbols as a
//! C program would reach them.
//!
//! What is held: a client that is not speaking TLS is taken off the port, and one event of the
//! library's source `ZEXT_EVENT_SOURCE_TLS_HANDSHAKE_DROPPED` and level
//! `ZEXT_EVENT_LEVEL_LIBRARY` follows, whose first integer is `ZEXT_EVENT_TLS_DROP_OTHER` and
//! whose second is the channel's own code (not 0: a failed handshake has one).
//!
//! A client that connects and says nothing is dropped once the accept budget passes, and its
//! event's first integer is `ZEXT_EVENT_TLS_DROP_STALLED` with the code 0 (a stall has none). The
//! budget passes on the time of the test, which stands but where the test moves it.
//!
//! The arena running out is held below the provider, where the arena can be made small
//! (`wz-tls-mbedtls`'s `arena_exhaustion`): here it is the one the provider starts, 4 MiB, so
//! `ZEXT_EVENT_TLS_DROP_NO_ROOM` is not reached through the ABI.
//!
//! The two tests share the process's event log, so they run one at a time and each reads from the
//! log's end as it was when the test began; and they are an executable of their own, as another
//! test's refused handshake would write to the log they read.
//!
//! Each test waits for its client's connection to end, driving the listener itself where the library
//! starts no read task (a build without `multi-thread`), and reads the log once the session is
//! closed, when no thread of the library is left to write to it.
//!
//! RED reproduction: with `Timed::tell_drop` left out of `accept`, the junk connection is
//! dropped as before and the log holds no event.

use wz_test_panics as _;

use std::ffi::{CStr, CString};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;

use base64::{engine::general_purpose, Engine};
use wz_capi_pico::event_log::{
    zext_event_read, zext_event_t, ZEXT_EVENT_LEVEL_LIBRARY, ZEXT_EVENT_RECORD,
    ZEXT_EVENT_SOURCE_TLS_HANDSHAKE_DROPPED, ZEXT_EVENT_TLS_DROP_OTHER,
    ZEXT_EVENT_TLS_DROP_STALLED,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    zp_config_insert, Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, Z_OK,
};
use wz_host_test_support::kept_port::KeptPort;
use wz_host_test_support::localhost_cert_key_pem;
use wz_host_test_support::stall::until;

#[path = "../support/program_time.rs"]
mod program_time;
use program_time::ProgramTime;

fn base64_of(pem: &str) -> CString {
    CString::new(general_purpose::STANDARD.encode(pem)).unwrap()
}

unsafe fn insert(cfg: &mut z_owned_config_t, key: u8, value: &CStr) {
    assert_eq!(
        zp_config_insert(z_config_loan_mut(cfg), key, value.as_ptr()),
        Z_OK
    );
}

/// A session on `time` that listens on `tls/127.0.0.1` at `port` with a certificate of its own.
unsafe fn listen(time: &ProgramTime, port: &KeptPort) -> z_owned_session_t {
    let (cert, key) = localhost_cert_key_pem();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    time.rule(&mut cfg);
    let endpoint = CString::new(format!("tls/127.0.0.1:{}", port.port())).unwrap();
    insert(&mut cfg, Z_CONFIG_LISTEN_KEY, &endpoint);
    insert(
        &mut cfg,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
        &base64_of(&cert),
    );
    insert(
        &mut cfg,
        Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
        &base64_of(&key),
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    assert_eq!(rc, Z_OK, "the listener opens on {endpoint:?}");
    session
}

/// Look once whether `listener` ended `client`'s connection, after a turn of the session where the
/// program is the one that drives it. A session that ended first fails the test, as nothing is left
/// to end the connection.
unsafe fn dropped_by(listener: &z_owned_session_t, client: &mut TcpStream) -> bool {
    let session = z_session_loan(listener);
    #[cfg(not(feature = "multi-thread"))]
    let runs = wz_capi_pico::zp_spin_once(session);
    #[cfg(feature = "multi-thread")]
    let runs = !wz_capi_pico::z_session_is_closed(session);
    assert!(runs, "the session ended with its client's connection open");
    let mut answer = [0u8; 256];
    loop {
        match client.read(&mut answer) {
            Ok(0) => return true,
            // The channel may say why before it ends.
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            // What the listener did not read is answered with a reset.
            Err(error) => return error.kind() != ErrorKind::WouldBlock,
        }
    }
}

/// Close `session`, which stops the threads the library runs it on.
unsafe fn close(mut session: z_owned_session_t) {
    assert_eq!(
        z_close(z_session_loan_mut(&mut session), std::ptr::null()),
        Z_OK
    );
    z_session_drop(z_session_move(&mut session));
}

/// One test at a time: they read one log.
static LOG: Mutex<()> = Mutex::new(());

/// A cursor at the end of the log as it stands.
unsafe fn log_end() -> u64 {
    let mut cursor = 0u64;
    loop {
        let mut event = zext_event_t::default();
        let mut args = [0u64; 4];
        assert_eq!(
            zext_event_read(&mut cursor, &mut event, args.as_mut_ptr(), args.len()),
            Z_OK
        );
        if event.kind != ZEXT_EVENT_RECORD {
            return cursor;
        }
    }
}

/// The next event from `*cursor` on that the library wrote for a dropped handshake, if one is
/// there: its two integers.
unsafe fn dropped_handshake_event(cursor: &mut u64) -> Option<[u64; 2]> {
    loop {
        let mut event = zext_event_t::default();
        let mut args = [0u64; 4];
        assert_eq!(
            zext_event_read(cursor, &mut event, args.as_mut_ptr(), args.len()),
            Z_OK
        );
        if event.kind != ZEXT_EVENT_RECORD {
            return None;
        }
        if event.source == ZEXT_EVENT_SOURCE_TLS_HANDSHAKE_DROPPED {
            assert_eq!(event.level, ZEXT_EVENT_LEVEL_LIBRARY);
            assert_eq!(event.arg_count, 2, "why, and the channel's code");
            return Some([args[0], args[1]]);
        }
    }
}

#[test]
fn a_client_that_is_not_speaking_tls_is_dropped_and_the_event_log_is_told() {
    let _one_at_a_time = LOG.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let (time, port) = (ProgramTime::new(), KeptPort::take());
    unsafe {
        let listener = listen(&time, &port);

        let mut cursor = log_end();
        let mut junk = TcpStream::connect(("127.0.0.1", port.port())).expect("the port accepts");
        junk.write_all(&[b'G'; 200]).expect("junk leaves");
        junk.set_nonblocking(true).expect("a read that waits not");

        until("the end of the junk's connection", || {
            dropped_by(&listener, &mut junk)
        });
        close(listener);
        let event = dropped_handshake_event(&mut cursor).expect("the log is told of the drop");
        assert_eq!(
            event[0], ZEXT_EVENT_TLS_DROP_OTHER,
            "a failed handshake is not a stall and not a lack of room"
        );
        assert_ne!(event[1], 0, "a failed handshake has the channel's own code");
    }
}

#[test]
fn a_client_that_never_speaks_is_dropped_as_a_stall_and_the_event_log_is_told() {
    let _one_at_a_time = LOG.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let (time, port) = (ProgramTime::new(), KeptPort::take());
    unsafe {
        let listener = listen(&time, &port);

        let mut cursor = log_end();
        let mut silent = TcpStream::connect(("127.0.0.1", port.port())).expect("the port accepts");
        silent.set_nonblocking(true).expect("a read that waits not");

        // The budget counts from the accept, which is the listener's to make, so the time moves
        // on until the connection ends.
        until("the end of the silent connection", || {
            time.advance_ms(1_000);
            dropped_by(&listener, &mut silent)
        });
        close(listener);
        let event = dropped_handshake_event(&mut cursor).expect("the log is told of the drop");
        assert_eq!(
            event[0], ZEXT_EVENT_TLS_DROP_STALLED,
            "a peer that sent nothing is a stall"
        );
        assert_eq!(event[1], 0, "a stall has no channel code");
    }
}
