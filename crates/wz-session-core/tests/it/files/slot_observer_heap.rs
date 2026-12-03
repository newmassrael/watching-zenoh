// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The slot observer in a HEAP build: one set of application registrations serving several
//! sessions, each with its own peer tables, and answering as the one-session observer does.
//!
//! The slot observer is the fixed-memory profile's cut of the registry (what the application
//! registers, once; what each peer writes, per session), written for a node with no allocator. It
//! has no reason to be refused to a build with one: its tables are `PeerTables` over the build's
//! storage policy, which is the heap's here. A listening engine that holds several peers needs
//! exactly this cut, so what is held here is what it relies on:
//!
//! - two peers number their aliases and their requests from the same ids, and a registration made
//!   once serves each of them under its own ids;
//! - what a queryable stages for a peer's query goes to THAT peer's tables and out through THAT
//!   session's sink, with the `Final` after the replies;
//! - for one session the slot observer sends what [`ApplicationLayerObserver`] sends and
//!   delivers what it delivers, which is what lets the engine move from one to the other.
//!
//! The fixed backing's own isolation and flood tests are `slot_observer_sessions.rs`; this file
//! compiles only where that one does not.
#![cfg(all(
    not(feature = "bounded-heapless"),
    feature = "alloc",
    feature = "codec-frame",
    feature = "session-unicast",
    feature = "codec-push",
    feature = "codec-declare",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "query-queryable",
    feature = "pubsub-put"
))]

use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use wz_codecs_test_support::TestWire;
use wz_session_core::bounded::{Arena, Lent, ARENA_ALIGN};
use wz_session_core::driver_loop::{lend_batch, IterationEvent};
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::observer::ApplicationLayerObserver;
use wz_session_core::peer_tables::{lend_peer_pools, PeerPoolRows, PeerRows, PeerTables};
use wz_session_core::push_build::build_push_aliased;
use wz_session_core::query_sink::{BoxedQuerySink, QueryView, ReplyOut};
use wz_session_core::reply_sink::BoxedReplySink;
use wz_session_core::reply_stage::ReplyStage;
use wz_session_core::request_build::build_request_query;
use wz_session_core::response_sink::{DeclareReplySink, LivelinessGetPrune, ResponseSink};
use wz_session_core::sink::{BoxedSink, SampleView};
use wz_session_core::slot_observer::{Requesters, SlotObserver};
use wz_session_core_test_support as fx;

type Req = Requesters<BoxedReplySink, BoxedReplySink>;

/// `messages` as one frame a peer sent, each record handed to `each` lent where the frame lies,
/// as a link's receive hands it (`lend_batch`).
fn lend(messages: Vec<NetworkMessage>, mut each: impl FnMut(IterationEvent<'_, '_>)) {
    let batch: Vec<u8> = messages
        .iter()
        .flat_map(|message| {
            message
                .encode_to_vec()
                .expect("a message a test writes encodes")
        })
        .collect();
    lend_batch(
        wz_session_core::ext_admit::ChainRules::BUILD,
        &batch,
        true,
        0,
        wz_session_core::qos::Priority::DEFAULT,
        &mut |event: IterationEvent<'_, '_>| each(event),
    )
    .expect("the frame walks");
}

fn declare_alias(id: u64, keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Declare(Box::new(fx::declare_envelope_decl_kexpr(fx::decl_kexpr(
        id, keyexpr,
    ))))
}

fn push_on(id: wz_session_core::wire_id::ExprId) -> NetworkMessage {
    NetworkMessage::Push(Box::new(
        build_push_aliased(id, None, b"v").expect("build the push"),
    ))
}

fn ask(rid: wz_session_core::wire_id::RequestId, keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Request(Box::new(
        build_request_query(
            rid,
            wz_session_core::wire_key::WireKey::literal(keyexpr).expect("a literal key"),
        )
        .expect("build the request"),
    ))
}

/// What one session's send path was told, in order: each reply as its wire bytes, each Final as
/// its request id.
#[derive(Default, Clone)]
struct Sent(Arc<Mutex<Vec<String>>>);

impl Sent {
    fn log(&self) -> Vec<String> {
        self.0.lock().expect("not poisoned").clone()
    }
}

impl ResponseSink for Sent {
    // The reply as the owned record the heap path builds of it, so the log reads its wire bytes.
    fn send_reply_parts(&self, parts: wz_session_core::reply_stage::ReplyParts<'_>) {
        if let Ok(response) = wz_session_core::query::QueryReply::from_parts(&parts).into_response()
        {
            self.0
                .lock()
                .expect("not poisoned")
                .push(format!("reply {:?}", response.wire()));
        }
    }

