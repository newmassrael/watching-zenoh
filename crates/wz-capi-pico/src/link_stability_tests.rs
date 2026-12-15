// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! One listening peer held by two clients and by a peer that dials it, all four in one process over
//! TCP on the loopback, each session driven by the multi-threaded engine's own read task, while
//! every node writes large payloads under both congestion controls and the dialling nodes ask the
//! listener (and the listener the dialling peer) a get every few milliseconds.
//!
//! The library's diagnostics are taken by a logger of the test's own, installed in place of the
//! library's sink: every record of the link target, at debug level, with the time and the thread it
//! was written on, and every warning of any target. A link that ends while the load runs is a
//! record of the link target at warning level (the engine tells each link's end with its cause), and
//! a node whose receptions stop is a link lost without one: either fails the test at once, with
//! every link record, what each node sent and received and how many gets went unanswered.
//!
//! Run on Windows by default, where a stream's posted sends and receives meet the system's
//! completion ports; elsewhere it is ignored and runs with `--ignored`.

use std::ffi::{c_void, CString};
use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wz_host_test_support::free_port;
use wz_session_core::diag::{self, Level, Logger, Sink};

use crate::lent_query::{
    z_closure_query, z_closure_query_move, z_loaned_query_t, z_owned_closure_query_t,
    z_query_keyexpr,
};
use crate::lent_reply::{
    z_closure_reply, z_closure_reply_move, z_loaned_reply_t, z_owned_closure_reply_t,
};
use crate::qos::{Z_CONGESTION_CONTROL_BLOCK, Z_CONGESTION_CONTROL_DROP};
use crate::{
    z_bytes_copy_from_buf, z_bytes_get_reader, z_bytes_move, z_bytes_reader_read, z_close,
    z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_declare_publisher, z_declare_queryable, z_declare_subscriber, z_get, z_get_options_default,
    z_get_options_t, z_loaned_sample_t, z_open, z_owned_bytes_t, z_owned_closure_sample_t,
    z_owned_config_t, z_owned_publisher_t, z_owned_queryable_t, z_owned_session_t,
    z_owned_subscriber_t, z_publisher_drop, z_publisher_loan, z_publisher_move,
    z_publisher_options_default, z_publisher_options_t, z_publisher_put, z_query_reply,
    z_queryable_drop, z_queryable_move, z_reply_is_ok, z_sample_payload, z_session_drop,
    z_session_loan, z_session_loan_mut, z_session_move, z_subscriber_drop, z_subscriber_move,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};

/// How long the load runs when no link ends: past the half minute the loss was first seen at.
const RUN: Duration = Duration::from_secs(45);

/// How long the nodes have, once open, to hear the listener and be heard by it.
const WARM_UP: Duration = Duration::from_secs(10);

/// How long a node may go without a payload from another before it is read as cut off.
const STALL: Duration = Duration::from_secs(5);

/// How often the test reads the records and the counts.
const LOOK: Duration = Duration::from_millis(250);

/// The nodes, by index: the listener, its two clients and the peer that dials it.
const NAMES: [&str; 4] = ["listener", "client-1", "client-2", "dialling-peer"];
const LISTENER: usize = 0;
const DIALLING_PEER: usize = 3;
const NODES: usize = NAMES.len();

/// The two flows each node writes: under `Z_CONGESTION_CONTROL_DROP`, and under
/// `Z_CONGESTION_CONTROL_BLOCK`, whose payloads are numbered so a gap is seen.
const FLOWS: [&str; 2] = ["drop", "block"];
const DROP_FLOW: usize = 0;
const BLOCK_FLOW: usize = 1;

/// How many puts a writer makes before it pauses a millisecond.
const BURST: usize = 32;

/// How often a node that asks gets, and how long each get waits for its replies.
const ASK_EVERY: Duration = Duration::from_millis(5);
const ASK_TIMEOUT_MS: u64 = 10_000;

/// The bytes of the reply a queryable gives.
const REPLY_BYTES: usize = 1024;

/// The sizes the flows cycle through: below a batch, about one, and past it into fragments, up to
/// the most a session rejoins.
fn sizes() -> [usize; 5] {
    let batch = wz_session_core::caps::PICO_UNICAST_BATCH_BYTES;
    let rejoined = wz_session_core::caps::PICO_FRAG_MAX_BYTES;
    [
        64,
        batch / 3,
        batch.saturating_sub(64),
        batch.saturating_add(rejoined.saturating_sub(batch) / 2),
        rejoined.saturating_sub(96),
    ]
}

