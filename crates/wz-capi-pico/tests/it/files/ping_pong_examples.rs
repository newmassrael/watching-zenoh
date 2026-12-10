// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh-pico's ping and pong example programs, call for call, as two sessions of the cooperative
//! engine on the loopback, each with its read task:
//!
//! - the pong declares a publisher and a subscriber with no handle, and answers each sample from
//!   inside the subscriber's callback with a put of the sample's own payload, read as the field
//!   the program reads it as (`vendor/zenoh-pico/examples/unix/c11/z_pong.c` @
//!   `z_owned_bytes_t payload = {._val = sample->payload};`);
//! - the ping declares a publisher and a subscriber with no handle whose callback counts, makes
//!   one payload over its own buffer, and for each round puts a clone of it and spins, calling
//!   nothing, until the count is the round's
//!   (`vendor/zenoh-pico/examples/unix/c11/z_ping.c` @ `} while (curr_val != target_value);`).
//!
//! The ping sends no round again and waits for the exact count, so an answer that never comes, or
//! comes twice, stops it for good. The test bounds each round and says which side stopped: how
//! many answers the ping heard, how many pings the pong heard, and how many puts it made of them.
//!
//! `coop_tcp_teardown` exchanges round trips too, but sends a ping again when no answer came and
//! takes any count at or past the round's, so a round trip that stops is not what it reads.
//!
//! ```text
//! cargo test -p wz-capi-pico --no-default-features \
//!     --features os-host,link-tcp,peer,multi-thread,object-pool \
//!     --test it files::ping_pong_examples::
//! ```
#![cfg(all(feature = "os-host", feature = "peer", feature = "multi-thread"))]

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::platform::z_bytes_from_buf;
use wz_capi_pico::{
    z_bytes_clone, z_bytes_drop, z_bytes_loan, z_bytes_move, z_close, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_declare_background_subscriber, z_declare_publisher, z_loaned_sample_t, z_open,
    z_owned_bytes_t, z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_publisher_drop,
    z_publisher_loan, z_publisher_move, z_publisher_put, z_sample_payload, z_session_drop,
    z_session_loan, z_session_loan_mut, z_session_move, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// The rounds the ping measures, after its warm-up's: the count the example programs are run with.
const ROUNDS: u64 = 20;

/// The rounds of a long run: the example ping makes thousands in its warm-up before the rounds
/// it measures, each of them the meeting of its thread with the read tasks again.
const LONG: u64 = 20_000;

/// The bytes of the ping's payload (`DEFAULT_PKT_SIZE`).
const PACKET: usize = 8;

/// How long a round may take before it is a stop: far past a round trip on the loopback of a
/// loaded host, and far below a call that does not return.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// How long the ping waits for its declarations before its first put. The program waits 50 ms;
/// the test waits longer, so a first put lost to the publisher's write filter on a loaded host
/// is not what a red round reads.
const DECLARED_WITHIN: Duration = Duration::from_millis(500);

/// What the pong's callback reads and counts.
struct Pong {
    publisher: z_owned_publisher_t,
    /// The pings its subscriber was handed.
    heard: AtomicU64,
    /// The answers its put took.
    answered: AtomicU64,
    /// The answers its put refused.
    refused: AtomicU64,
}

// SAFETY: the publisher's handle may be used from any thread, as zenoh-pico's is, and the counts
// are atomic; the read task's callback is the only thread that puts through it.
unsafe impl Sync for Pong {}

/// The receive buffers a session's links share in the library built at zenoh-pico's own bounds,
/// which a session of a build of a larger pool states to open as that library's does.
const POOLS_OF_TWO: &CStr = c"RX_POOL_BUFFERS=2";

/// A session of `mode`, or of the mode a config that names none opens in (a client), with
/// `endpoint` under `key` and the `limits` it states, if any.
unsafe fn open(
    mode: Option<&CStr>,
    limits: Option<&CStr>,
    key: u8,
    endpoint: &str,
) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    if let Some(mode) = mode {
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                mode.as_ptr()
            ),
            Z_OK
        );
    }
    if let Some(limits) = limits {
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                ZEXT_CONFIG_LIMITS_KEY,
                limits.as_ptr()
            ),
            Z_OK
        );
    }
    let endpoint = CString::new(endpoint).unwrap();
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK,
        "the session opens on {endpoint:?}"
    );
    session
}

unsafe fn publisher(session: &z_owned_session_t, key: &CStr) -> z_owned_publisher_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    assert_eq!(
        z_declare_publisher(
            z_session_loan(session),
            &mut publisher,
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
        ),
        Z_OK
    );
    publisher
}