    fn send_response_final(
        &self,
        request_id: wz_session_core::wire_id::RequestId,
        _qos: wz_session_core::sample::QosLevel,
    ) {
        self.0
            .lock()
            .expect("not poisoned")
            .push(format!("final {request_id}"));
    }
}

impl DeclareReplySink for Sent {
    #[cfg(feature = "liveliness-token")]
    fn send_declare_token_reply(&self, _token_id: u64, _keyexpr: &str, _interest_id: u64) {}

    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn send_declare_final_reply(&self, interest_id: u64) {
        self.0
            .lock()
            .expect("not poisoned")
            .push(format!("declare final {interest_id}"));
    }

    #[cfg(feature = "declare-subscriber")]
    fn send_declare_subscriber_reply(
        &self,
        _subscriber_id: u64,
        _keyexpr: &str,
        _interest_id: u64,
    ) {
    }

    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(&self, _subscriber_id: u64) {}
}

impl LivelinessGetPrune for Sent {
    #[cfg(feature = "liveliness-get")]
    fn prune_liveliness_get_interest(&self, _interest_id: u64) {}
}

/// A queryable that answers with two replies on the key it was asked, the payloads naming it.
fn two_replies() -> BoxedQuerySink {
    BoxedQuerySink::new(|query: &dyn QueryView, out: &mut dyn ReplyOut| {
        let _ = out.send(wz_session_core::query_sink::AnswerParts::keyed(
            query.keyexpr(),
            b"first",
        ));
        let _ = out.send(wz_session_core::query_sink::AnswerParts::keyed(
            query.keyexpr(),
            b"second",
        ));
    })
}

/// A slot observer with one subscriber on everything and the queryable, and what the subscriber
/// was handed.
fn slot() -> (SlotObserver, Arc<Mutex<Vec<String>>>) {
    let mut observer = SlotObserver::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let into = seen.clone();
    observer
        .tables
        .subscribers
        .register_sink(
            "**",
            Locality::Any,
            BoxedSink::new(move |sample: &dyn SampleView| {
                into.lock()
                    .expect("not poisoned")
                    .push(sample.keyexpr().to_string());
            }),
        )
        .expect("register the subscriber");
    observer
        .tables
        .queryables
        .register_sink("demo/q/**", Locality::Any, false, two_replies())
        .expect("register the queryable");
    (observer, seen)
}

fn dispatch(
    observer: &mut SlotObserver,
    peers: &mut PeerTables,
    requesters: &mut Req,
    sent: &Sent,
    messages: Vec<NetworkMessage>,
) {
    lend(messages, |event| {
        observer.dispatch(&mut (), &mut *peers, &mut *requesters, event, sent);
    });
}

/// Two peers number their aliases from the same id; the one subscriber the application registered
/// hears each push under THAT peer's key. The control is a session that never declared the id,
/// which resolves nothing for it.
#[test]
fn the_same_alias_id_from_two_sessions_names_two_keyexprs() {
    let (mut observer, seen) = slot();
    let (mut a, mut b) = (PeerTables::new(), PeerTables::new());
    let (mut ra, mut rb) = (Req::new(), Req::new());
    let sent = Sent::default();

    dispatch(
        &mut observer,
        &mut a,
        &mut ra,
        &sent,
        vec![declare_alias(5, "a/side")],
    );
    dispatch(
        &mut observer,
        &mut b,
        &mut rb,
        &sent,
        vec![declare_alias(5, "b/side")],
    );
    dispatch(&mut observer, &mut a, &mut ra, &sent, vec![push_on(5)]);
    dispatch(&mut observer, &mut b, &mut rb, &sent, vec![push_on(5)]);
    assert_eq!(
        *seen.lock().expect("not poisoned"),
        vec!["a/side".to_string(), "b/side".to_string()],
        "id 5 means a/side in session A and b/side in session B"
    );

    let (mut c, mut rc) = (PeerTables::new(), Req::new());
    dispatch(&mut observer, &mut c, &mut rc, &sent, vec![push_on(5)]);
    assert_eq!(
        seen.lock().expect("not poisoned").len(),
        2,
        "no alias, no delivery"
    );
}

