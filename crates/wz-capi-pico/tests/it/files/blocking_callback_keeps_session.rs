// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A subscriber callback that blocks for longer than the session lease must not
//! cost the C application its session.
//!
//! ## What this pins
//!
//! A pico program's callbacks run on the thread that reads its session's links:
//! the read task, here as in zenoh-pico. A callback that blocks therefore stops
//! that thread, and with it whatever the session would have done on it. zenoh-pico
//! keeps its lease on a task of its own, so its peer still hears from it while a
//! callback blocks; a measured run of stock pico `z_pub` into a subscriber whose
//! callback slept 15 s and 35 s showed the session standing on the pico library.
//!
//! The far end is a second session of this library on threads of its own: it
//! dials the listener, publishes every 200 ms and keeps running while the
//! listener's callback is blocked, so it reads the listener's lease the way any
//! peer does. The listener advertises a 10 s lease, the callback blocks for
//! longer than that, and the dialer must still hold its link afterwards, and the
//! listener must still deliver a sample that arrives after the block.
//!
//! ## What keeps it non-vacuous
//!
//! The callback proves it entered and proves how long it blocked, and the block
//! is asserted to exceed the lease. Without those two a pass could be a callback
//! that never ran, or one that returned before a lease could have expired. The
//! dialer's link is read by the peers it lists (`z_info_peers_zid`), and its
//! first reading must be the listener, or a later count of none would measure
//! nothing.

#![cfg(all(feature = "peer", feature = "multi-thread"))]

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_pico::zid::{z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber, z_loaned_sample_t,
    z_open, z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t, z_owned_subscriber_t,
    z_put, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_subscriber_move,
    z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_runtime_tokio_test_support::free_port;

const KEYEXPR: &std::ffi::CStr = c"wz/blocking/data";

/// The session lease this library advertises in its OPEN.
const LEASE: Duration = Duration::from_secs(10);

/// Longer than the lease with room to spare, so a listener that falls silent
/// while its callback blocks is caught by the dialer's lease check before the
/// callback returns.
const LONG_BLOCK: Duration = Duration::from_secs(13);

/// The control: well inside the lease, so a failure here is the harness's and
/// not the lease's.
const SHORT_BLOCK: Duration = Duration::from_secs(2);

struct Ctx {
    block: Duration,
    received: Arc<AtomicUsize>,
    entered: Arc<AtomicBool>,
    released: Arc<AtomicBool>,
    blocked_for_ms: Arc<AtomicUsize>,
    released_at: Arc<std::sync::Mutex<Option<Instant>>>,
}

/// What one run observed.
struct Run {
    released_in_time: bool,
    blocked_for: Duration,
    /// When the dialer lost its link against when the callback returned: negative is during the
    /// block (the listener fell silent and the dialer's lease of it expired), positive is after
    /// it (the listener closed the link on resuming), `None` is that it did not end.
    ended_ms_after_release: Option<i128>,
    ended_while_blocked: bool,
    delivered_after: bool,
    ended_after_release: bool,
    received_at_release: usize,
    received_now: usize,
}

/// The first sample blocks for the context's `block`; every later one counts.
///
/// # Safety
/// `ctx` is the `Ctx` this test leaked into the closure.
unsafe extern "C" fn on_sample_block_once(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const Ctx);
    let first = ctx.received.fetch_add(1, Ordering::SeqCst) == 0;
    if first {
        let began = Instant::now();
        ctx.entered.store(true, Ordering::SeqCst);
        std::thread::sleep(ctx.block);
        ctx.blocked_for_ms
            .store(began.elapsed().as_millis() as usize, Ordering::SeqCst);
        *ctx.released_at.lock().unwrap() = Some(Instant::now());
        ctx.released.store(true, Ordering::SeqCst);
    }
}