/// The test's own logger: every record of the link target and every warning, each with the time
/// since the test began and the thread that wrote it.
struct Kept {
    records: Mutex<Vec<String>>,
    /// A record of the link target at warning level or more serious was written: a link ended, or
    /// an endpoint came to no link.
    link_lost: AtomicBool,
}

static STARTED: OnceLock<Instant> = OnceLock::new();

fn since_start() -> Duration {
    STARTED.get_or_init(Instant::now).elapsed()
}

impl Sink for Kept {
    fn write(&self, level: Level, target: &str, args: fmt::Arguments<'_>) {
        let link = target == diag::LINK_TARGET;
        if !link && level > Level::Warn {
            return;
        }
        let thread = std::thread::current();
        let mut line = String::new();
        let _ = write!(
            line,
            "{:>9.3}s [{}] {level:?} {target}: {args}",
            since_start().as_secs_f64(),
            thread
                .name()
                .map_or_else(|| format!("{:?}", thread.id()), str::to_owned)
        );
        if let Ok(mut records) = self.records.lock() {
            records.push(line);
        }
        if link && level <= Level::Warn {
            self.link_lost.store(true, Ordering::SeqCst);
        }
    }

    fn flush(&self) {}
}

static LOGGER: Logger<Kept> = Logger::new(Kept {
    records: Mutex::new(Vec::new()),
    link_lost: AtomicBool::new(false),
});

/// What one node heard: the payloads of each node's flows, and the gaps in each node's numbered
/// flow.
#[derive(Default)]
struct Heard {
    payloads: [[AtomicU64; 2]; NODES],
    next: Mutex<[Option<u32>; NODES]>,
    gaps: AtomicU64,
    out_of_order: AtomicU64,
    unreadable: AtomicU64,
}

impl Heard {
    /// The payloads heard from every node but `me`.
    fn others_count(&self, me: usize) -> u64 {
        (0..NODES)
            .filter(|from| *from != me)
            .map(|from| {
                self.payloads[from]
                    .iter()
                    .map(|count| count.load(Ordering::Relaxed))
                    .sum::<u64>()
            })
            .sum()
    }
}

/// What one node wrote: the puts each flow made, those the library refused and the code of the
/// last refusal.
#[derive(Default)]
struct Wrote {
    put: [AtomicU64; 2],
    refused: [AtomicU64; 2],
    refused_with: [AtomicI8; 2],
}

/// The gets one node asked, by how they ended.
#[derive(Default)]
struct Asked {
    asked: AtomicU64,
    refused: AtomicU64,
    refused_with: AtomicI8,
    answered: AtomicU64,
    unanswered: AtomicU64,
    error_replies: AtomicU64,
}

/// A get's own count, handed to its closure and let go of by its drop.
struct OneGet {
    replies: AtomicUsize,
    asked: Arc<Asked>,
}

/// A session the test's threads share.
struct Shared(z_owned_session_t);

// SAFETY: the multi-threaded library's doors take a session from any thread of a program.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

/// A context pointer of a value the test keeps for the whole run.
fn context_of<T>(value: &'static T) -> *mut c_void {
    core::ptr::from_ref(value).cast_mut().cast()
}

/// A payload of `len` bytes, at least its head: its writer, its flow and its number.
fn payload(from: usize, flow: usize, number: u32, len: usize) -> z_owned_bytes_t {
    let mut bytes = vec![0x5a_u8; len.max(8)];
    bytes[0] = u8::try_from(from).expect("a node's index");
    bytes[1] = u8::try_from(flow).expect("a flow's index");
    bytes[2..6].copy_from_slice(&number.to_le_bytes());
    // SAFETY: a zeroed payload is the null one, which the constructor overwrites from a live
    // buffer of its length.
    unsafe {
        let mut owned: z_owned_bytes_t = core::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut owned, bytes.as_ptr(), bytes.len()),
            Z_OK
        );
        owned
    }
}

