// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A router node's shared memory taken through the port's [`SessionApi`]: a router node and the
//! clients of the registry that dial it, in one process, the port's methods called on both
//! without a C door between.
//!
//! A node offers shared memory in its handshake as a registry session does, when its ABI offers
//! it and its document enables it (`AbiChoices::offer_shm`, `transport/shared_memory/enabled`):
//! each test opens a node and a client with both, beside a client that offers none. The rest of
//! the port's operations on a routing session are the cooperative engine's tests
//! (`wz-capi-coop`'s `tests::router_role`); these stay until the routing session carries a
//! chunk to its router as a chunk.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_runtime_tokio::session::LocalDeliveryDrain;
use wz_runtime_tokio::session_glue::{TxQueueConf, WhatAmI};
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::{AnswerParts, QueryRef, ReplyOut};
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::sink::SampleRef;
use wz_shm_host::shm_buffer::IssuedBuffer;

use super::*;
use crate::drive::{FaceDrive, NodeRole};
use crate::faces::no_shm_clients;
use crate::open_plan::{AbiChoices, IntoArguments, OpenPlan, StatedEndpoints, TokioEngine};
use wz_capi_port::QueryRow;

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
    while !(told(&on_shared) && told(&on_plain) && told(&on_node)) && Instant::now() < deadline {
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
fn a_reply_of_the_nodes_queryable_in_a_chunk_reaches_a_shm_peer_as_the_chunk_and_another_as_bytes()
{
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
