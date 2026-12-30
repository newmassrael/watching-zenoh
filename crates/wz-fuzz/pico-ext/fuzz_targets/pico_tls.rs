// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The records a peer sends over a `tls/` link, into the library's Mbed TLS channel on the
//! cooperative engine (`tls-mbedtls`): the bytes of a client that dialled a session's `tls/`
//! listener, and the bytes of a server a session dialled over `tls/`, each from the far end of a
//! loopback socket, as a C program's peer would send them. Each input opens the session it reaches
//! and closes it before it ends, the listener among them: a session keeps its state in the
//! system's pages (`wz-capi-coop`'s `arena::HostPages`), which the leak checker does not read, so a
//! session left open past an input would have every block of the allocator it still holds read as
//! lost.
//!
//! Input: the first byte chooses the end (even: a client of the listener; odd: the server a session
//! dials), the rest is what that peer sends, written as it is and the connection then shut for
//! writing.
//!
//! Held beside not crashing: neither end completes a handshake from bytes that hold no key either
//! end shares, so the listener accepts no link and a dial does not open its session.

#![no_main]

use std::ffi::{CStr, CString};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use libfuzzer_sys::fuzz_target;
use wz_capi_pico::link_facts::{zext_session_get_links, zext_session_links_t, SessionLinkCounts};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_CONNECT_TIMEOUT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, Z_OK,
};

/// A synthetic identity made for this target alone: a self-signed P-256 certificate for
/// `localhost` and `127.0.0.1`, valid to 2126, and its private key, each the base64 of its PEM as
/// the `*_BASE64` keys take it. The listener presents it and a dial trusts it as its root.
const CERTIFICATE: &CStr = c"LS0tLS1CRUdJTiBDRVJUSUZJQ0FURS0tLS0tCk1JSUJtakNDQVVHZ0F3SUJBZ0lVTVFKZGhvLzJMWjMyL1B1Tll6b051bjZjK3Awd0NnWUlLb1pJemowRUF3SXcKRkRFU01CQUdBMVVFQXd3SmJHOWpZV3hvYjNOME1DQVhEVEkyTVRJd016QTNOVEV3TUZvWUR6SXhNall4TVRBNQpNRGMxTVRBd1dqQVVNUkl3RUFZRFZRUUREQWxzYjJOaGJHaHZjM1F3V1RBVEJnY3Foa2pPUFFJQkJnZ3Foa2pPClBRTUJCd05DQUFSVmYvbjIycytqYWE3dVdJeUFxL1N5RDc2Slp4OGY0UktaMFpkTGo1eEVLYXp6by9MUkxQa2EKVGREZlBXWm5YcUpYYVZIcUtQb1dIVXU3bjBpblAvUklvMjh3YlRBZEJnTlZIUTRFRmdRVWd4U09QaUppczdZTgp1QUlNRnRyU2NvMytIQUF3SHdZRFZSMGpCQmd3Rm9BVWd4U09QaUppczdZTnVBSU1GdHJTY28zK0hBQXdEd1lEClZSMFRBUUgvQkFVd0F3RUIvekFhQmdOVkhSRUVFekFSZ2dsc2IyTmhiR2h2YzNTSEJIOEFBQUV3Q2dZSUtvWkkKemowRUF3SURSd0F3UkFJZ1lnQlA2R2U5WVhUbHJUaGxTei9UakxXZUZpQll3RlBieWV5eS9SV3hqL29DSUd4RwpJdWVYbTk3R0lFN2hyaHZCT2ZiUGIzaTdtT3RVM2JSbEkvR01sWHlpCi0tLS0tRU5EIENFUlRJRklDQVRFLS0tLS0K";
const PRIVATE_KEY: &CStr = c"LS0tLS1CRUdJTiBQUklWQVRFIEtFWS0tLS0tCk1JR0hBZ0VBTUJNR0J5cUdTTTQ5QWdFR0NDcUdTTTQ5QXdFSEJHMHdhd0lCQVFRZ0Ira3JWWmQxQzYxNUQ5QzcKbkZvRnhNQS9lMFptWFdwQUhPRmtOc2tIOWk2aFJBTkNBQVJWZi9uMjJzK2phYTd1V0l5QXEvU3lENzZKWng4Zgo0UktaMFpkTGo1eEVLYXp6by9MUkxQa2FUZERmUFdablhxSlhhVkhxS1BvV0hVdTduMGluUC9SSQotLS0tLUVORCBQUklWQVRFIEtFWS0tLS0tCg==";