/// A subscriber's call: the payload counted under its writer and flow, a numbered one held to
/// the number that writer's flow is at.
unsafe extern "C" fn hear(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context is a node's `Heard`, kept for the whole run.
    let heard = unsafe { &*context.cast::<Heard>() };
    // SAFETY: the sample is the callback's own.
    let mut reader = unsafe { z_bytes_get_reader(z_sample_payload(sample)) };
    let mut head = [0u8; 6];
    // SAFETY: a reader of the sample's payload and a buffer of its length.
    let read = unsafe { z_bytes_reader_read(&mut reader, head.as_mut_ptr(), head.len()) };
    let (from, flow) = (usize::from(head[0]), usize::from(head[1]));
    if read != head.len() || from >= NODES || flow >= FLOWS.len() {
        heard.unreadable.fetch_add(1, Ordering::Relaxed);
        return;
    }
    heard.payloads[from][flow].fetch_add(1, Ordering::Relaxed);
    if flow != BLOCK_FLOW {
        return;
    }
    let number = u32::from_le_bytes([head[2], head[3], head[4], head[5]]);
    let Ok(mut next) = heard.next.lock() else {
        return;
    };
    match next[from] {
        Some(expected) if number > expected => {
            heard
                .gaps
                .fetch_add(u64::from(number - expected), Ordering::Relaxed);
        }
        Some(expected) if number < expected => {
            heard.out_of_order.fetch_add(1, Ordering::Relaxed);
            return;
        }
        _ => {}
    }
    next[from] = Some(number.wrapping_add(1));
}

/// A queryable's call: one reply of [`REPLY_BYTES`] on the query's own key.
unsafe extern "C" fn answer(query: *const z_loaned_query_t, _context: *mut c_void) {
    let mut reply = payload(0, 0, 0, REPLY_BYTES);
    // SAFETY: the query is the callback's own, and the reply is moved into the door.
    unsafe {
        let _ = z_query_reply(
            query,
            z_query_keyexpr(query),
            z_bytes_move(&mut reply),
            core::ptr::null(),
        );
    }
}

/// A get's call: one more reply.
unsafe extern "C" fn replied(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    // SAFETY: the context is the get's own `OneGet`, let go of by its drop alone.
    let get = unsafe { &*context.cast::<OneGet>() };
    get.replies.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the reply is the callback's own.
    if !unsafe { z_reply_is_ok(reply) } {
        get.asked.error_replies.fetch_add(1, Ordering::Relaxed);
    }
}

/// A get's drop, its end: answered when any reply came.
unsafe extern "C" fn get_ended(context: *mut c_void) {
    // SAFETY: the box `ask` made for this get, let go of here once.
    let get = unsafe { Box::from_raw(context.cast::<OneGet>()) };
    if get.replies.load(Ordering::Relaxed) > 0 {
        get.asked.answered.fetch_add(1, Ordering::Relaxed);
    } else {
        get.asked.unanswered.fetch_add(1, Ordering::Relaxed);
    }
}

/// A key expression view of `text`, which outlives it.
unsafe fn view(text: &CString) -> z_view_keyexpr_t {
    let mut key: z_view_keyexpr_t = core::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut key, text.as_ptr()), Z_OK);
    key
}

/// A session of `mode` that listens on `127.0.0.1:{port}`, or dials it.
unsafe fn open(mode: &CString, listens: bool, port: u16) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = core::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_MODE_KEY,
            mode.as_ptr()
        ),
        Z_OK
    );
    let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).expect("no NUL");
    let key = if listens {
        Z_CONFIG_LISTEN_KEY
    } else {
        Z_CONFIG_CONNECT_KEY
    };
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = core::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), core::ptr::null()),
        Z_OK,
        "the session opens"
    );
    session
}

/// The load's threads, the word that stops them and the count of those that ended.
struct Load {
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicUsize>,
    threads: Vec<JoinHandle<()>>,
}

impl Load {
    /// Run `body` on a thread of its own named `name`, until the load is stopped.
    fn spawn(&mut self, name: String, body: impl FnOnce(&AtomicBool) + Send + 'static) {
        let (stop, ended) = (self.stop.clone(), self.ended.clone());
        let thread = std::thread::Builder::new()
            .name(name)
            .spawn(move || {
                body(&stop);
                ended.fetch_add(1, Ordering::SeqCst);
            })
            .expect("a load thread");
        self.threads.push(thread);
    }
}

