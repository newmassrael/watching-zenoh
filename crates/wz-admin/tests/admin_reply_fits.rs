// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An admin reply fits its bound, or it is refused and counted, on the fixed
//! backing (fixed-memory step S9b, exhaustion row R7).
//!
//! The node's admin queryable is registered the way a node with no allocator does
//! it: a process-wide [`AdminReplyArena`] sized by the deploy file's
//! `admin_reply_bytes`, and each reply written where it is made, through a pass
//! held to the session's payload bound. A GET is dispatched through the real query
//! path (`dispatch_messages`, the registry, the pass), and the heap is counted over
//! the whole dispatch:
//!
//! - a reply of EXACTLY the bound is built, written and owed its `Final`, and the
//!   dispatch costs the heap nothing;
//! - a reply one byte over is refused, counted in the arena, answered to the
//!   querier as a typed error reply (written like any other reply), and costs the
//!   heap nothing either; it is never cut short;
//! - the session that was refused, and a second session asked something that
//!   fits, are served afterwards: a refusal is one leg's, not the node's.
//!
//! What a reply costs when it is encoded onto the wire is the codec mirrors' step and
//! is not claimed here: the window ends where the pass hands the reply on, into room
//! the test made before the GET.
//!
//! Compiles only on the fixed backing, where the capacities are hard, with the query path and
//! the Err reply: the core features it needs are this target's `required-features`
//! (`Cargo.toml` @ `name = "admin_reply_fits"`), which a `cfg` in this file could not name.

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

use wz_admin::admin_reply::{AdminReplyArena, AdminReplyRefusals};
use wz_admin::adminspace::{AdminNodeFacts, AdminSession};
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::query::{QueryPeer, QueryableRegistry};
use wz_session_core::query_sink::{BoxedQuerySink, QueryRef, ReplyOut};
use wz_session_core::reply_pass::ReplyPass;
use wz_session_core::reply_stage::{
    AnswerParts, ErrParts, PartsBody, PartsKind, ReplyBounds, ReplyParts, ReplyRefusals,
    RequestFinals,
};
use wz_session_core::request_build::RequestQueryBuilder;
use wz_session_core::text_out::TextOut;

/// Counts the allocations made BY THE CURRENT THREAD.
struct CountingAllocator;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call forwards to `System` unchanged; the only addition is a
// thread-local counter bump, which neither allocates nor unwinds.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn allocations_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCATIONS.with(Cell::get);
    let out = f();
    (out, ALLOCATIONS.with(Cell::get) - before)
}

/// The bytes of the root document of the node below (`{"locators":[...],
/// "metadata":null,"plugins":null,"sessions":[],"version":"v1","zid":"a1b2"}`),
/// counted off the document, with `plugins` two bytes shorter (`{}` for `null`) in a
/// build that has the plugin legs.
const ROOT_BYTES: usize = if cfg!(feature = "adminspace-plugins-handlers") {
    105
} else {
    107
};

const LOCATORS: [&str; 1] = ["udp/10.0.0.1:7447"];

/// A registry holding the node's admin queryable over an arena of `BODY` bytes,
/// and the arena, to read its counts.
fn node<const BODY: usize>() -> (
    QueryableRegistry<BoxedQuerySink>,
    Arc<Mutex<AdminReplyArena<BODY>>>,
) {
    let arena = Arc::new(Mutex::new(AdminReplyArena::<BODY>::new()));
    let shared = arena.clone();
    let mut registry = QueryableRegistry::with_sink_backing();
    registry
        .register_sink(
            "@/a1b2/peer/**",
            Locality::Any,
            false,
            BoxedQuerySink::new(move |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                let sessions: [AdminSession; 0] = [];
                let mut arena = shared.lock().expect("not poisoned");
                let _ = arena.answer(
                    query,
                    out,
                    AdminNodeFacts {
                        zid_hex: "a1b2",
                        whatami: "peer",
                        version: "v1",
                        metadata_json: "null",
                        read: true,
                        stats: None,
                        locators: LOCATORS.iter().copied(),
                        sessions: sessions.iter().map(AdminSession::view),
                        multicast_peers: core::iter::empty(),
                    },
                    &[],
                    &[],
                    |config| config.push_str("{}"),
                );
            }),
        )
        .expect("register the admin queryable");
    (registry, arena)
}

fn get(rid: wz_session_core::wire_id::RequestId, keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Request(Box::new(
        RequestQueryBuilder::new(
            rid,
            wz_session_core::wire_key::WireKey::literal(keyexpr).expect("a literal key"),
        )
        .build()
        .expect("build"),
    ))
}