/// How long the far end waits for what it reads, and a connection for its end.
const PATIENCE: Duration = Duration::from_secs(2);

/// How many numbers the listener is offered before the harness gives up on the host.
const LISTEN_ATTEMPTS: u32 = 64;

/// The draws of [`unautoselected_port`] made in this process.
static DRAWS: AtomicU32 = AtomicU32::new(0);

/// The first number the host's kernel hands a `bind(:0)`: Linux states its range in
/// `/proc/sys/net/ipv4/ip_local_port_range`, and the other kernels take the IANA dynamic range.
fn autoselect_first() -> u16 {
    std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range")
        .ok()
        .and_then(|range| range.split_whitespace().next()?.parse().ok())
        .unwrap_or(49_152)
}

/// A number for the listener the kernel never hands a `bind(:0)` (above the privileged numbers and
/// below [`autoselect_first`]), drawn afresh each call. Nothing binds it here: a number bound and
/// let go is the next `bind(:0)`'s if the kernel picks from there, so the listener's own bind is
/// the claim, and one something else holds fails it and is drawn again ([`listener`]).
fn unautoselected_port() -> u16 {
    let first = 1_024u32;
    let last = u32::from(autoselect_first()).saturating_sub(1).max(first);
    let draw = DRAWS.fetch_add(1, Ordering::Relaxed);
    let mixed = draw.wrapping_mul(2_654_435_761) ^ std::process::id().wrapping_mul(40_503);
    u16::try_from(first + mixed % (last - first + 1)).expect("a number below the autoselect range")
}

/// Insert `value` under `key` into `config`.
///
/// # Safety
/// `config` is a live owned config.
unsafe fn insert(config: &mut z_owned_config_t, key: u8, value: &CStr) {
    assert_eq!(
        zp_config_insert(z_config_loan_mut(config), key, value.as_ptr()),
        Z_OK,
        "zp_config_insert {key:#x}"
    );
}

/// A session that listens with the target's identity on a loopback port no `bind(:0)` is handed,
/// and the port: each number drawn is offered to the session's own bind, and one it cannot listen
/// on is drawn again.
fn listener() -> (z_owned_session_t, u16) {
    for _ in 0..LISTEN_ATTEMPTS {
        let port = unautoselected_port();
        if let Some(session) = listening_on(port) {
            return (session, port);
        }
    }
    panic!(
        "the listener opened on none of {LISTEN_ATTEMPTS} numbers below the kernel's autoselect \
         range: the harness is wrong"
    );
}

/// A session that listens with the target's identity on `port` of the loopback; `None` where it
/// does not open, its session let go.
fn listening_on(port: u16) -> Option<z_owned_session_t> {
    let endpoint = CString::new(format!("tls/127.0.0.1:{port}")).expect("no NUL");
    // SAFETY: a fresh config and session; one that opened the caller closes and drops, one that
    // did not is dropped here.
    unsafe {
        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        insert(&mut config, Z_CONFIG_LISTEN_KEY, &endpoint);
        insert(
            &mut config,
            Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
            CERTIFICATE,
        );
        insert(
            &mut config,
            Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
            PRIVATE_KEY,
        );
        let mut session: z_owned_session_t = core::mem::zeroed();
        if z_open(&mut session, z_config_move(&mut config), core::ptr::null()) == Z_OK {
            return Some(session);
        }
        z_session_drop(z_session_move(&mut session));
        None
    }
}

