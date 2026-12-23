// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A subscriber's callback that blocks past the session's lease leaves the peers hearing the
//! session while it blocks, as upstream zenoh's does: zenoh's receive task calls the callbacks
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @ `transport.read_messages(batch, link,`)
//! while its transmit task sends a KeepAlive on each tick the link was silent in (same file @ `let
//! message: TransportMessage = KeepAlive.into();`), so a peer's lease of the session runs on
//! whatever its callbacks do. The session here sends its keep-alives beside its read
//! (`LeaseTask`); the control opens the same listener with them left to the read, zenoh-pico's
//! one executor, and its dialer loses the link while the callback blocks.
//!
//! What a session does once its callback returns is not judged here: upstream's own receive task
//! finds its lease of the peer expired then (same file @ `bail!("{link}: expired after {}
//! milliseconds"`), which a block past the lease always reaches.
//!
//! Each dialer is a second session of this engine on a thread of its own: it dials the listener,
//! publishes every 200 ms and is told when its link goes by a watch of its session's faces, so
//! it judges the listener's lease as any peer does. The callback states that it ran and how long
//! it blocked, and each dialer first lists the listener, so a pass cannot be a callback that never
//! blocked or a dialer that never held the link.
//!
//! A dialer that keeps its link is evidence only where the same dialer would have lost it: a
//! dialer that is not told its lease ran out, or is told past the block, keeps the link to a
//! silent listener too, and the judged run passes having judged nothing. So the judged run reads
//! the control's count first (`dialers_lost_to_silence`) and fails with it.
//!
//! The going of the link is told, not looked for: a dialer whose lease of the listener ran out
//! dials it again at once, and the listener takes the new link while its callbacks block, on the
//! thread of its read that serves its ports and owns no face (`wz-capi-coop`'s
//! `src/engine/owners.rs`), which no callback blocks. The dialer then lists no peer for the
//! length of one handshake, which a look every 200 ms does not meet.
//!
//! There is a dialer for each thread of the listener's read that reads faces (`READERS`), and
//! each thread's first callback blocks: a read of a team of threads steps a face lent to a blocked
//! thread on no other, and a thread left free reads the other faces and sends their keep-alives,
//! so the control silences the listener only once every thread that reads its faces is blocked.
//!
//! The dialers are sessions of this process, so where the faces go to the process's pool of
//! owners (`concurrent-reads`) the threads that read their links are the listener's too: with
//! every owner blocked, a dialer reads nothing and judges no lease, and the control finds no link
//! gone while the test above passes having judged nothing. So the runs go one at a time, and the
//! pool is named wider than the threads one run blocks, as a peer in a process of its own has a
//! receive runtime its listener's callbacks cannot hold.
//!
//! The width of that pool is fixed by the first start of a read in the process (`wz-capi-coop`'s
//! `OwnerPool::lay`), as upstream's receive runtime reads its count once, so each test runs in a
//! process of its own (`wz_host_test_support::child_test`) and names the width before its
//! listener opens: a test beside it in one process could have laid the pool narrower first.

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};

use super::*;
use crate::abi::{
    z_moved_bytes_t, z_moved_closure_sample_t, z_moved_session_t, z_moved_subscriber_t,
    z_owned_closure_sample_t, z_owned_subscriber_t, z_view_keyexpr_t,
};
use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use crate::zid::{
    z_closure_zid, z_id_t, z_info_peers_zid, z_moved_closure_zid_t, z_owned_closure_zid_t,
};

const KEY: &str = "wz/coop/blocking";

/// The lease the listener advertises, which its dialer judges it by.
const LEASE: Duration = Duration::from_secs(10);

/// Longer than the lease with room for the dialer's check to come round, so a listener that falls
/// silent while its callback blocks is caught before the callback returns.
const BLOCK: Duration = Duration::from_secs(13);

/// The threads of the listener's read that read faces, as zenoh-c's library runs its receive
/// tasks on two (`wz-capi-coop`'s `read-team`, which this library's cooperative engine runs),
/// each of which one dialer's sample blocks; a read of one thread is blocked by the first.
const READERS: usize = 2;

/// The variable that makes a run of this binary the child of one of the tests below, and which
/// runs it makes: [`CONTROL`] alone, or [`JUDGED`] after it.
const CHILD: &str = "WZ_BLOCKED_CALLBACK_RUN";
const CONTROL: &str = "control";
const JUDGED: &str = "judged";

/// What a child prints once its runs passed, which its parent reads: a child that ran no test
/// prints nothing.
const PASSED: &str = "blocked-callback runs passed";

/// The width a run names the process's pool: one owner past the threads it blocks.
#[cfg(feature = "concurrent-reads")]
const WIDTH: usize = READERS + 1;

