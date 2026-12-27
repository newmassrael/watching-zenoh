// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lifecycle open query of a node with no allocator (open-debt of
//! `docs/session-lifecycle-intent.md`, decision D6, step 6.2b-3), through the node's own admin
//! queryable and a session's own tables.
//!
//! - `GET @/<zid>/<whatami>/session/open/<peer-zid>` asks the node to hold the peer and is
//!   answered in the words the heap profile's open query uses, each refusal by its own name,
//!   with nothing allocated;
//! - a pattern is never a target: a wildcard that merely intersects the key opens nothing and
//!   gets no reply, and a key that names no zid is refused as such;
//! - a node that does not permit it refuses and opens nothing, and the capability document
//!   lists `open`, which is all this profile binds;
//! - a node that was given no opener answers none of it.
//!
//! Compiles only on the slot profile.
#![cfg(all(
    feature = "session-slot",
    feature = "adminspace-core",
    feature = "adminspace-write"
))]

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use wz_session_core::byte_run::ReplyRun;
use wz_session_core::lifecycle_monitor::{Grant, Monitor, NoRecord, Policy};
use wz_session_core::lifecycle_node::Verb;
use wz_session_core::lifecycle_wire::{OpenMode, OpenOutcome, RefusedReason};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::peer_tables::{PeerTables, PEER_LINK};
use wz_session_core::query::{QueryPeer, QueryableRegistry};
use wz_session_core::reply_pass::ReplyPass;
use wz_session_core::reply_stage::{AnswerParts, ErrParts, PartsBody, PartsKind, ReplyParts};
use wz_session_core::request_build::RequestQueryBuilder;
use wz_session_mcu::admin_fixed::{
    host_admin_queryable_fixed_with_open, AdminHost, AdminQuerySink, FixedNodeIdentity,
    FixedNodeStatus, InBand, NoOpening, NodeOpening,
};
use wz_session_mcu::admin_host::ConnectControl;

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

const ZID: &str = "a1b2";

fn identity() -> FixedNodeIdentity {
    FixedNodeIdentity::new(ZID, "peer", "wz-test", &["udp/10.0.0.1:7447"]).expect("identity fits")
}

/// An opener that records the zids it was asked for and answers one outcome, as the node's
/// own would after its checks.
struct Recording {
    permitted: bool,
    outcome: Mutex<OpenOutcome>,
    /// How many times it was asked, and for whom last. Fixed storage: a recorder that grew a
    /// vector would put an allocation of the test's own inside the count.
    asked: AtomicUsize,
    last: Mutex<[u8; 16]>,
}

impl Recording {
    const fn new(permitted: bool) -> Self {
        Self {
            permitted,
            outcome: Mutex::new(OpenOutcome::Accepted),
            asked: AtomicUsize::new(0),
            last: Mutex::new([0; 16]),
        }
    }

    fn answer(&self, outcome: OpenOutcome) {
        *self.outcome.lock().expect("the lock") = outcome;
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    fn last(&self) -> [u8; 16] {
        *self.last.lock().expect("the lock")
    }
}

/// The node's write permit, a grant to anyone.
impl Policy for Recording {
    fn grants_anyone(&self, _verb: Verb) -> bool {
        self.permitted
    }

