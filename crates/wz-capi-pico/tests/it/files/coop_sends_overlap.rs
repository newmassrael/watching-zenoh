// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sends of one session that overlap on its faces: a listening peer and [`DIALLERS`] peers that
//! dial it over the loopback, each of the sessions shared by [`PUTTERS`] threads that put, by key
//! and through publishers, with congestion control that blocks and that drops, and by a thread
//! that gets, for [`RUN`]; every other dialler opens as a client, and a put's payload is mostly a
//! few bytes and now and then a batch's or more. On the listener every put fans out to every
//! dialler's face while a get holds every face and a query's reply holds the face it came by; on a
//! dialler the puts and the gets share its one face. With `shared-key-ids`, as the host library is built, a publisher's
//! first put with no plan asks every face how it names the key under the take that decides the
//! put, which holds no face's place and so may find one another thread holds. A panic of any
//! thread ends the process across the C boundary. The run must show, besides finishing:
//!
//! - every put that blocks rather than drops reaches the peer once, in the order its thread made
//!   them;
//! - every get ends by its Final, within [`READ_OUT`] of the threads' last put, which is before
//!   its timeout whenever it was asked, and each session's gets are answered;
//! - every reply a queryable's callback made reaches its get, and a reply the callback was refused
//!   is the one that did not: the replies the gets were handed are the replies made, exactly, and
//!   the callbacks were handed the replies made and refused;
//! - no call stops for good: a run in which no thread makes a call for [`STALL`] fails with what
//!   each was doing;
//! - the listener reads each of its links in its turn: no dialler goes unheard for longer than
//!   [`LINK_SILENCE`] while the threads put, and no put that blocks waits as long as
//!   [`WAIT_BEFORE_CLOSE`], the wait that ends its link.
//!
//! ```text
//! cargo test -p wz-capi-pico --features object-pool,shared-key-ids --test it files::coop_sends_overlap::
//! ```
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "os-host",
    feature = "peer",
    feature = "multi-thread",
    feature = "query",
    feature = "queryable"
))]

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_move, z_bytes_to_slice, z_close, z_closure_query,
    z_closure_query_move, z_closure_reply, z_closure_reply_move, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_congestion_control_t, z_declare_publisher, z_declare_queryable, z_declare_subscriber, z_get,
    z_get_options_default, z_get_options_t, z_loaned_bytes_t, z_loaned_query_t, z_loaned_reply_t,
    z_loaned_sample_t, z_open, z_owned_bytes_t, z_owned_config_t, z_owned_publisher_t,
    z_owned_queryable_t, z_owned_session_t, z_owned_slice_t, z_owned_subscriber_t,
    z_publisher_loan, z_publisher_move, z_publisher_options_default, z_publisher_options_t,
    z_publisher_put, z_put, z_put_options_default, z_put_options_t, z_query_consolidation_none,
    z_query_keyexpr, z_query_reply, z_queryable_move, z_queryable_options_default,
    z_queryable_options_t, z_reply_is_ok, z_sample_payload, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan,
    z_slice_move, z_subscriber_move, z_undeclare_publisher, z_undeclare_queryable,
    z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// The peers that dial the listener: with the listener, the sessions one program holds at once in
/// the build's default (`HELD_SESSIONS`), since the run is one program of the executable and holds
/// one program's share of the process pools (`crate::programs`); a session past that share opens
/// only while another test leaves its own unused, and is refused as out of memory otherwise.
const DIALLERS: usize = 3;

/// The sessions of the run: the listener, at index 0, and the diallers.
const NODES: usize = DIALLERS + 1;

/// The threads of each session that put.
const PUTTERS: usize = 2;

/// The outbound slots, and the receive buffers, the links of a session share: fewer than the
/// listener's links.
const POOLED: usize = 2;

/// The threads of each session: its putters, then its getter.
const THREADS_PER_NODE: usize = PUTTERS + 1;

/// How long the threads call.
const RUN: Duration = Duration::from_secs(10);

/// How long past the threads' last put a get may still be pending: what the sessions take to read
/// out what their streams hold then, at their own pace. A get waits its turn in two streams, its
/// Request behind the puts its session sent before it and its Final behind the puts its peer sent
/// before that. Windows bounds what a stream holds, and how soon one read again says so; elsewhere
/// the run states it ([`STREAM_BUFFER`]). So the subscribers are slow only while the threads put
/// ([`slow_now`]) and the gets are held to the end of the run, not to a time of their own: what a
/// stream holds then weighs what a read with nothing slow takes to cross it.
const READ_OUT: Duration = Duration::from_secs(20);