/// Whether the build holds the owners a run names (`CONFIG_WZ_LIMIT_MOST_RECEIVE_OWNERS`). A
/// build of fewer refuses that width at the name rather than narrowing it, and a pool no wider
/// than the threads a run blocks leaves the dialers no owner, so no run of this file can be made
/// in it.
#[cfg(feature = "concurrent-reads")]
const RUNS: bool = wz_session_core::caps::MOST_RECEIVE_OWNERS >= WIDTH;

/// What a build that holds too few owners for a run states in its place: the width a run names is
/// refused, naming the owners the build holds, and the width named before is kept.
#[cfg(feature = "concurrent-reads")]
fn the_build_refuses_a_runs_width() {
    eprintln!(
        "blocked_callback: the build holds {} owners, fewer than the {WIDTH} a run names; \
         judging the refusal of that width, no run",
        wz_session_core::caps::MOST_RECEIVE_OWNERS
    );
    let before = wz_capi_coop::read_team_width();
    assert_eq!(
        wz_capi_coop::name_read_team(core::num::NonZeroUsize::new(WIDTH)),
        Err(wz_capi_coop::ReadTeamRefused {
            named: WIDTH,
            most: wz_session_core::caps::MOST_RECEIVE_OWNERS,
        }),
        "a width past the owners the build holds is refused: in this build the lease cannot be \
         judged, as every owner a pool may have is blocked, and the verdict is the refusal"
    );
    assert_eq!(
        wz_capi_coop::read_team_width(),
        before,
        "a refused width moves nothing"
    );
}

/// Where the faces go to the process's pool of owners, name it [`WIDTH`] wide, if it is not
/// already: the owner left takes the dialers' faces off the blocked ones (`wz-capi-coop`'s
/// `src/engine/owners.rs`), as it would any face whose read slot is free. A pool no count names
/// is two wide, and the run then blocks all of it. Asked before the listener opens: the first start
/// of a read lays the pool as wide as it is named then, and a width past the places laid is
/// refused.
fn leave_the_dialers_an_owner() {
    #[cfg(feature = "concurrent-reads")]
    if wz_capi_coop::read_team_width() <= READERS {
        wz_capi_coop::name_read_team(core::num::NonZeroUsize::new(WIDTH))
            .expect("the build holds the owners a run names (`RUNS`)");
    }
}

/// What the listener's callbacks state: whether one ran, how long the first blocked and when the
/// first of them returned.
#[derive(Default)]
struct Blocked {
    calls: AtomicUsize,
    entered: AtomicBool,
    blocked_ms: AtomicUsize,
    released: Mutex<Option<Instant>>,
}

/// The first [`READERS`] samples each block for [`BLOCK`]; every later one is counted.
unsafe extern "C" fn block_once(
    _sample: *const crate::abi::z_loaned_sample_t,
    context: *mut c_void,
) {
    // SAFETY: the context is a leaked `Blocked` of the test's.
    let blocked = unsafe { &*(context as *const Blocked) };
    let call = blocked.calls.fetch_add(1, Ordering::SeqCst);
    if call < READERS {
        let began = Instant::now();
        blocked.entered.store(true, Ordering::SeqCst);
        std::thread::sleep(BLOCK);
        if call == 0 {
            blocked
                .blocked_ms
                .store(began.elapsed().as_millis() as usize, Ordering::SeqCst);
        }
        blocked
            .released
            .lock()
            .unwrap()
            .get_or_insert_with(Instant::now);
    }
}

unsafe extern "C" fn count_peer(_id: *const z_id_t, context: *mut c_void) {
    // SAFETY: the context is the `AtomicUsize` of `peers`, live for the enumeration.
    unsafe { &*(context as *const AtomicUsize) }.fetch_add(1, Ordering::SeqCst);
}

/// How many peers `session` lists (`z_info_peers_zid`).
fn peers(session: &z_owned_session_t) -> usize {
    let peers = AtomicUsize::new(0);
    // SAFETY: the closure is a local handed on by move; the context outlives the enumeration.
    unsafe {
        let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
        z_closure_zid(
            &mut closure,
            Some(count_peer),
            None,
            (&peers as *const AtomicUsize).cast_mut().cast(),
        );
        let _ = z_info_peers_zid(
            z_session_loan(session),
            (&mut closure as *mut z_owned_closure_zid_t).cast::<z_moved_closure_zid_t>(),
        );
    }
    peers.load(Ordering::SeqCst)
}

