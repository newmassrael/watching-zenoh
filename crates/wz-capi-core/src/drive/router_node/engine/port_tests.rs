// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A router node taken through the port's [`SessionEngine`], as the advanced subscriber's host
//! and the groups take it: a router node and a client of the registry that dials it, in one
//! process, and the port's methods called on both without a C door between.
//!
//! The C doors reach most of these operations through [`RouterState`]'s own methods, so a test
//! of a door says nothing of the port's wording of them (the keys it hands the forwarder, the
//! locality it maps, the id it keeps for a liveliness subscription). Each test here names the
//! methods it takes and what it reads on the other node.
//!
//! # Control
//!
//! All four tests were shown to fail in ONE build in which five methods did nothing: the queryable
//! declared nowhere, the token not declared, the liveliness subscription not made, the matching
//! listener and the face watch not registered. The token and the liveliness subscription were
//! stubbed together, so that test is shown to need the pair and not either of them alone.
//!
//! # Shared memory
//!
//! A node offers shared memory in its handshake as a registry session does, when its ABI offers
//! it and its document enables it (`AbiChoices::offer_shm`, `transport/shared_memory/enabled`):
//! the tests above open with neither, which is why their links negotiate none. The test of the
//! port's shared-memory publication (`publish_shm_on_wire_all`) opens both ends with both, beside
//! a client that offers none, in a build with `session-extshm`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wz_session_core::query_sink::AnswerParts;

use wz_runtime_tokio::session::LocalDeliveryDrain;
use wz_runtime_tokio::session_glue::{TxQueueConf, WhatAmI};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::face::FaceEventKind;
use wz_session_core::query_mode::ConsolidationMode;
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

use super::*;
use crate::drive::{FaceDrive, NodeRole};
use crate::faces::no_shm_clients;
use crate::open_plan::{AbiChoices, IntoArguments, OpenPlan, StatedEndpoints, TokioEngine};
use wz_capi_port::{PeerLists, QueryRow};

const WAIT: Duration = Duration::from_secs(15);

/// A queryable whose handler writes what `answer` writes for each query, through the port of
/// `engine` by the row it is handed, as a host's handler answers in its call; a call's row is
/// answered, so a refusal of it reds the test that declared the queryable.
fn answering(
    engine: &Arc<wz_capi_port::PortEngine>,
    answer: impl Fn(&QueryRef<'_>, &mut dyn ReplyOut) + Send + Sync + 'static,
) -> QueryableSink {
    let engine = Arc::downgrade(engine);
    QueryableSink::shared(move |query: &QueryRef<'_>, row: QueryRow| {
        let engine = engine
            .upgrade()
            .expect("the engine outlives the calls of its queryables");
        assert_eq!(
            engine.answer_query(row, query.keyexpr, &mut |out| answer(query, out)),
            Ok(()),
            "the row of a call answers its query"
        );
    })
}

/// Whether `check` holds within [`WAIT`], asked every few milliseconds.
fn eventually(check: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    check()
}

/// What the zenoh-c ABI decides about an open, as a C program that opens a session gets it.
fn abi_choices() -> AbiChoices {
    abi_choices_offering(false)
}

/// [`abi_choices`], with the handshake offering shared memory when `offer_shm` says so.
fn abi_choices_offering(offer_shm: bool) -> AbiChoices {
    AbiChoices {
        tx_queue: TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        start_read_task: true,
        local_delivery: LocalDeliveryDrain::Caller,
        liveliness_to_self: true,
        initial_interest: true,
        reply_keys: Default::default(),
        face_drive: FaceDrive::PerFace,
        shm_clients: no_shm_clients(),
        offer_shm,
        groups_report_shm: false,
    }
}

/// The plan of a session of `mode`, with multicast scouting off.
fn plan(whatami: WhatAmI, mode: &str, connect: Vec<String>, listen: Vec<String>) -> OpenPlan {
    plan_stating(whatami, mode, connect, listen, "")
}

/// [`plan`], its document stating `more` (keys written as `, key: value`) after the mode and the
/// scouting.
fn plan_stating(
    whatami: WhatAmI,
    mode: &str,
    connect: Vec<String>,
    listen: Vec<String>,
    more: &str,
) -> OpenPlan {
    let document =
        format!(r#"{{ mode: "{mode}", scouting: {{ multicast: {{ enabled: false }} }}{more} }}"#);
    OpenPlan::resolve::<TokioEngine>(
        whatami,
        StatedEndpoints { connect, listen },
        Some(&document),
        wz_runtime_tokio::policy::Original::ZenohC,
    )
    .expect("a document a session opens on")
}

/// A router node on loopback, listening on a port it chooses.
fn open_node() -> Arc<RouterState> {
    open_node_as(NodeRole::Router, Vec::new())
}

/// A node of `role` on loopback, listening on a port it chooses and dialling `connect`.
fn open_node_as(role: NodeRole, connect: Vec<String>) -> Arc<RouterState> {
    let (whatami, mode) = match role {
        NodeRole::Router => (WhatAmI::Router, "router"),
        NodeRole::Peer => (WhatAmI::Peer, "peer"),
        NodeRole::Client => (WhatAmI::Client, "client"),
    };
    let plan = plan(
        whatami,
        mode,
        connect,
        vec![format!(
            "tcp/127.0.0.1:{}",
            wz_runtime_tokio_test_support::free_port()
        )],
    );
    let arguments = plan.into_arguments(abi_choices());
    Arc::new(arguments.run_node(role).expect("the node opens"))
}

/// A session of the registry, a client that dials `connect`: the other end of the link, as a C
/// program that opens a session opens it. Its engine is the port of the registry of faces.
struct Client(crate::drive::SessionState);

impl Client {
    fn open(connect: Vec<String>) -> Self {
        let plan = plan(WhatAmI::Client, "client", connect, Vec::new());
        Self(
            plan.into_arguments(abi_choices())
                .run()
                .expect("the client opens"),
        )
    }

    fn as_engine(&self) -> Arc<wz_capi_port::PortEngine> {
        self.0.shared.as_engine()
    }

    fn close(&self) {
        self.0.close();
    }
}

/// A router node and a client that dialled it, the link up on both sides.
fn pair() -> (Arc<RouterState>, Client) {
    let router = open_node();
    let locator = router
        .listen_locators()
        .first()
        .expect("the router listens")
        .clone();
    let peer = Client::open(vec![locator]);
    assert!(
        eventually(|| !router.as_engine().face_snapshots().is_empty()
            && !peer.as_engine().face_snapshots().is_empty()),
        "the client's link did not come up: the node listens on {:?} and holds {} face(s), the \
         client holds {}",
        router.listen_locators(),
        router.as_engine().face_snapshots().len(),
        peer.as_engine().face_snapshots().len()
    );
    (router, peer)
}

/// A node runs under the snapshot its open hands it and not under the build's: it holds the
/// handed one, whose `routing-face-drive` is not the build's, opens under it and makes its
/// forwarder under it.
#[test]
fn a_node_holds_the_snapshot_its_open_hands_it() {
    use wz_session_core::policy::{RoutingFaceDrive, SessionPolicy};
    let build = SessionPolicy::defaults();
    let other = if build.routing_face_drive() == RoutingFaceDrive::TaskPerFace {
        RoutingFaceDrive::OneTask
    } else {
        RoutingFaceDrive::TaskPerFace
    };
    let mut handed = SessionPolicy::defaults();
    if handed.select_routing_face_drive(other).is_err() {
        // The build allows one face drive: there is no other snapshot to hand.
        return;
    }
    let plan = OpenPlan::resolve_under::<TokioEngine>(
        WhatAmI::Router,
        StatedEndpoints {
            connect: Vec::new(),
            listen: vec![format!(
                "tcp/127.0.0.1:{}",
                wz_runtime_tokio_test_support::free_port()
            )],
        },
        Some(r#"{ mode: "router", scouting: { multicast: { enabled: false } } }"#),
        |_| wz_session_core::policy_document::Resolved::unchanged(handed),
    )
    .expect("a document a router opens on");
    let node = plan
        .into_arguments(abi_choices())
        .run_node(NodeRole::Router)
        .expect("the node opens");
    assert_eq!(*node.session_policy(), handed);
    assert_eq!(node.session_policy().routing_face_drive(), other);
    assert_ne!(*node.session_policy(), build);
    // The forwarder whose machines serve the faces is made under the same snapshot.
    assert_eq!(*node.forwarder().policy(), handed);
    node.close();
}

/// The port's queryable answers a query a face asks, and a get through the port finds both the
/// queryable of another node and the node's own.
#[test]
fn a_queryable_declared_through_the_port_answers_a_get_through_the_port() {
    let (router, peer) = pair();
    let (engine, other) = (router.as_engine(), peer.as_engine());

    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let id = engine
        .declare_entity_on_wire(
            "wz/port/q/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Queryable {
                history: false,
                complete: false,
                allowed_origin: Locality::Any,
                sink: answering(
                    &engine,
                    move |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                        counted.fetch_add(1, Ordering::SeqCst);
                        out.send(AnswerParts::keyed(query.keyexpr, b"from the router"))
                            .expect("a reply on the query's own key");
                    },
                ),
            },
        )
        .expect("a node has queryables")
        .id;

    // The peer asks, over the link: the reply is the router's.
    let replies = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
    let ask = |engine: &Arc<wz_capi_port::PortEngine>, key: &str| {
        let replies = Arc::clone(&replies);
        engine
            .get(
                wz_capi_port::GetAsk {
                    keyexpr: key,
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Query(&QueryOptions::default()),
                },
                None,
                wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    if reply.kind == ReplyKind::Put {
                        replies
                            .lock()
                            .unwrap()
                            .push((reply.keyexpr.to_owned(), reply.payload.to_vec()));
                    }
                }),
            )
            .expect("a node asks with one leg")
    };
    // The registry's port asks on more than one leg (its own queryables and the face's); how many
    // is its own say, and the node's is one.
    assert!(ask(&other, "wz/port/q/a") >= 1);
    assert!(
        eventually(|| !replies.lock().unwrap().is_empty()),
        "the peer's get through the port had no reply"
    );
    assert_eq!(
        replies.lock().unwrap()[0],
        ("wz/port/q/a".to_owned(), b"from the router".to_vec())
    );

    // The router asks of itself: the node's own queryable is one of those a get reaches.
    replies.lock().unwrap().clear();
    assert_eq!(ask(&engine, "wz/port/q/b"), 1);
    assert!(
        eventually(|| !replies.lock().unwrap().is_empty()),
        "the router's get through the port did not reach its own queryable"
    );
    assert!(asked.load(Ordering::SeqCst) >= 2);

    // Undeclared, it is asked no more.
    engine.undeclare_entity(id);
    let before = asked.load(Ordering::SeqCst);
    replies.lock().unwrap().clear();
    assert!(ask(&other, "wz/port/q/c") >= 1);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        asked.load(Ordering::SeqCst),
        before,
        "an undeclared queryable was asked"
    );
    assert!(replies.lock().unwrap().is_empty());
}