/// Write `bytes` on `stream` and shut it for writing, then read what the other end sends until
/// it closes or the patience runs out.
fn send_and_drain(mut stream: TcpStream, bytes: &[u8]) {
    stream
        .set_read_timeout(Some(PATIENCE))
        .expect("a read timeout");
    stream
        .set_write_timeout(Some(PATIENCE))
        .expect("a write timeout");
    // The other end may close before it read all of it: that is its answer, not the harness's.
    let _ = stream.write_all(bytes);
    let _ = stream.shutdown(Shutdown::Write);
    let mut sink = [0u8; 4096];
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

/// A client of a listener that sends `bytes`.
fn client(bytes: &[u8]) {
    let (mut session, port) = listener();
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    send_and_drain(stream, bytes);
    let mut links = zext_session_links_t {
        struct_size: core::mem::size_of::<zext_session_links_t>(),
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        counts: SessionLinkCounts {
            dialled: usize::MAX,
            accepted: usize::MAX,
            dialled_synced: usize::MAX,
            accepted_synced: usize::MAX,
            lost_frames: u64::MAX,
            messages_lost_this_life: u64::MAX,
            links_lost: u64::MAX,
            framed_data_lost_this_life: u64::MAX,
            declared_links_lost: u32::MAX,
            loss_detail_result: i8::MAX,
            reserved: [u8::MAX; 3],
            dispatch_lost: u64::MAX,
            unread_key_lost: u64::MAX,
            messages_lost_since_open: u64::MAX,
        },
    };
    // SAFETY: the listening session is live until it is dropped below; `links` is writable.
    let rc = unsafe { zext_session_get_links(z_session_loan(&session), &mut links) };
    // SAFETY: the session this input opened, closed and dropped once.
    unsafe {
        z_close(z_session_loan_mut(&mut session), core::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
    assert_eq!(rc, Z_OK, "session_links of the listener");
    assert_eq!(
        links.counts.accepted, 0,
        "the listener accepted a link from bytes that hold no key"
    );
}

/// A session that dials a server that sends `bytes`.
fn server(bytes: &[u8]) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback port");
    let port = listener.local_addr().expect("its address").port();
    listener
        .set_nonblocking(true)
        .expect("a listener that does not block");
    let endpoint = CString::new(format!("tls/127.0.0.1:{port}")).expect("no NUL");
    std::thread::scope(|scope| {
        let far = scope.spawn(|| {
            let deadline = Instant::now() + PATIENCE;
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break Some(stream),
                    Err(_) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(1))
                    }
                    Err(_) => break None,
                }
            };
            let Some(mut stream) = stream else {
                return;
            };
            stream.set_nonblocking(false).expect("a blocking stream");
            stream
                .set_read_timeout(Some(PATIENCE))
                .expect("a read timeout");
            // The client's hello first, so the bytes answer it as a server's would.
            let mut hello = [0u8; 4096];
            let _ = stream.read(&mut hello);
            send_and_drain(stream, bytes);
        });
        // SAFETY: a fresh config and session, closed and dropped here.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            insert(&mut config, Z_CONFIG_CONNECT_KEY, &endpoint);
            insert(&mut config, Z_CONFIG_CONNECT_TIMEOUT_KEY, c"0");
            insert(
                &mut config,
                Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
                CERTIFICATE,
            );
            let mut session: z_owned_session_t = core::mem::zeroed();
            let rc = z_open(&mut session, z_config_move(&mut config), core::ptr::null());
            if rc == Z_OK {
                z_close(z_session_loan_mut(&mut session), core::ptr::null());
            }
            z_session_drop(z_session_move(&mut session));
            assert_ne!(
                rc, Z_OK,
                "a dial opened its session over bytes that hold no key"
            );
        }
        far.join().expect("the far end");
    });
}

fuzz_target!(|data: &[u8]| {
    let Some((&end, bytes)) = data.split_first() else {
        return;
    };
    if end % 2 == 0 {
        client(bytes);
    } else {
        server(bytes);
    }
});
