// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer's queries may make the session owe it, on the fixed backing
//! (fixed-memory step S9a, exhaustion row R4: replies are fallible).
//!
//! A queryable writes each reply as it makes it, and the session owes the requester a
//! `Final` after them. The `Final`s are a table of declared capacity here
//! ([`caps::MAX_PENDING_FINALS`]) and a payload has a bound
//! ([`caps::MAX_REPLY_PAYLOAD_BYTES`]); what does not fit is REFUSED, COUNTED and
//! reported to the handler, never grown for and never cut short:
//!
//! - no count of rows bounds the replies one query has: each is written as it is made;
//! - the reply whose payload is past the bound is an `Err` to the handler, and the
//!   refusing call costs the heap nothing;
//! - the request whose `Final` the table could not hold never reaches a queryable;
//! - one session's full table does not move another session's.
//!
//! What writing a reply costs the heap is the writer's, not claimed here.
//!
//! Compiles only on the fixed backing, where the capacities are hard.
#![cfg(all(
    feature = "bounded-heapless",
    feature = "query-queryable",
    feature = "codec-request"
))]

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

use wz_session_core::caps;
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::query::{QueryPeer, QueryableRegistry};
use wz_session_core::query_sink::{QueryRef, QuerySink, ReplyError, ReplyOut};
use wz_session_core::reply_pass::ReplyPass;
use wz_session_core::reply_stage::{ReplyBounds, ReplyParts, ReplyRefusals};
use wz_session_core::request_build::RequestQueryBuilder;

/// The Finals a test's dispatch left owed to its rows (link 1), each let go of in the order the
/// rows lie, as a caller does once the replies are sent.
fn owed<P: wz_session_core::bounded::Storage>(
    rows: &mut wz_session_core::query_rows::FinalHolds<P>,
) -> Vec<(
    wz_session_core::wire_id::RequestId,
    wz_session_core::sample::QosLevel,
)> {
    let mut owed = Vec::new();
    rows.take_owed(1, |rid, qos| owed.push((rid, qos)));
    owed
}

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

/// What a handler saw each reply attempt answer, and what the refusing attempts
/// cost the heap.
#[derive(Default)]
struct Seen {
    answers: Vec<Result<(), ReplyError>>,
    refused_allocations: Vec<usize>,
    runs: usize,
}

/// A queryable that replies with each payload in `payloads`, in order, and
/// records the answer to every attempt.
struct Replier {
    payloads: Vec<Vec<u8>>,
    seen: Arc<Mutex<Seen>>,
}

impl QuerySink for Replier {
    fn handle(&mut self, _query: &QueryRef<'_>, out: &mut dyn ReplyOut) {
        for payload in &self.payloads {
            let (answer, allocations) = allocations_during(|| {
                out.send(wz_session_core::query_sink::AnswerParts::put(payload))
            });
            let mut seen = self.seen.lock().expect("not poisoned");
            seen.answers.push(answer);
            if answer.is_err() {
                seen.refused_allocations.push(allocations);
            }
            drop(seen);
        }
        self.seen.lock().expect("not poisoned").runs += 1;
    }
}

fn registry(payloads: Vec<Vec<u8>>) -> (QueryableRegistry<Replier>, Arc<Mutex<Seen>>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let mut registry: QueryableRegistry<Replier> = QueryableRegistry::with_sink_backing();
    registry
        .register_sink(
            "demo/**",
            Locality::Any,
            false,
            Replier {
                payloads,
                seen: seen.clone(),
            },
        )
        .expect("register");
    (registry, seen)
}

fn request(rid: wz_session_core::wire_id::RequestId) -> NetworkMessage {
    NetworkMessage::Request(Box::new(
        RequestQueryBuilder::new(
            rid,
            wz_session_core::wire_key::WireKey::literal("demo/a").expect("a literal key"),
        )
        .build()
        .expect("build"),
    ))
}

/// How many queries whose `Final`s are owed each hold a row: all but the last, which is left to the
/// `Final`s of the queries refused from then on.
const ANSWERED: usize = caps::MAX_PENDING_FINALS - 1;

/// The number of the `nth` of queries numbered so far apart that no row of the table says of two how
/// they end, so each needs one of its own while its `Final` is owed.
fn apart(nth: u32) -> wz_session_core::wire_id::RequestId {
    nth * 1_000
}