/// A node's queryables and tokens take the entity ids its subscribers take: the last one is
/// handed out, and then both are refused and nothing is hosted for them, while what holds the
/// last id is retracted by it.
#[test]
fn a_node_with_no_entity_id_left_refuses_a_queryable_and_a_token() {
    let router = open_node();
    let engine = router.as_engine();
    router
        .engine
        .next_entity_id
        .store(u64::from(u32::MAX), Ordering::Relaxed);
    let answer = || -> QueryableSink { QueryableSink::shared(|_: &QueryRef<'_>, _: QueryRow| {}) };
    let queryables = |key: &str| {
        engine.matching_status(
            FilterPlane::Queryables {
                complete_required: false,
            },
            key,
            Locality::Any,
        )
    };

    let token = engine
        .declare_entity_on_wire(
            "wz/port/spent/t/last",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Token,
        )
        .map(|declared| declared.id);
    assert_eq!(
        token,
        Ok(EntityRow::by_id(u32::MAX)),
        "the last entity id is handed out"
    );
    let refused = engine.declare_entity_on_wire(
        "wz/port/spent/q",
        WireKey::literal(),
        None,
        wz_capi_port::EntityOrder::Queryable {
            history: false,
            complete: false,
            allowed_origin: Locality::Any,
            sink: answer(),
        },
    );
    assert_eq!(
        refused,
        Err(Refusal::NoEntityId),
        "a queryable past the last id is refused"
    );
    assert_eq!(
        queryables("wz/port/spent/q"),
        Some(false),
        "a refused queryable is not hosted"
    );
    assert_eq!(
        engine
            .declare_entity_on_wire(
                "wz/port/spent/t/refused",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Token
            )
            .map(|declared| declared.id),
        Err(Refusal::NoEntityId),
        "a token past the last id is refused"
    );
    assert_eq!(
        router.liveliness.alive("wz/port/spent/**"),
        vec!["wz/port/spent/t/last".to_owned()],
        "only the token that took the last id is alive"
    );

    engine.undeclare_entity(EntityRow::by_id(u32::MAX));
    assert!(
        router.liveliness.alive("wz/port/spent/**").is_empty(),
        "the last id retracts the token that holds it"
    );
}

/// The port's one undeclaration retracts a node's entity of whichever kind its row names: the
/// node hands every kind its id from one count, so the id is in one map alone. A token's row takes
/// the token and leaves the subscriber and the queryable standing, a queryable's the queryable,
/// and a row retracted already takes nothing. The words the ABI keeps beside an entity
/// (`entity_key_loan`) are each lent entity's own and go with it; a token keeps none. Turned red
/// by an undeclaration that reads the subscriptions alone, or that takes from a map of another
/// kind, or by a key loan answered for a token or past its entity.
#[test]
fn a_nodes_one_undeclaration_takes_the_entity_of_any_kind() {
    let router = open_node();
    let engine = router.as_engine();
    let counts = || {
        (
            router.engine.subscriptions.lock().unwrap().len(),
            router.engine.queryables.lock().unwrap().len(),
            router.engine.tokens.lock().unwrap().len(),
        )
    };
    let subscriber = engine
        .declare_entity_on_wire(
            "wz/port/one/s",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(|_: &wz_session_core::sink::SampleRef<'_>| {}),
            },
        )
        .expect("a node has subscribers")
        .id;
    let queryable = engine
        .declare_entity_on_wire(
            "wz/port/one/q",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Queryable {
                history: false,
                complete: false,
                allowed_origin: Locality::Any,
                sink: QueryableSink::shared(|_: &QueryRef<'_>, _: QueryRow| {}),
            },
        )
        .expect("a node has queryables")
        .id;
    let token = engine
        .declare_entity_on_wire(
            "wz/port/one/t",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Token,
        )
        .expect("a node has tokens")
        .id;
    assert_eq!(counts(), (1, 1, 1), "CONTROL: one of each kind stands");
    let sub_words = engine
        .entity_key_loan(subscriber)
        .expect("a subscription keeps the words of its key's loan");
    assert_ne!(
        Some(sub_words),
        engine.entity_key_loan(queryable),
        "each entity its own"
    );
    assert!(
        engine.entity_key_loan(queryable).is_some(),
        "and a queryable"
    );
    assert_eq!(
        engine.entity_key_loan(token),
        None,
        "no door lends a token's key"
    );
    assert!(engine.entity_key(token).is_absent(), "nor its key");
    assert_eq!(
        // SAFETY: the subscription's box, which stands while it does.
        unsafe { engine.key_of_loan(sub_words) },
        engine.entity_key(subscriber),
        "the words' box names their subscription"
    );
    let key = engine.entity_key(subscriber);
    // SAFETY: the view names the entry's text, which stands while the subscription does.
    let text = unsafe { core::slice::from_raw_parts(key.start, key.len) };
    assert_eq!(
        text, b"wz/port/one/s",
        "the subscription's key, read off its entry"
    );

    engine.undeclare_entity(token);
    assert_eq!(counts(), (1, 1, 0), "the token's row takes the token alone");
    assert!(
        router.liveliness.alive("wz/port/one/**").is_empty(),
        "the token is gone"
    );
    engine.undeclare_entity(queryable);
    assert_eq!(
        counts(),
        (1, 0, 0),
        "the queryable's row takes the queryable alone"
    );
    assert_eq!(
        engine.entity_key_loan(queryable),
        None,
        "a queryable retracted keeps none"
    );
    engine.undeclare_entity(token);
    engine.undeclare_entity(queryable);
    assert_eq!(counts(), (1, 0, 0), "a row retracted already takes nothing");
    engine.undeclare_entity(subscriber);
    assert_eq!(counts(), (0, 0, 0), "the subscriber's row takes it");
}

/// A group joined on a node whose event subscriber takes the last entity id is refused when its
/// queryable finds none left, and the subscriber it had declared is retracted with the refusal.
#[cfg(feature = "group")]
#[test]
fn a_group_whose_queryable_is_refused_retracts_its_event_subscriber() {
    let router = open_node();
    router
        .engine
        .next_entity_id
        .store(u64::from(u32::MAX), Ordering::Relaxed);

    let joined = crate::group::NodeGroup::join(
        &router,
        "wz/port/group".to_owned(),
        wz_session_core::group_membership::Member::new("one"),
        wz_runtime_tokio::qos::Priority::DEFAULT,
    );
    assert!(
        matches!(
            joined,
            Err(crate::group::NodeGroupError::Refused(
                "the member's queryable was refused"
            ))
        ),
        "the join is refused at its queryable"
    );
    assert_eq!(
        router.engine.entity_id(),
        None,
        "the event subscriber took the last id"
    );
    assert!(
        router.engine.subscriptions.lock().unwrap().is_empty(),
        "the event subscriber is retracted with the refusal"
    );
    assert!(router.engine.queryables.lock().unwrap().is_empty());
}

/// A token declared through the port is told to a liveliness subscription made through the port
/// on the other node and on the node itself, and its retraction is told as a delete.
#[test]
fn a_token_and_a_liveliness_subscription_through_the_port_tell_each_other() {
    let (router, peer) = pair();
    let (engine, other) = (router.as_engine(), peer.as_engine());

    type Seen = Arc<Mutex<Vec<(LivelinessSampleKind, String)>>>;
    let watch = |engine: &Arc<wz_capi_port::PortEngine>, history: bool| -> (Seen, EntityRow) {
        let seen: Seen = Arc::default();
        let sink = Arc::clone(&seen);
        let id = engine
            .declare_entity_on_wire(
                "wz/port/live/**",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::LivelinessSubscriber {
                    history,
                    sink: wz_capi_port::LivelinessSink::shared(
                        move |sample: LivelinessSample<'_>| {
                            sink.lock()
                                .unwrap()
                                .push((sample.kind, sample.keyexpr.to_owned()));
                        },
                    ),
                },
            )
            .expect("a node has liveliness subscriptions")
            .id;
        (seen, id)
    };
    // With its history: the client's interest may reach the node after the token is declared, and
    // a subscription that asked for no history is then told of nothing, which is the registry's
    // say and not the node's. What the node answers a history interest with is the node's.
    let (on_peer, peer_sub) = watch(&other, true);
    let (on_router, router_sub) = watch(&engine, false);

    let token = engine
        .declare_entity_on_wire(
            "wz/port/live/router",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Token,
        )
        .map(|declared| declared.id)
        .expect("a node has tokens");
    let put = (LivelinessSampleKind::Put, "wz/port/live/router".to_owned());
    assert!(
        eventually(|| on_peer.lock().unwrap().contains(&put)),
        "the peer's subscription was not told of the token"
    );
    assert!(
        eventually(|| on_router.lock().unwrap().contains(&put)),
        "the node's own subscription was not told of its own token"
    );

    engine.undeclare_entity(token);
    let delete = (
        LivelinessSampleKind::Delete,
        "wz/port/live/router".to_owned(),
    );
    assert!(
        eventually(|| on_peer.lock().unwrap().contains(&delete)),
        "the peer's subscription was not told the token went"
    );
    assert!(
        eventually(|| on_router.lock().unwrap().contains(&delete)),
        "the node's own subscription was not told its token went"
    );

    // A subscription made with its history is told of the token that is already alive, and one
    // that was undeclared is told of nothing more.
    let alive = engine
        .declare_entity_on_wire(
            "wz/port/live/again",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Token,
        )
        .map(|declared| declared.id)
        .expect("a node has tokens");
    let (with_history, history_sub) = watch(&other, true);
    let again = (LivelinessSampleKind::Put, "wz/port/live/again".to_owned());
    assert!(
        eventually(|| with_history.lock().unwrap().contains(&again)),
        "a subscription with history was not told of the token that was alive"
    );
    other.undeclare_entity(peer_sub);
    let told = on_peer.lock().unwrap().len();
    engine.undeclare_entity(alive);
    assert!(
        eventually(|| with_history.lock().unwrap().contains(&(
            LivelinessSampleKind::Delete,
            "wz/port/live/again".to_owned()
        ))),
        "the subscription still made was not told the token went"
    );
    assert_eq!(
        on_peer.lock().unwrap().len(),
        told,
        "an undeclared liveliness subscription was told"
    );
    other.undeclare_entity(history_sub);
    engine.undeclare_entity(router_sub);
}

/// A liveliness get through the port finds the tokens alive that meet its key, the other node's
/// and the node's own, in one leg that ends on the face's thread after the get returns (a node
/// that asks no router ends it at the face's next turn, as upstream tells a get's end by its
/// callback and not by the call's return); a token that went is found no more, and a key nothing
/// meets finds nothing.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_get_through_the_port_finds_the_tokens_alive() {
    let (router, peer) = pair();
    let (engine, other) = (router.as_engine(), peer.as_engine());

    /// Counts the end of a get: its one callback is let go when its last leg ended.
    struct Ended(Arc<AtomicUsize>);
    impl Drop for Ended {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    // The keys a get through the port finds, in order, read once the get has ended, and whether it
    // ended within the wait.
    let alive = |key: &str| -> (Vec<String>, bool) {
        let keys = Arc::new(Mutex::new(Vec::<String>::new()));
        let ended = Arc::new(AtomicUsize::new(0));
        let into = Arc::clone(&keys);
        let end = Ended(Arc::clone(&ended));
        let callback = wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
            let _ = &end;
            if reply.kind == ReplyKind::Put {
                into.lock().unwrap().push(reply.keyexpr.to_owned());
            }
        });
        engine
            .get(
                wz_capi_port::GetAsk {
                    keyexpr: key,
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Tokens {
                        timeout_ms: 0,
                        told: wz_session_core::reply_sink::DeadlineTold::Reply,
                    },
                },
                None,
                callback,
            )
            .expect("a node asks liveliness queries");
        let all_ended = eventually(|| ended.load(Ordering::SeqCst) == 1);
        let mut keys = keys.lock().unwrap().clone();
        keys.sort();
        (keys, all_ended)
    };

    let from_peer = other
        .declare_entity_on_wire(
            "wz/port/lg/peer",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Token,
        )
        .map(|declared| declared.id)
        .expect("a client has tokens");
    let _own = engine
        .declare_entity_on_wire(
            "wz/port/lg/router",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Token,
        )
        .map(|declared| declared.id)
        .expect("a node has tokens");
    let both = vec!["wz/port/lg/peer".to_owned(), "wz/port/lg/router".to_owned()];
    assert!(
        eventually(|| alive("wz/port/lg/**").0 == both),
        "a get through the port did not find the client's token and the node's own: {:?}",
        alive("wz/port/lg/**").0
    );
    assert!(alive("wz/port/lg/**").1, "a leg of the get never ended");
    assert_eq!(alive("wz/port/other/**").0, Vec::<String>::new());

    other.undeclare_entity(from_peer);
    assert!(
        eventually(|| alive("wz/port/lg/**").0 == ["wz/port/lg/router"]),
        "a get through the port still found the token the client retracted: {:?}",
        alive("wz/port/lg/**").0
    );
}