unsafe extern "C" fn count_peer(_id: *const z_id_t, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// How many peers `session` lists (`z_info_peers_zid`).
unsafe fn peers(session: &z_owned_session_t) -> usize {
    let peers = AtomicUsize::new(0);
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
    peers.load(Ordering::SeqCst)
}

/// A session opened with `endpoint` under `key`, or `None` when the open fails.
unsafe fn open_with(key: u8, endpoint: &std::ffi::CStr) -> Option<z_owned_session_t> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    (z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK).then_some(session)
}

/// The dialer: a session that dials the listener, publishes a sample every 200 ms until told to
/// stop, and records when the listener stops being among its peers, which is what an expired
/// lease or a closed link ends in.
fn dialer(
    endpoint: CString,
    ready: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    ended_at: Arc<std::sync::Mutex<Option<Instant>>>,
) {
    // SAFETY: each call is handed what the C API asks of it, and the session is closed and
    // dropped once, below.
    unsafe {
        let mut session = None;
        for _ in 0..250 {
            session = open_with(Z_CONFIG_CONNECT_KEY, &endpoint);
            if session.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut session = session.expect("the dialer never opened");
        let mut known = false;
        for _ in 0..250 {
            if peers(&session) > 0 {
                known = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            known,
            "the dialer never listed the listener among its peers"
        );
        ready.store(true, Ordering::SeqCst);
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, KEYEXPR.as_ptr()), Z_OK);
        while !stop.load(Ordering::SeqCst) {
            let mut bytes = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_str(&mut bytes, c"blocking-callback".as_ptr()),
                Z_OK
            );
            let _ = z_put(
                z_session_loan(&session),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut bytes),
                std::ptr::null(),
            );
            if peers(&session) == 0 {
                let mut ended = ended_at.lock().unwrap();
                if ended.is_none() {
                    *ended = Some(Instant::now());
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
}

fn wait_for<F: Fn() -> bool>(cond: F, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn run_with_block(block: Duration) -> Run {
    let port = free_port();
    let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let received = Arc::new(AtomicUsize::new(0));
    let entered = Arc::new(AtomicBool::new(false));
    let released = Arc::new(AtomicBool::new(false));
    let blocked_for_ms = Arc::new(AtomicUsize::new(0));
    let released_at = Arc::new(std::sync::Mutex::new(None));
    let ended_at = Arc::new(std::sync::Mutex::new(None));
    let ctx = Box::into_raw(Box::new(Ctx {
        block,
        received: received.clone(),
        entered: entered.clone(),
        released: released.clone(),
        blocked_for_ms: blocked_for_ms.clone(),
        released_at: released_at.clone(),
    }));

    // SAFETY: each call is handed what the C API asks of it; the session and its subscriber
    // are let go of once, below, after the dialer has stopped.
    let (mut session, mut sub) = unsafe {
        let session =
            open_with(Z_CONFIG_LISTEN_KEY, &endpoint).expect("the listener's z_open failed");
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample_block_once),
                None,
                ctx as *mut c_void
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, KEYEXPR.as_ptr()), Z_OK);
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&session),
                &mut sub,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        (session, sub)
    };

    let ready = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let peer = {
        let (ready, stop, ended_at) = (ready.clone(), stop.clone(), ended_at.clone());
        std::thread::spawn(move || dialer(endpoint, ready, stop, ended_at))
    };
    assert!(
        wait_for(|| ready.load(Ordering::SeqCst), Duration::from_secs(10)),
        "the dialer never held a link to the listener"
    );

    // PRECONDITION: the callback ran and is now blocked.
    assert!(
        wait_for(|| entered.load(Ordering::SeqCst), Duration::from_secs(10)),
        "no sample ever reached the C subscriber, so there was no callback to block"
    );

    // THE GATE, part one: ride out the whole block and the lease with it.
    let released_in_time = wait_for(
        || released.load(Ordering::SeqCst),
        block + Duration::from_secs(10),
    );
    let received_at_release = received.load(Ordering::SeqCst);

    // THE GATE, part two: a sample that arrives after the release is delivered.
    let delivered_after = wait_for(
        || received.load(Ordering::SeqCst) > received_at_release + 3,
        Duration::from_secs(10),
    );
    let ended_after_release = ended_at.lock().unwrap().is_some();

    stop.store(true, Ordering::SeqCst);
    peer.join().expect("the dialer's thread panicked");
    // SAFETY: the subscriber and the session were made above and are let go of once.
    unsafe {
        z_undeclare_subscriber(z_subscriber_move(&mut sub));
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
        drop(Box::from_raw(ctx));
    }

    // WHEN the dialer lost its link, against when the callback returned. Reading a flag right
    // after the release cannot tell a link that died of the listener's silence during the
    // block from one the listener closed in the moment it resumed.
    let released_instant = *released_at.lock().unwrap();
    let ended_instant = *ended_at.lock().unwrap();
    let ended_ms_after_release = match (ended_instant, released_instant) {
        (Some(ended), Some(released)) if ended >= released => {
            Some(ended.duration_since(released).as_millis() as i128)
        }
        (Some(ended), Some(released)) => {
            Some(-(released.duration_since(ended).as_millis() as i128))
        }
        _ => None,
    };
    let ended_while_blocked = ended_ms_after_release.is_some_and(|ms| ms < 0);

    Run {
        released_in_time,
        blocked_for: Duration::from_millis(blocked_for_ms.load(Ordering::SeqCst) as u64),
        ended_ms_after_release,
        ended_while_blocked,
        delivered_after,
        ended_after_release,
        received_at_release,
        received_now: received.load(Ordering::SeqCst),
    }
}