/// A writer of `node`'s `flow` on `session` until the load stops.
fn write_flow(
    session: &'static Shared,
    node: usize,
    flow: usize,
    wrote: &'static Wrote,
) -> impl FnOnce(&AtomicBool) + Send {
    move |stop| {
        let key =
            CString::new(format!("wz/stab/data/{}/{}", NAMES[node], FLOWS[flow])).expect("no NUL");
        let sizes = sizes();
        // SAFETY: every pointer is to a live value of this frame or to the session the test keeps
        // open past this thread.
        unsafe {
            let ke = view(&key);
            let mut options: z_publisher_options_t = core::mem::zeroed();
            z_publisher_options_default(&mut options);
            options.congestion_control = if flow == DROP_FLOW {
                Z_CONGESTION_CONTROL_DROP
            } else {
                Z_CONGESTION_CONTROL_BLOCK
            };
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&session.0),
                    &mut publisher,
                    z_view_keyexpr_loan(&ke),
                    &options,
                ),
                Z_OK
            );
            let mut number: u32 = 0;
            while !stop.load(Ordering::Relaxed) {
                for _ in 0..BURST {
                    let len = sizes[number as usize % sizes.len()];
                    let mut bytes = payload(node, flow, number, len);
                    let put = z_publisher_put(
                        z_publisher_loan(&publisher),
                        z_bytes_move(&mut bytes),
                        core::ptr::null(),
                    );
                    if put == Z_OK {
                        wrote.put[flow].fetch_add(1, Ordering::Relaxed);
                    } else {
                        wrote.refused[flow].fetch_add(1, Ordering::Relaxed);
                        wrote.refused_with[flow].store(put, Ordering::Relaxed);
                    }
                    // A refused put's number is used again, so the readers count no gap for it.
                    if put == Z_OK || flow == DROP_FLOW {
                        number = number.wrapping_add(1);
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            z_publisher_drop(z_publisher_move(&mut publisher));
        }
    }
}

/// An asker of the queryable of `of` from `session` until the load stops.
fn ask(
    session: &'static Shared,
    of: &'static str,
    asked: Arc<Asked>,
) -> impl FnOnce(&AtomicBool) + Send {
    move |stop| {
        let key = CString::new(format!("wz/stab/ask/{of}")).expect("no NUL");
        while !stop.load(Ordering::Relaxed) {
            let context = Box::into_raw(Box::new(OneGet {
                replies: AtomicUsize::new(0),
                asked: asked.clone(),
            }));
            // SAFETY: the closure owns `context` from here: its drop lets it go, a refused get's
            // too. The key and the session outlive the call.
            unsafe {
                let ke = view(&key);
                let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_reply(&mut closure, Some(replied), Some(get_ended), context.cast()),
                    Z_OK
                );
                let mut options: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut options);
                options.timeout_ms = ASK_TIMEOUT_MS;
                asked.asked.fetch_add(1, Ordering::Relaxed);
                let get = z_get(
                    z_session_loan(&session.0),
                    z_view_keyexpr_loan(&ke),
                    c"".as_ptr(),
                    z_closure_reply_move(&mut closure),
                    &mut options,
                );
                if get != Z_OK {
                    asked.refused.fetch_add(1, Ordering::Relaxed);
                    asked.refused_with.store(get, Ordering::Relaxed);
                }
            }
            std::thread::sleep(ASK_EVERY);
        }
    }
}