    fn each_grant(&self, _verb: Verb, _visit: &mut dyn FnMut(Grant<'_>) -> bool) {}
}

impl NodeOpening for Recording {
    fn monitor(&self) -> Monitor<'_> {
        Monitor::new(self, &NoRecord)
    }

    fn open(&self, zid: &[u8; 16], _mode: OpenMode) -> OpenOutcome {
        self.asked.fetch_add(1, Ordering::SeqCst);
        *self.last.lock().expect("the lock") = *zid;
        *self.outcome.lock().expect("the lock")
    }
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

/// What a session was written, each reply as the admin queryable made it, as `(key, Put body as
/// text)`; an Err reply as `(key, "ERR " + body)`. Kept in room made before the GET, so writing a reply allocates nothing and
/// the heap counted over the dispatch is the dispatch's own.
struct Written {
    bytes: Vec<u8>,
    /// Each reply's start in `bytes`, its key's length, its body's, and whether it is an Err.
    replies: Vec<(usize, usize, usize, bool)>,
}

impl Written {
    fn with_room() -> Self {
        Self {
            bytes: Vec::with_capacity(16 * 1024),
            replies: Vec::with_capacity(16),
        }
    }

    fn keep(&mut self, parts: &ReplyParts<'_>) {
        let (body, err) = match parts.kind {
            PartsKind::Reply {
                answer:
                    AnswerParts {
                        body: PartsBody::Put(payload),
                        ..
                    },
                ..
            } => (*payload, false),
            PartsKind::Err {
                error: ErrParts { payload, .. },
            } => (ReplyRun::of(payload), true),
            PartsKind::Reply { .. } => panic!("an admin reply is a Put"),
        };
        let key = parts.keyexpr.as_bytes();
        assert!(
            self.bytes.len() + key.len() + body.len() <= self.bytes.capacity()
                && self.replies.len() < self.replies.capacity(),
            "the room made before the GET holds every reply"
        );
        let start = self.bytes.len();
        self.bytes.extend_from_slice(key);
        body.each(wz_session_core::thin_call::OnBytes::new(&mut |slice| {
            self.bytes.extend_from_slice(slice)
        }));
        self.replies.push((start, key.len(), body.len(), err));
    }

    fn replies(&self) -> Vec<(String, String)> {
        self.replies
            .iter()
            .map(|&(start, key, body, err)| {
                let text = |from: usize, len: usize| {
                    String::from_utf8(self.bytes[from..from + len].to_vec()).expect("text")
                };
                let body_text = text(start + key, body);
                (
                    text(start, key),
                    if err {
                        format!("ERR {body_text}")
                    } else {
                        body_text
                    },
                )
            })
            .collect()
    }
}

fn session() -> Box<PeerTables> {
    Box::new(PeerTables::new())
}

fn peer(first: u8) -> [u8; 16] {
    let mut zid = [0u8; 16];
    zid[0] = first;
    zid
}

/// Ask `key` of a node that binds `opener`, and what its session was told, with the heap
/// counted over the dispatch.
fn ask<O: InBand>(opener: &'static O, key: &str) -> (Vec<(String, String)>, usize) {
    static STATUS: FixedNodeStatus<3> = FixedNodeStatus::new(true);
    static HOST: AdminHost<1024> = AdminHost::new();
    static CONTROL: ConnectControl = ConnectControl::new(true);
    let mut registry: QueryableRegistry<AdminQuerySink<1024, 3, O>> =
        QueryableRegistry::with_sink_backing();
    host_admin_queryable_fixed_with_open(
        &mut registry,
        identity(),
        &STATUS,
        &HOST,
        Some(&CONTROL),
        Some(&CONTROL),
        opener,
    )
    .expect("a fresh registry takes the admin queryable");
    let mut peers = session();
    let messages = [get(1, key)];
    // The link the GET arrives on proved the commander's zid (decision D12), as a secure session's
    // does.
    let mut asking = QueryPeer::default();
    asking.set_requester(Some(COMMANDER));
    let mut written = Written::with_room();
    let bounds = peers.reply_bounds();
    let (_, allocations) = allocations_during(|| {
        let peers = peers.views_mut();
        asking.dispatch_messages(
            &mut registry,
            &messages,
            peers.subscribers.shared().mapping_spaces(),
            &mut ReplyPass::new(bounds, |parts: &ReplyParts<'_>| written.keep(parts)),
            &mut peers.finals.of_link(PEER_LINK, 0),
        );
    });
    assert_eq!(peers.finals.len(), 1, "a GET is terminated either way");
    (written.replies(), allocations)
}

const OPEN_KEY: &str = "@/a1b2/peer/session/open/1f";

/// The zid the link of every GET here proved.
const COMMANDER: [u8; 16] = [0x5c; 16];

#[test]
fn an_open_is_answered_in_the_words_of_the_heap_profile_with_nothing_allocated() {
    static OPENER: Recording = Recording::new(true);
    let (replies, allocations) = ask(&OPENER, OPEN_KEY);
    assert_eq!(allocations, 0, "heap allocations of the GET");
    assert_eq!(
        replies,
        vec![(
            OPEN_KEY.to_string(),
            "{\"verdict\":\"opening\"}".to_string()
        )]
    );
    assert_eq!(
        (OPENER.asked(), OPENER.last()),
        (1, peer(0x1f)),
        "(times asked, the peer the key names)"
    );

    for (outcome, reason) in [
        (OpenOutcome::NotAZid, RefusedReason::PeerNotAZid),
        (OpenOutcome::OpenerGone, RefusedReason::OpenerGone),
        (OpenOutcome::NoRoom, RefusedReason::NoRoom),
        (OpenOutcome::Unverifiable, RefusedReason::Unverifiable),
    ] {
        OPENER.answer(outcome);
        let (replies, allocations) = ask(&OPENER, OPEN_KEY);
        assert_eq!(allocations, 0);
        assert_eq!(
            replies,
            vec![(
                OPEN_KEY.to_string(),
                format!(
                    "{{\"verdict\":\"refused\",\"reason\":\"{}\"}}",
                    reason.words()
                )
            )],
            "{outcome:?}"
        );
    }
}

#[test]
fn a_pattern_is_not_a_target_and_a_key_that_is_no_zid_is_refused_as_such() {
    static OPENER: Recording = Recording::new(true);
    for pattern in [
        "@/a1b2/peer/session/open/*",
        "@/a1b2/peer/session/open/**",
        "@/a1b2/peer/session/open/$*",
        "@/a1b2/peer/session/**",
    ] {
        let (replies, _) = ask(&OPENER, pattern);
        assert!(
            replies
                .iter()
                .all(|(key, _)| !key.contains("session/open/")),
            "{pattern} reached the open verb: {replies:?}"
        );
    }
    assert_eq!(OPENER.asked(), 0, "a pattern opens nothing");

    let bad = "@/a1b2/peer/session/open/01";
    let (replies, _) = ask(&OPENER, bad);
    assert_eq!(
        replies,
        vec![(
            bad.to_string(),
            format!(
                "{{\"verdict\":\"refused\",\"reason\":\"{}\"}}",
                RefusedReason::PeerNotAZid.words()
            )
        )]
    );
    assert_eq!(OPENER.asked(), 0);
}

#[test]
fn a_node_that_does_not_permit_it_refuses_and_opens_nothing() {
    static OPENER: Recording = Recording::new(false);
    let (replies, _) = ask(&OPENER, OPEN_KEY);
    assert_eq!(
        replies,
        vec![(
            OPEN_KEY.to_string(),
            format!(
                "{{\"verdict\":\"refused\",\"reason\":\"{}\"}}",
                RefusedReason::OpenNotPermitted.words()
            )
        )]
    );
    assert_eq!(OPENER.asked(), 0);
}

#[test]
fn the_capability_document_lists_the_one_verb_this_profile_binds() {
    static OPENER: Recording = Recording::new(true);
    let key = "@/a1b2/peer/session/verbs";
    let (replies, allocations) = ask(&OPENER, key);
    assert_eq!(allocations, 0);
    assert_eq!(
        replies,
        vec![(key.to_string(), "{\"verbs\":[\"open\"]}".to_string())]
    );
    assert_eq!(OPENER.asked(), 0, "asking opens nothing");
}

/// The in-band transport held to the table every transport of the contract is held to
/// (`wz_session_mcu::contract`, decision D7): the same cases the control port answers, asked as a
/// GET on the node's own key. The tests above are this transport's own: the heap not touched, a
/// pattern not a target, the capability document.
#[cfg(feature = "test-support")]
#[test]
fn the_in_band_query_conforms_to_the_contract_every_transport_is_held_to() {
    use wz_session_mcu::contract::{self, Binding, CASES, REPEATS};

    for case in CASES {
        let key = format!(
            "@/a1b2/peer/session/open/{}{}",
            case.key_mode_chunk(),
            case.peer_text
        );
        let opener: &'static contract::Recording =
            Box::leak(Box::new(contract::Recording::for_case(case)));
        let answers: Vec<Option<String>> = (0..REPEATS)
            .map(|_| {
                let replies = match case.binding {
                    Binding::Bound => ask(opener, &key).0,
                    Binding::Unbound => {
                        static NONE: NoOpening = NoOpening;
                        ask(&NONE, &key).0
                    }
                };
                replies
                    .into_iter()
                    .find(|(reply_key, _)| *reply_key == key)
                    .map(|(_, body)| body)
            })
            .collect();
        let seen: Vec<Option<&str>> = answers.iter().map(Option::as_deref).collect();
        contract::judge_answers(case, &seen).unwrap_or_else(|v| panic!("{v:?}: {seen:?}"));
        if matches!(case.binding, Binding::Bound) {
            contract::judge_asking(case, opener).unwrap_or_else(|v| panic!("{v:?}"));
        }
    }
}

/// What a node binds of the verbs is what its build names (decision D7; a verb is a capability of
/// the build): this holds for any subset of `lifecycle-close`, `lifecycle-reset` and
/// `lifecycle-status`, so a build of one verb runs it too. The capability document lists the verbs
/// bound and no other, a key of a verb not bound gets no reply, and the function refuses an unbound
/// verb by its own name and orders nothing.
#[cfg(all(feature = "lifecycle-verbs", feature = "test-support"))]
mod binding {
    use super::*;
    use wz_session_core::lifecycle_monitor::{Asker, Channel, Object, Request};
    use wz_session_core::lifecycle_node::{lifecycle_verdict, Command, Commander, LifecycleNode};
    use wz_session_core::text_out::FixedText;
    use wz_session_mcu::admin_fixed::InBandVerbs;
    use wz_session_mcu::connect_manager::{PeerStore, StoreNode};

    /// Every verb is granted to the pipe and to [`COMMANDER`], so that a refusal is for want of a
    /// binding and for nothing else.
    struct Yes;

    impl Policy for Yes {
        fn pipe_commands(&self, _verb: Verb) -> bool {
            true
        }
        fn each_grant(&self, _verb: Verb, visit: &mut dyn FnMut(Grant<'_>) -> bool) {
            visit(Grant {
                commander: &COMMANDER,
                key: None,
            });
        }
    }

    const BOUND: [(Verb, &str, bool); 4] = [
        (Verb::Close, "close", cfg!(feature = "lifecycle-close")),
        (Verb::Reset, "reset", cfg!(feature = "lifecycle-reset")),
        (Verb::Status, "status", cfg!(feature = "lifecycle-status")),
        (Verb::Open, "open", true),
    ];

    fn node() -> &'static InBandVerbs<StoreNode<Yes>> {
        let store: &'static PeerStore = Box::leak(Box::new(PeerStore::new()));
        Box::leak(Box::new(InBandVerbs::new(StoreNode::new(store, Yes))))
    }

    #[test]
    fn a_node_binds_exactly_the_verbs_its_build_names_and_refuses_the_rest_by_name() {
        let node = node().node();
        for (verb, name, bound) in BOUND {
            assert_eq!(node.binds(verb), bound, "{name}");
            let request = Request {
                subject: Commander::Pipe,
                verb,
                object: Object {
                    peer: "1f",
                    generation: None,
                    key: None,
                    digest: None,
                },
                channel: Channel::Pipe,
            };
            assert_eq!(
                node.monitor().decide(node.binds(verb), &request).permits(),
                bound,
                "{name}: a bound verb is permitted by Yes"
            );
        }
        let refused = |reason: RefusedReason| {
            format!(
                "{{\"verdict\":\"refused\",\"reason\":\"{}\"}}",
                reason.words()
            )
        };
        for (command, bound, reason) in [
            (
                Command::Close { peer: "1f" },
                cfg!(feature = "lifecycle-close"),
                RefusedReason::NotPermitted,
            ),
            (
                Command::Reset {
                    peer: "1f",
                    generation: "1",
                },
                cfg!(feature = "lifecycle-reset"),
                RefusedReason::ResetNotPermitted,
            ),
            (
                Command::Status { peer: "1f" },
                cfg!(feature = "lifecycle-status"),
                RefusedReason::StatusNotPermitted,
            ),
        ] {
            let mut out = FixedText::<256>::new();
            lifecycle_verdict(node, command, Asker::PIPE, &mut out);
            assert_eq!(
                out.prefix() == refused(reason),
                !bound,
                "{command:?}: {}",
                out.prefix()
            );
        }
    }

    #[test]
    fn the_capability_document_lists_exactly_the_bound_verbs_and_an_unbound_verb_gets_no_reply() {
        let node = node();
        let key = "@/a1b2/peer/session/verbs";
        let names: Vec<String> = BOUND
            .iter()
            .filter(|(_, _, bound)| *bound)
            .map(|(_, name, _)| format!("\"{name}\""))
            .collect();
        let (replies, allocations) = ask(node, key);
        assert_eq!(allocations, 0);
        assert_eq!(
            replies,
            vec![(
                key.to_string(),
                format!("{{\"verbs\":[{}]}}", names.join(","))
            )]
        );

        for (_, name, bound) in BOUND {
            let key = match name {
                "reset" => "@/a1b2/peer/session/reset/1/1f".to_string(),
                other => format!("@/a1b2/peer/session/{other}/1f"),
            };
            let (replies, _) = ask(node, &key);
            let answered = replies.iter().any(|(reply_key, _)| *reply_key == key);
            assert_eq!(answered, bound, "{name}");
        }
    }
}

/// The node that binds all four verbs in band (`lifecycle-verbs`), over a store of its own: the
/// table of `close`, `reset` and `status` that every transport is held to (decision D7), asked as
/// GETs on the node's own keys, each with the heap not touched.
#[cfg(all(
    feature = "lifecycle-close",
    feature = "lifecycle-reset",
    feature = "lifecycle-status",
    feature = "test-support"
))]
mod verbs {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use wz_session_core::caps::MAX_PEER_NODES;
    use wz_session_core::lifecycle_contract::verbs::{
        judge_session, Permits, Profile, Request, SessionCase, HELD, SESSION_CASES,
    };
    use wz_session_core::lifecycle_node::{Generation, LifecycleNode, Zid};
    use wz_session_core::lifecycle_wire::{CloseOrder, MachineReport, SessionLinks};
    use wz_session_core::peer_connection::PeerConnectionState;
    use wz_session_mcu::admin_fixed::InBandVerbs;
    use wz_session_mcu::connect_manager::{PeerStore, StoreNode};

