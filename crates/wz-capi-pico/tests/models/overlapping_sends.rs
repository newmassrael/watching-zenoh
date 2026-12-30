// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sends of one session that overlap on its faces: a listening peer and two sessions that dial it,
//! one a peer and one a client. The listener and the peer are each shared by a thread that puts, by
//! key and through a publisher, with congestion control that blocks and that drops, some of the
//! payloads past a batch, and a thread that gets; the client answers and hears. On the listener a
//! put fans out to both faces while a get holds both and a query's reply holds the face it came by;
//! on the peer the puts and the gets share its one face. Each session's subscriber stops its read
//! task for a while on the first sample, so the links run out of room and sends wait. In every
//! schedule drawn:
//!
//! - every put that blocks rather than drops reaches each peer of its session once, in the order
//!   its thread made them;
//! - every get ends by its Final, before its timeout, and is answered;
//! - every reply a queryable's callback made reaches its get, and a reply the callback was refused
//!   is the one that did not: the replies the gets were handed are the replies made, exactly;
//! - no call stops for good, which the model reports as the run it happens in.
//!
//! The scenario is of a build with `reader-never-waits`: its sessions put to each other past what
//! their links hold while each answers the other's gets, and in a build without it a read waits for
//! room as a put does, so two of them wait for each other until the bound of the wait ends it and a
//! put that blocks is refused (`docs/design/reader-stops-for-room.md`, section 7, clause 6).

use std::ffi::CString;

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_query_consolidation_none, z_query_keyexpr, z_query_reply,
    z_reply_is_ok,
};

use super::shared_session::bytes_of;
use super::*;

/// The listener, at index 0, a peer that dials it and a client that does.
const SESSIONS: usize = 3;

/// The sessions whose threads put and get: the listener and the peer.
const CALLERS: usize = 2;

/// The gets of each getter.
const GETS: usize = 2;

/// The timeout of each get, inside the sessions' lease: one that is not answered ends at it.
const ASK_MS: u64 = 4_000;

/// How long of the model's time a subscriber stops its session's read on its first sample.
const SLOW_MS: u64 = 50;

/// pico's `Z_CONGESTION_CONTROL_DROP`: a put dropped where its link has no room.
const CONGESTION_DROP: z_congestion_control_t = 0;

/// A payload in a batch, and one past the batch of the default build, which leaves as fragments.
const SMALL: usize = 16;
const LARGE: usize = 3_000;
const _: () = assert!(
    LARGE > <PicoUnicastBatchBytes as LimitSpec>::DEFAULT
        && LARGE < wz_session_core::caps::PICO_FRAG_MAX_BYTES,
    "a large put is one the sessions send in fragments"
);

/// The puts of each putter: whether it goes through the session's publisher, which blocks, or by
/// its key; whether it blocks; and its size.
const PUTS: [(bool, bool, usize); 6] = [
    (false, true, SMALL),
    (true, true, LARGE),
    (false, false, SMALL),
    (false, true, LARGE),
    (true, true, SMALL),
    (false, false, LARGE),
];

/// Fewer receive buffers than the listener has links, and an answer owed to each session's get.
const LIMITS: &CStr = c"MAX_PENDING_FINALS=3,MAX_PENDING_REPLIES=3,RX_POOL_BUFFERS=2";

const EVERY_PUT: &CStr = c"overlap/put/**";
const EVERY_ASK: &CStr = c"overlap/ask/**";

/// What a session's subscriber was handed, in order, and whether it stopped the read yet.
#[derive(Default)]
struct Heard {
    payloads: Mutex<Vec<Vec<u8>>>,
    probed: AtomicBool,
    slowed: AtomicBool,
}

impl Heard {
    /// The puts that block of the session `node` heard, each by its place in its thread's order.
    fn blocking_of(&self, node: usize) -> Vec<usize> {
        let whose = format!("{node}:b:");
        let heard = self.payloads.lock();
        let texts = heard.iter().map(|bytes| String::from_utf8_lossy(bytes));
        let own = texts.filter_map(|text| {
            let seq = text.strip_prefix(&whose)?.split(':').next()?.parse();
            Some(seq.expect("a put's place"))
        });
        own.collect()
    }
}