/// The control. A callback that blocks for well under the lease must leave the
/// session standing and delivering; if this fails the harness is wrong, and the
/// long-block verdict below means nothing.
#[test]
fn a_callback_that_blocks_briefly_keeps_the_session_and_its_delivery() {
    let _program = crate::programs::admit();
    let run = run_with_block(SHORT_BLOCK);
    assert!(run.released_in_time, "the blocked callback never returned");
    assert!(!run.ended_while_blocked, "the dialer lost its link");
    assert!(
        run.delivered_after && !run.ended_after_release,
        "no delivery after the callback returned (at release {}, now {})",
        run.received_at_release,
        run.received_now
    );
}

#[test]
fn a_callback_that_blocks_past_the_lease_keeps_the_session_and_its_delivery() {
    let _program = crate::programs::admit();
    assert!(
        LONG_BLOCK > LEASE + Duration::from_secs(2),
        "the block must outlast the lease or the test proves nothing"
    );
    // A race the read loop could lose in some runs passes a single run on a build that has it.
    // `WZ_BLOCKING_REPEAT` runs the case that many times in one process (default 1), which is
    // how a change to the read loop is checked against it; the hosted lanes run it once.
    let repeats = std::env::var("WZ_BLOCKING_REPEAT")
        .ok()
        .and_then(|text| text.parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(1);
    for attempt in 1..=repeats {
        long_block_run(attempt, repeats);
    }
}

fn long_block_run(attempt: usize, repeats: usize) {
    let run = run_with_block(LONG_BLOCK);
    eprintln!(
        "long block {attempt}/{repeats}: ended_ms_after_release {:?}",
        run.ended_ms_after_release
    );
    assert!(run.released_in_time, "the blocked callback never returned");
    assert!(
        run.blocked_for >= LEASE,
        "the callback blocked for less than the lease, so a listener that fell silent \
         could not have been caught"
    );
    assert!(
        !run.ended_while_blocked,
        "the dialer lost its link {:?} ms after the callback returned (negative: during \
         the block, the listener fell silent and the dialer's lease of it expired)",
        run.ended_ms_after_release
    );
    assert!(
        run.delivered_after && !run.ended_after_release,
        "the session did not keep delivering after the callback returned: the link ended {:?} \
         ms after the release (positive: the listener closed it on resuming, judging a peer \
         silent whose frames were waiting unread), received at release {}, now {}",
        run.ended_ms_after_release,
        run.received_at_release,
        run.received_now
    );
}