/// The matching listener of the port reads a subscriber of the other node: false with none, true
/// once one is declared there, false again once it is gone; and the status asked at a moment
/// says the same.
#[test]
fn a_matching_listener_through_the_port_follows_a_subscriber_of_the_other_node() {
    let (router, peer) = pair();
    let (engine, other) = (router.as_engine(), peer.as_engine());

    let told: Arc<Mutex<Vec<bool>>> = Arc::default();
    let sink = Arc::clone(&told);
    let listener = engine
        .declare_matching_listener(
            FilterPlane::Subscribers,
            "wz/port/match/a",
            wz_capi_port::MatchingSink::shared(move |matching| sink.lock().unwrap().push(matching)),
            false,
        )
        .expect("a node holds every matching listener it is asked for");
    assert_eq!(
        engine.matching_status(
            FilterPlane::Subscribers,
            "wz/port/match/a",
            Locality::Remote
        ),
        Some(false)
    );

    let subscriber = other
        .declare_entity_on_wire(
            "wz/port/match/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: wz_capi_port::SubscriberSink::shared(
                    |_: &wz_session_core::sink::SampleRef<'_>| {},
                ),
            },
        )
        .expect("a node with ids left declares")
        .id;
    assert!(
        eventually(|| told.lock().unwrap().last() == Some(&true)),
        "the listener was not told a subscriber matched"
    );
    assert_eq!(
        engine.matching_status(
            FilterPlane::Subscribers,
            "wz/port/match/a",
            Locality::Remote
        ),
        Some(true)
    );
    // The same listener in a locality that excludes the other node's subscriber reads false.
    assert_eq!(
        engine.matching_status(
            FilterPlane::Subscribers,
            "wz/port/match/a",
            Locality::SessionLocal
        ),
        Some(false)
    );

    other.undeclare_entity(subscriber);
    assert!(
        eventually(|| told.lock().unwrap().last() == Some(&false)),
        "the listener was not told the subscriber went"
    );
    assert_eq!(
        engine.matching_status(
            FilterPlane::Subscribers,
            "wz/port/match/a",
            Locality::Remote
        ),
        Some(false)
    );

    // A listener that is undeclared is told of nothing more.
    engine.undeclare_matching_listener(listener);
    let count = told.lock().unwrap().len();
    let again = other
        .declare_entity_on_wire(
            "wz/port/match/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: wz_capi_port::SubscriberSink::shared(
                    |_: &wz_session_core::sink::SampleRef<'_>| {},
                ),
            },
        )
        .expect("a node with ids left declares")
        .id;
    assert!(eventually(|| {
        engine.matching_status(
            FilterPlane::Subscribers,
            "wz/port/match/a",
            Locality::Remote,
        ) == Some(true)
    }));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        told.lock().unwrap().len(),
        count,
        "an undeclared matching listener was told"
    );
    other.undeclare_entity(again);
}

/// A router node on loopback opened under `handed`, listening on a port it chooses.
fn open_node_under(handed: wz_session_core::policy::SessionPolicy) -> Arc<RouterState> {
    let plan = OpenPlan::resolve_under::<TokioEngine>(
        WhatAmI::Router,
        StatedEndpoints {
            connect: Vec::new(),
            listen: vec![format!(
                "tcp/127.0.0.1:{}",
                wz_runtime_tokio_test_support::free_port()
            )],
        },
        Some(r#"{ mode: "router", scouting: { multicast: { enabled: false } } }"#),
        |_| wz_session_core::policy_document::Resolved::unchanged(handed),
    )
    .expect("a document a router opens on");
    Arc::new(
        plan.into_arguments(abi_choices())
            .run_node(NodeRole::Router)
            .expect("the node opens"),
    )
}

/// A node counts its own subscriber, for a matching listener and a write filter that ask for the
/// session's own, only where its snapshot's `local-subscriber` is on, as a session does: zenoh-c's
/// snapshot counts it and zenoh-pico's does not. Turned red by a node that counts its own
/// entities whatever its snapshot (`counts_own` not read where a listener or a filter is
/// declared).
#[test]
fn a_node_counts_its_own_subscriber_only_under_its_local_subscriber_policy() {
    use wz_session_core::policy::{Original, SessionPolicy};
    for (original, own) in [(Original::ZenohC, true), (Original::ZenohPico, false)] {
        let handed = SessionPolicy::of_original(original);
        if handed.local_subscriber() != own {
            // The build's domain holds one value, which both originals open at.
            continue;
        }
        let node = open_node_under(handed);
        let engine = node.as_engine();
        let subscriber = engine
            .declare_entity_on_wire(
                "wz/port/own/**",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Subscriber {
                    allowed_origin: Locality::Any,
                    sink: wz_capi_port::SubscriberSink::shared(
                        |_: &wz_session_core::sink::SampleRef<'_>| {},
                    ),
                },
            )
            .expect("a node with ids left declares")
            .id;
        let told: Arc<Mutex<Vec<bool>>> = Arc::default();
        let sink = Arc::clone(&told);
        let listener = engine
            .declare_matching_listener(
                FilterPlane::Subscribers,
                "wz/port/own/a",
                wz_capi_port::MatchingSink::shared(move |matching| {
                    sink.lock().unwrap().push(matching)
                }),
                true,
            )
            .expect("a node holds every matching listener it is asked for");
        if own {
            assert!(
                eventually(|| told.lock().unwrap().last() == Some(&true)),
                "{original:?}: the listener was not told of the node's own subscriber"
            );
        } else {
            std::thread::sleep(Duration::from_millis(300));
            assert!(
                !told.lock().unwrap().contains(&true),
                "{original:?}: the listener counted the node's own subscriber"
            );
        }
        let filter = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                "wz/port/own/b",
                &WireKey::literal(),
                None,
                true,
                None,
            )
            .expect("a node keeps every filter")
            .id;
        assert_eq!(
            node.engine
                .filter_facts(filter)
                .map(|(_, _, counts)| counts),
            Some(own),
            "{original:?}: the filter's count of the node's own"
        );
        engine.undeclare_write_filter(filter);
        engine.undeclare_matching_listener(listener);
        engine.undeclare_entity(subscriber);
        node.close();
    }
}

/// A write filter's record keeps its entity's schema as given, a non-UTF-8 one included, and the
/// ABI's words in a box of the record's: its key loan, read back as the filter's key, and its
/// facts, zero when declared; none of them is answered once the filter is undeclared. The CONTROL
/// is a filter declared with no schema. Turned red by a schema kept as other bytes or not kept
/// (`schema`), a loan read back as no key (`loan`), or words answered past the filter (`gone`).
#[test]
fn a_write_filters_record_keeps_its_schema_and_words() {
    use wz_session_core::session_tables::{FILTER_FACTS_WORDS, KEY_LOAN_WORDS};

    let (router, _peer) = pair();
    let engine = router.as_engine();
    let schema = [0xff_u8, 0x00, 0xc3, 0x28];
    let declare = |key: &str, schema: Option<&[u8]>| {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                None,
                false,
                schema,
            )
            .expect("a node keeps every filter")
            .id
    };
    let filter = declare("wz/port/schema", Some(&schema));
    let plain = declare("wz/port/plain", None);
    // SAFETY: the filter stands while its schema is read.
    let kept = engine
        .filter_schema(filter)
        .map(|view| unsafe { view.bytes() }.to_vec());
    assert_eq!(kept.as_deref(), Some(&schema[..]), "schema");
    assert!(engine.filter_schema(plain).is_none(), "CONTROL");
    let loan = engine.filter_key_loan(filter).expect("the filter's words");
    let facts = engine.filter_facts(filter).expect("the filter's facts");
    // SAFETY: the words lie in the record's box, which stands, and nothing else reads them.
    unsafe {
        assert_eq!(*loan.as_ptr(), [0; KEY_LOAN_WORDS], "zero when declared");
        assert_eq!(
            *facts.as_ptr(),
            [0; FILTER_FACTS_WORDS],
            "zero when declared"
        );
    }
    // SAFETY: the filter's own words, which stand while it does.
    let key = unsafe { engine.key_of_loan(loan) };
    // SAFETY: the view names the record's text, which stands while the record does.
    let text = unsafe { core::slice::from_raw_parts(key.start, key.len) };
    assert_eq!(text, b"wz/port/schema", "loan");
    engine.undeclare_write_filter(filter);
    assert_eq!(engine.filter_key_loan(filter), None, "gone");
    assert_eq!(engine.filter_facts(filter), None, "gone");
    assert!(engine.filter_schema(filter).is_none(), "gone");
}