unsafe extern "C" fn on_put(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context the test made, leaked; the sample is the call's.
    let (heard, bytes) = unsafe {
        let bytes = bytes_of(z_sample_payload(sample));
        (&*context.cast::<Heard>(), bytes)
    };
    if bytes == b"probe" {
        heard.probed.store(true, Ordering::SeqCst);
        return;
    }
    heard.payloads.lock().push(bytes);
    if !heard.slowed.swap(true, Ordering::SeqCst) {
        wz_host_sync::sleep_ms(SLOW_MS);
    }
}

/// The replies a session's queryable made: each answered `Z_OK`, and each refused, which the
/// session's reader made with no room on the query's link and did not wait for.
#[derive(Default)]
struct Answered {
    made: AtomicUsize,
    refused: AtomicUsize,
}

/// Every get is answered with one reply on the key it asked, counted as made or refused.
unsafe extern "C" fn on_asked(query: *const z_loaned_query_t, context: *mut c_void) {
    // SAFETY: the context the test made, leaked; the query is the call's.
    unsafe {
        let answered = &*context.cast::<Answered>();
        let mut bytes = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, c"a".as_ptr()), Z_OK);
        let code = z_query_reply(
            query,
            z_query_keyexpr(query),
            z_bytes_move(&mut bytes),
            std::ptr::null(),
        );
        let count = if code == Z_OK {
            &answered.made
        } else {
            &answered.refused
        };
        count.fetch_add(1, Ordering::SeqCst);
    }
}

/// What a get was handed: its answers, and its ends.
#[derive(Default)]
struct Replies {
    answers: AtomicUsize,
    ends: AtomicUsize,
}

unsafe extern "C" fn on_reply_counted(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    // SAFETY: the context the test made, leaked; the reply is the call's.
    unsafe {
        let answers = usize::from(z_reply_is_ok(reply));
        let replies = &*context.cast::<Replies>();
        replies.answers.fetch_add(answers, Ordering::SeqCst);
    }
}

unsafe extern "C" fn on_replies_end(context: *mut c_void) {
    // SAFETY: as above.
    let replies = unsafe { &*context.cast::<Replies>() };
    replies.ends.fetch_add(1, Ordering::SeqCst);
}

/// One session of the scenario and what it declared.
struct Node {
    session: z_owned_session_t,
    publisher: z_owned_publisher_t,
    subscriber: z_owned_subscriber_t,
    queryable: z_owned_queryable_t,
    heard: &'static Heard,
    answered: &'static Answered,
}

// SAFETY: the ABI's handles may be used from any thread at once in a multi-threaded build, as
// zenoh-pico's are; each is let go of once, after every thread of the scenario has ended.
unsafe impl Sync for Node {}

/// The key the session `node` puts on.
fn put_key(node: usize) -> CString {
    CString::new(format!("overlap/put/n{node}")).expect("no NUL in the key")
}

/// The session at index `node`: the first listens, and the others dial it, the last as a client.
///
/// # Safety
/// Called on a thread of a model's run, with `streams` alive while the session is.
unsafe fn node(streams: &Arc<Streams>, node: usize) -> Node {
    // SAFETY: every object is made here; the contexts are leaked.
    unsafe {
        let end = if node == 0 {
            Z_CONFIG_LISTEN_KEY
        } else {
            Z_CONFIG_CONNECT_KEY
        };
        let mode = if node + 1 == SESSIONS {
            c"client"
        } else {
            c"peer"
        };
        let session = open_with(streams, end, |config| {
            state_in(config, Z_CONFIG_MODE_KEY, mode);
            state_in(config, ZEXT_CONFIG_LIMITS_KEY, LIMITS);
        });
        let heard: &'static Heard = Box::leak(Box::default());
        let subscriber = subscriber_on(
            &session,
            EVERY_PUT,
            on_put,
            core::ptr::from_ref(heard).cast_mut().cast(),
        );
        let answered: &'static Answered = Box::leak(Box::default());
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_query(
                &mut closure,
                Some(on_asked),
                None,
                core::ptr::from_ref(answered).cast_mut().cast()
            ),
            Z_OK
        );
        let asked = CString::new(format!("overlap/ask/n{node}")).expect("no NUL in the key");
        let view = key(&asked);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&session),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                z_closure_query_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        let publisher = blocking_publisher_on(&session, &put_key(node));
        Node {
            session,
            publisher,
            subscriber,
            queryable,
            heard,
            answered,
        }
    }
}