fn no_aliases() -> hashbrown::HashMap<u64, String> {
    hashbrown::HashMap::new()
}

/// The payload length of each reply written, and what the bound refused, of a dispatch that
/// writes through a pass held to the build's bound.
fn written(
    dispatch: impl FnOnce(&mut ReplyPass<&mut dyn FnMut(&ReplyParts<'_>)>),
) -> (Vec<usize>, ReplyRefusals) {
    let mut lengths = Vec::new();
    let mut keep = |parts: &ReplyParts<'_>| lengths.push(parts.bounded_lengths().0);
    let refusals = {
        let mut pass = ReplyPass::new(
            ReplyBounds::BUILD,
            &mut keep as &mut dyn FnMut(&ReplyParts<'_>),
        );
        dispatch(&mut pass);
        pass.refusals()
    };
    (lengths, refusals)
}

/// More replies to one query than `MAX_PENDING_REPLIES`: each is written as it is made and none
/// is refused, the count bounding the consolidating gets' hold and no queryable. Turned red by a
/// writer that bounds how many replies one query has.
#[test]
fn every_reply_past_pending_replies_is_written_and_none_refused() {
    let n = caps::MAX_PENDING_REPLIES + 4;
    let (mut reg, seen) = registry(vec![b"x".to_vec(); n]);
    let mut finals =
        wz_session_core::query_rows::FinalHolds::<wz_session_core::bounded::Static>::new_static();
    let aliases = no_aliases();
    let (lengths, refusals) = written(|pass| {
        QueryPeer::default().dispatch_messages(
            &mut reg,
            &[request(1)],
            &aliases,
            pass,
            &mut finals.of_link(1, 0),
        );
    });
    let seen = seen.lock().expect("not poisoned");
    assert_eq!(
        (seen.answers.clone(), lengths.len(), refusals),
        (vec![Ok(()); n], n, ReplyRefusals::default()),
        "(answers, replies written, refusals counted)"
    );
    assert_eq!(
        finals.len(),
        1,
        "the query was still admitted, and owes its Final"
    );
}

#[test]
fn a_payload_past_reply_payload_bytes_is_refused_not_truncated() {
    let max = caps::MAX_REPLY_PAYLOAD_BYTES;
    let (mut reg, seen) = registry(vec![vec![7u8; max], vec![7u8; max + 1], vec![7u8; max * 4]]);
    let mut finals =
        wz_session_core::query_rows::FinalHolds::<wz_session_core::bounded::Static>::new_static();
    let aliases = no_aliases();
    let (lengths, refusals) = written(|pass| {
        QueryPeer::default().dispatch_messages(
            &mut reg,
            &[request(1)],
            &aliases,
            pass,
            &mut finals.of_link(1, 0),
        );
    });
    let seen = seen.lock().expect("not poisoned");
    assert_eq!(
        (
            seen.answers.clone(),
            seen.refused_allocations.clone(),
            refusals.payload_too_large
        ),
        (
            vec![
                Ok(()),
                Err(ReplyError::PayloadTooLarge),
                Err(ReplyError::PayloadTooLarge)
            ],
            vec![0, 0],
            2
        ),
        "(answers, heap allocations of the refused calls, refusals counted)"
    );
    // What was written is the whole payload that fit, not a cut of the ones that did not, each of
    // which an Err stands in the place of.
    let cut = ReplyParts::cut(1, wz_session_core::sample::QosLevel::DEFAULT)
        .map(|err| err.bounded_lengths().0);
    let mut expected = vec![max];
    expected.extend(cut.into_iter().chain(cut));
    assert_eq!(lengths, expected);
}

#[test]
fn the_request_past_pending_finals_never_reaches_a_queryable_and_is_counted() {
    let n = ANSWERED;
    let (mut reg, seen) = registry(Vec::new());
    // The queryable answers nothing: a writer that takes no reply serves.
    let mut replies = wz_session_core::reply_pass::NoReplyUnderLock;
    let mut finals =
        wz_session_core::query_rows::FinalHolds::<wz_session_core::bounded::Static>::new_static();
    let aliases = no_aliases();
    let msgs: Vec<NetworkMessage> = (1..=n as u32 + 1).map(apart).map(request).collect();
    for m in &msgs[..n] {
        QueryPeer::default().dispatch_messages(
            &mut reg,
            std::slice::from_ref(m),
            &aliases,
            &mut replies,
            &mut finals.of_link(1, 0),
        );
    }
    let (_, allocations) = allocations_during(|| {
        QueryPeer::default().dispatch_messages(
            &mut reg,
            &msgs[n..],
            &aliases,
            &mut replies,
            &mut finals.of_link(1, 0),
        );
    });
    let runs = seen.lock().expect("not poisoned").runs;
    assert_eq!(
        (finals.len(), finals.refused(), runs, allocations),
        (n, 1, n, 0),
        "(finals owed, requests refused, handler runs, allocations of the refused request)"
    );
    // The Finals owed are the ones that were admitted, in order, and a drain makes room.
    let rids: Vec<u32> = owed(&mut finals).into_iter().map(|(rid, _)| rid).collect();
    assert_eq!(rids, (1..=n as u32).map(apart).collect::<Vec<_>>());
    QueryPeer::default().dispatch_messages(
        &mut reg,
        &msgs[n..],
        &aliases,
        &mut replies,
        &mut finals.of_link(1, 0),
    );
    assert_eq!(finals.len(), 1, "after a drain the refused rid is admitted");
}

/// Queries answered one after another, numbered in turn as a requester numbers its own, share the
/// rows their `Final`s are owed by: more of them than the table has rows each reach the queryable,
/// none is refused, and each is owed its `Final`. Turned red by a table that gives every `Final`
/// owed a row of its own.
#[test]
fn queries_numbered_in_turn_past_pending_finals_each_reach_the_queryable() {
    let past = 2 * caps::MAX_PENDING_FINALS as u32 + 1;
    let (mut reg, seen) = registry(Vec::new());
    let mut replies = wz_session_core::reply_pass::NoReplyUnderLock;
    let mut finals =
        wz_session_core::query_rows::FinalHolds::<wz_session_core::bounded::Static>::new_static();
    let aliases = no_aliases();
    for rid in 1..=past {
        QueryPeer::default().dispatch_messages(
            &mut reg,
            &[request(rid)],
            &aliases,
            &mut replies,
            &mut finals.of_link(1, 0),
        );
    }
    let runs = seen.lock().expect("not poisoned").runs;
    assert_eq!((finals.refused(), runs), (0, past as usize));
    let mut rids: Vec<u32> = owed(&mut finals).into_iter().map(|(rid, _)| rid).collect();
    rids.sort_unstable();
    assert_eq!(rids, (1..=past).collect::<Vec<_>>());
}

#[test]
fn one_session_with_full_tables_leaves_the_other_sessions_replies_and_finals_alone() {
    let (mut reg, seen) = registry(vec![b"x".to_vec()]);
    let aliases = no_aliases();
    let mut flooded_finals =
        wz_session_core::query_rows::FinalHolds::<wz_session_core::bounded::Static>::new_static();
    let mut quiet_finals =
        wz_session_core::query_rows::FinalHolds::<wz_session_core::bounded::Static>::new_static();
    written(|pass| {
        for rid in 1..=(ANSWERED as u32 + 4) {
            QueryPeer::default().dispatch_messages(
                &mut reg,
                &[request(apart(rid))],
                &aliases,
                &mut *pass,
                &mut flooded_finals.of_link(1, 0),
            );
        }
    });
    let runs_after_flood = seen.lock().expect("not poisoned").runs;
    let (quiet_replies, quiet_refusals) = written(|pass| {
        QueryPeer::default().dispatch_messages(
            &mut reg,
            &[request(1)],
            &aliases,
            pass,
            &mut quiet_finals.of_link(1, 0),
        );
    });
    let runs_after_quiet = seen.lock().expect("not poisoned").runs;
    assert_eq!(
        (
            flooded_finals.len(),
            flooded_finals.refused(),
            quiet_finals.len(),
            quiet_finals.refused(),
            quiet_replies.len(),
            quiet_refusals,
            runs_after_quiet - runs_after_flood
        ),
        (
            ANSWERED,
            4,
            1,
            0,
            1,
            ReplyRefusals::default(),
            1
        ),
        "(flooded finals, flooded refusals, quiet finals, quiet refusals, quiet replies, quiet reply refusals, quiet handler runs)"
    );
}