/// A subscriber with no handle on `key`, calling `call` with `context`, with no drop, as both
/// programs declare theirs.
unsafe fn background(
    session: &z_owned_session_t,
    key: &CStr,
    call: unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void),
    context: *mut c_void,
) {
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(&mut closure, Some(call), None, context),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    assert_eq!(
        z_declare_background_subscriber(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
}

/// The pong's callback: a put of the sample's payload, copied out of the sample as the field the
/// program copies, which the loaned payload is the address of.
unsafe extern "C" fn answer(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let pong = &*(context as *const Pong);
    pong.heard.fetch_add(1, Ordering::SeqCst);
    let mut payload: z_owned_bytes_t =
        core::ptr::read(z_sample_payload(sample).cast::<z_owned_bytes_t>());
    let put = z_publisher_put(
        z_publisher_loan(&pong.publisher),
        z_bytes_move(&mut payload),
        std::ptr::null(),
    );
    let count = if put == Z_OK {
        &pong.answered
    } else {
        &pong.refused
    };
    count.fetch_add(1, Ordering::SeqCst);
}

/// The frames `session` handed its links that they did not write, where the build counts them
/// (`link-facts`): what a round that stops reports of each end.
fn lost_frames(session: &z_owned_session_t) -> Option<u64> {
    #[cfg(feature = "link-facts")]
    {
        let mut links = wz_capi_pico::link_facts::zext_session_links_t::default();
        // SAFETY: a session this test owns, and a struct of the size it states.
        let code = unsafe {
            wz_capi_pico::link_facts::zext_session_get_links(z_session_loan(session), &mut links)
        };
        (code == Z_OK).then_some(links.lost_frames)
    }
    #[cfg(not(feature = "link-facts"))]
    {
        let _ = session;
        None
    }
}

/// The ping's callback: it counts.
unsafe extern "C" fn count(_sample: *const z_loaned_sample_t, context: *mut c_void) {
    (*(context as *const AtomicU64)).fetch_add(1, Ordering::SeqCst);
}

/// The two programs' run, the pong a peer that listens and the ping a session of `ping_mode` that
/// dials it and states `ping_limits`: every one of `rounds` rounds of the ping is answered once,
/// the pong hearing each ping once and answering it and the ping hearing each answer once. A put
/// of the ping's that fails is put again, as the program puts it again; the pong's put is made
/// once, as the program's is, so a ping it does not answer ends the rounds. No put of either is
/// refused: the only other thread of each session is its read task, which sends nothing here.
#[cfg(feature = "link-tcp")]
fn every_round_is_answered_once(ping_mode: Option<&CStr>, ping_limits: Option<&CStr>, rounds: u64) {
    // SAFETY: the calls a pico program makes, on handles this test owns; what the callbacks read
    // is leaked, so a callback that runs after a failed assertion reads live memory.
    unsafe {
        let port = free_port();
        let endpoint = format!("tcp/127.0.0.1:{port}");

        let mut pong_session = open(Some(c"peer"), None, Z_CONFIG_LISTEN_KEY, &endpoint);
        let pong: &'static mut Pong = Box::leak(Box::new(Pong {
            publisher: publisher(&pong_session, c"test/pong"),
            heard: AtomicU64::new(0),
            answered: AtomicU64::new(0),
            refused: AtomicU64::new(0),
        }));
        let pong: &'static Pong = pong;
        background(
            &pong_session,
            c"test/ping",
            answer,
            core::ptr::from_ref(pong).cast_mut().cast::<c_void>(),
        );

        let mut ping_session = open(ping_mode, ping_limits, Z_CONFIG_CONNECT_KEY, &endpoint);
        let mut ping = publisher(&ping_session, c"test/ping");
        let heard: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(0)));
        background(
            &ping_session,
            c"test/pong",
            count,
            core::ptr::from_ref(heard).cast_mut().cast::<c_void>(),
        );

        let data: &'static mut [u8; PACKET] = Box::leak(Box::new([0, 1, 2, 3, 4, 5, 6, 7]));
        std::thread::sleep(DECLARED_WITHIN);
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_from_buf(
                &mut payload,
                data.as_mut_ptr(),
                PACKET,
                None,
                std::ptr::null_mut()
            ),
            Z_OK
        );

        let mut ping_refused = 0_u64;
        let started = Instant::now();
        for round in 1..=rounds {
            let deadline = Instant::now() + ANSWER_WITHIN;
            loop {
                let mut current: z_owned_bytes_t = std::mem::zeroed();
                assert_eq!(
                    z_bytes_clone(&mut current, z_bytes_loan(&payload)),
                    Z_OK,
                    "round {round}: the payload is cloned"
                );
                let put = z_publisher_put(
                    z_publisher_loan(&ping),
                    z_bytes_move(&mut current),
                    std::ptr::null(),
                );
                if put == Z_OK {
                    break;
                }
                ping_refused += 1;
                assert!(
                    Instant::now() < deadline,
                    "round {round}: the ping's put keeps failing, last with {put}"
                );
            }
            // The program's wait: a spin on the count, with no call into the library.
            while heard.load(Ordering::SeqCst) != round && Instant::now() < deadline {
                std::hint::spin_loop();
            }
            if heard.load(Ordering::SeqCst) == round {
                continue;
            }
            // The stop's place: what each side had heard, then one more put of the round, which a
            // ping held unread by the pong, or unwritten by the ping, comes out behind, and which
            // a ping dropped does not bring back.
            let stopped_at = started.elapsed();
            let stopped = (
                heard.load(Ordering::SeqCst),
                pong.heard.load(Ordering::SeqCst),
                pong.answered.load(Ordering::SeqCst),
            );
            let mut again: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_clone(&mut again, z_bytes_loan(&payload)), Z_OK);
            let put_again = z_publisher_put(
                z_publisher_loan(&ping),
                z_bytes_move(&mut again),
                std::ptr::null(),
            );
            std::thread::sleep(Duration::from_secs(2));
            panic!(
                "round {round}: the ping stopped {stopped_at:?} after its first put, with \
                 (its answers, the pong's pings heard, the pong's answers) at {stopped:?}, \
                 {ping_refused} of its puts failed and put again; frames handed to a link and \
                 not written: the ping's {:?}, the pong's {:?}. One more put of the round, \
                 answered {put_again}, brought them to {:?}",
                lost_frames(&ping_session),
                lost_frames(&pong_session),
                (
                    heard.load(Ordering::SeqCst),
                    pong.heard.load(Ordering::SeqCst),
                    pong.answered.load(Ordering::SeqCst),
                ),
            );
        }
        // The ping hears the last answer while the pong's callback is still in the put that
        // sent it: the pong's count of that put is waited for.
        let deadline = Instant::now() + ANSWER_WITHIN;
        while pong.answered.load(Ordering::SeqCst) + pong.refused.load(Ordering::SeqCst) != rounds
            && Instant::now() < deadline
        {
            std::hint::spin_loop();
        }
        assert_eq!(
            (
                pong.heard.load(Ordering::SeqCst),
                pong.answered.load(Ordering::SeqCst),
                pong.refused.load(Ordering::SeqCst),
                ping_refused,
            ),
            (rounds, rounds, 0, 0),
            "the pong heard each ping once and answered it, and no put of the ping's failed"
        );

        z_bytes_drop(z_bytes_move(&mut payload));
        z_publisher_drop(z_publisher_move(&mut ping));
        assert_eq!(
            z_close(z_session_loan_mut(&mut ping_session), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut ping_session));
        assert_eq!(
            z_close(z_session_loan_mut(&mut pong_session), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut pong_session));
    }
}