/// A write filter's undeclaration through the port retires the matching listeners declared on
/// it, each handler let go of by the time it returns, as zenoh-pico's filter takes its callbacks
/// with it, and a listener's own undeclaration, by its row through the one undeclaration of every
/// entity, returns with its handler let go of too and answers what it found. The CONTROL is a
/// listener of another filter, which stands until its own undeclaration. Turned red by a node that
/// refuses a listener on its filter, whose filter's listeners outlive it, or whose undeclaration
/// of a listener's row retracts nothing or answers it found what it did not.
#[test]
fn a_write_filters_undeclaration_through_the_port_retires_its_listeners() {
    let (router, _peer) = pair();
    let engine = router.as_engine();
    let filter = |key: &str| {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                None,
                false,
                None,
            )
            .expect("a node keeps every filter")
            .id
    };
    let (first, other) = (filter("wz/port/ret/1"), filter("wz/port/ret/2"));
    let (first_token, other_token) = (Arc::new(()), Arc::new(()));
    let first_alive = Arc::downgrade(&first_token);
    let other_alive = Arc::downgrade(&other_token);
    let on_first = engine
        .declare_filter_matching_listener(
            first,
            wz_capi_port::MatchingSink::shared(move |_matching: bool| {
                let _ = &first_token;
            }),
        )
        .expect("a node holds a listener on its filter");
    let on_other = engine
        .declare_filter_matching_listener(
            other,
            wz_capi_port::MatchingSink::shared(move |_matching: bool| {
                let _ = &other_token;
            }),
        )
        .expect("a node holds a listener on its filter");
    engine.undeclare_write_filter(first);
    assert!(
        first_alive.upgrade().is_none(),
        "the filter's listener went with it"
    );
    assert!(
        other_alive.upgrade().is_some(),
        "CONTROL: another filter's listener stands"
    );
    assert_eq!(
        engine.undeclare_entity(on_first),
        wz_capi_port::Retraction::Unknown,
        "a listener its filter retired is found no more"
    );
    assert_eq!(
        engine.undeclare_entity(on_other),
        wz_capi_port::Retraction::Retracted,
        "a standing listener is retracted by its row, as an entity is"
    );
    assert!(
        other_alive.upgrade().is_none(),
        "a listener's own undeclaration returns with its handler let go of"
    );
    assert_eq!(
        engine.undeclare_entity(on_other),
        wz_capi_port::Retraction::Unknown,
        "and once"
    );
    engine.undeclare_write_filter(other);
}

/// A matching listener undeclared through the port on another thread while its handler runs on
/// the node's face: the undeclaration returns only once the call has returned and the handler is
/// let go of. Turned red by an undeclaration that returns with the call running or the handler
/// held.
#[test]
fn a_listeners_undeclaration_through_the_port_waits_for_its_running_call() {
    let (router, peer) = pair();
    let (engine, other) = (router.as_engine(), peer.as_engine());
    let token = Arc::new(());
    let alive = Arc::downgrade(&token);
    let (entered_tx, entered) = std::sync::mpsc::channel::<()>();
    let (release, release_rx) = std::sync::mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    let listener = engine
        .declare_matching_listener(
            FilterPlane::Subscribers,
            "wz/port/wait/a",
            wz_capi_port::MatchingSink::shared(move |matching: bool| {
                let _ = &token;
                if matching {
                    let _ = entered_tx.lock().unwrap().send(());
                    let _ = release_rx.lock().unwrap().recv();
                }
            }),
            false,
        )
        .expect("a node holds every matching listener it is asked for");
    let _subscriber = other
        .declare_entity_on_wire(
            "wz/port/wait/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: wz_capi_port::SubscriberSink::shared(
                    |_: &wz_session_core::sink::SampleRef<'_>| {},
                ),
            },
        )
        .expect("a node with ids left declares")
        .id;
    entered
        .recv_timeout(WAIT)
        .expect("the listener is told a subscriber matched");
    let returned = Arc::new(AtomicBool::new(false));
    let undeclarer = {
        let engine = Arc::clone(&engine);
        let returned = Arc::clone(&returned);
        std::thread::spawn(move || {
            engine.undeclare_matching_listener(listener);
            returned.store(true, Ordering::SeqCst);
        })
    };
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        !returned.load(Ordering::SeqCst),
        "the undeclaration waits while the call runs"
    );
    assert!(alive.upgrade().is_some(), "CONTROL: the handler is held");
    release.send(()).expect("the call waits");
    undeclarer.join().expect("the undeclaration returns");
    assert!(
        alive.upgrade().is_none(),
        "it returned with the handler let go of"
    );
}

/// The face watch of the port is told of a link as it comes up and as it goes down, with the
/// peer's identity, and the snapshots list the face while it is up. A watch that was removed is
/// told of nothing, and says it was gone the second time it is removed.
#[test]
fn a_face_watch_through_the_port_is_told_of_a_link_coming_and_going() {
    let router = open_node();
    let engine = router.as_engine();
    assert!(engine.face_snapshots().is_empty());
    assert!(!engine.has_router_peer());

    /// What a watch was told of a face: the kind, the peer's zid and its role in wire form.
    type Told = Vec<(FaceEventKind, [u8; 16], u8)>;
    let events: Arc<Mutex<Told>> = Arc::default();
    let sink = Arc::clone(&events);
    let watch = engine
        .watch_faces(FaceEventSink::of_arc(Arc::new(
            move |kind: FaceEventKind, face: &FaceSnapshot| {
                sink.lock().unwrap().push((kind, face.zid, face.whatami));
            },
        )))
        .expect("an open node watches its faces");

    let locator = router.listen_locators()[0].clone();
    let peer = Client::open(vec![locator]);
    let peer_zid = peer.as_engine().zid();
    assert!(
        eventually(|| events
            .lock()
            .unwrap()
            .iter()
            .any(|(kind, zid, _)| *kind == FaceEventKind::Up && *zid == peer_zid)),
        "the watch was not told the peer's link came up"
    );
    // A client is role 2 in its 2-bit wire form, a router role 0.
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .any(|(_, zid, whatami)| *zid == peer_zid && *whatami == 2));
    assert!(engine
        .face_snapshots()
        .iter()
        .any(|face| face.zid == peer_zid));
    assert_eq!(
        engine.peer_identities(),
        vec![(peer_zid.to_vec(), 2)],
        "the identities of the faces are the client's"
    );
    // The client has a router at the other end of its link, the node has a client.
    assert!(peer.as_engine().has_router_peer());
    assert!(!engine.has_router_peer());

    peer.close();
    assert!(
        eventually(|| events
            .lock()
            .unwrap()
            .iter()
            .any(|(kind, zid, _)| *kind == FaceEventKind::Down && *zid == peer_zid)),
        "the watch was not told the peer's link went down"
    );
    assert!(eventually(|| engine.face_snapshots().is_empty()));

    assert!(engine.unwatch_faces(watch));
    assert!(!engine.unwatch_faces(watch), "a watch that is gone says so");
    let told = events.lock().unwrap().len();
    let again = Client::open(vec![router.listen_locators()[0].clone()]);
    assert!(eventually(|| !engine.face_snapshots().is_empty()));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        events.lock().unwrap().len(),
        told,
        "a watch that was removed was told"
    );
    again.close();
}

/// A node that dials a node: a router and a peer node each dial a router node, and each holds
/// the other as a face with the other's role. This is the link two nodes of a mesh make, which
/// the registry client of the tests above is not.
#[test]
fn a_node_that_dials_a_node_holds_it_as_a_face() {
    // (the dialling node's role, its wire form as the router node reads it)
    for (role, wire) in [(NodeRole::Router, 0u8), (NodeRole::Peer, 1u8)] {
        let router = open_node();
        let locator = router
            .listen_locators()
            .first()
            .expect("the router listens")
            .clone();
        let dialler = open_node_as(role, vec![locator]);
        let (engine, other) = (router.as_engine(), dialler.as_engine());
        let dialler_zid = other.zid();
        assert!(
            eventually(|| !engine.face_snapshots().is_empty() && !other.face_snapshots().is_empty()),
            "a {role:?} node's link to a router node did not come up: the router holds {} \
             face(s), the dialling node holds {}",
            engine.face_snapshots().len(),
            other.face_snapshots().len()
        );
        assert_eq!(
            engine.peer_identities(),
            vec![(dialler_zid.to_vec(), wire)],
            "the router node holds the {role:?} node as a face of its role"
        );
        assert_eq!(
            other.peer_identities(),
            vec![(engine.zid().to_vec(), 0)],
            "the {role:?} node holds the router node as a router"
        );
        assert!(other.has_router_peer());
        dialler.close();
        assert!(
            eventually(|| engine.face_snapshots().is_empty()),
            "the router node kept the face of a {role:?} node that closed"
        );
        router.close();
    }
}

/// A node numbers none of its links, retries and reserves nothing and addresses no query to one
/// node, so every operation that states one of those is refused by name and makes nothing, and the
/// same operation stating none is taken: the router engine's answer to the policies, which never
/// takes a stated call as if nothing were stated.
#[test]
fn a_node_refuses_each_statement_by_name_and_takes_a_call_that_states_none() {
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::link_restriction::LinkRestriction;
    use wz_session_core::sink::SampleRef;

    let router = open_node();
    let engine = router.as_engine();
    let key = "wz/port/links";
    let one = LinkRestriction::only([1]).expect("one slot");
    let retry = AdmissionRetry {
        attempts: 2,
        delay_ms: 5,
    };

    for (stated, named) in [
        (
            PublishOptions::put().with_links(one),
            StatementNotHonoured::Links,
        ),
        (
            PublishOptions::put().with_admission_retry(retry),
            StatementNotHonoured::AdmissionRetry,
        ),
        (
            PublishOptions::put().with_atomic_tx(),
            StatementNotHonoured::AtomicTx,
        ),
    ] {
        assert_eq!(
            engine.publish_on_wire_all(key, &WireKey::literal(), b"v", &stated),
            Err(FanoutError::NotHonoured(named)),
            "a publish that states {named:?}"
        );
    }
    assert!(engine
        .publish_on_wire_all(key, &WireKey::literal(), b"v", &PublishOptions::put())
        .is_ok());

    let called = Arc::new(AtomicUsize::new(0));
    for (stated, named) in [
        (
            QueryOptions::default().with_links(one),
            StatementNotHonoured::Links,
        ),
        (
            QueryOptions::default().with_target_peer([0xc7]),
            StatementNotHonoured::TargetPeer,
        ),
    ] {
        assert_eq!(
            engine.get(
                wz_capi_port::GetAsk {
                    keyexpr: key,
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Query(&stated)
                },
                None,
                {
                    let into = Arc::clone(&called);
                    wz_capi_port::ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                        into.fetch_add(1, Ordering::SeqCst);
                    })
                }
            ),
            Err(Refusal::NotHonoured(named)),
            "a get that states {named:?} is refused by that statement and asks no link"
        );
    }
    assert_eq!(
        called.load(Ordering::SeqCst),
        0,
        "no reply reached a get that states something"
    );
    assert_eq!(
        engine.get(
            wz_capi_port::GetAsk {
                keyexpr: key,
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Query(&QueryOptions::default())
            },
            None,
            wz_capi_port::ReplyCallback::shared(|_: &ReplyRef<'_>| {})
        ),
        Ok(1),
        "a get that states no set is the node's one leg"
    );

    let sink = || SubscriberSink::shared(|_: &SampleRef<'_>| {});
    assert_eq!(
        engine.declare_entity_on_link_set(
            key,
            WireKey::literal(),
            one,
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: sink()
            }
        ),
        Err(Refusal::NotHonoured(StatementNotHonoured::Links)),
        "a limited subscriber"
    );
    let taken = engine
        .declare_entity_on_link_set(
            key,
            WireKey::literal(),
            LinkRestriction::Any,
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: sink(),
            },
        )
        .expect("no set is never refused, and a node has an id for a subscriber")
        .id;
    engine.undeclare_entity(taken);

    assert_eq!(
        engine
            .declare_entity_on_link_set(
                key,
                WireKey::literal(),
                one,
                None,
                wz_capi_port::EntityOrder::Token
            )
            .map(|declared| declared.id),
        Err(Refusal::NotHonoured(StatementNotHonoured::Links)),
        "a limited token"
    );
    let token = engine
        .declare_entity_on_link_set(
            key,
            WireKey::literal(),
            LinkRestriction::Any,
            None,
            wz_capi_port::EntityOrder::Token,
        )
        .map(|declared| declared.id)
        .expect("no set is never refused, and a node has an id for a token");
    engine.undeclare_entity(token);

    router.close();
}