/// A listener of `endpoint` whose keep-alives go where `lease` says, opened as `z_open` opens
/// one, with the lease it advertises stated, scouting nothing so that no other test's peer finds
/// it and holds a link to it.
fn listener(endpoint: &str, lease: Option<LeaseBesideRead>) -> z_owned_session_t {
    let batch = wz_session_core::limits::SessionLimits::defaults()
        .pico_unicast_batch_bytes()
        .to_string();
    let lease_ms = LEASE.as_millis().to_string();
    let cfg = stating(&[
        ("mode", "\"peer\""),
        ("listen/endpoints", endpoint),
        ("scouting/multicast/enabled", "false"),
        ("transport/link/tx/batch_size", batch.as_str()),
        ("transport/link/tx/lease", lease_ms.as_str()),
    ]);
    let session = open_keeping(cfg, NO_SHM_CLIENTS, lease).expect("the listener opens");
    z_owned_session_t::from_handle(Box::into_raw(Box::new(session)) as Handle)
}

/// A subscriber of [`KEY`] on `session` whose callback is [`block_once`].
fn subscribe_blocking(
    session: &z_owned_session_t,
    blocked: &'static Blocked,
) -> z_owned_subscriber_t {
    let key = CString::new(KEY).unwrap();
    // SAFETY: the view, the closure and the subscriber are locals handed on; the context is
    // 'static.
    unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        crate::sub::z_closure_sample(
            &mut closure,
            Some(block_once),
            None,
            (blocked as *const Blocked).cast_mut().cast(),
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            crate::sub::z_declare_subscriber(
                z_session_loan(session),
                &mut subscriber,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        subscriber
    }
}

/// The dialer: a client of `endpoint` that publishes on [`KEY`] every 200 ms until `stop`, once
/// it lists the listener (`ready`) and every other dialer does (`begin`), and writes when a face of
/// its session first goes (`ended`). A dialer that published sooner would block the thread of the
/// listener's read that another dialer's handshake waits for.
fn dialer(
    endpoint: String,
    ready: Arc<AtomicBool>,
    begin: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    ended: Arc<Mutex<Option<Instant>>>,
) {
    let key = CString::new(KEY).unwrap();
    // SAFETY: every handle is a local of this thread's, dropped by move once.
    unsafe {
        let (code, mut session) = open_stating(&[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", endpoint),
        ]);
        assert_eq!(code, Z_OK, "the dialer reaches the listener");
        let listed = Instant::now() + Duration::from_secs(10);
        while peers(&session) == 0 {
            assert!(
                Instant::now() < listed,
                "the dialer never listed the listener"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        // Watched before the dialer says it holds the link, so no going of it is untold.
        let engine = crate::session::session_handle(z_session_loan(&session))
            .expect("the dialer's session")
            .engine();
        let lost = ended.clone();
        let Ok(watch) = wz_capi_port::SessionApi::watch_faces(
            &*engine,
            FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                if kind == FaceEventKind::Down {
                    lost.lock().unwrap().get_or_insert_with(Instant::now);
                }
            })),
        ) else {
            panic!("the dialer's faces are watched");
        };
        ready.store(true, Ordering::SeqCst);
        while !begin.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        while !stop.load(Ordering::SeqCst) {
            let mut payload = payload_of(4);
            let _ = crate::put::z_put(
                z_session_loan(&session),
                z_view_keyexpr_loan(&view),
                (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        wz_capi_port::SessionApi::unwatch_faces(&*engine, watch);
        drop(engine);
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}

/// Whether `check` holds within `budget`.
fn within(budget: Duration, check: impl Fn() -> bool) -> bool {
    let end = Instant::now() + budget;
    while Instant::now() < end {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    check()
}

/// What one run saw: how long the first callback blocked, and how many dialers lost their link
/// before the first callback returned.
struct Run {
    blocked: Duration,
    ended_while_blocked: usize,
}

/// A listener whose keep-alives go where `lease` says, dialled by [`READERS`] dialers, each
/// thread of its read blocked for [`BLOCK`] by the first sample it takes.
fn run(lease: Option<LeaseBesideRead>) -> Run {
    leave_the_dialers_an_owner();
    let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
    let blocked: &'static Blocked = Box::leak(Box::default());
    let mut listening = listener(&endpoint, lease);
    let mut subscriber = subscribe_blocking(&listening, blocked);
    let begin = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let dialers: Vec<_> = (0..READERS)
        .map(|_| {
            let ready = Arc::new(AtomicBool::new(false));
            let ended = Arc::new(Mutex::new(None));
            let thread = {
                let (endpoint, ready, begin, stop, ended) = (
                    endpoint.clone(),
                    ready.clone(),
                    begin.clone(),
                    stop.clone(),
                    ended.clone(),
                );
                std::thread::spawn(move || dialer(endpoint, ready, begin, stop, ended))
            };
            (ready, ended, thread)
        })
        .collect();
    assert!(
        within(Duration::from_secs(20), || dialers
            .iter()
            .all(|(ready, _, _)| ready.load(Ordering::SeqCst))),
        "a dialer never held a link to the listener"
    );
    begin.store(true, Ordering::SeqCst);
    assert!(
        within(Duration::from_secs(20), || blocked
            .entered
            .load(Ordering::SeqCst)),
        "no sample reached the listener's subscriber, so no callback blocked"
    );
    assert!(
        within(BLOCK + Duration::from_secs(10), || blocked
            .released
            .lock()
            .unwrap()
            .is_some()),
        "the blocked callback never returned"
    );
    stop.store(true, Ordering::SeqCst);
    let ended: Vec<Option<Instant>> = dialers
        .into_iter()
        .map(|(_, ended, thread)| {
            thread.join().expect("the dialer's thread");
            ended
                .lock()
                .map(|ended| *ended)
                .expect("the dialer's record")
        })
        .collect();
    // SAFETY: the subscriber and the session were made above and are let go of once.
    unsafe {
        let _ = crate::sub::z_undeclare_subscriber(
            (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>(),
        );
        z_session_drop((&mut listening as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
    let released = blocked
        .released
        .lock()
        .unwrap()
        .expect("the callback returned");
    Run {
        blocked: Duration::from_millis(blocked.blocked_ms.load(Ordering::SeqCst) as u64),
        ended_while_blocked: ended
            .iter()
            .filter(|ended| ended.is_some_and(|ended| ended < released))
            .count(),
    }
}

/// How many dialers lose their link to the same listener with its keep-alives left to its read,
/// zenoh-pico's contract, while every thread that reads its faces is blocked: what a dialer of
/// this harness does with a listener that fell silent.
fn dialers_lost_to_silence() -> usize {
    eprintln!("blocked_callback: the build holds the owners a run names; judging the lease");
    let run = run(None);
    assert!(
        run.blocked >= LEASE + Duration::from_secs(2),
        "the callback blocked {:?}, too short for a lease to run out",
        run.blocked
    );
    run.ended_while_blocked
}

/// The runs of the test that named `runs`, in this process, which no other test started a read
/// in: the control, and where `runs` is [`JUDGED`] the judged run after it.
fn child_runs(runs: &str) {
    #[cfg(feature = "concurrent-reads")]
    if !RUNS {
        the_build_refuses_a_runs_width();
        std::println!("{PASSED}");
        return;
    }
    assert_eq!(
        dialers_lost_to_silence(),
        READERS,
        "CONTROL: a dialer kept its link to a listener that fell silent, so one kept to a \
         listener that did not says nothing"
    );
    if runs == JUDGED {
        let run = run(Some(LeaseBesideRead));
        assert!(
            run.blocked >= LEASE + Duration::from_secs(2),
            "the callback blocked {:?}, too short for a lease to run out",
            run.blocked
        );
        assert_eq!(
            run.ended_while_blocked, 0,
            "a dialer lost its link while the callbacks blocked"
        );
    }
    std::println!("{PASSED}");
}

/// The child of the tests below: the runs its variable names (`child_runs`), and nothing in a run
/// of the binary that set none.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test opens a session on the host's network, a free port and its \
              sockets, which the interpreter does not have"
)]
fn blocked_callback_child() {
    if let Some(runs) = std::env::var_os(CHILD) {
        child_runs(&runs.to_string_lossy());
    }
}

/// Run `runs` in a child run of this binary, a process of its own, and read that it passed.
fn in_a_process_of_its_own(runs: &str) {
    let ran = wz_host_test_support::child_test(
        "session::coop_engine::tests::blocked_callback::blocked_callback_child",
    )
    .env(CHILD, runs)
    .output()
    .expect("the child run starts");
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains(PASSED),
        "the child's {runs} runs passed: {said}{}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// zenoh-c's session: its keep-alives go beside its read, so every dialer keeps its link through
/// callbacks that block every thread of the read past the lease. CONTROL: the dialers lose their
/// link to the same listener with its keep-alives left to its read. Turned red by a session whose
/// keep-alives the read alone sends (`open_config` stating no `LeaseBesideRead`), a lease turn
/// that sends none, or dialers that would keep their link to a silent listener as well.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test runs this binary again as a child process, which the interpreter \
              cannot start"
)]
fn a_callback_that_blocks_past_the_lease_leaves_the_peers_hearing_the_session() {
    in_a_process_of_its_own(JUDGED);
}

/// The control: the same listener with its keep-alives left to its read, zenoh-pico's contract,
/// falls silent while every thread that reads its faces is blocked and each dialer's lease of it
/// runs out, which each dialer is told before the callbacks return. Turned red by a harness whose
/// blocks leave a thread that reads a face free, or by a dialer whose session holds the going of a
/// link its lease ended until the silent peer ends its stream (`SessionLinkActions::close_link`).
#[test]
#[cfg_attr(
    miri,
    ignore = "the test runs this binary again as a child process, which the interpreter \
              cannot start"
)]
fn a_callback_that_blocks_past_the_lease_silences_a_session_whose_read_keeps_it() {
    in_a_process_of_its_own(CONTROL);
}