/// When every get has ended, counted from the threads' start.
const GETS_ENDED_BY: Duration = RUN.saturating_add(READ_OUT);

/// The timeout of each get; one that is not answered ends at it. The whole of [`GETS_ENDED_BY`],
/// so a get that ends at its timeout ends past it at whatever moment of the run it was asked.
const GET_TIMEOUT: Duration = GETS_ENDED_BY;

/// How long a get is waited for to end, or a peer for what was sent to it.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);

/// How long the run may go with no thread making a call before it is a stop and not a wait.
const STALL: Duration = Duration::from_secs(30);

/// pico's congestion controls: a put dropped where its link has no room, and one that waits for
/// room.
const CONGESTION_DROP: z_congestion_control_t = 0;
const CONGESTION_BLOCK: z_congestion_control_t = 1;

/// The largest payload a put carries: past one batch of the default build (2,048 bytes) and
/// below its largest message (4,096).
const LARGEST_PAYLOAD: usize = 3000;

/// Every this many samples a subscriber is handed while the threads put, it holds the read of
/// its session for [`SLOW_FOR`].
const SLOW_EVERY: u64 = 64;
const SLOW_FOR: Duration = Duration::from_millis(20);

/// The longest a listener may go without a sample from one dialler while the threads put: each
/// of its links is read in its turn whatever the others hold, so one is never left unread for
/// longer than a few of the subscriber's slow stretches ([`SLOW_FOR`]).
const LINK_SILENCE: Duration = Duration::from_secs(1);

/// How long a put that blocks waits for room before its session closes the link, the config's
/// default (`transport/link/tx/queue/congestion_control/block/wait_before_close`).
const WAIT_BEFORE_CLOSE: Duration =
    Duration::from_micros(wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US);

/// The bytes each end of the run's streams buffers, where the host's kernel would choose it and
/// grow it to megabytes: at a slow subscriber's pace ([`SLOW_EVERY`]
/// samples a [`SLOW_FOR`], which the listener's links share) a stream so deep holds many seconds
/// of reading, and how long a put waits for room is then as much the kernel's doing, which says
/// when some of it was read, as the session's. Both buffers of this size hold less reading than
/// [`WAIT_BEFORE_CLOSE`] at that pace, so a put that waits it out is the session's doing.
#[cfg(unix)]
const STREAM_BUFFER: i32 = 64 * 1024;

/// The sizes of the run's payloads, the same on every run.
const SEED: u64 = 0x5EED_B10C_0004;

/// The keys of the run. Synthetic.
const EVERY_PUT: &CStr = c"overlap/put/**";
const EVERY_ASK: &CStr = c"overlap/ask/**";

/// The calls a putter makes, in turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Call {
    PutBlock = 1,
    PutDrop = 2,
    PublisherBlock = 3,
    PublisherDrop = 4,
}

const PUTS: [Call; 4] = [
    Call::PutBlock,
    Call::PutDrop,
    Call::PublisherBlock,
    Call::PublisherDrop,
];

/// What a getter's beat reads while it waits for a get.
const DOING_GET: u8 = 5;

/// Write every panic's backtrace before the process ends: a panic of the library ends it across
/// the C boundary, and the backtrace names the send that failed.
fn report_panics() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            eprintln!("{}", std::backtrace::Backtrace::force_capture());
            previous(info);
        }));
    });
}

/// What one thread is doing, read by the watch of the run.
#[derive(Default)]
struct Beat {
    /// Each call's start and end.
    steps: AtomicU64,
    /// The call under way, `0` between calls.
    doing: AtomicU8,
}

impl Beat {
    fn start(&self, doing: u8) {
        self.doing.store(doing, Ordering::SeqCst);
        self.steps.fetch_add(1, Ordering::SeqCst);
    }

    fn end(&self) {
        self.doing.store(0, Ordering::SeqCst);
        self.steps.fetch_add(1, Ordering::SeqCst);
    }
}

/// A put that blocks, as a subscriber heard it: the session and the thread that made it, and its
/// place in that thread's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Put {
    node: usize,
    putter: usize,
    seq: u64,
}

/// The puts that block a session's subscriber was handed, in the order it was handed them.
#[derive(Default)]
struct Heard {
    puts: Mutex<Vec<Put>>,
    /// Every sample the subscriber was handed, of either congestion control.
    samples: AtomicU64,
    /// When the threads began to put, once they have.
    began: OnceLock<Instant>,
    /// By the session a sample came from: when the last one was heard (milliseconds since the
    /// threads began, `0` for none yet), and the longest stretch of the run with none heard
    /// after one was ([`Heard::silent`]).
    last_from_ms: [AtomicU64; NODES],
    longest_silence_ms: [AtomicU64; NODES],
}

