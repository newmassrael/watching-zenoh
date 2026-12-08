// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a pico C program that publishes and then closes is owed: every `z_put` that returned
//! `Z_OK` before `z_close` reaches the peer, however much was still on its way when the close
//! came.
//!
//! Both peers are the exported C ABI, so this is the drop-in program's own view. Real pico's
//! `z_close` moves no outbound byte (`vendor/zenoh-pico/src/session/utils.c` @
//! `z_result_t _z_session_close(_z_session_t *zn) {`):
//! its `z_put` writes on the calling thread the whole way down (`_z_write` -> `_z_send_n_msg` ->
//! `_z_transport_tx_send_n_msg`), so by the time it returns the bytes are the kernel's. A session
//! of this library stages what a put hands it into its links' queues and open frames, which pico
//! does not have, so the close owes what pico's put already did: what is staged leaves before the
//! session is let go.
//!
//! The lever is a peer that stops reading: the acceptor's subscriber callback sleeps on one put,
//! its receive buffer fills, the dialer's send buffer fills behind it, and the dialer queues far
//! more than the kernel takes before it closes. Each tail is fragmented and small enough for the
//! acceptor to rejoin: it is this crate too, and it rejoins no message past pico's
//! `FRAG_MAX_SIZE` as its build states it, exactly as pico drops one.

#![cfg(all(feature = "peer", feature = "multi-thread"))]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US;

use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_to_slice, z_close, z_closure_sample, z_config_default,
    z_config_loan_mut, z_config_move, z_congestion_control_t, z_declare_subscriber,
    z_loaned_bytes_t, z_loaned_sample_t, z_open, z_owned_config_t, z_owned_session_t,
    z_owned_slice_t, z_owned_subscriber_t, z_put, z_put_options_default, z_put_options_t,
    z_sample_payload, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};

/// One of the payloads published immediately before `z_close`.
///
/// It is sized by what has to be TRUE of it, not by taste. It must be past one
/// negotiated batch, so each put leaves as fragments and a close that cut it
/// short could leave a prefix of a chain on the wire. And its message must stay within the
/// largest one the acceptor rejoins (pico's `FRAG_MAX_SIZE`,
/// `wz_session_core::caps::PICO_FRAG_MAX_BYTES`), or the acceptor would drop it
/// as pico does and the test would be measuring that drop instead of the drain.
/// The headroom covers the message's encoding beside its payload: the key and
/// the headers, a few dozen bytes.
const TAIL_BYTES: usize = wz_session_core::caps::PICO_FRAG_MAX_BYTES - 256;

/// The bytes queued back-to-back before the close, which is what has to be TRUE
/// in number: enough that the session cannot possibly have handed them all to the
/// kernel by the time `z_close` is called. That makes an un-drained loss
/// deterministic rather than a race this fixture only sometimes wins. Six MiB:
/// more than a loopback socket pair buffers between a stalled reader and its
/// writer.
const TAIL_TOTAL_BYTES: usize = 6 * 1024 * 1024;

/// How many tail puts are queued back-to-back before the close.
const TAIL_COUNT: usize = TAIL_TOTAL_BYTES / TAIL_BYTES;

/// The fixture's sizes are what it claims of them, for the numbers this build
/// states: a tail fragments, and the three kinds of put are told apart by length.
const _: () = {
    assert!(
        TAIL_BYTES > wz_session_core::caps::PICO_UNICAST_BATCH_BYTES,
        "a tail must be past one batch, or no put fragments"
    );
    assert!(STALL_TRIGGER_BYTES != TAIL_BYTES && CALIBRATION_BYTES != TAIL_BYTES);
    assert!(STALL_TRIGGER_BYTES != CALIBRATION_BYTES);
};

/// zenoh-pico's `Z_CONGESTION_CONTROL_BLOCK`, the tails' congestion control. A put's default is
/// `Z_CONGESTION_CONTROL_DROP`, whose `Z_OK` promises no delivery while the link is full: a tail
/// dropped as it was put would be counted as one the close discarded.
const CONGESTION_BLOCK: z_congestion_control_t = 1;

/// The put whose delivery makes the acceptor stop reading.
///
/// A subscriber closure runs on the acceptor's read task, the one that reads the
/// link, so a closure that sleeps stops the peer reading, its receive buffer
/// fills, the dialer's send buffer fills behind it, and the dialer's session
/// holds frames still queued. That is the state
/// `z_close` has to survive, and nothing smaller than a socket-buffer's worth of
/// payload can produce it.
///
/// A slow subscriber callback is also just what a pico C program does, so this
/// is not a synthetic condition — it is the ordinary one. Its size only names it,
/// so it rides one batch.
const STALL_TRIGGER_BYTES: usize = 1000;