    /// The verbs the case permits, granted to [`COMMANDER`], the zid the link of every GET here
    /// proved.
    struct CasePermits(Permits);

    impl Policy for CasePermits {
        fn each_grant(&self, verb: Verb, visit: &mut dyn FnMut(Grant<'_>) -> bool) {
            let granted = match verb {
                Verb::Open => true,
                Verb::Close => self.0.close,
                Verb::Reset => self.0.reset,
                Verb::Status => self.0.status,
                Verb::Configure => false,
            };
            if granted {
                visit(Grant {
                    commander: &COMMANDER,
                    key: None,
                });
            }
        }
    }

    /// The store's node, counting the closes it was told to order.
    struct Counting {
        inner: StoreNode<CasePermits>,
        orders: AtomicU32,
    }

    impl LifecycleNode for Counting {
        fn binds(&self, verb: Verb) -> bool {
            self.inner.binds(verb)
        }
        fn monitor(&self) -> Monitor<'_> {
            self.inner.monitor()
        }
        fn open(&self, peer: &Zid, mode: OpenMode) -> OpenOutcome {
            self.inner.open(peer, mode)
        }
        fn withdraw(&self, peer: &Zid) {
            self.inner.withdraw(peer);
        }
        fn order_close(&self, peer: &Zid) -> CloseOrder {
            self.orders.fetch_add(1, Ordering::SeqCst);
            self.inner.order_close(peer)
        }
        fn take_generation(&self, peer: &Zid, generation: u64) -> Generation {
            self.inner.take_generation(peer, generation)
        }
        fn links(&self, peer: &Zid) -> SessionLinks {
            self.inner.links(peer)
        }
        fn read_machines(&self, peer: &Zid, read: &mut dyn FnMut(&[MachineReport<'_>])) {
            self.inner.read_machines(peer, read);
        }
    }

    fn key_of(request: &Request) -> String {
        match request {
            Request::Close(peer) => format!("@/a1b2/peer/session/close/{peer}"),
            Request::Reset(peer, generation) => {
                format!("@/a1b2/peer/session/reset/{generation}/{peer}")
            }
            Request::Status(peer) => format!("@/a1b2/peer/session/status/{peer}"),
        }
    }

    /// A node over a store the case's world is put in, and the store's full record of generations
    /// when `full`.
    fn node_of(case: &SessionCase, full: bool) -> &'static InBandVerbs<Counting> {
        let store: &'static PeerStore = Box::leak(Box::new(PeerStore::new()));
        if case.world.open_links == 1 {
            let held =
                wz_session_core::credential_identity::zid_from_key_text(HELD).expect("a zid");
            assert!(store.seed_node_for_test(held, 1, PeerConnectionState::Established));
        }
        let node = Counting {
            inner: StoreNode::new(store, CasePermits(case.world.permits)),
            orders: AtomicU32::new(0),
        };
        if full {
            for at in (0u8..).take(MAX_PEER_NODES) {
                let other = [0xe0 + at; 16];
                assert_eq!(node.take_generation(&other, 1), Generation::Taken);
            }
        }
        Box::leak(Box::new(InBandVerbs::new(node)))
    }