/// One ask's legs: the Put replies they are handed, whether the ask's one callback was let go of,
/// and whether it had been handed a Put when it was. The engine lets go of the callback once,
/// when the ask's last leg ended, whatever number of legs it issued.
#[derive(Default)]
struct Legs {
    replies: Mutex<Vec<Vec<u8>>>,
    ended: AtomicUsize,
    answered_ended: AtomicUsize,
}

/// An ask's end, counted when its callback is let go of. `answered` tells an ask a queryable
/// answered from one that reached none.
struct LegEnd {
    legs: Arc<Legs>,
    answered: AtomicBool,
}

impl Drop for LegEnd {
    fn drop(&mut self) {
        if *self.answered.get_mut() {
            self.legs.answered_ended.fetch_add(1, Ordering::SeqCst);
        }
        self.legs.ended.fetch_add(1, Ordering::SeqCst);
    }
}

/// Ask `key` once through `asker`'s port, its replies consolidated as `consolidation` says: how
/// many legs were issued, and what they are handed.
fn ask_counting_legs(
    asker: &Arc<wz_capi_port::PortEngine>,
    key: &str,
    consolidation: ConsolidationMode,
) -> (usize, Arc<Legs>) {
    let legs = Arc::new(Legs::default());
    let options = QueryOptions::default().with_consolidation(consolidation);
    let issued = asker
        .get(
            wz_capi_port::GetAsk {
                keyexpr: key,
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Query(&options),
            },
            None,
            {
                let end = LegEnd {
                    legs: Arc::clone(&legs),
                    answered: AtomicBool::new(false),
                };
                wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    if reply.kind == ReplyKind::Put {
                        end.answered.store(true, Ordering::SeqCst);
                        end.legs
                            .replies
                            .lock()
                            .unwrap()
                            .push(reply.payload.to_vec());
                    }
                })
            },
        )
        .expect("the engine asks queries");
    (issued, legs)
}

/// Declare on `keeper` a queryable under `key` whose handler keeps each query and answers none,
/// and ask it through `asker` until a query is kept, its replies consolidated as `consolidation`
/// says, by the row its call is handed (`keep_query`). The kept query is answered through the
/// keeper's port by the row the keep returns (`answer_query`) and the leg it answers stays open;
/// the ask's one callback is let go of once the keep is released (`release_query`), `holds` (what
/// the keeper keeps) is none after, and a keep released answers nothing more. With no consolidation the reply is handed over while the query is kept; with
/// `Latest` it is held until the query ends, as zenoh's session holds each key's newest reply
/// (`zenoh/src/api/session.rs` @ `ConsolidationMode::Auto | ConsolidationMode::Latest => {`).
fn a_kept_query_answers_and_ends_through_the_port(
    keeper: &Arc<wz_capi_port::PortEngine>,
    asker: &Arc<wz_capi_port::PortEngine>,
    key: &str,
    holds: impl Fn() -> usize,
    consolidation: ConsolidationMode,
) {
    let kept: Arc<Mutex<Vec<(String, QueryRow)>>> = Arc::default();
    let into = Arc::clone(&kept);
    let engine = Arc::downgrade(keeper);
    let queryable = keeper
        .declare_entity_on_wire(
            &format!("{key}/*"),
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Queryable {
                history: false,
                complete: false,
                allowed_origin: Locality::Any,
                sink: QueryableSink::shared(move |query: &QueryRef<'_>, row: QueryRow| {
                    let held = engine
                        .upgrade()
                        .expect("the keeper outlives the calls of its queryable")
                        .keep_query(row)
                        .expect("room to keep the query")
                        .expect("the query this handler answers");
                    into.lock().unwrap().push((query.keyexpr.to_owned(), held));
                }),
            },
        )
        .expect("a session has queryables")
        .id;

    // Each ask names a key of its own, so the keep of the last one is told from a keep of an
    // earlier ask that arrived late.
    let deadline = Instant::now() + WAIT;
    let mut attempt = 0_u32;
    let (asked, issued, legs, held) = loop {
        attempt += 1;
        let asked = format!("{key}/{attempt}");
        let (issued, legs) = ask_counting_legs(asker, &asked, consolidation);
        let kept_of = || {
            kept.lock()
                .unwrap()
                .iter()
                .find(|(of, _)| *of == asked)
                .map(|(_, held)| *held)
        };
        let waited = Instant::now() + Duration::from_millis(500);
        while kept_of().is_none() && Instant::now() < waited {
            std::thread::sleep(Duration::from_millis(10));
        }
        if let Some(held) = kept_of() {
            break (asked, issued, legs, held);
        }
        assert!(
            Instant::now() < deadline,
            "no query reached the keeping queryable"
        );
    };
    assert!(holds() >= 1, "the keeper keeps the query");
    assert!(issued >= 1, "the ask issued a leg");
    assert_eq!(
        legs.ended.load(Ordering::SeqCst),
        0,
        "the ask is open while its query is kept"
    );

    keeper
        .answer_query(held, &asked, &mut |out| {
            out.send(AnswerParts::keyed(&asked, b"kept"))
                .expect("a reply on the query's own key");
        })
        .expect("a kept query is answered by the row its keep returned");
    let latest = consolidation == ConsolidationMode::Latest;
    if latest {
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            legs.replies.lock().unwrap().is_empty(),
            "a Latest query handed a reply over before its end"
        );
    } else {
        assert!(
            eventually(|| !legs.replies.lock().unwrap().is_empty()),
            "the reply made through the port did not arrive"
        );
        assert_eq!(legs.replies.lock().unwrap()[0], b"kept".to_vec());
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(
        legs.answered_ended.load(Ordering::SeqCst),
        0,
        "the ask the kept query answered ended while its query was kept"
    );

    let all: Vec<QueryRow> = kept
        .lock()
        .unwrap()
        .drain(..)
        .map(|(_, held)| held)
        .collect();
    for each in all {
        keeper.release_query(each);
    }
    assert!(
        eventually(|| legs.ended.load(Ordering::SeqCst) == 1),
        "the ask's callback was not let go of once its keep was released"
    );
    assert_eq!(
        legs.answered_ended.load(Ordering::SeqCst),
        1,
        "the ask the kept query answered ended with the release"
    );
    if latest {
        assert_eq!(
            *legs.replies.lock().unwrap(),
            [b"kept".to_vec()],
            "a Latest query hands its key's reply over at its end"
        );
    }
    assert_eq!(holds(), 0, "a keep released is kept no more");

    let mut answered = false;
    assert_eq!(
        keeper.answer_query(held, &asked, &mut |_out| answered = true),
        Err(wz_session_core::query_sink::ReplyError::NoQuery),
        "the row of a keep released names no query"
    );
    assert!(!answered, "a keep released was answered");
    keeper.undeclare_entity(queryable);
}

/// A get asked through `asker`'s port under a token, of a queryable of `keeper` that keeps the
/// query and answers nothing: the token's cancel ends the get while the query is still kept, and
/// returns once the get's callback was let go of, the engine holding the get's fan until after it;
/// a get asked under a token already cancelled is refused `Cancelled` and let go of in the call.
fn a_get_under_a_token_is_ended_by_its_cancel_through_the_port(
    keeper: &Arc<wz_capi_port::PortEngine>,
    asker: &Arc<wz_capi_port::PortEngine>,
    key: &str,
) {
    use wz_capi_port::cancellation::{CancellationToken, TokenRef};

    let kept: Arc<Mutex<Vec<(String, QueryRow)>>> = Arc::default();
    let into = Arc::clone(&kept);
    let engine = Arc::downgrade(keeper);
    let queryable = keeper
        .declare_entity_on_wire(
            &format!("{key}/*"),
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Queryable {
                history: false,
                complete: false,
                allowed_origin: Locality::Any,
                sink: QueryableSink::shared(move |query: &QueryRef<'_>, row: QueryRow| {
                    let held = engine
                        .upgrade()
                        .expect("the keeper outlives the calls of its queryable")
                        .keep_query(row)
                        .expect("room to keep the query")
                        .expect("the query this handler answers");
                    into.lock().unwrap().push((query.keyexpr.to_owned(), held));
                }),
            },
        )
        .expect("a session has queryables")
        .id;
    let ask = |asked: &str, token: &wz_capi_port::lodge::Strong<CancellationToken>| {
        let legs = Arc::new(Legs::default());
        let end = LegEnd {
            legs: Arc::clone(&legs),
            answered: AtomicBool::new(false),
        };
        let issued = asker.get(
            wz_capi_port::GetAsk {
                keyexpr: asked,
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Query(&QueryOptions::default()),
            },
            Some(TokenRef::shared(token.clone())),
            wz_capi_port::ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                let _held = &end;
            }),
        );
        (issued, legs)
    };

    // Each ask names a key of its own, under a token of its own, so the keep of the last one is
    // told from a keep of an earlier ask that arrived late.
    let deadline = Instant::now() + WAIT;
    let mut attempt = 0_u32;
    let (token, legs) = loop {
        attempt += 1;
        let asked = format!("{key}/{attempt}");
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, legs) = ask(&asked, &token);
        assert!(issued.is_ok(), "{issued:?}");
        let waited = Instant::now() + Duration::from_millis(500);
        let is_kept = || kept.lock().unwrap().iter().any(|(of, _)| *of == asked);
        while !is_kept() && Instant::now() < waited {
            std::thread::sleep(Duration::from_millis(10));
        }
        if is_kept() {
            break (token, legs);
        }
        assert!(
            Instant::now() < deadline,
            "no query reached the keeping queryable"
        );
    };
    assert_eq!(
        legs.ended.load(Ordering::SeqCst),
        0,
        "CONTROL: the get is open while its query is kept"
    );
    let cancelling = token.clone();
    let (cancelled_tx, cancelled) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        cancelling.cancel();
        let _ = cancelled_tx.send(());
    });
    cancelled
        .recv_timeout(WAIT)
        .expect("the cancel returned while the query is kept");
    assert_eq!(
        legs.ended.load(Ordering::SeqCst),
        1,
        "the cancel returned once the get's callback was let go of"
    );
    assert_eq!(token.active(), 0, "the get's fan was let go of");
    assert!(!kept.lock().unwrap().is_empty(), "the query is still kept");

    let (issued, refused) = ask(&format!("{key}/cancelled"), &token);
    assert_eq!(issued, Err(Refusal::Cancelled));
    assert_eq!(
        refused.ended.load(Ordering::SeqCst),
        1,
        "a refused get's callback is let go of in the call"
    );

    let all: Vec<QueryRow> = kept
        .lock()
        .unwrap()
        .drain(..)
        .map(|(_, held)| held)
        .collect();
    for each in all {
        keeper.release_query(each);
    }
    keeper.undeclare_entity(queryable);
}