impl Heard {
    /// The sequence of the puts of `putter` of `node` this subscriber heard, in order.
    fn of(&self, node: usize, putter: usize) -> Vec<u64> {
        self.puts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|put| put.node == node && put.putter == putter)
            .map(|put| put.seq)
            .collect()
    }

    /// Count the stretch from `last` to `until` (milliseconds since the threads began) in which
    /// no sample of `from` was heard, as far as it lies in the run: one that ends past the run's
    /// end, or is still open there, is a silence of the run up to that end, where a stretch
    /// counted only once it closed within the run would leave a link unread for the rest of the
    /// run uncounted.
    fn silent(&self, from: usize, last: u64, until: u64) {
        let until = until.min(u64::try_from(RUN.as_millis()).unwrap_or(u64::MAX));
        if last != 0 && until > last {
            self.longest_silence_ms[from].fetch_max(until - last, Ordering::SeqCst);
        }
    }

    /// When this subscriber last heard each session, milliseconds since the threads began (`0`
    /// for none yet).
    fn last_heard(&self) -> Vec<u64> {
        self.last_from_ms
            .iter()
            .map(|ms| ms.load(Ordering::SeqCst))
            .collect()
    }
}

/// The bytes of `payload`; none for a payload that cannot be read. Asserts nothing, so a callback
/// may call it.
unsafe fn bytes_of(payload: *const z_loaned_bytes_t) -> Vec<u8> {
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if payload.is_null() || z_bytes_to_slice(payload, &mut slice) != Z_OK {
        return Vec::new();
    }
    let loaned = z_slice_loan(&slice);
    let data = z_slice_data(loaned);
    let out = if data.is_null() {
        Vec::new()
    } else {
        std::slice::from_raw_parts(data, z_slice_len(loaned)).to_vec()
    };
    z_slice_drop(z_slice_move(&mut slice));
    out
}

/// A put's payload of `size` bytes at least: `node:putter:b:seq:` for one that blocks,
/// `node:putter:d:seq:` for one that drops, filled up to `size`.
fn payload(node: usize, putter: usize, block: bool, seq: u64, size: usize) -> Vec<u8> {
    let kind = if block { 'b' } else { 'd' };
    let mut bytes = format!("{node}:{putter}:{kind}:{seq}:").into_bytes();
    if bytes.len() < size {
        bytes.resize(size, b'.');
    }
    bytes
}

/// SplitMix64: the same sizes for the same seed on every run, whatever the threads' interleaving.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A payload's size: mostly a few bytes, now and then one past the default build's batch
    /// (2,048 bytes), which is sent in fragments there and fills a link's room in a few puts
    /// wherever the batch is larger.
    fn payload_size(&mut self) -> usize {
        match self.next_u64() % 64 {
            0 => LARGEST_PAYLOAD,
            1..=7 => 1024,
            8..=23 => 256,
            24..=39 => 64,
            _ => 16,
        }
    }
}

/// The put that blocks `payload` names; `None` for one that drops or is not a put of the run.
fn blocking_put(payload: &[u8]) -> Option<Put> {
    let text = std::str::from_utf8(payload).ok()?;
    let mut fields = text.split(':');
    let node = fields.next()?.parse().ok()?;
    let putter = fields.next()?.parse().ok()?;
    if fields.next()? != "b" {
        return None;
    }
    let seq = fields.next()?.parse().ok()?;
    Some(Put { node, putter, seq })
}

/// The session a payload of the run names as its sender; `None` for one that names none.
fn sender(payload: &[u8]) -> Option<usize> {
    std::str::from_utf8(payload)
        .ok()?
        .split(':')
        .next()?
        .parse()
        .ok()
        .filter(|node| *node < NODES)
}

unsafe extern "C" fn heard_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let heard = &*(context as *const Heard);
    let bytes = bytes_of(z_sample_payload(sample));
    if let (Some(from), Some(began)) = (sender(&bytes), heard.began.get()) {
        // Never 0, which stands for none heard yet.
        let now = u64::try_from(began.elapsed().as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let last = heard.last_from_ms[from].swap(now, Ordering::SeqCst);
        heard.silent(from, last, now);
    }
    if let Some(put) = blocking_put(&bytes) {
        if let Ok(mut puts) = heard.puts.lock() {
            puts.push(put);
        }
    }
    // Now and then the subscriber takes its time, as a program's does, so the read of its session
    // falls behind its peers' puts, their streams fill and their sends wait for room.
    let nth = heard.samples.fetch_add(1, Ordering::Relaxed);
    if nth % SLOW_EVERY == SLOW_EVERY - 1 && slow_now(heard.began.get()) {
        std::thread::sleep(SLOW_FOR);
    }
}