/// Turned red by a round trip between two peers that stops after the first (an answer the ping's
/// read task does not hand its callback, a put of the ping's that does not go out while its
/// thread spins, or a pong that stops answering after its first put from inside a callback), and
/// by an answer handed twice.
#[test]
#[cfg(feature = "link-tcp")]
fn every_round_of_a_peer_ping_is_answered_once() {
    let _program = crate::programs::admit();
    every_round_is_answered_once(Some(c"peer"), None, ROUNDS);
}

/// The ping in the mode the example program opens in when it is told an endpoint and no mode, a
/// client: turned red by a client's round trip that stops, as the one above is by a peer's.
#[test]
#[cfg(feature = "link-tcp")]
fn every_round_of_a_client_ping_is_answered_once() {
    let _program = crate::programs::admit();
    every_round_is_answered_once(None, None, ROUNDS);
}

/// The client ping with the pools of the library built at zenoh-pico's own bounds: turned red by
/// a round trip that stops where the session's one link shares two outbound slots and two
/// receive buffers (a put that waits for a slot the answer's delivery holds, or an answer left
/// unread for want of a buffer).
#[test]
#[cfg(feature = "link-tcp")]
fn every_round_of_a_client_ping_with_pools_of_two_is_answered_once() {
    let _program = crate::programs::admit();
    every_round_is_answered_once(None, Some(POOLS_OF_TWO), ROUNDS);
}

/// The client ping's long run, as the example's warm-up makes it: turned red by a round in
/// thousands that stops (a pong whose put from its callback is refused or written nowhere, which
/// the program does not put again; a put of the ping's answered as sent that does not go out; an
/// answer read and not handed to the ping's callback), and by a put that fails where no other
/// thread of its session sends.
#[test]
#[cfg(feature = "link-tcp")]
fn every_round_of_a_long_client_ping_is_answered_once() {
    let _program = crate::programs::admit();
    every_round_is_answered_once(None, None, LONG);
}

/// The long run with the pools of the library built at zenoh-pico's own bounds.
#[test]
#[cfg(feature = "link-tcp")]
fn every_round_of_a_long_client_ping_with_pools_of_two_is_answered_once() {
    let _program = crate::programs::admit();
    every_round_is_answered_once(None, Some(POOLS_OF_TWO), LONG);
}