/// Two peers ask with the same request id. Each is answered through its own session's send path,
/// with its own two replies and its own Final after them, and neither is told the other's.
#[test]
fn two_sessions_asking_with_one_request_id_are_each_answered_on_their_own_sink() {
    let (mut observer, _seen) = slot();
    let (mut a, mut b) = (PeerTables::new(), PeerTables::new());
    let (mut ra, mut rb) = (Req::new(), Req::new());
    let (sent_a, sent_b) = (Sent::default(), Sent::default());

    dispatch(
        &mut observer,
        &mut a,
        &mut ra,
        &sent_a,
        vec![ask(7, "demo/q/a")],
    );
    dispatch(
        &mut observer,
        &mut b,
        &mut rb,
        &sent_b,
        vec![ask(7, "demo/q/b")],
    );

    for (sent, name) in [(&sent_a, "a"), (&sent_b, "b")] {
        let log = sent.log();
        assert_eq!(
            log.len(),
            3,
            "session {name}: two replies and a Final: {log:?}"
        );
        assert!(log[0].starts_with("reply") && log[1].starts_with("reply"));
        assert_eq!(
            log[2], "final 7",
            "session {name}: the Final follows the replies"
        );
    }
    assert_ne!(
        sent_a.log()[0],
        sent_b.log()[0],
        "each reply names the key its own peer asked"
    );
}

/// A host that holds each `Final` behind the callbacks still to answer drains the replies alone:
/// the two replies leave, the `Final` stays owed in the session's tables, and sending it after
/// is what the full drain would have sent, in the same order. The control is the full drain,
/// which sends all three at once.
#[test]
fn the_replies_can_be_drained_with_the_final_held_back() {
    let (mut observer, _seen) = slot();
    let (mut peers, mut requesters) = (PeerTables::new(), Req::new());
    let held = Sent::default();

    lend(vec![ask(7, "demo/q/a")], |event| {
        observer.dispatch_event(&mut (), &mut peers, &mut requesters, event);
    });
    observer.flush_pending_replies(&mut peers, &mut requesters, &held);
    let log = held.log();
    assert_eq!(log.len(), 2, "two replies and no Final: {log:?}");
    assert!(log.iter().all(|line| line.starts_with("reply")));

    let mut owed: Vec<(wz_session_core::wire_id::RequestId, _)> = Vec::new();
    peers
        .finals
        .end_owed(wz_session_core::peer_tables::PEER_LINK, |rid, qos| {
            owed.push((rid, qos))
        });
    assert_eq!(owed.len(), 1, "the Final is still owed");
    assert_eq!(owed[0].0, 7);
    for (rid, qos) in owed {
        held.send_response_final(rid, qos);
    }

    let whole = Sent::default();
    let (mut peers, mut requesters) = (PeerTables::new(), Req::new());
    let (mut observer, _seen) = slot();
    dispatch(
        &mut observer,
        &mut peers,
        &mut requesters,
        &whole,
        vec![ask(7, "demo/q/a")],
    );
    assert_eq!(
        held.log(),
        whole.log(),
        "held back and then sent is what the full drain sends"
    );
}

/// For one session the slot observer sends and delivers what the one-session observer does: the
/// same replies, byte for byte, the same Final after them, and the same samples to the same
/// subscriber, for the same frames.
#[test]
fn for_one_session_the_slot_observer_does_what_the_application_observer_does() {
    let frames = || {
        vec![
            vec![declare_alias(5, "demo/p/alias")],
            vec![push_on(5), ask(3, "demo/q/x")],
            vec![ask(4, "demo/q/y/z"), push_on(5)],
        ]
    };

    // The slot observer, one session.
    let (mut slot_observer, slot_seen) = slot();
    let (mut peers, mut requesters) = (PeerTables::new(), Req::new());
    let slot_sent = Sent::default();
    for messages in frames() {
        dispatch(
            &mut slot_observer,
            &mut peers,
            &mut requesters,
            &slot_sent,
            messages,
        );
    }

    // The application observer, the same registrations.
    let mut ap = ApplicationLayerObserver::new();
    let ap_seen = Arc::new(Mutex::new(Vec::new()));
    let into = ap_seen.clone();
    ap.register_subscriber(
        "**",
        Locality::Any,
        BoxedSink::new(move |sample: &dyn SampleView| {
            into.lock()
                .expect("not poisoned")
                .push(sample.keyexpr().to_string());
        }),
    )
    .expect("register the subscriber");
    ap.with_app(|app_half| {
        app_half
            .queryables
            .register_sink("demo/q/**", Locality::Any, false, two_replies())
            .expect("register the queryable")
    });
    let ap_sent = Sent::default();
    for messages in frames() {
        lend(messages, |event| {
            ap.dispatch(event, &ap_sent);
        });
    }

    assert_eq!(
        ap_sent.log().len(),
        6,
        "two queries, two replies and a Final each"
    );
    assert_eq!(
        slot_sent.log(),
        ap_sent.log(),
        "the same sends, in the same order, byte for byte"
    );
    assert_eq!(
        *slot_seen.lock().expect("not poisoned"),
        *ap_seen.lock().expect("not poisoned"),
        "and the same deliveries"
    );
    assert_eq!(slot_seen.lock().expect("not poisoned").len(), 2);
}