/// Whether a subscriber takes its time over a sample now: while the threads put, which began at
/// `began`, and never before or after. What the streams hold when the threads stop is then read
/// out at the sessions' own pace, so a get asked during the run is held to the run's end
/// ([`READ_OUT`]) and not to a slow subscriber's pace over whatever the host's kernel let the
/// streams hold.
fn slow_now(began: Option<&Instant>) -> bool {
    began.is_some_and(|began| began.elapsed() < RUN)
}

unsafe extern "C" fn heard_drop(context: *mut c_void) {
    drop(Arc::from_raw(context as *const Heard));
}

/// The replies a session's queryable made: each answered `Z_OK`, and each refused, which the
/// session's reader made with no room on the query's link and did not wait for.
#[derive(Default)]
struct Answered {
    made: AtomicU64,
    refused: AtomicU64,
}

/// Every get is answered with one reply on the key it asked, counted as made or refused.
unsafe extern "C" fn answer(query: *const z_loaned_query_t, context: *mut c_void) {
    let answered = &*(context as *const Answered);
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_buf(&mut bytes, b"a".as_ptr(), 1), Z_OK);
    let rc = z_query_reply(
        query,
        z_query_keyexpr(query),
        z_bytes_move(&mut bytes),
        std::ptr::null(),
    );
    if rc == Z_OK {
        answered.made.fetch_add(1, Ordering::SeqCst);
    } else {
        answered.refused.fetch_add(1, Ordering::SeqCst);
    }
}

unsafe extern "C" fn answered_drop(context: *mut c_void) {
    drop(Arc::from_raw(context as *const Answered));
}

unsafe fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(
        z_view_keyexpr_from_str(&mut ke, key.as_ptr()),
        Z_OK,
        "{key:?}"
    );
    ke
}

/// The key `putter` of `node` puts on.
fn put_key(node: usize, putter: usize) -> CString {
    CString::new(format!("overlap/put/n{node}/p{putter}")).unwrap()
}

unsafe fn open(endpoint_key: u8, endpoint: &str, mode: &CStr) -> z_owned_session_t {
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
    // A publisher for each congestion control of each putter; every session's get may be owed
    // its answer at once. The listener's links share fewer receive buffers than they are, as the
    // host library's profile states them, and each encodes into a ring of its own, so a send on
    // one face fills that face's ring and none of the others'.
    let limits = CString::new(format!(
        "MAX_PUBLISHERS={publishers},MAX_PENDING_FINALS={NODES},MAX_PENDING_REPLIES={NODES},\
         RX_POOL_BUFFERS={POOLED}",
        publishers = 2 * PUTTERS
    ))
    .unwrap();
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            ZEXT_CONFIG_LIMITS_KEY,
            limits.as_ptr()
        ),
        Z_OK,
        "the build holds the limits {limits:?}"
    );
    let endpoint = CString::new(endpoint).unwrap();
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), endpoint_key, endpoint.as_ptr()),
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

/// One session of the run and what it declared.
struct Node {
    session: z_owned_session_t,
    /// Each putter's publishers: the one that blocks, then the one that drops.
    publishers: Vec<[z_owned_publisher_t; 2]>,
    subscriber: z_owned_subscriber_t,
    queryable: z_owned_queryable_t,
    heard: Arc<Heard>,
    answered: Arc<Answered>,
}

// SAFETY: the ABI's handles may be used from any thread at once in a multi-threaded build, as
// zenoh-pico's are; each is let go of once, after every thread of the run has ended.
unsafe impl Send for Node {}
// SAFETY: as `Send`.
unsafe impl Sync for Node {}

unsafe fn publisher(
    session: &z_owned_session_t,
    key: &CStr,
    congestion: z_congestion_control_t,
) -> z_owned_publisher_t {
    let ke = view(key);
    let mut opts: z_publisher_options_t = std::mem::zeroed();
    z_publisher_options_default(&mut opts);
    opts.congestion_control = congestion;
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    assert_eq!(
        z_declare_publisher(
            z_session_loan(session),
            &mut publisher,
            z_view_keyexpr_loan(&ke),
            &opts,
        ),
        Z_OK,
        "the publisher on {key:?}"
    );
    publisher
}