/// A get of the node asked under a token, the registry's client keeping its query: the node keeps
/// the get's fan with its callback and its cancel ends the node's query. Turned red by a node that
/// refuses a get's token or keeps no fan of it (`fan_on` in the node's `get`), or one that lets
/// the fan go before the callback (`fan_undo::holding_fan`).
#[test]
fn a_get_of_the_node_under_a_token_is_ended_by_its_cancel() {
    let (router, peer) = pair();
    a_get_under_a_token_is_ended_by_its_cancel_through_the_port(
        &peer.as_engine(),
        &router.as_engine(),
        "wz/port/token/node",
    );
    peer.close();
    router.close();
}

/// The same of the registry's client asking, the node keeping the query: the registry holds the
/// get's fan in its record of the get (`PlacedGet`), after the callback.
#[test]
fn a_get_of_the_registry_under_a_token_is_ended_by_its_cancel() {
    let (router, peer) = pair();
    a_get_under_a_token_is_ended_by_its_cancel_through_the_port(
        &router.as_engine(),
        &peer.as_engine(),
        "wz/port/token/registry",
    );
    peer.close();
    router.close();
}

/// A query a node's own queryable keeps past its handler is answered and ended through the node's
/// port, the registry's client asking.
#[test]
fn a_query_the_node_keeps_is_answered_and_ended_through_its_port() {
    let (router, peer) = pair();
    a_kept_query_answers_and_ends_through_the_port(
        &router.as_engine(),
        &peer.as_engine(),
        "wz/port/kept/node",
        || router.engine.kept.kept(),
        ConsolidationMode::None,
    );
    peer.close();
    router.close();
}

/// A query of the registry's client of the default mode (`Latest`) that the node keeps hands the
/// reply made through the node's port over at its end, not before.
#[test]
fn a_latest_query_the_node_keeps_is_answered_at_its_end() {
    let (router, peer) = pair();
    a_kept_query_answers_and_ends_through_the_port(
        &router.as_engine(),
        &peer.as_engine(),
        "wz/port/kept/latest-node",
        || router.engine.kept.kept(),
        ConsolidationMode::Latest,
    );
    peer.close();
    router.close();
}

/// A query a queryable of the registry keeps past its handler is answered on the face it came in
/// on and ended through the registry's port, the node asking.
#[cfg(feature = "queryable")]
#[test]
fn a_query_the_registry_keeps_is_answered_and_ended_through_its_port() {
    let (router, peer) = pair();
    a_kept_query_answers_and_ends_through_the_port(
        &peer.as_engine(),
        &router.as_engine(),
        "wz/port/kept/registry",
        || peer.0.shared.kept_queries.kept(),
        ConsolidationMode::None,
    );
    peer.close();
    router.close();
}

/// A query of the node's own face of the default mode (`Latest`) that the registry keeps hands the
/// reply over at its end, as the registry's client does: the node consolidates the replies of its
/// get as a session does. Turned red by a node whose get hands every reply over as it comes.
#[cfg(feature = "queryable")]
#[test]
fn a_latest_query_of_the_node_the_registry_keeps_is_answered_at_its_end() {
    let (router, peer) = pair();
    a_kept_query_answers_and_ends_through_the_port(
        &peer.as_engine(),
        &router.as_engine(),
        "wz/port/kept/latest-registry",
        || peer.0.shared.kept_queries.kept(),
        ConsolidationMode::Latest,
    );
    peer.close();
    router.close();
}

/// A node keeps nothing by a row outside a call of its queryables, neither by a call's row nor by
/// one of a keep, and refuses a keep once the node is closed. Turned red by a `keep_query` that
/// keeps where no call of the row runs, or one that reads the closed flag after the call.
#[test]
fn a_node_keeps_nothing_by_a_row_outside_a_call_and_refuses_once_closed() {
    let router = open_node();
    let engine = router.as_engine();
    for generation in [wz_capi_port::CALL_ROWS | 1, 1] {
        assert_eq!(
            engine.keep_query(QueryRow { generation, rid: 1 }),
            Ok(None),
            "outside a call there is no query to keep"
        );
    }
    router.close();
    assert_eq!(
        engine.keep_query(QueryRow {
            generation: wz_capi_port::CALL_ROWS | 1,
            rid: 1
        }),
        Err(Refusal::Closed),
        "a closed node keeps nothing"
    );
    assert_eq!(router.engine.kept.kept(), 0);
}

/// The port's shared-memory publication, over links that negotiated shared memory.
#[cfg(feature = "session-extshm")]
mod shared_memory {
    use wz_runtime_tokio::shm_buffer::IssuedBuffer;
    use wz_session_core::query_sink::AnswerParts;
    use wz_session_core::sink::SampleRef;

    use super::*;

    /// What a document states for a session to offer shared memory.
    const SHM_ENABLED: &str = ", transport: { shared_memory: { enabled: true } }";

    const KEY: &str = "wz/port/shm";
    const BODY: &[u8] = b"a chunk the node published";

    /// A router node on loopback that offers shared memory to the sessions it accepts.
    fn open_node_offering_shm() -> Arc<RouterState> {
        let plan = plan_stating(
            WhatAmI::Router,
            "router",
            Vec::new(),
            vec![format!(
                "tcp/127.0.0.1:{}",
                wz_runtime_tokio_test_support::free_port()
            )],
            SHM_ENABLED,
        );
        Arc::new(
            plan.into_arguments(abi_choices_offering(true))
                .run_node(NodeRole::Router)
                .expect("the node opens"),
        )
    }

    /// A registry client that dials `connect` and offers shared memory.
    fn client_offering_shm(connect: Vec<String>) -> Client {
        let plan = plan_stating(WhatAmI::Client, "client", connect, Vec::new(), SHM_ENABLED);
        Client(
            plan.into_arguments(abi_choices_offering(true))
                .run()
                .expect("the client opens"),
        )
    }

    /// What a subscriber was handed: each payload, and whether it came as a chunk of shared
    /// memory rather than as bytes.
    type Got = Arc<Mutex<Vec<(Vec<u8>, bool)>>>;