    fn serve(case: &SessionCase, profile: Profile, full: bool) {
        let node = node_of(case, full);
        let answers: Vec<Option<String>> = case
            .requests
            .iter()
            .map(|request| {
                let key = key_of(request);
                let (replies, allocations) = ask(node, &key);
                assert_eq!(allocations, 0, "heap allocations of {key}");
                replies
                    .into_iter()
                    .find(|(reply_key, _)| *reply_key == key)
                    .map(|(_, body)| body)
            })
            .collect();
        let seen: Vec<Option<&str>> = answers.iter().map(Option::as_deref).collect();
        let orders = node.node().orders.load(Ordering::SeqCst);
        judge_session(case, profile, &seen, orders)
            .unwrap_or_else(|violation| panic!("{violation:?}: {seen:?}"));
    }

    #[test]
    fn the_in_band_queries_of_the_verbs_conform_to_the_table_with_nothing_allocated() {
        if MAX_PEER_NODES == 0 {
            // A node built for no peer by its zid has no place to put one in a world.
            return;
        }
        let mut ran = 0;
        for case in SESSION_CASES
            .iter()
            .filter(|case| case.reachable_with_one_link_per_peer())
        {
            serve(case, Profile::Heap, false);
            if case.fixed.is_some() {
                serve(case, Profile::Fixed, true);
            }
            ran += 1;
        }
        assert!(ran >= 7, "the cases a fixed node can be put in: {ran}");
    }