/// How long that closure sleeps.
///
/// Long enough that a close which ends its drain on a short clock loses the tail by
/// construction, with no dependence on host speed. The bound that remains is the
/// wait a queued message is given for room ([`WAIT_BEFORE_CLOSE_US`]), an order of
/// magnitude above this, so the headroom does not depend on winning a race either.
const STALL_MS: u64 = 200;

/// The fixture owns its own precondition rather than assuming it.
///
/// A peer-side stall this test induces must stay well UNDER the wait a queued
/// message is given for room, or the session gives the message up on that bound
/// and the test silently starts measuring the wedged-peer defence instead of the
/// drain. Checked at compile time so raising either constant without the other
/// cannot ship.
const _: () = assert!(
    STALL_MS * 4 <= WAIT_BEFORE_CLOSE_US / 1000,
    "STALL_MS must stay well under WAIT_BEFORE_CLOSE_US, or this fixture measures the \
     wait for room instead of the teardown drain"
);

/// The calibration payload, published and confirmed BEFORE the tail.
///
/// It owns this fixture's precondition: it proves the subscriber declaration has
/// propagated and the publish path reaches the acceptor's closure, so a red on
/// the tail is the teardown drain and not an un-propagated subscription.
const CALIBRATION_BYTES: usize = 1200;

/// Deterministic, size-dependent filler: a truncated delivery cannot masquerade
/// as a whole one because the trailing bytes are position-dependent.
fn payload_of(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

/// Every delivered payload, by length, in arrival order: the tails share one length,
/// so each is kept and counted rather than the last overwriting the rest.
type Delivered = Arc<Mutex<HashMap<usize, Vec<Vec<u8>>>>>;

struct Ctx {
    delivered: Delivered,
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const Ctx);

    let payload: *const z_loaned_bytes_t = z_sample_payload(sample);
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(payload, &mut slice) == Z_OK {
        let loaned = z_slice_loan(&slice);
        let data = z_slice_data(loaned);
        let len = z_slice_len(loaned);
        if !data.is_null() {
            let bytes = std::slice::from_raw_parts(data, len).to_vec();
            ctx.delivered
                .lock()
                .unwrap()
                .entry(len)
                .or_default()
                .push(bytes);
        }
        z_slice_drop(z_slice_move(&mut slice));

        // RECORD FIRST, THEN SLEEP. The publisher polls for this length to
        // learn that the stall has begun, so sleeping before the insert above
        // would hand it a window that had already closed.
        if len == STALL_TRIGGER_BYTES {
            std::thread::sleep(Duration::from_millis(STALL_MS));
        }
    }
}

unsafe extern "C" fn on_drop(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *const Ctx as *mut Ctx));
}

use wz_host_test_support::free_port;