/// The session at index `node`, which listens on `port` of the loopback (the first) or dials it,
/// with its subscriber of every put, its queryable of every get and its putters' publishers.
unsafe fn node(node: usize, port: u16) -> Node {
    let endpoint = format!("tcp/127.0.0.1:{port}");
    let key = if node == 0 {
        Z_CONFIG_LISTEN_KEY
    } else {
        Z_CONFIG_CONNECT_KEY
    };
    // Every other dialler is a client, so the listener's faces are of both modes.
    let mode = if node % 2 == 1 { c"client" } else { c"peer" };
    let session = open(key, &endpoint, mode);
    let heard = Arc::new(Heard::default());
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(heard_sample),
            Some(heard_drop),
            Arc::into_raw(Arc::clone(&heard)) as *mut c_void,
        ),
        Z_OK
    );
    let ke = view(EVERY_PUT);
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
    let answered = Arc::new(Answered::default());
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(answer),
            Some(answered_drop),
            Arc::into_raw(Arc::clone(&answered)) as *mut c_void,
        ),
        Z_OK
    );
    let ask = CString::new(format!("overlap/ask/n{node}")).unwrap();
    let ke = view(&ask);
    let mut opts: z_queryable_options_t = std::mem::zeroed();
    z_queryable_options_default(&mut opts);
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    assert_eq!(
        z_declare_queryable(
            z_session_loan(&session),
            &mut queryable,
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            &opts,
        ),
        Z_OK
    );
    let publishers = (0..PUTTERS)
        .map(|putter| {
            let key = put_key(node, putter);
            [
                publisher(&session, &key, CONGESTION_BLOCK),
                publisher(&session, &key, CONGESTION_DROP),
            ]
        })
        .collect();
    Node {
        session,
        publishers,
        subscriber,
        queryable,
        heard,
        answered,
    }
}

/// A put of `payload` by its key `key`.
unsafe fn put(
    session: &z_owned_session_t,
    key: &CStr,
    congestion: z_congestion_control_t,
    payload: &[u8],
) -> ZResult {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut bytes, payload.as_ptr(), payload.len()),
        Z_OK
    );
    let ke = view(key);
    let mut opts: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut opts);
    opts.congestion_control = congestion;
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut bytes),
        &opts,
    )
}

/// A put of `payload` through `publisher`.
unsafe fn publish(publisher: &z_owned_publisher_t, payload: &[u8]) -> ZResult {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut bytes, payload.as_ptr(), payload.len()),
        Z_OK
    );
    z_publisher_put(
        z_publisher_loan(publisher),
        z_bytes_move(&mut bytes),
        std::ptr::null(),
    )
}

/// The answers to one get, and whether it has ended: its closure's drop is the library's word
/// that it has.
#[derive(Default)]
struct Replies {
    answers: AtomicUsize,
    ended: AtomicBool,
}

unsafe extern "C" fn reply_heard(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let replies = &*(context as *const Replies);
    if z_reply_is_ok(reply) {
        replies.answers.fetch_add(1, Ordering::SeqCst);
    }
}

unsafe extern "C" fn replies_end(context: *mut c_void) {
    let replies = Arc::from_raw(context as *const Replies);
    replies.ended.store(true, Ordering::SeqCst);
}

/// What one get came to: the answers it was handed and when it ended, counted from the threads'
/// start.
struct Got {
    answers: usize,
    ended: Duration,
}