/// A publisher of `session`'s on `at` whose puts wait for room.
///
/// # Safety
/// `session` is an open session of the test's.
unsafe fn blocking_publisher_on(session: &z_owned_session_t, at: &CStr) -> z_owned_publisher_t {
    // SAFETY: the caller's.
    unsafe {
        let view = key(at);
        let mut options: wz_capi_pico::z_publisher_options_t = std::mem::zeroed();
        wz_capi_pico::z_publisher_options_default(&mut options);
        options.congestion_control = CONGESTION_BLOCK;
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(session),
                &mut publisher,
                z_view_keyexpr_loan(&view),
                &options,
            ),
            Z_OK
        );
        publisher
    }
}

/// Make [`PUTS`] on `node`, the session at index `at`: how many of them block.
fn putter(at: usize, node: &Node) -> usize {
    let mut blocking = 0;
    for (made, &(through_publisher, blocks, size)) in PUTS.iter().enumerate() {
        let (kind, seq) = if blocks { ('b', blocking) } else { ('d', made) };
        let mut sent = format!("{at}:{kind}:{seq}:").into_bytes();
        sent.resize(size, b'.');
        // SAFETY: the session and its publisher stand until every thread has ended.
        let code = unsafe {
            let mut bytes = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_buf(&mut bytes, sent.as_ptr(), sent.len()),
                Z_OK
            );
            if through_publisher {
                z_publisher_put(
                    z_publisher_loan(&node.publisher),
                    z_bytes_move(&mut bytes),
                    std::ptr::null(),
                )
            } else {
                let own = put_key(at);
                let view = key(&own);
                let mut options: z_put_options_t = std::mem::zeroed();
                z_put_options_default(&mut options);
                options.congestion_control = if blocks {
                    CONGESTION_BLOCK
                } else {
                    CONGESTION_DROP
                };
                z_put(
                    z_session_loan(&node.session),
                    z_view_keyexpr_loan(&view),
                    z_bytes_move(&mut bytes),
                    &options,
                )
            }
        };
        // A put that drops may be refused where its link has no room; no peer counts it.
        if blocks {
            assert_eq!(code, Z_OK, "session {at}: put {made} blocks");
            blocking += 1;
        }
    }
    blocking
}

/// Make [`GETS`] gets of every other session's queryable on `node`, each waited for: the answers
/// they were handed.
fn getter(at: usize, node: &Node) -> usize {
    let mut answers = 0;
    for made in 0..GETS {
        let replies: &'static Replies = Box::leak(Box::default());
        let asked_ns = model::now_ns();
        // SAFETY: the session stands until every thread has ended; the context is leaked.
        unsafe {
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_reply(
                    &mut closure,
                    Some(on_reply_counted),
                    Some(on_replies_end),
                    core::ptr::from_ref(replies).cast_mut().cast()
                ),
                Z_OK
            );
            let view = key(EVERY_ASK);
            let mut options: z_get_options_t = std::mem::zeroed();
            z_get_options_default(&mut options);
            options.timeout_ms = ASK_MS;
            options.consolidation = z_query_consolidation_none();
            assert_eq!(
                z_get(
                    z_session_loan(&node.session),
                    z_view_keyexpr_loan(&view),
                    std::ptr::null(),
                    z_closure_reply_move(&mut closure),
                    &mut options,
                ),
                Z_OK
            );
        }
        let ended = until(|| replies.ends.load(Ordering::SeqCst) != 0);
        let took_ms = (model::now_ns() - asked_ns) / 1_000_000;
        assert!(
            ended && took_ms < ASK_MS,
            "session {at}: get {made} ends by its Finals, not at its timeout: {took_ms} ms"
        );
        answers += replies.answers.load(Ordering::SeqCst);
    }
    answers
}