/// What the run read: each node's puts and what it heard of each other node, the gets, and every
/// record the test's logger kept, in the order they were written.
fn report(
    why: &str,
    heard: &[&'static Heard; NODES],
    wrote: &[&'static Wrote; NODES],
    asked: &[(usize, &'static str, Arc<Asked>)],
) -> String {
    let mut out = format!("{why} at {:.3}s\n", since_start().as_secs_f64());
    for (node, name) in NAMES.iter().enumerate() {
        let _ = writeln!(
            out,
            "{name}: put drop {} (refused {}, last {}), put block {} (refused {}, last {})",
            wrote[node].put[DROP_FLOW].load(Ordering::Relaxed),
            wrote[node].refused[DROP_FLOW].load(Ordering::Relaxed),
            wrote[node].refused_with[DROP_FLOW].load(Ordering::Relaxed),
            wrote[node].put[BLOCK_FLOW].load(Ordering::Relaxed),
            wrote[node].refused[BLOCK_FLOW].load(Ordering::Relaxed),
            wrote[node].refused_with[BLOCK_FLOW].load(Ordering::Relaxed),
        );
        for (from, source) in NAMES.iter().enumerate() {
            if from != node {
                let _ = writeln!(
                    out,
                    "  heard from {source}: drop {}, block {}",
                    heard[node].payloads[from][DROP_FLOW].load(Ordering::Relaxed),
                    heard[node].payloads[from][BLOCK_FLOW].load(Ordering::Relaxed),
                );
            }
        }
        let _ = writeln!(
            out,
            "  numbered gaps {}, out of order {}, unreadable {}",
            heard[node].gaps.load(Ordering::Relaxed),
            heard[node].out_of_order.load(Ordering::Relaxed),
            heard[node].unreadable.load(Ordering::Relaxed),
        );
    }
    for (node, of, asked) in asked {
        let _ = writeln!(
            out,
            "{} asked {of}: {} gets, refused {} (last {}), answered {}, unanswered {}, \
             error replies {}",
            NAMES[*node],
            asked.asked.load(Ordering::Relaxed),
            asked.refused.load(Ordering::Relaxed),
            asked.refused_with.load(Ordering::Relaxed),
            asked.answered.load(Ordering::Relaxed),
            asked.unanswered.load(Ordering::Relaxed),
            asked.error_replies.load(Ordering::Relaxed),
        );
    }
    out.push_str("records of the link target and warnings, in order:\n");
    if let Ok(records) = LOGGER.sink().records.lock() {
        for line in records.iter() {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Stop the load and fail with what the run read. The load's threads and the sessions are left as
/// they are: a thread may be held in a put on the lost link, and the records already say what a
/// close would.
fn fail(
    why: &str,
    load: &Load,
    heard: &[&'static Heard; NODES],
    wrote: &[&'static Wrote; NODES],
    asked: &[(usize, &'static str, Arc<Asked>)],
) -> ! {
    load.stop.store(true, Ordering::SeqCst);
    panic!("{}", report(why, heard, wrote, asked));
}

/// The listener holds its two clients and the peer that dials it for the whole run while every
/// node writes large payloads under both congestion controls and gets are asked both ways: no
/// record of the link target at warning level is written and no node stops hearing the others.
/// Turned red by a link of the listener's that ends under the load (a socket closed or failed
/// while its session still holds it, a lease that expires behind a full send), which the records
/// of the stream's closes and failures name by handle and thread.
#[test]
#[cfg_attr(
    not(windows),
    ignore = "the load a Windows host lost a link under; run with --ignored"
)]
fn a_listener_holds_its_clients_and_its_dialling_peer_under_load() {
    since_start();
    assert!(
        diag::install(&LOGGER).is_ok(),
        "the test's logger is the process's"
    );
    diag::set_level(Some(Level::Debug));

    let port = free_port();
    let (peer, client) = (c"peer".to_owned(), c"client".to_owned());
    // SAFETY: each session is opened once, the listener first, and kept for the whole run; its
    // threads end before it closes, or the test fails with them still running.
    let owned: [*mut Shared; NODES] = unsafe {
        let listener = Box::into_raw(Box::new(Shared(open(&peer, true, port))));
        [
            listener,
            Box::into_raw(Box::new(Shared(open(&client, false, port)))),
            Box::into_raw(Box::new(Shared(open(&client, false, port)))),
            Box::into_raw(Box::new(Shared(open(&peer, false, port)))),
        ]
    };
    // SAFETY: the sessions are never let go of while the load's threads read them.
    let sessions: [&'static Shared; NODES] = owned.map(|session| unsafe { &*session });
    let heard: [&'static Heard; NODES] =
        core::array::from_fn(|_| &*Box::leak(Box::<Heard>::default()));
    let wrote: [&'static Wrote; NODES] =
        core::array::from_fn(|_| &*Box::leak(Box::<Wrote>::default()));

    let everything = c"wz/stab/data/**".to_owned();
    let mut subscribers: Vec<z_owned_subscriber_t> = Vec::new();
    let mut queryables: Vec<z_owned_queryable_t> = Vec::new();
    // SAFETY: every pointer is to a live value of this frame or a node's count kept for the run.
    unsafe {
        let ke = view(&everything);
        for (node, session) in sessions.iter().enumerate() {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(hear), None, context_of(heard[node])),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session.0),
                    &mut subscriber,
                    z_view_keyexpr_loan(&ke),
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            subscribers.push(subscriber);
        }
        for node in [LISTENER, DIALLING_PEER] {
            let key = CString::new(format!("wz/stab/ask/{}", NAMES[node])).expect("no NUL");
            let ke = view(&key);
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(answer), None, core::ptr::null_mut()),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&sessions[node].0),
                    &mut queryable,
                    z_view_keyexpr_loan(&ke),
                    z_closure_query_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            queryables.push(queryable);
        }
    }

    let mut load = Load {
        stop: Arc::new(AtomicBool::new(false)),
        ended: Arc::new(AtomicUsize::new(0)),
        threads: Vec::new(),
    };
    for (node, session) in sessions.iter().enumerate() {
        for (flow, name) in FLOWS.iter().enumerate() {
            load.spawn(
                format!("{}-{name}", NAMES[node]),
                write_flow(session, node, flow, wrote[node]),
            );
        }
    }
    let asked: Vec<(usize, &'static str, Arc<Asked>)> = [
        (1, NAMES[LISTENER]),
        (2, NAMES[LISTENER]),
        (DIALLING_PEER, NAMES[LISTENER]),
        (LISTENER, NAMES[DIALLING_PEER]),
    ]
    .into_iter()
    .map(|(node, of)| (node, of, Arc::new(Asked::default())))
    .collect();
    for (node, of, counts) in &asked {
        load.spawn(
            format!("{}-asks", NAMES[*node]),
            ask(sessions[*node], of, counts.clone()),
        );
    }

    let failed = |why: &str, load: &Load| fail(why, load, &heard, &wrote, &asked);

    let began = Instant::now();
    // Each node hears the listener and the listener hears each node before the run is timed.
    let connected = |node: usize| -> bool {
        let any = |from: usize| {
            heard[node].payloads[from]
                .iter()
                .any(|count| count.load(Ordering::Relaxed) > 0)
        };
        if node == LISTENER {
            (1..NODES).all(any)
        } else {
            any(LISTENER)
        }
    };
    while !(0..NODES).all(connected) {
        if LOGGER.sink().link_lost.load(Ordering::SeqCst) {
            failed("a link ended before every node was heard", &load);
        }
        if began.elapsed() > WARM_UP {
            failed("the nodes were not all heard within the warm-up", &load);
        }
        std::thread::sleep(LOOK);
    }

    let mut last: [(u64, Instant); NODES] =
        core::array::from_fn(|node| (heard[node].others_count(node), Instant::now()));
    let run_began = Instant::now();
    while run_began.elapsed() < RUN {
        std::thread::sleep(LOOK);
        if LOGGER.sink().link_lost.load(Ordering::SeqCst) {
            failed("a link ended while the load ran", &load);
        }
        for (node, (count, at)) in last.iter_mut().enumerate() {
            let now = heard[node].others_count(node);
            if now > *count {
                *count = now;
                *at = Instant::now();
            } else if at.elapsed() > STALL {
                failed(
                    &format!("{} heard nothing for {STALL:?}", NAMES[node]),
                    &load,
                );
            }
        }
    }

    load.stop.store(true, Ordering::SeqCst);
    let until = Instant::now() + Duration::from_secs(20);
    while load.ended.load(Ordering::SeqCst) < load.threads.len() {
        if Instant::now() > until {
            failed("a load thread did not end once told to", &load);
        }
        std::thread::sleep(LOOK);
    }
    for thread in load.threads.drain(..) {
        thread.join().expect("a load thread");
    }
    // What a run that held its links carried, shown with the run's output.
    std::println!(
        "{}",
        report("the run held every link", &heard, &wrote, &asked)
    );
    // SAFETY: every load thread ended, so nothing reads a session any more; each entity and
    // session is let go of once, and a session's block with it.
    unsafe {
        for subscriber in &mut subscribers {
            z_subscriber_drop(z_subscriber_move(subscriber));
        }
        for queryable in &mut queryables {
            z_queryable_drop(z_queryable_move(queryable));
        }
        for session in owned.into_iter().rev() {
            let mut session = Box::from_raw(session);
            z_close(z_session_loan_mut(&mut session.0), core::ptr::null());
            z_session_drop(z_session_move(&mut session.0));
        }
    }
}