/// A `z_put` that `z_close` follows immediately must still reach the peer.
///
/// This is the observable a pico C program has: its `z_put` has written the bytes
/// by the time it returns, so a program that publishes and closes on the next
/// line does not lose the publish. A frame still queued when the session is let
/// go would be lost with no error anywhere, because `z_put` had already returned
/// `Z_OK`.
#[test]
fn a_put_immediately_before_z_close_is_drained_not_discarded() {
    let _program = crate::programs::admit();
    let port = free_port();
    let listen = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let connect = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();

    let delivered: Delivered = Arc::new(Mutex::new(HashMap::new()));
    let delivered_acc = delivered.clone();
    let sub_ready = Arc::new(AtomicBool::new(false));
    let sub_ready_acc = sub_ready.clone();
    let done = Arc::new(AtomicBool::new(false));
    let done_acc = done.clone();

    let (started_tx, started_rx) = mpsc::channel::<()>();
    let acceptor = std::thread::spawn(move || unsafe {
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
        let _ = started_tx.send(());
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK,
            "acceptor z_open failed"
        );

        let ctx = Box::into_raw(Box::new(Ctx {
            delivered: delivered_acc,
        })) as *mut c_void;
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), Some(on_drop), ctx),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"teardown/**".as_ptr()),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK,
            "acceptor z_declare_subscriber failed"
        );
        sub_ready_acc.store(true, Ordering::SeqCst);

        // The acceptor outlives the dialer on purpose: the whole question is
        // what the peer sees AFTER the publisher has closed, so it must still
        // be reading when the dialer's session is already gone.
        for _ in 0..3000 {
            if done_acc.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    });

    started_rx.recv().unwrap();

    let mut session: z_owned_session_t = unsafe { std::mem::zeroed() };
    let mut opened = false;
    for _ in 0..250 {
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_CONNECT_KEY,
                    connect.as_ptr()
                ),
                Z_OK
            );
            if z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
                opened = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(opened, "dialer z_open never succeeded");

    for _ in 0..500 {
        if sub_ready.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        sub_ready.load(Ordering::SeqCst),
        "acceptor never declared its subscriber"
    );

    // --- calibration: the fixture proves its own precondition ---------------
    //
    // Retried, because the subscription may still be propagating. Once THIS
    // arrives, the publish path is known good and the session is known live, so
    // the single-shot tail below has no excuse but the drain.
    let calibration = payload_of(CALIBRATION_BYTES);
    let mut calibrated = false;
    for _ in 0..150 {
        if delivered.lock().unwrap().contains_key(&CALIBRATION_BYTES) {
            calibrated = true;
            break;
        }
        unsafe {
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"teardown/calibration".as_ptr()),
                Z_OK
            );
            let mut bytes = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_buf(&mut bytes, calibration.as_ptr(), calibration.len()),
                Z_OK
            );
            assert_eq!(
                z_put(
                    z_session_loan(&session),
                    z_view_keyexpr_loan(&ke),
                    wz_capi_pico::z_bytes_move(&mut bytes),
                    std::ptr::null(),
                ),
                Z_OK,
                "calibration z_put returned an error"
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        calibrated,
        "the calibration put never arrived — the fixture's own publish path is \
         broken, so nothing below measures the teardown drain"
    );

    // --- the gate: publish once, close on the next line ---------------------
    //
    // SINGLE SHOT. A retry loop here would defeat the fixture: the property is
    // that the ONE put issued before `z_close` survives the close, and a second
    // attempt cannot be made once the session is closed anyway.
    // --- arm the stall ------------------------------------------------------
    //
    // Every buffer below is precomputed, because the whole publish-and-close
    // sequence has to fit inside the acceptor's STALL_MS sleep.
    let tail = payload_of(TAIL_BYTES);
    let tail_keys: Vec<std::ffi::CString> = (0..TAIL_COUNT)
        .map(|i| std::ffi::CString::new(format!("teardown/tail/{i}")).unwrap())
        .collect();
    let trigger = payload_of(STALL_TRIGGER_BYTES);
    let mut stalled = false;
    for _ in 0..300 {
        if delivered.lock().unwrap().contains_key(&STALL_TRIGGER_BYTES) {
            stalled = true;
            break;
        }
        unsafe {
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"teardown/stall".as_ptr()),
                Z_OK
            );
            let mut bytes = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_buf(&mut bytes, trigger.as_ptr(), trigger.len()),
                Z_OK
            );
            assert_eq!(
                z_put(
                    z_session_loan(&session),
                    z_view_keyexpr_loan(&ke),
                    wz_capi_pico::z_bytes_move(&mut bytes),
                    std::ptr::null(),
                ),
                Z_OK,
                "the stall-trigger z_put returned an error"
            );
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        stalled,
        "the acceptor never reported the stall trigger, so it is still reading \
         and the tails below would drain with no back pressure — the fixture \
         would pass without measuring anything"
    );

    for (i, ke_str) in tail_keys.iter().enumerate() {
        let rc = unsafe {
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut ke, ke_str.as_ptr()), Z_OK);
            let mut bytes = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_buf(&mut bytes, tail.as_ptr(), tail.len()),
                Z_OK
            );
            let mut options: z_put_options_t = std::mem::zeroed();
            z_put_options_default(&mut options);
            options.congestion_control = CONGESTION_BLOCK;
            z_put(
                z_session_loan(&session),
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_bytes_move(&mut bytes),
                &options,
            )
        };
        assert_eq!(
            rc, Z_OK,
            "tail z_put {i} was rejected before the close, so the close is untested"
        );
    }

    // No sleep, no flush, no politeness: this is the C program that publishes
    // and closes.
    unsafe {
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }

    // The close has returned, so the drain (if any) has already run to
    // completion — `z_close` joins the driver thread. What remains is only the
    // acceptor's own read + reassembly of bytes already on the wire.
    // ONE bounded wait for the whole set, not one per size: `z_close` has
    // already returned, so no further byte can leave this host and a per-size
    // timeout would only multiply the same expired deadline.
    let arrived = || {
        delivered
            .lock()
            .unwrap()
            .get(&TAIL_BYTES)
            .map_or(0, Vec::len)
    };
    for _ in 0..150 {
        if arrived() >= TAIL_COUNT {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    done.store(true, Ordering::SeqCst);
    acceptor.join().expect("acceptor thread panicked");

    let arrived = arrived();
    assert_eq!(
        arrived,
        TAIL_COUNT,
        "z_put returned Z_OK for {TAIL_COUNT} tails and then z_close discarded \
         {} of them. The peer received the {CALIBRATION_BYTES}-byte \
         calibration but not every tail: the close let go of the session with \
         frames still queued.",
        TAIL_COUNT.saturating_sub(arrived)
    );

    // Arrival is not enough: a close that cut a chain short could leave a PREFIX
    // of it on the wire, and a fixture that only counted samples would call a
    // truncated reassembly a pass. A truncated chain is a sample of another
    // length, so it is not among these; each of these is checked byte for byte.
    let map = delivered.lock().unwrap();
    for (i, actual) in map[&TAIL_BYTES].iter().enumerate() {
        assert!(
            actual == &tail,
            "tail {i} arrived with {} bytes but they differ from what was \
             published — the drain flushed a partial chain",
            actual.len()
        );
    }
}

/// An idle `z_close` must return at once, not sit out a drain window.
///
/// This guards the ONE thing the delivery test above cannot see. Delivery is
/// insensitive to WHEN the drain ends — a close that drains its queue and then
/// lingers has still delivered everything — so only a latency assertion can
/// catch a drain that ends on a clock rather than on the work being done. The
/// assertion is an ABSOLUTE ceiling: a drain that ends on any clock at all fails
/// it.
///
/// The bound is the MINIMUM over several closes rather than any single one: a
/// loaded host can stretch one teardown, but a clock-terminated drain stretches
/// EVERY one, so the minimum separates the two without depending on the host
/// being quiet.
#[test]
fn an_idle_z_close_does_not_burn_the_whole_drain_window() {
    let _program = crate::programs::admit();
    const ROUNDS: usize = 5;

    let port = free_port();
    let listen = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let connect = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let done_acc = done.clone();

    let (started_tx, started_rx) = mpsc::channel::<()>();
    let acceptor = std::thread::spawn(move || unsafe {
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
        let _ = started_tx.send(());
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK,
            "acceptor z_open failed"
        );
        for _ in 0..3000 {
            if done_acc.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    });
    started_rx.recv().unwrap();

    let mut fastest = Duration::MAX;
    for round in 0..ROUNDS {
        let mut session: z_owned_session_t = unsafe { std::mem::zeroed() };
        let mut opened = false;
        for _ in 0..250 {
            unsafe {
                let mut cfg: z_owned_config_t = std::mem::zeroed();
                assert_eq!(z_config_default(&mut cfg), Z_OK);
                assert_eq!(
                    zp_config_insert(
                        z_config_loan_mut(&mut cfg),
                        Z_CONFIG_CONNECT_KEY,
                        connect.as_ptr()
                    ),
                    Z_OK
                );
                if z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
                    opened = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(opened, "dialer z_open never succeeded on round {round}");

        // Nothing was published, so there is nothing to flush and the drain has
        // no work to wait for.
        let started = std::time::Instant::now();
        unsafe {
            z_close(z_session_loan_mut(&mut session), std::ptr::null());
        }
        let elapsed = started.elapsed();
        unsafe {
            z_session_drop(z_session_move(&mut session));
        }
        fastest = fastest.min(elapsed);
    }

    done.store(true, Ordering::SeqCst);
    acceptor.join().expect("acceptor thread panicked");

    // ABSOLUTE, and deliberately not derived from any drain constant: the
    // property is "an idle close does no waiting at all", and a ceiling computed
    // from a timeout would silently relax if that timeout ever grew. 25 ms is
    // two orders of magnitude above an idle close's 0.1 ms and half of a 50 ms
    // drain window, so it separates them without a race.
    const IDLE_CLOSE_CEILING: Duration = Duration::from_millis(25);
    assert!(
        fastest < IDLE_CLOSE_CEILING,
        "the fastest of {ROUNDS} idle z_close calls took {fastest:?}, which is \
         not below {IDLE_CLOSE_CEILING:?} — the drain is ending on a clock \
         instead of when the queue is empty. A session with nothing pending has \
         nothing to drain, so its close should return at once."
    );
}

/// Small messages put in a burst and `z_close` on the next line: the frame the session still
/// holds open must reach the peer too.
///
/// The first test queues fragmented tails, which leave the session as they are put. A message
/// of a few bytes does not: the data plane stages it into the open frame of its priority, which
/// leaves when the link falls idle. A close that lets the session go before that frame left
/// drops it with the session: the puts of the last moments of a burst return `Z_OK` and never
/// arrive.
///
/// Many short sessions rather than one, because the loss is a race between the close and the
/// idle flush and one close wins it often. The payload is what must be TRUE of it: small
/// enough to share a frame with its neighbours, and of a length no other test here tells apart.
#[test]
fn a_burst_of_small_puts_before_z_close_is_not_left_in_the_open_frame() {
    let _program = crate::programs::admit();
    const ROUNDS: usize = 10;
    const BURST: usize = 2000;
    const BURST_BYTES: usize = 8;

    let port = free_port();
    let listen = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let connect = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();

    let delivered: Delivered = Arc::new(Mutex::new(HashMap::new()));
    let delivered_acc = delivered.clone();
    let sub_ready = Arc::new(AtomicBool::new(false));
    let sub_ready_acc = sub_ready.clone();
    let done = Arc::new(AtomicBool::new(false));
    let done_acc = done.clone();

    let (started_tx, started_rx) = mpsc::channel::<()>();
    let acceptor = std::thread::spawn(move || unsafe {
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
        let _ = started_tx.send(());
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK,
            "acceptor z_open failed"
        );

        let ctx = Box::into_raw(Box::new(Ctx {
            delivered: delivered_acc,
        })) as *mut c_void;
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), Some(on_drop), ctx),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"teardown/**".as_ptr()),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK,
            "acceptor z_declare_subscriber failed"
        );
        sub_ready_acc.store(true, Ordering::SeqCst);

        for _ in 0..3000 {
            if done_acc.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    });

    started_rx.recv().unwrap();

    let count_of = |len: usize| delivered.lock().unwrap().get(&len).map_or(0, Vec::len);
    let put = |session: &z_owned_session_t, key: &std::ffi::CStr, payload: &[u8]| unsafe {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut bytes = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut bytes, payload.as_ptr(), payload.len()),
            Z_OK
        );
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            wz_capi_pico::z_bytes_move(&mut bytes),
            std::ptr::null(),
        )
    };
    let calibration = payload_of(CALIBRATION_BYTES);
    let burst = payload_of(BURST_BYTES);

    for round in 0..ROUNDS {
        let mut session: z_owned_session_t = unsafe { std::mem::zeroed() };
        let mut opened = false;
        for _ in 0..250 {
            unsafe {
                let mut cfg: z_owned_config_t = std::mem::zeroed();
                assert_eq!(z_config_default(&mut cfg), Z_OK);
                assert_eq!(
                    zp_config_insert(
                        z_config_loan_mut(&mut cfg),
                        Z_CONFIG_CONNECT_KEY,
                        connect.as_ptr()
                    ),
                    Z_OK
                );
                if z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
                    opened = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(opened, "dialer z_open never succeeded on round {round}");
        for _ in 0..500 {
            if sub_ready.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            sub_ready.load(Ordering::SeqCst),
            "acceptor never declared its subscriber"
        );

        // The precondition, proved every round: this session's publish path reaches the
        // acceptor's closure, so a shortfall below is the close and not a subscription that had
        // not propagated yet.
        let before = count_of(CALIBRATION_BYTES);
        let mut calibrated = false;
        for _ in 0..150 {
            if count_of(CALIBRATION_BYTES) > before {
                calibrated = true;
                break;
            }
            assert_eq!(
                put(&session, c"teardown/calibration", &calibration),
                Z_OK,
                "calibration z_put returned an error"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            calibrated,
            "the calibration put never arrived on round {round}, so nothing below measures the close"
        );

        for i in 0..BURST {
            assert_eq!(
                put(&session, c"teardown/burst", &burst),
                Z_OK,
                "burst z_put {i} was rejected before the close, so the close is untested"
            );
        }
        // No sleep, no flush: the C program that publishes and closes.
        unsafe {
            z_close(z_session_loan_mut(&mut session), std::ptr::null());
            z_session_drop(z_session_move(&mut session));
        }
    }

    // ONE bounded wait for the whole set: every close has returned, so no further byte can
    // leave this host.
    for _ in 0..150 {
        if count_of(BURST_BYTES) >= ROUNDS * BURST {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    done.store(true, Ordering::SeqCst);
    acceptor.join().expect("acceptor thread panicked");

    let arrived = count_of(BURST_BYTES);
    assert_eq!(
        arrived,
        ROUNDS * BURST,
        "z_put returned Z_OK for {} small puts and z_close left {} of them in the session's open \
         frame. The frame a session still holds open when it closes must leave before the \
         session is let go.",
        ROUNDS * BURST,
        (ROUNDS * BURST).saturating_sub(arrived)
    );
}