/// Put a probe from `from` until `to` hears it: each then knows the other's subscriber.
///
/// # Safety
/// Both are open sessions of the test's.
unsafe fn converge(from: &Node, to: &Node) {
    let heard = until(|| {
        // SAFETY: the caller's.
        unsafe { put(&from.session, c"overlap/put/probe", c"probe") };
        to.heard.probed.load(Ordering::SeqCst)
    });
    assert!(heard, "CONTROL: no put crossed");
}

/// The sends that found no room at the other end, over every run of the search.
static WITHOUT_ROOM: AtomicUsize = AtomicUsize::new(0);

fn overlap() {
    let streams = Streams::new();
    streams.keep_refused(STACK_BYTES);
    // SAFETY: every object is the test's own, alive while it is used, and let go of once every
    // thread has ended.
    unsafe {
        let nodes: [Node; SESSIONS] = core::array::from_fn(|at| node(&streams, at));
        for dialler in &nodes[1..] {
            converge(dialler, &nodes[0]);
            nodes[0].heard.probed.store(false, Ordering::SeqCst);
        }
        for dialler in &nodes[1..] {
            converge(&nodes[0], dialler);
        }

        let callers: &[Node] = &nodes[..CALLERS];
        let (blocking, answers) = model::scope(|scope| {
            let threads: Vec<_> = callers
                .iter()
                .enumerate()
                .map(|(at, node)| {
                    (
                        scope.spawn(move || putter(at, node)),
                        scope.spawn(move || getter(at, node)),
                    )
                })
                .collect();
            let ended = threads
                .into_iter()
                .map(|(puts, gets)| (puts.join(), gets.join()));
            ended.collect::<(Vec<usize>, Vec<usize>)>()
        });

        assert!(
            answers.iter().all(|&of| of > 0),
            "each session's gets are answered: {answers:?}"
        );
        let of_nodes = |count: fn(&Answered) -> &AtomicUsize| -> usize {
            let counts = nodes.iter().map(|node| count(node.answered));
            counts.map(|count| count.load(Ordering::SeqCst)).sum()
        };
        assert_eq!(
            answers.iter().sum::<usize>(),
            of_nodes(|answered| &answered.made),
            "the gets are handed every reply the callbacks made ({} refused)",
            of_nodes(|answered| &answered.refused)
        );
        for (from, to) in [(1, 0), (0, 1), (0, 2)] {
            let made: Vec<usize> = (0..blocking[from]).collect();
            let heard = nodes[to].heard;
            let _ = until(|| heard.blocking_of(from).len() >= made.len());
            assert_eq!(
                heard.blocking_of(from),
                made,
                "session {to} hears each put that blocks of session {from} once, in its order"
            );
        }
        WITHOUT_ROOM.fetch_add(streams.refused_for_room(), Ordering::SeqCst);

        // The diallers first, then the listener.
        for mut node in nodes.into_iter().rev() {
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut node.publisher)),
                Z_OK
            );
            assert_eq!(
                z_undeclare_subscriber(z_subscriber_move(&mut node.subscriber)),
                Z_OK
            );
            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut node.queryable)),
                Z_OK
            );
            close(node.session);
        }
    }
}

/// Seven threads, whose schedules are drawn. The CONTROL is the sends that found no room.
#[test]
fn sends_that_overlap_on_a_sessions_faces_each_reach_their_peer() {
    model::check_with(SAMPLED, overlap);
    assert!(
        WITHOUT_ROOM.load(Ordering::SeqCst) > 0,
        "CONTROL: every send of every run found room, so none waited for it"
    );
}