/// What a dispatch tells of the Finals its queries owe, counted: the keeper a session hands it,
/// which holds nothing it would allocate for.
#[derive(Default)]
struct OwedFinals {
    owed: usize,
}

impl OwedFinals {
    /// How many Finals the dispatch owes.
    fn owed(&self) -> usize {
        self.owed
    }
}

impl RequestFinals for OwedFinals {
    fn arrive(&mut self, _rid: wz_session_core::wire_id::RequestId) -> bool {
        true
    }

    fn owe_final(
        &mut self,
        _rid: wz_session_core::wire_id::RequestId,
        _qos: wz_session_core::sample::QosLevel,
    ) {
        self.owed += 1;
    }

    fn close(&mut self, _rid: wz_session_core::wire_id::RequestId) {}

    fn forget(&mut self, _rid: wz_session_core::wire_id::RequestId) {
        self.owed += 1;
    }
}

fn no_aliases() -> hashbrown::HashMap<u64, String> {
    hashbrown::HashMap::new()
}

/// One reply a session was written: a Put's payload, or an Err's payload and whether it named
/// its encoding.
#[derive(Debug, PartialEq)]
enum Reply<'a> {
    Put(&'a [u8]),
    Err { encoded: bool, payload: &'a [u8] },
}

/// What a session was written, each reply as the admin queryable made it, kept in room made
/// before the GET, so writing a reply allocates nothing and the heap counted over the dispatch is
/// the dispatch's own.
struct Written {
    bytes: Vec<u8>,
    /// Each reply's payload, as where it starts in `bytes` and its length, and whether it is an
    /// Err and named its encoding.
    replies: Vec<(usize, usize, Option<bool>)>,
}

impl Written {
    fn with_room() -> Self {
        Self {
            bytes: Vec::with_capacity(16 * 1024),
            replies: Vec::with_capacity(16),
        }
    }

    fn keep(&mut self, parts: &ReplyParts<'_>) {
        // A Put's payload is a run, which may lie in more than one slice: it is kept slice by slice.
        let (payload, err) = match parts.kind {
            PartsKind::Reply {
                answer:
                    AnswerParts {
                        body: PartsBody::Put(run),
                        ..
                    },
                ..
            } => (*run, None),
            PartsKind::Err {
                error: ErrParts { encoding, payload },
            } => (
                wz_session_core::byte_run::ReplyRun::of(payload),
                Some(encoding.is_some()),
            ),
            PartsKind::Reply { .. } => panic!("an admin reply is a Put"),
        };
        assert!(
            self.bytes.len() + payload.len() <= self.bytes.capacity()
                && self.replies.len() < self.replies.capacity(),
            "the room made before the GET holds every reply"
        );
        self.replies.push((self.bytes.len(), payload.len(), err));
        payload.each(wz_session_core::thin_call::OnBytes::new(&mut |slice| {
            self.bytes.extend_from_slice(slice)
        }));
    }

    fn replies(&self) -> Vec<Reply<'_>> {
        self.replies
            .iter()
            .map(|&(start, len, err)| {
                let payload = &self.bytes[start..start + len];
                match err {
                    None => Reply::Put(payload),
                    Some(encoded) => Reply::Err { encoded, payload },
                }
            })
            .collect()
    }

    /// The payloads of the Put replies, as text.
    fn puts(&self) -> Vec<String> {
        self.replies()
            .into_iter()
            .filter_map(|reply| match reply {
                Reply::Put(payload) => Some(String::from_utf8_lossy(payload).into_owned()),
                Reply::Err { .. } => None,
            })
            .collect()
    }
}

#[test]
fn an_admin_reply_of_exactly_the_bound_is_delivered_with_zero_allocations() {
    let (mut registry, arena) = node::<ROOT_BYTES>();
    let (mut written, mut finals) = (Written::with_room(), OwedFinals::default());
    let messages = [get(1, "@/a1b2/peer")];
    let aliases = no_aliases();
    let (refusals, allocations) = allocations_during(|| {
        let mut pass = ReplyPass::new(ReplyBounds::BUILD, |parts: &ReplyParts<'_>| {
            written.keep(parts)
        });
        QueryPeer::default().dispatch_messages(
            &mut registry,
            &messages,
            &aliases,
            &mut pass,
            &mut finals,
        );
        pass.refusals()
    });
    let replies = written.puts();
    assert_eq!(
        (
            allocations,
            written.replies().len(),
            replies.first().map(String::len),
            finals.owed(),
            arena.lock().unwrap().refusals(),
            refusals,
        ),
        (
            0,
            1,
            Some(ROOT_BYTES),
            1,
            AdminReplyRefusals::default(),
            ReplyRefusals::default()
        ),
        "(heap allocations of the dispatch, replies written, bytes of the reply, Finals owed, \
         arena refusals, pass refusals)"
    );
    let body = replies[0].clone();
    assert!(
        body.starts_with("{\"locators\":[\"udp/10.0.0.1:7447\"]"),
        "{body}"
    );
    assert!(body.ends_with("\"zid\":\"a1b2\"}"), "{body}");
}