    fn subscribe(engine: &Arc<wz_capi_port::PortEngine>) -> (Got, EntityRow) {
        let got: Got = Arc::default();
        let sink = Arc::clone(&got);
        let id = engine.declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: wz_capi_port::SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let shared = sample
                        .payload_shared
                        .and_then(|bytes| bytes.shm_chunk())
                        .is_some();
                    sink.lock().unwrap().push((sample.payload.to_vec(), shared));
                }),
            },
        );
        (got, id.expect("a node with ids left declares").id)
    }

    /// A chunk published through the port goes to a client that negotiated shared memory as the
    /// chunk, to a client that did not as its bytes, and to the node's own subscriber as the
    /// chunk; and the port says it has a peer of shared memory only once such a client is linked.
    #[test]
    fn a_chunk_published_through_the_port_reaches_a_shm_peer_as_the_chunk_and_another_as_bytes() {
        let node = open_node_offering_shm();
        let engine = node.as_engine();
        let locator = node.listen_locators()[0].clone();

        let plain = Client::open(vec![locator.clone()]);
        assert!(eventually(|| engine.face_snapshots().len() == 1));
        assert!(
            !engine.has_shm_peer(),
            "the port has a peer of shared memory while its one client offered none"
        );
        let shared = client_offering_shm(vec![locator]);
        assert!(
            eventually(|| engine.has_shm_peer()),
            "the port has no peer of shared memory with a client that offered it linked"
        );

        let (on_shared, _) = subscribe(&shared.as_engine());
        let (on_plain, _) = subscribe(&plain.as_engine());
        let (on_node, _) = subscribe(&engine);

        let mut chunk = IssuedBuffer::alloc(BODY.len()).expect("a POSIX segment");
        chunk.write(BODY);
        let chunk = Arc::new(chunk);
        // The clients' subscriptions reach the node over their links; until they have, a
        // publication has fewer faces to go to, so it is sent again until each has one.
        let deadline = Instant::now() + WAIT;
        let told = |got: &Got| !got.lock().unwrap().is_empty();
        while !(told(&on_shared) && told(&on_plain) && told(&on_node)) && Instant::now() < deadline
        {
            engine
                .publish_shm_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    chunk.send_handle(),
                    &PublishOptions::default(),
                )
                .expect("a node publishes a chunk");
            std::thread::sleep(Duration::from_millis(100));
        }

        let first = |got: &Got, who: &str| {
            got.lock()
                .unwrap()
                .first()
                .cloned()
                .unwrap_or_else(|| panic!("{who} was handed nothing"))
        };
        assert_eq!(
            first(&on_shared, "the client of shared memory"),
            (BODY.to_vec(), true),
            "the client that negotiated shared memory was not handed the chunk"
        );
        assert_eq!(
            first(&on_plain, "the client without shared memory"),
            (BODY.to_vec(), false),
            "the client that negotiated no shared memory was not handed the bytes"
        );
        assert_eq!(
            first(&on_node, "the node's own subscriber"),
            (BODY.to_vec(), true),
            "the node's own subscriber was not handed the chunk"
        );
        shared.close();
        plain.close();
        node.close();
    }

    const ASKED: &str = "wz/port/shm/q";

    /// What a queryable was asked with: each query's value, and whether it was handed as a chunk
    /// of shared memory rather than as bytes.
    fn answer(engine: &Arc<wz_capi_port::PortEngine>) -> (Got, EntityRow) {
        let got: Got = Arc::default();
        let sink = Arc::clone(&got);
        let id = engine
            .declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Queryable { history: false, complete: // Not complete, so that a query of best matching is routed to every one.
                false, allowed_origin: Locality::Any, sink: QueryableSink::shared(
                    move |query: &QueryRef<'_>, _row: QueryRow| {
                        let shared = query
                            .payload_shared
                            .and_then(|bytes| bytes.shm_chunk())
                            .is_some();
                        sink.lock()
                            .unwrap()
                            .push((query.payload.unwrap_or_default().to_vec(), shared));
                    },
                ) },
            )
            .expect("a session has queryables")
            .id;
        (got, id)
    }

    /// A chunk with [`BODY`] in it.
    fn chunk() -> Arc<IssuedBuffer> {
        let mut chunk = IssuedBuffer::alloc(BODY.len()).expect("a POSIX segment");
        chunk.write(BODY);
        Arc::new(chunk)
    }

    fn first(got: &Got, who: &str) -> (Vec<u8>, bool) {
        got.lock()
            .unwrap()
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("{who} was handed nothing"))
    }

    /// `ask` again every 100 ms until each of `got` has been handed something, or [`WAIT`] ends:
    /// the declarations of the clients reach the node over their links.
    fn until_each_is_told(got: &[&Got], mut ask: impl FnMut()) {
        let deadline = Instant::now() + WAIT;
        let told = |got: &Got| !got.lock().unwrap().is_empty();
        while !got.iter().all(|got| told(got)) && Instant::now() < deadline {
            ask();
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// A get through the node's port whose value is a chunk (`get_shm_on_wire`) sends the chunk's
    /// descriptor to a client that negotiated shared memory and its bytes to one that did not, and
    /// the node's own queryable reads the chunk.
    #[test]
    fn a_get_of_the_node_sends_its_chunk_as_a_descriptor_to_a_shm_peer_and_as_bytes_to_another() {
        let node = open_node_offering_shm();
        let engine = node.as_engine();
        let locator = node.listen_locators()[0].clone();
        let plain = Client::open(vec![locator.clone()]);
        let shared = client_offering_shm(vec![locator]);
        assert!(eventually(|| engine.has_shm_peer()));

        let (on_shared, _) = answer(&shared.as_engine());
        let (on_plain, _) = answer(&plain.as_engine());
        let (on_node, _) = answer(&engine);
        let value = chunk();
        until_each_is_told(&[&on_shared, &on_plain, &on_node], || {
            assert_eq!(
                engine.get_shm_on_wire(
                    ASKED,
                    &WireKey::literal(),
                    &QueryOptions::default(),
                    value.send_handle(),
                    None,
                    wz_capi_port::ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
                ),
                Ok(1),
                "a node asks with a chunk on one leg"
            );
        });

        assert_eq!(
            first(&on_shared, "the queryable of the client of shared memory"),
            (BODY.to_vec(), true),
            "the client that negotiated shared memory was not asked with the chunk"
        );
        assert_eq!(
            first(
                &on_plain,
                "the queryable of the client without shared memory"
            ),
            (BODY.to_vec(), false),
            "the client that negotiated no shared memory was not asked with the bytes"
        );
        assert_eq!(
            first(&on_node, "the node's own queryable"),
            (BODY.to_vec(), true),
            "the node's own queryable was not asked with the chunk"
        );
        shared.close();
        plain.close();
        node.close();
    }

    /// A get with a chunk (`get_shm_on_wire`) asked for an owner is ended by its owner's
    /// `cancel_gets_of` while the node's queryable keeps the query, whether the node or a client
    /// of it asks: the callback is let go of by the time the cancel returns. Turned red by a get
    /// with a chunk given no fan of its owner's (`owned_get` in either `get_shm_on_wire`),
    /// which the cancel does not find and which then waits for its timeout.
    #[test]
    fn a_get_with_a_chunk_is_ended_by_its_owner() {
        /// One closure of a get, counted while it lives.
        struct Live(Arc<AtomicUsize>);
        impl Drop for Live {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }

        let node = open_node_offering_shm();
        let engine = node.as_engine();
        let shared = client_offering_shm(vec![node.listen_locators()[0].clone()]);
        assert!(eventually(|| engine.has_shm_peer()));
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let into = Arc::clone(&kept);
        let keeper = Arc::downgrade(&engine);
        let _queryable = engine
            .declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Queryable {
                    history: false,
                    complete: false,
                    allowed_origin: Locality::Any,
                    sink: QueryableSink::shared(move |_: &QueryRef<'_>, row: QueryRow| {
                        let held = keeper
                            .upgrade()
                            .expect("the node outlives the calls of its queryable")
                            .keep_query(row)
                            .expect("room to keep the query")
                            .expect("the query this handler answers");
                        into.lock().unwrap().push(held);
                    }),
                },
            )
            .expect("a session has queryables");
        let value = chunk();
        for (asker, who) in [(&engine, "the node"), (&shared.as_engine(), "a client")] {
            let place = Box::new(0_u8);
            let owner = wz_capi_port::GetsOwner::of_place(&*place);
            let live = Arc::new(AtomicUsize::new(0));
            kept.lock().unwrap().clear();
            let deadline = Instant::now() + WAIT;
            while kept.lock().unwrap().is_empty() {
                assert!(
                    Instant::now() < deadline,
                    "{who}: the queryable kept no get"
                );
                live.fetch_add(1, Ordering::SeqCst);
                let alive = Live(Arc::clone(&live));
                asker
                    .get_shm_on_wire(
                        ASKED,
                        &WireKey::literal(),
                        &QueryOptions::default(),
                        value.send_handle(),
                        None,
                        wz_capi_port::ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                            let _ = &alive;
                        })
                        .asked_for(owner),
                    )
                    .unwrap_or_else(|refused| panic!("{who} asks with a chunk: {refused}"));
                std::thread::sleep(Duration::from_millis(100));
            }
            assert_ne!(
                live.load(Ordering::SeqCst),
                0,
                "CONTROL: {who}: the kept query holds its get open"
            );
            asker.cancel_gets_of(owner, true);
            assert_eq!(
                live.load(Ordering::SeqCst),
                0,
                "{who}: a get of the owner outlived its owner's cancel"
            );
            for row in kept.lock().unwrap().drain(..) {
                engine.release_query(row);
            }
        }
        shared.close();
        node.close();
    }

    /// What a client that negotiated shared memory sends the node as a chunk through its port, the
    /// value of a get (`get_shm_on_wire` of the registry) and a publication, the node's own
    /// queryable and subscriber read as the chunk: the node reads a descriptor with the default
    /// reader, having been opened over none.
    #[test]
    fn a_queryable_and_a_subscriber_of_the_node_read_the_chunks_a_shm_peer_sends() {
        let node = open_node_offering_shm();
        let engine = node.as_engine();
        let shared = client_offering_shm(vec![node.listen_locators()[0].clone()]);
        assert!(eventually(|| engine.has_shm_peer()));
        let other = shared.as_engine();

        let (asked, _) = answer(&engine);
        let (told, _) = subscribe(&engine);
        let value = chunk();
        until_each_is_told(&[&asked], || {
            other
                .get_shm_on_wire(
                    ASKED,
                    &WireKey::literal(),
                    &QueryOptions::default(),
                    value.send_handle(),
                    None,
                    wz_capi_port::ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
                )
                .expect("a client asks with a chunk");
        });
        until_each_is_told(&[&told], || {
            other
                .publish_shm_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    value.send_handle(),
                    &PublishOptions::default(),
                )
                .expect("a client publishes a chunk");
        });

        assert_eq!(
            first(&asked, "the node's own queryable"),
            (BODY.to_vec(), true),
            "the node's own queryable did not read the chunk the client asked with"
        );
        assert_eq!(
            first(&told, "the node's own subscriber"),
            (BODY.to_vec(), true),
            "the node's own subscriber did not read the chunk the client published"
        );
        shared.close();
        node.close();
    }

    /// A reply a client that negotiated shared memory makes with a chunk, to a get of the node's
    /// own session through its port (`get`), is handed to the get as the chunk: the node
    /// reads it while it routes the reply, as it reads a value or a publication, since its own
    /// face negotiates nothing and would refuse the descriptor.
    #[test]
    fn a_get_of_the_node_reads_the_chunk_a_shm_peer_replies_with() {
        let node = open_node_offering_shm();
        let engine = node.as_engine();
        let shared = client_offering_shm(vec![node.listen_locators()[0].clone()]);
        assert!(eventually(|| engine.has_shm_peer()));

        let value = chunk();
        let replied = Arc::clone(&value);
        let answerer = shared.as_engine();
        let _queryable = answerer
            .declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Queryable {
                    history: false,
                    complete: false,
                    allowed_origin: Locality::Any,
                    sink: answering(
                        &answerer,
                        move |_query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                            let handle = replied.send_handle();
                            let _ = out.send(AnswerParts::keyed_meta(
                                ASKED,
                                BODY,
                                wz_session_core::query_sink::ReplyMeta::new()
                                    .with_shared(Some(&handle)),
                            ));
                        },
                    ),
                },
            )
            .expect("a session has queryables")
            .id;

        let got: Got = Arc::default();
        until_each_is_told(&[&got], || {
            let sink = Arc::clone(&got);
            engine
                .get(
                    wz_capi_port::GetAsk {
                        keyexpr: ASKED,
                        wire: &WireKey::literal(),
                        of: wz_capi_port::GetOf::Query(&QueryOptions::default()),
                    },
                    None,
                    wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                        if reply.kind == ReplyKind::Put {
                            let shared = reply
                                .payload_shared
                                .and_then(|bytes| bytes.shm_chunk())
                                .is_some();
                            sink.lock().unwrap().push((reply.payload.to_vec(), shared));
                        }
                    }),
                )
                .expect("a session asks queries");
        });

        assert_eq!(
            first(&got, "the node's own get"),
            (BODY.to_vec(), true),
            "the node's own get was not handed the chunk the client replied with"
        );
        shared.close();
        node.close();
    }

    /// Ask `ASKED` through `engine`'s port, keeping in `got` each Put reply's payload and
    /// whether it was handed as a chunk of shared memory rather than as bytes.
    fn ask_keeping_replies(engine: &Arc<wz_capi_port::PortEngine>, got: &Got) {
        let sink = Arc::clone(got);
        engine
            .get(
                wz_capi_port::GetAsk {
                    keyexpr: ASKED,
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Query(&QueryOptions::default()),
                },
                None,
                wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    if reply.kind == ReplyKind::Put {
                        let shared = reply
                            .payload_shared
                            .and_then(|bytes| bytes.shm_chunk())
                            .is_some();
                        sink.lock().unwrap().push((reply.payload.to_vec(), shared));
                    }
                }),
            )
            .expect("the engine asks queries");
    }

    /// A reply the node's own queryable makes with a chunk goes to a client that negotiated
    /// shared memory as the chunk, to a client that did not as its bytes, and to a get of the
    /// node's own session as the chunk: the node holds the chunk for the faces it sends the reply
    /// to, as it holds the chunk of a publication of its own.
    #[test]
    fn a_reply_of_the_nodes_queryable_in_a_chunk_reaches_a_shm_peer_as_the_chunk_and_another_as_bytes(
    ) {
        let node = open_node_offering_shm();
        let engine = node.as_engine();
        let locator = node.listen_locators()[0].clone();
        let plain = Client::open(vec![locator.clone()]);
        let shared = client_offering_shm(vec![locator]);
        assert!(eventually(|| engine.has_shm_peer()));

        let replied = chunk();
        let _queryable = engine
            .declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Queryable {
                    history: false,
                    complete: false,
                    allowed_origin: Locality::Any,
                    sink: answering(
                        &engine,
                        move |_query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                            let handle = replied.send_handle();
                            let _ = out.send(AnswerParts::keyed_meta(
                                ASKED,
                                BODY,
                                wz_session_core::query_sink::ReplyMeta::new()
                                    .with_shared(Some(&handle)),
                            ));
                        },
                    ),
                },
            )
            .expect("a node has queryables")
            .id;

        let (on_shared, on_plain, on_node): (Got, Got, Got) = Default::default();
        let (shared_engine, plain_engine) = (shared.as_engine(), plain.as_engine());
        until_each_is_told(&[&on_shared, &on_plain, &on_node], || {
            for (asker, got) in [
                (&shared_engine, &on_shared),
                (&plain_engine, &on_plain),
                (&engine, &on_node),
            ] {
                if got.lock().unwrap().is_empty() {
                    ask_keeping_replies(asker, got);
                }
            }
        });

        assert_eq!(
            first(&on_shared, "the get of the client of shared memory"),
            (BODY.to_vec(), true),
            "the client that negotiated shared memory was not handed the chunk"
        );
        assert_eq!(
            first(&on_plain, "the get of the client without shared memory"),
            (BODY.to_vec(), false),
            "the client that negotiated no shared memory was not handed the bytes"
        );
        assert_eq!(
            first(&on_node, "the node's own get"),
            (BODY.to_vec(), true),
            "the node's own get was not handed the chunk its own queryable replied with"
        );
        shared.close();
        plain.close();
        node.close();
    }
}