/// One block of an arena's memory, aligned as an arena's spans start.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; ARENA_ALIGN]);

/// A peer's tables lent `each` rows of every table, with room for each reply's key and payload
/// of 64 bytes, what its peer writes kept in pools of `each` rows of every kind, and their rows'
/// keys kept in a key arena of 1 KiB, from an arena the test process leaks, so it outlives them.
fn lent_peers(each: usize) -> PeerTables<Lent> {
    use wz_session_core::key_arena::KeySpace;

    let rows = PeerRows {
        pending_declares: each,
        replies: each,
        reply_bytes: ReplyStage::<Lent>::area_bytes(each, 64, 64).expect("a small area"),
        finals: each,
    };
    let pool_rows = PeerPoolRows {
        aliases: each,
        remote_decls: each,
        interests: each,
    };
    let bytes = PeerTables::<Lent>::arena_bytes(rows).expect("within the address space")
        + pool_rows.arena_bytes().expect("small pools")
        + KeySpace::span_bytes(1024).expect("a small key arena");
    let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
    let region: &'static mut [Block] = vec![Block([0; ARENA_ALIGN]); blocks].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least `bytes`
    // bytes, and is leaked, so nothing else uses it and it outlives every lent table.
    let mut arena = unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) };
    let keys = arena
        .lend_keys(1024, SessionLimits::defaults().max_keyexpr_bytes_held())
        .expect("the arena is laid out for the key arena");
    lend_peer_pools(&mut arena, keys, pool_rows).expect("the arena is laid out for the pools");
    PeerTables::<Lent>::lent(&mut arena, keys, rows, &SessionLimits::defaults())
        .expect("the arena is laid out for the tables")
}

/// A peer whose tables an arena lent is answered as one on the heap is: two replies and the Final
/// after them, for one query and then for the next, which is staged in the rows the drain of the
/// first left.
#[test]
fn a_peer_whose_tables_are_lent_is_answered_in_the_rows_it_was_lent() {
    let (mut observer, _seen) = slot();
    let mut peers = lent_peers(2);
    let mut requesters = Req::new();
    let sent = Sent::default();
    for rid in [7, 8] {
        lend(vec![ask(rid, "demo/q/a")], |event| {
            observer.dispatch(&mut (), &mut peers, &mut requesters, event, &sent);
        });
    }
    let log = sent.log();
    assert_eq!(log.len(), 6, "two replies and a Final each: {log:?}");
    assert!(log[0].starts_with("reply") && log[1].starts_with("reply"));
    assert_eq!(log[2], "final 7");
    assert!(log[3].starts_with("reply") && log[4].starts_with("reply"));
    assert_eq!(log[5], "final 8");
}

/// The answers staged to a lent peer's subscriber interests are drained and the staging keeps its
/// rows: the next interest's chain is staged in them and drained in its turn.
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
#[test]
fn a_lent_peers_interest_answers_drain_and_keep_their_rows() {
    let (mut observer, _seen) = slot();
    let mut peers = lent_peers(2);
    let mut requesters = Req::new();
    let sent = Sent::default();
    for interest_id in [5u64, 6] {
        observer
            .tables
            .subscribers
            .respond_to_subscriber_interest_borrowed(
                &mut peers.subscribers,
                interest_id,
                Some("demo/**"),
                false,
                true,
                false,
            );
        observer.flush_pending(&mut peers, &mut requesters, &sent);
    }
    assert_eq!(sent.log(), vec!["declare final 5", "declare final 6"]);
}

/// The answers staged to a lent peer's liveliness interests are drained in place: the one row the
/// staging was lent holds the next answer once the drain has sent the first.
#[cfg(feature = "liveliness-token")]
#[test]
fn a_lent_peers_liveliness_answers_drain_in_place() {
    use wz_session_core::declare::local_token::LocalTokenRegistry;

    let (mut observer, _seen) = slot();
    let mut peers = lent_peers(1);
    let mut requesters = Req::new();
    let sent = Sent::default();
    let none = LocalTokenRegistry::new();
    for interest_id in [3u64, 4] {
        assert!(
            peers.token_answers.stage(&none, None, interest_id).is_ok(),
            "interest {interest_id}: the row is free"
        );
        observer.flush_pending(&mut peers, &mut requesters, &sent);
    }
    assert_eq!(sent.log(), vec!["declare final 3", "declare final 4"]);
}