#[test]
fn one_byte_more_is_refused_counted_and_answered_with_a_typed_error_at_zero_allocations() {
    let (mut registry, arena) = node::<{ ROOT_BYTES - 1 }>();
    let (mut written, mut finals) = (Written::with_room(), OwedFinals::default());
    let messages = [get(1, "@/a1b2/peer")];
    let aliases = no_aliases();
    let (_, allocations) = allocations_during(|| {
        QueryPeer::default().dispatch_messages(
            &mut registry,
            &messages,
            &aliases,
            &mut ReplyPass::new(ReplyBounds::BUILD, |parts: &ReplyParts<'_>| {
                written.keep(parts)
            }),
            &mut finals,
        );
    });
    let refusals = arena.lock().unwrap().refusals();
    // Nothing the querier is handed is the root document, cut or whole.
    let replies = written.replies();
    assert!(
        written.puts().is_empty(),
        "a refused document is not delivered in part"
    );
    assert_eq!(
        (
            allocations,
            refusals.too_large,
            refusals.key_too_long,
            finals.owed()
        ),
        (0, 1, 0, 1),
        "(heap allocations, legs refused as too large, as key too long, Finals owed): the \
         querier still gets its Final"
    );
    // With the Err reply feature (required by this target) the querier is TOLD, in a typed
    // reply.
    assert_eq!(replies.len(), 1);
    match &replies[0] {
        Reply::Err { encoded, payload } => {
            assert!(encoded, "the error says what it is encoded as");
            let text = String::from_utf8(payload.to_vec()).expect("text");
            assert_eq!(
                text,
                format!(
                    "{{\"error\":\"admin_reply_too_large\",\"needed\":{},\"capacity\":{}}}",
                    ROOT_BYTES,
                    ROOT_BYTES - 1
                )
            );
        }
        other => panic!("a typed Err reply, got {other:?}"),
    }
}

#[test]
fn a_refusal_leaves_the_session_and_the_others_served() {
    // The arena is the node's, one for every session. Room for the config document
    // and not the root one: the root GET is refused and the config GET is not.
    let (mut registry, arena) = node::<{ ROOT_BYTES - 1 }>();
    let aliases = no_aliases();
    let (mut a_written, mut a_finals) = (Written::with_room(), OwedFinals::default());
    let (mut b_written, mut b_finals) = (Written::with_room(), OwedFinals::default());

    // The root GET's refusal is answered with an Err reply, which session A is written; what
    // the config GETs write is read apart from it.
    let mut refused = Written::with_room();
    QueryPeer::default().dispatch_messages(
        &mut registry,
        &[get(1, "@/a1b2/peer")],
        &aliases,
        &mut ReplyPass::new(ReplyBounds::BUILD, |parts: &ReplyParts<'_>| {
            refused.keep(parts)
        }),
        &mut a_finals,
    );
    assert_eq!(arena.lock().unwrap().refusals().too_large, 1);

    // The same session asks something that fits, and the next session too.
    let messages = [get(2, "@/a1b2/peer/config")];
    let (_, allocations) = allocations_during(|| {
        QueryPeer::default().dispatch_messages(
            &mut registry,
            &messages,
            &aliases,
            &mut ReplyPass::new(ReplyBounds::BUILD, |parts: &ReplyParts<'_>| {
                a_written.keep(parts)
            }),
            &mut a_finals,
        );
        QueryPeer::default().dispatch_messages(
            &mut registry,
            &messages,
            &aliases,
            &mut ReplyPass::new(ReplyBounds::BUILD, |parts: &ReplyParts<'_>| {
                b_written.keep(parts)
            }),
            &mut b_finals,
        );
    });
    assert_eq!(
        (
            allocations,
            a_written.puts(),
            b_written.puts(),
            a_finals.owed(),
            b_finals.owed(),
            arena.lock().unwrap().refusals().too_large,
        ),
        (0, vec!["{}".to_string()], vec!["{}".to_string()], 2, 1, 1),
        "(heap allocations, config replies of session A, of session B, Finals owed to A, to B, \
         refusals so far): the refusal was the root leg's alone"
    );
}