/// A get of every session's queryable: how many answered and when it ended, counted from `since`,
/// once it ended within [`ANSWER_WITHIN`]; `None` for a get still pending then.
unsafe fn get(session: &z_owned_session_t, since: Instant) -> Option<Got> {
    let replies = Arc::new(Replies::default());
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(reply_heard),
            Some(replies_end),
            Arc::into_raw(Arc::clone(&replies)) as *mut c_void,
        ),
        Z_OK
    );
    let ke = view(EVERY_ASK);
    let mut opts: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut opts);
    // Every queryable answers on the key the get asked, so the default consolidation, the latest
    // reply of each key, would hand the get one reply of all those made for it; the run counts
    // each reply made against the replies the gets were handed.
    opts.consolidation = z_query_consolidation_none();
    opts.timeout_ms = u64::try_from(GET_TIMEOUT.as_millis()).unwrap_or(u64::MAX);
    assert_eq!(
        z_get(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
            z_closure_reply_move(&mut closure),
            &mut opts,
        ),
        Z_OK,
        "the get is sent"
    );
    let deadline = Instant::now() + ANSWER_WITHIN;
    while Instant::now() < deadline {
        if replies.ended.load(Ordering::SeqCst) {
            return Some(Got {
                answers: replies.answers.load(Ordering::SeqCst),
                ended: since.elapsed(),
            });
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

/// What the threads share.
struct Run {
    nodes: Vec<Node>,
    /// Each node's threads' beats, its putters' then its getter's, node after node.
    beats: Vec<Beat>,
    /// The threads that have ended, by return or by panic.
    ended: AtomicUsize,
    started: Instant,
}

/// Counts a thread's end however it ends, its unwinding included.
struct Ended<'a>(&'a AtomicUsize);

impl Drop for Ended<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// What one putter came to: how many puts that block it made, each answered `Z_OK`, and the
/// longest one of them took.
struct Putted {
    blocked: u64,
    longest: Duration,
}

/// What `putter` of `node` came to.
fn putter(run: &Run, node: usize, putter: usize) -> Putted {
    let _ended = Ended(&run.ended);
    let beat = &run.beats[node * THREADS_PER_NODE + putter];
    let at = &run.nodes[node];
    let key = put_key(node, putter);
    let mut sizes = Rng(SEED ^ ((node * PUTTERS + putter) as u64));
    let (mut blocked, mut dropped) = (0u64, 0u64);
    let mut longest = Duration::ZERO;
    for call in PUTS.iter().copied().cycle() {
        if run.started.elapsed() >= RUN {
            break;
        }
        beat.start(call as u8);
        let block = matches!(call, Call::PutBlock | Call::PublisherBlock);
        let seq = if block { blocked } else { dropped };
        let sent = payload(node, putter, block, seq, sizes.payload_size());
        let called = Instant::now();
        // SAFETY: the session and its publishers are open until every thread has ended.
        let rc = unsafe {
            match call {
                Call::PutBlock => put(&at.session, &key, CONGESTION_BLOCK, &sent),
                Call::PutDrop => put(&at.session, &key, CONGESTION_DROP, &sent),
                Call::PublisherBlock => publish(&at.publishers[putter][0], &sent),
                Call::PublisherDrop => publish(&at.publishers[putter][1], &sent),
            }
        };
        if block {
            let took = called.elapsed();
            longest = longest.max(took);
            // Its peers' side of the wait, beside its own: a peer that last heard this session
            // when the put began to wait did not read its link since, and one that heard it
            // through the wait read a link that still took nothing.
            assert_eq!(
                rc,
                Z_OK,
                "node {node} putter {putter}: the put {blocked} that blocks ({call:?}), answered after {took:?}, {:?} into the run; when each node last heard this one, ms into the run (0 for never): {:?}",
                run.started.elapsed(),
                run.nodes
                    .iter()
                    .map(|peer| peer.heard.last_from_ms[node].load(Ordering::SeqCst))
                    .collect::<Vec<u64>>()
            );
            blocked += 1;
        } else {
            // A put that drops may be refused where its link has no room; no peer counts it.
            dropped += 1;
        }
        beat.end();
    }
    Putted { blocked, longest }
}

/// What `node`'s getter came to: the answers its gets were handed, how many it made, those still
/// pending at [`GETS_ENDED_BY`], which no Final of the queries they asked ended in time, and how
/// long past the threads' last put the last of them ended.
#[derive(Debug)]
struct Gets {
    answers: usize,
    made: usize,
    outlived: usize,
    longest_tail: Duration,
}

/// `node`'s gets for the run, each one waited for to end.
fn getter(run: &Run, node: usize) -> Gets {
    let _ended = Ended(&run.ended);
    let beat = &run.beats[node * THREADS_PER_NODE + PUTTERS];
    let mut gets = Gets {
        answers: 0,
        made: 0,
        outlived: 0,
        longest_tail: Duration::ZERO,
    };
    while run.started.elapsed() < RUN {
        beat.start(DOING_GET);
        // SAFETY: the session is open until every thread has ended.
        let got = unsafe { get(&run.nodes[node].session, run.started) };
        let Some(got) = got else {
            panic!(
                "node {node}: the get {} ends within {ANSWER_WITHIN:?}",
                gets.made
            );
        };
        gets.answers += got.answers;
        gets.made += 1;
        if got.ended >= GETS_ENDED_BY {
            gets.outlived += 1;
        }
        gets.longest_tail = gets.longest_tail.max(got.ended.saturating_sub(RUN));
        beat.end();
    }
    gets
}

/// Wait while the threads run; a run in which none makes a call for [`STALL`] fails with what
/// each was doing.
fn watch(run: &Run) {
    let steps = || -> u64 {
        run.beats
            .iter()
            .map(|beat| beat.steps.load(Ordering::SeqCst))
            .sum()
    };
    let mut seen = steps();
    let mut moved = Instant::now();
    while run.ended.load(Ordering::SeqCst) < run.beats.len() {
        std::thread::sleep(Duration::from_millis(20));
        let now = steps();
        if now != seen {
            seen = now;
            moved = Instant::now();
            continue;
        }
        let doing: Vec<u8> = run
            .beats
            .iter()
            .map(|beat| beat.doing.load(Ordering::SeqCst))
            .collect();
        assert!(
            moved.elapsed() < STALL,
            "no thread made a call for {STALL:?}; the call each was in, node after node, its putters then its getter (0 between calls): {doing:?}"
        );
    }
}

/// Put from `from`, the session at index `from_index`, until `to` hears it: each then knows the
/// other's subscriber. The probe is numbered as a putter no thread of the run is.
unsafe fn converge(from: &Node, from_index: usize, to: &Node) {
    let deadline = Instant::now() + ANSWER_WITHIN;
    let key = put_key(from_index, 0);
    let mut seq = 0;
    while to.heard.of(from_index, PUTTERS).is_empty() {
        assert!(
            Instant::now() < deadline,
            "node {from_index} never reached its peer's subscriber"
        );
        assert_eq!(
            put(
                &from.session,
                &key,
                CONGESTION_BLOCK,
                &payload(from_index, PUTTERS, true, seq, 0)
            ),
            Z_OK
        );
        seq += 1;
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn sends_that_overlap_on_a_sessions_faces_each_reach_their_peer() {
    let _program = crate::programs::admit();
    report_panics();
    let port = free_port();
    // SAFETY: every handle is made here and let go of once at the end, after every thread ended.
    let nodes: Vec<Node> = (0..NODES).map(|at| unsafe { node(at, port) }).collect();
    // Both ends of each dialler's connection.
    #[cfg(unix)]
    assert!(
        wz_host_test_support::socket_buffers::hold_sockets_of(port, STREAM_BUFFER) >= 2 * DIALLERS,
        "the run states what each of its streams holds"
    );
    // The listener hears every dialler, and every dialler hears the listener.
    let pairs: Vec<(usize, usize)> = (1..NODES)
        .map(|dialler| (dialler, 0))
        .chain((1..NODES).map(|dialler| (0, dialler)))
        .collect();
    for &(from, to) in &pairs {
        // SAFETY: both sessions are open.
        unsafe { converge(&nodes[from], from, &nodes[to]) };
    }

    let run = Arc::new(Run {
        nodes,
        beats: (0..NODES * THREADS_PER_NODE)
            .map(|_| Beat::default())
            .collect(),
        ended: AtomicUsize::new(0),
        started: Instant::now(),
    });
    for node in &run.nodes {
        let _ = node.heard.began.set(run.started);
    }
    let mut putters = Vec::new();
    let mut getters = Vec::new();
    for node in 0..NODES {
        for at in 0..PUTTERS {
            let run = Arc::clone(&run);
            let thread = std::thread::Builder::new()
                .name(format!("overlap-n{node}-put{at}"))
                .spawn(move || putter(&run, node, at))
                .expect("a putter's thread");
            putters.push((node, at, thread));
        }
        let run = Arc::clone(&run);
        let thread = std::thread::Builder::new()
            .name(format!("overlap-n{node}-get"))
            .spawn(move || getter(&run, node))
            .expect("a getter's thread");
        getters.push(thread);
    }
    watch(&run);
    // Every putter is joined before any panic of one is raised again, so the measures below are
    // printed whatever the outcome: a host's log of the run is its measure.
    let joined: Vec<_> = putters
        .into_iter()
        .map(|(node, at, thread)| (node, at, thread.join()))
        .collect();
    // What each session went without from each of its senders, and how long each put that
    // blocks waited. A sender not heard since some moment of the run was not heard up to its end.
    let run_end_ms = u64::try_from(RUN.as_millis()).unwrap_or(u64::MAX);
    let last_heard: Vec<Vec<u64>> = run
        .nodes
        .iter()
        .map(|node| node.heard.last_heard())
        .collect();
    for (node, lasts) in run.nodes.iter().zip(&last_heard) {
        for (from, &last) in lasts.iter().enumerate() {
            node.heard.silent(from, last, run_end_ms);
        }
    }
    eprintln!(
        "when each node last heard each sender, ms into the run (0 for never): {last_heard:?}"
    );
    let silences: Vec<Vec<u64>> = run
        .nodes
        .iter()
        .map(|node| {
            node.heard
                .longest_silence_ms
                .iter()
                .map(|ms| ms.load(Ordering::SeqCst))
                .collect()
        })
        .collect();
    eprintln!("each node's longest silence of each sender while the threads put, ms: {silences:?}");
    let mut blocked = [[0u64; PUTTERS]; NODES];
    let mut longest = [[Duration::ZERO; PUTTERS]; NODES];
    let mut panicked = None;
    for (node, at, outcome) in joined {
        match outcome {
            Ok(putted) => {
                blocked[node][at] = putted.blocked;
                longest[node][at] = putted.longest;
            }
            Err(panic) => panicked = panicked.or(Some(panic)),
        }
    }
    eprintln!("each node's putters' longest put that blocks: {longest:?}");
    if let Some(panic) = panicked {
        std::panic::resume_unwind(panic);
    }
    // Every link of the listener is read in its turn: no dialler goes unheard for long while the
    // diallers put, whatever the listener's other links hold.
    for (dialler, &silence) in silences[0].iter().enumerate().skip(1) {
        assert!(
            Duration::from_millis(silence) <= LINK_SILENCE,
            "the listener hears dialler {dialler} within {LINK_SILENCE:?} while it puts; each node's longest silence of each sender, ms: {silences:?}"
        );
    }
    // A put that blocks finds room before its wait ends the link.
    for (node, putters) in longest.iter().enumerate() {
        for (at, &took) in putters.iter().enumerate() {
            assert!(
                took < WAIT_BEFORE_CLOSE,
                "node {node} putter {at}: a put that blocks finds room within {WAIT_BEFORE_CLOSE:?}; each node's putters' longest: {longest:?}"
            );
        }
    }
    let mut received = 0u64;
    let mut gets = Vec::new();
    for thread in getters {
        let got = match thread.join() {
            Ok(got) => got,
            Err(panic) => std::panic::resume_unwind(panic),
        };
        received += u64::try_from(got.answers).unwrap_or(u64::MAX);
        gets.push(got);
    }
    // Every get ended by its Final, after every reply its queries' callbacks made: the gets were
    // handed each reply made, and none of those refused.
    let made: u64 = run
        .nodes
        .iter()
        .map(|node| node.answered.made.load(Ordering::SeqCst))
        .sum();
    let refused: u64 = run
        .nodes
        .iter()
        .map(|node| node.answered.refused.load(Ordering::SeqCst))
        .sum();
    eprintln!("replies made {made}, refused {refused}, handed to the gets {received}");
    eprintln!("each node's gets: {gets:?}");
    for (node, got) in gets.iter().enumerate() {
        assert!(got.answers > 0, "node {node}: its gets are answered");
        assert_eq!(
            got.outlived, 0,
            "node {node}: every get ends by its Finals within {READ_OUT:?} of the threads' last put, not by its timeout ({GET_TIMEOUT:?})"
        );
    }
    assert_eq!(
        received, made,
        "the gets are handed every reply the callbacks made ({refused} refused)"
    );

    let deadline = Instant::now() + ANSWER_WITHIN;
    for &(from, to) in &pairs {
        for (at, &made) in blocked[from].iter().enumerate() {
            let made: Vec<u64> = (0..made).collect();
            let heard = &run.nodes[to].heard;
            while heard.of(from, at).len() < made.len() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(
                heard.of(from, at),
                made,
                "node {to} hears each put that blocks of node {from}'s putter {at} once, in the order it was made"
            );
        }
    }

    let Ok(run) = Arc::try_unwrap(run) else {
        panic!("every thread has ended, and holds the run no more");
    };
    // The diallers first, then the listener.
    for mut node in run.nodes.into_iter().rev() {
        // SAFETY: each handle is live and let go of once, here.
        unsafe {
            for pair in &mut node.publishers {
                for publisher in pair {
                    assert_eq!(z_undeclare_publisher(z_publisher_move(publisher)), Z_OK);
                }
            }
            assert_eq!(
                z_undeclare_subscriber(z_subscriber_move(&mut node.subscriber)),
                Z_OK
            );
            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut node.queryable)),
                Z_OK
            );
            let _ = z_close(z_session_loan_mut(&mut node.session), std::ptr::null());
            z_session_drop(z_session_move(&mut node.session));
        }
    }
}