    #[test]
    fn a_pattern_is_no_target_of_a_verb_and_the_capability_document_lists_all_four() {
        let case = &SESSION_CASES[0];
        let node = node_of(case, false);
        for pattern in [
            "@/a1b2/peer/session/close/*",
            "@/a1b2/peer/session/reset/*/1f",
            "@/a1b2/peer/session/reset/1/*",
            "@/a1b2/peer/session/status/$*",
            "@/a1b2/peer/session/**",
        ] {
            let (replies, _) = ask(node, pattern);
            assert!(
                replies
                    .iter()
                    .all(|(key, _)| key.as_str() == "@/a1b2/peer/session/verbs"),
                "{pattern} reached a verb: {replies:?}"
            );
        }
        assert_eq!(
            node.node().orders.load(Ordering::SeqCst),
            0,
            "a pattern orders nothing"
        );

        let key = "@/a1b2/peer/session/verbs";
        let (replies, allocations) = ask(node, key);
        assert_eq!(allocations, 0);
        assert_eq!(
            replies,
            vec![(
                key.to_string(),
                "{\"verbs\":[\"close\",\"reset\",\"status\",\"open\"]}".to_string()
            )]
        );
    }
}

#[test]
fn a_node_with_no_opener_answers_none_of_it() {
    static NONE: NoOpening = NoOpening;
    for key in [OPEN_KEY, "@/a1b2/peer/session/verbs"] {
        let (replies, _) = ask(&NONE, key);
        assert!(
            replies.iter().all(|(reply_key, _)| reply_key != key),
            "{key}: {replies:?}"
        );
    }
}