/// Sets its flag when dropped: what a C closure's `drop(context)` stands for.
struct LetGoFlag(Arc<std::sync::atomic::AtomicBool>);

impl Drop for LetGoFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// What a subscriber [`subscribe_holding`] declared tells: whether its call began, and in it
/// whether it ran as a delivery of the node; whether its callback was let go of; and what lets
/// its call end.
#[derive(Default)]
struct Holding {
    entered: std::sync::atomic::AtomicBool,
    inside: std::sync::atomic::AtomicBool,
    go: std::sync::atomic::AtomicBool,
    dropped: Arc<std::sync::atomic::AtomicBool>,
}

/// A subscriber of `node` on `key` whose call holds until `holding.go` is set, five seconds at
/// most, so a wait that should not happen ends rather than hangs.
fn subscribe_holding(node: &Arc<RouterState>, key: &str, holding: &Arc<Holding>) -> EntityRow {
    use wz_capi_port::EngineDeliveries;
    use wz_session_core::sink::SampleRef;

    let held = LetGoFlag(Arc::clone(&holding.dropped));
    let told = Arc::clone(holding);
    let deliveries = node.engine.deliveries;
    node.as_engine()
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _ = &held;
                    told.inside
                        .store(deliveries.delivers_here(), Ordering::SeqCst);
                    told.entered.store(true, Ordering::SeqCst);
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while !told.go.load(Ordering::SeqCst) && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }),
            },
        )
        .expect("an open node declares")
        .id
}

/// Put on `key` of `node` from a thread of its own.
fn put_elsewhere(node: &Arc<RouterState>, key: &'static str) -> std::thread::JoinHandle<()> {
    let engine = node.as_engine();
    std::thread::spawn(move || {
        engine
            .publish_on_wire_all(
                key,
                &WireKey::literal(),
                b"x",
                &PublishOptions::put().with_locality(Locality::Any),
            )
            .expect("the node takes its own put");
    })
}

/// The node's undeclare of a subscriber returns with its callback let go of. Turned red by an
/// undeclare that returns while the callback is held.
#[test]
fn a_nodes_undeclare_returns_with_the_callback_let_go_of() {
    let node = open_node();
    let holding = Arc::new(Holding::default());
    holding.go.store(true, Ordering::SeqCst);
    let id = subscribe_holding(&node, "wz/node/release", &holding);
    assert!(
        !holding.dropped.load(Ordering::SeqCst),
        "held while declared"
    );
    node.as_engine().undeclare_entity(id);
    assert!(
        holding.dropped.load(Ordering::SeqCst),
        "let go of when the undeclare returns"
    );
    node.close();
}

/// An undeclare made inside a delivery of the node returns at once while the subscriber's call
/// runs on another thread, the callback still held, and the call is itself a delivery of the
/// node. Turned red by a sample callback that does not enter the node's delivery, or an
/// undeclare that waits there (five seconds, and returns with the callback let go of).
#[test]
fn an_undeclare_inside_a_delivery_of_the_node_returns_at_once() {
    let node = open_node();
    let holding = Arc::new(Holding::default());
    let id = subscribe_holding(&node, "wz/node/inside", &holding);
    let putter = put_elsewhere(&node, "wz/node/inside");
    assert!(
        eventually(|| holding.entered.load(Ordering::SeqCst)),
        "the subscriber's call began"
    );
    assert!(
        holding.inside.load(Ordering::SeqCst),
        "the call is a delivery of the node"
    );
    let engine = node.as_engine();
    node.engine
        .deliveries
        .within(|| engine.undeclare_entity(id));
    assert!(
        !holding.dropped.load(Ordering::SeqCst),
        "the undeclare returned while the call held the callback"
    );
    holding.go.store(true, Ordering::SeqCst);
    putter.join().expect("the putting thread");
    assert!(
        eventually(|| holding.dropped.load(Ordering::SeqCst)),
        "let go of as the call ended"
    );
    node.close();
}

/// An undeclare made inside another session's callback waits for the subscriber's call on
/// another thread, and returns with the callback let go of. Turned red by an undeclare that
/// does not wait outside the node's own deliveries.
#[test]
fn an_undeclare_inside_another_sessions_callback_waits_for_the_call() {
    let node = open_node();
    let holding = Arc::new(Holding::default());
    let id = subscribe_holding(&node, "wz/node/other", &holding);
    let putter = put_elsewhere(&node, "wz/node/other");
    assert!(
        eventually(|| holding.entered.load(Ordering::SeqCst)),
        "the subscriber's call began"
    );
    let releaser = {
        let holding = Arc::clone(&holding);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            holding.go.store(true, Ordering::SeqCst);
        })
    };
    let engine = node.as_engine();
    crate::deliveries::Deliveries::new().within(|| engine.undeclare_entity(id));
    assert!(
        holding.go.load(Ordering::SeqCst),
        "the undeclare returned before the call could end"
    );
    assert!(
        holding.dropped.load(Ordering::SeqCst),
        "let go of when the undeclare returns"
    );
    releaser.join().expect("the releasing thread");
    putter.join().expect("the putting thread");
    node.close();
}

/// The node's declaration of a subscription answers its key as the text it keeps for it, naming no
/// declaration as it declares none, and its record keeps that text until the subscription is
/// retracted.
///
/// # Control
///
/// Lending the program's own buffer in place of the node's copy reds the address assertion (that
/// buffer is let go of before the key is read); a record left after the retraction reds the last.
#[test]
fn the_node_lends_a_subscriptions_key_as_its_own_literal_until_it_is_retracted() {
    let (router, _peer) = pair();
    let engine = router.as_engine();
    let asked = String::from("wz/port/lent/**");
    let wz_capi_port::Declared { id, key: view } = engine
        .declare_entity_on_wire(
            &asked,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: wz_capi_port::SubscriberSink::shared(
                    |_: &wz_session_core::sink::SampleRef<'_>| {},
                ),
            },
        )
        .expect("a node with ids left declares");
    let asked_at = asked.as_ptr();
    drop(asked);
    assert_ne!(view.start, asked_at, "the node keeps a copy of its own");
    // SAFETY: the node keeps the text until the subscription is retracted, which it is not yet.
    let text = unsafe { core::slice::from_raw_parts(view.start, view.len) };
    assert_eq!(text, b"wz/port/lent/**");
    assert_eq!(view.own, None, "the node declares no key");
    let kept = |row: EntityRow| {
        router
            .engine
            .subscriptions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&row.as_id()?)
            .map(|subscribed| (subscribed.key.as_ptr(), subscribed.key.len()))
    };
    assert_eq!(
        kept(id),
        Some((view.start, view.len)),
        "CONTROL: the record keeps the text the declaration lent"
    );
    engine.undeclare_entity(id);
    assert_eq!(kept(id), None, "retracted, the record and its key are gone");
}

/// The node's declaration of a queryable answers its key as the text it keeps for it, naming no
/// declaration as it declares none, and its record keeps that text until the queryable is
/// retracted.
///
/// # Control
///
/// Lending the program's own buffer in place of the node's copy reds the address assertion (that
/// buffer is let go of before the key is read); a record left after the retraction reds the last.
#[test]
fn the_node_lends_a_queryables_key_as_its_own_literal_until_it_is_retracted() {
    let (router, _peer) = pair();
    let engine = router.as_engine();
    let asked = String::from("wz/port/lent/qbl/**");
    let wz_capi_port::Declared { id, key: view } = engine
        .declare_entity_on_wire(
            &asked,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Queryable {
                history: false,
                complete: false,
                allowed_origin: Locality::Any,
                sink: QueryableSink::shared(|_, _| {}),
            },
        )
        .expect("a node with ids left declares");
    let asked_at = asked.as_ptr();
    drop(asked);
    assert_ne!(view.start, asked_at, "the node keeps a copy of its own");
    // SAFETY: the node keeps the text until the queryable is retracted, which it is not yet.
    let text = unsafe { core::slice::from_raw_parts(view.start, view.len) };
    assert_eq!(text, b"wz/port/lent/qbl/**");
    assert_eq!(view.own, None, "the node declares no key");
    let kept = |row: EntityRow| {
        router
            .engine
            .queryables
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&row.as_id()?)
            .map(|hosted| (hosted.key.as_ptr(), hosted.key.len()))
    };
    assert_eq!(
        kept(id),
        Some((view.start, view.len)),
        "CONTROL: the record keeps the text the declaration lent"
    );
    engine.undeclare_entity(id);
    assert_eq!(kept(id), None, "retracted, the record and its key are gone");
}
