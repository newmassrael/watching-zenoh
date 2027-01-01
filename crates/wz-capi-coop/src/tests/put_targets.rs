// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publish addressed to a set of nodes (`publish-targets`): judged once under the take that
//! decides it, sent to the face of each node of the set or to none, whatever room their links
//! have, and handed to the session's own subscribers once where the set names the session's own
//! node. A listener and the two clients that dialled it, in the simulated world under each seed of
//! its list: a client that stops reading is a stream whose room the world withholds, and a wait
//! for that room spends its whole bound of the session's clock. And a publish addressed to a list of
//! nodes (`TargetNodes::reached`): sent to the face of each node of it that is reached, whatever
//! becomes of the others.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::{FanoutError, StatementNotHonoured, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::peer_target::{TargetNodes, MAX_PEER_ID_BYTES};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::SessionZid;
use wz_session_core::sink::SampleRef;

use super::config_zid;
// The listener hands its own subscribers its puts where the build carries that delivery, and the
// tests read its own leg only there.
#[cfg(feature = "local-subscriber")]
use super::delivering_locally as listener_policy;
use super::listen::{host, world_client, world_listener_under};
use super::sim::{
    each_seed, end_stream_beside, leave_stream_beside, room_again, turn_beside, HandedSession,
    IpEngine, Leaves, Sim, SESSION_HOST,
};
#[cfg(not(feature = "local-subscriber"))]
use crate::engine::resolve_policy as listener_policy;
use crate::EngineHold;

/// A subscriber on `key` of `session` that takes every locality, and how many samples it heard.
fn counting(session: &IpEngine, key: &'static str) -> Arc<AtomicUsize> {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// The id of `zid` as a set of nodes holds it, padded with zero bytes.
pub(super) fn padded(zid: SessionZid) -> [u8; MAX_PEER_ID_BYTES] {
    let mut id = [0u8; MAX_PEER_ID_BYTES];
    id[..zid.as_slice().len()].copy_from_slice(zid.as_slice());
    id
}

/// What a put to `set` on `key` under `locality` answered.
fn put_to(
    session: &IpEngine,
    key: &str,
    set: &[[u8; MAX_PEER_ID_BYTES]],
    locality: Locality,
) -> Result<usize, FanoutError> {
    let nodes = TargetNodes::new(set).expect("a set of nodes");
    session.publish_on_wire_all(
        key,
        &WireKey::literal(),
        b"v",
        &PublishOptions::put()
            .with_locality(locality)
            .with_target_nodes(nodes),
    )
}

/// What a put to `list` on `key` under `locality`, sent to the nodes of it that are reached,
/// answered.
#[cfg(feature = "publish-reached-targets")]
fn put_to_reached(
    session: &IpEngine,
    key: &str,
    list: &[[u8; MAX_PEER_ID_BYTES]],
    locality: Locality,
) -> Result<usize, FanoutError> {
    let nodes = TargetNodes::reached(list).expect("a list of nodes");
    session.publish_on_wire_all(
        key,
        &WireKey::literal(),
        b"v",
        &PublishOptions::put()
            .with_locality(locality)
            .with_target_nodes(nodes),
    )
}

fn unreached() -> Result<usize, FanoutError> {
    Err(FanoutError::NotHonoured(
        StatementNotHonoured::NodesUnreached,
    ))
}

/// A listener puts to sets of the two clients that dialled it: to both, each hears it once; to a
/// client and a node no face reaches, neither hears it and the put answers `NodesUnreached`,
/// while the CONTROL, a plain put after it, is heard by both; to a client under a locality that
/// sends nothing on a link, or to the session's own node under one that keeps it from its own
/// subscribers, none hears it. Where the session hands its own samples to its own subscribers, a
/// set that names its own node beside a client is heard once by its own subscriber and once by
/// that client, and not by the other; a set of its own node alone is heard by its own subscriber
/// alone. Turned red by a set sent to the nodes it reaches and not refused whole (`Target::unreached`
/// dropped from `Session::decide_put`), a put sent to every face (`Reach::reaches_peer` reading no
/// set), or a session's own leg skipped or taken twice (`Target::takes_own`).
#[test]
fn a_put_to_a_set_of_nodes_reaches_each_of_them_once_or_none() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| config.max_faces = 2,
            listener_policy,
        );
        let listener = sim.hand(engine);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let own = counting(&listener, "demo/set/**");
        let heard = [
            counting(&first, "demo/set/**"),
            counting(&second, "demo/set/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let counts = || {
            [
                own.load(Ordering::SeqCst),
                heard[0].load(Ordering::SeqCst),
                heard[1].load(Ordering::SeqCst),
            ]
        };
        let id = |byte| padded(config_zid(byte).expect("the config's id"));
        let (me, x, y) = (id(0xa1), id(0xc1), id(0xc2));
        let nobody = [0xee; MAX_PEER_ID_BYTES];

        assert!(put_to(&listener, "demo/set/both", &[x, y], Locality::Remote).is_ok());
        sim.turns_until("both clients to hear it", || counts() == [0, 1, 1]);
        sim.turns_to_rest();
        assert_eq!(counts(), [0, 1, 1], "each node of the set once");

        assert_eq!(
            put_to(&listener, "demo/set/none", &[x, nobody], Locality::Remote),
            unreached()
        );
        assert_eq!(
            put_to(&listener, "demo/set/none", &[x], Locality::SessionLocal),
            unreached(),
            "a locality that sends nothing on a link reaches no other node"
        );
        assert_eq!(
            put_to(&listener, "demo/set/none", &[me, x], Locality::Remote),
            unreached(),
            "a locality that keeps it from the session's own subscribers"
        );
        listener
            .publish_on_wire_all(
                "demo/set/after",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("CONTROL: a plain put the links carry");
        sim.turns_until("CONTROL: both clients to hear the plain put", || {
            counts() == [0, 2, 2]
        });
        sim.turns_to_rest();
        assert_eq!(counts(), [0, 2, 2], "nothing of a set refused whole");

        #[cfg(feature = "local-subscriber")]
        {
            assert!(put_to(&listener, "demo/set/own", &[me, x], Locality::Any).is_ok());
            assert_eq!(counts()[0], 1, "its own subscriber within the call, once");
            sim.turns_until("the client of the set to hear it", || counts() == [1, 3, 2]);
            sim.turns_to_rest();
            assert_eq!(counts(), [1, 3, 2], "the other client heard none");

            assert!(put_to(&listener, "demo/set/alone", &[me], Locality::Any).is_ok());
            sim.turns_to_rest();
            assert_eq!(
                counts(),
                [2, 3, 2],
                "its own node alone sends nothing on a link"
            );
        }
        #[cfg(not(feature = "local-subscriber"))]
        assert_eq!(
            put_to(&listener, "demo/set/alone", &[me], Locality::Any),
            unreached(),
            "a build that hands the session nothing of its own reaches no own node"
        );
    });
}

/// A put to a set or a list whose node no face reaches goes to nobody and is told to the log at the
/// first and at each doubling, by no key and no node. The CONTROLS: an empty list, which names nobody,
/// and a put addressed to no node. Turned red by a line for each put or for none, by an empty list
/// told of, and by a line that names the node.
#[cfg(all(feature = "publish-reached-targets", feature = "query"))]
#[test]
fn a_put_to_a_node_no_face_reaches_is_told_seldom() {
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (engine, _endpoint) =
        world_listener_under(&sim, SESSION_HOST, |_config| {}, listener_policy);
    let listener = sim.hand(engine);
    super::warnings::keep();
    let _ = super::warnings::take();
    let nobody = [[0xee; MAX_PEER_ID_BYTES]];
    assert_eq!(
        put_to_reached(&listener, "demo/set/none", &[], Locality::Any),
        unreached()
    );
    let unaddressed = listener.publish_on_wire_all(
        "demo/set/plain",
        &WireKey::literal(),
        b"v",
        &PublishOptions::put(),
    );
    assert_eq!(unaddressed, Ok(0));
    assert_eq!(super::warnings::take(), Vec::<String>::new(), "CONTROL");
    for made in 0..5 {
        let sent = if made % 2 == 0 {
            put_to(&listener, "demo/set/a", &nobody, Locality::Any)
        } else {
            put_to_reached(&listener, "demo/set/b", &nobody, Locality::Any)
        };
        assert_eq!(sent, unreached(), "put {made}");
    }
    let told = super::warnings::take();
    assert_eq!(told.len(), 3, "{told:?}");
    for (line, so_far) in told.iter().zip([1, 2, 4]) {
        assert!(line.ends_with(&format!("{so_far} so far")), "{line}");
        assert!(!line.contains("demo") && !line.contains("eeee"), "{line}");
    }
}

/// A listener puts to lists of the two clients that dialled it: a list that names one client twice
/// and a node no face reaches is heard by that client once and by the other not at all, where the
/// same two nodes as a set are heard by neither; an empty list, a list of which no node is reached
/// and one whose locality sends nothing on a link are answered `NodesUnreached` and heard by none.
/// Where the session hands its own samples to its own subscribers, a list that names its own node
/// beside one no face reaches is heard by its own subscriber once. The CONTROL is a plain put both
/// hear. Turned red by a list judged as a set (`Target::unreached`), by one sent under promises to
/// every node or none (`TargetNodes::all_or_none` not asked), or by a put sent twice to a node its
/// list names twice.
#[cfg(feature = "publish-reached-targets")]
#[test]
fn a_put_to_a_list_of_nodes_goes_to_each_of_them_reached_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| config.max_faces = 2,
            listener_policy,
        );
        let listener = sim.hand(engine);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let own = counting(&listener, "demo/list/**");
        let heard = [
            counting(&first, "demo/list/**"),
            counting(&second, "demo/list/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let counts = || {
            [
                own.load(Ordering::SeqCst),
                heard[0].load(Ordering::SeqCst),
                heard[1].load(Ordering::SeqCst),
            ]
        };
        let id = |byte| padded(config_zid(byte).expect("the config's id"));
        let (x, nobody) = (id(0xc1), [0xee; MAX_PEER_ID_BYTES]);

        assert_eq!(
            put_to(&listener, "demo/list/set", &[x, nobody], Locality::Remote),
            unreached(),
            "CONTROL: the same nodes as a set"
        );
        assert!(put_to_reached(
            &listener,
            "demo/list/some",
            &[x, nobody, x],
            Locality::Remote
        )
        .is_ok());
        sim.turns_until("the client of the list to hear it", || counts()[1] > 0);
        sim.turns_to_rest();
        assert_eq!(counts(), [0, 1, 0], "the node reached, once");

        for (why, list, locality) in [
            ("an empty list", &[][..], Locality::Remote),
            ("no node reached", &[nobody][..], Locality::Remote),
            ("nothing on a link", &[x][..], Locality::SessionLocal),
        ] {
            assert_eq!(
                put_to_reached(&listener, "demo/list/none", list, locality),
                unreached(),
                "{why}"
            );
        }
        listener
            .publish_on_wire_all(
                "demo/list/after",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("CONTROL: a plain put the links carry");
        sim.turns_until("CONTROL: both clients to hear the plain put", || {
            counts() == [0, 2, 1]
        });
        sim.turns_to_rest();
        assert_eq!(
            counts(),
            [0, 2, 1],
            "nothing of a list no node of which is reached"
        );

        let own_alone = put_to_reached(
            &listener,
            "demo/list/own",
            &[id(0xa1), nobody],
            Locality::Any,
        );
        sim.turns_to_rest();
        #[cfg(feature = "local-subscriber")]
        {
            assert!(own_alone.is_ok());
            assert_eq!(counts(), [1, 2, 1], "its own subscriber, once");
        }
        #[cfg(not(feature = "local-subscriber"))]
        {
            assert_eq!(own_alone, unreached());
            assert_eq!(counts(), [0, 2, 1], "a session handed nothing of its own");
        }
    });
}

/// The most blocking puts made into a link that takes nothing more before one finds no room: the
/// stream takes the first's frame or owes it, and a put after it asks for room it does not find.
const PUT_AT_MOST: usize = 8;

/// How long a blocking put of the listener's waits for room in all, in microseconds.
const WAIT_US: u64 = 200_000;

/// The keys a subscriber heard, in order.
type Keys = Arc<Mutex<Vec<String>>>;

/// A subscriber on `demo/set/**` of `session` that takes every locality, and the keys it heard.
fn hearing(session: &IpEngine) -> Keys {
    let heard = Keys::default();
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            "demo/set/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.keyexpr.to_owned());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// A put of `payload` by `listener` on `key` to the set of the two clients that dialled it
/// ([`TwoClients`]) under `congestion`, with nothing for its own subscribers.
fn put_from(
    listener: &IpEngine,
    key: &str,
    congestion: CongestionControl,
    payload: &[u8],
) -> Result<usize, FanoutError> {
    let id = |byte| padded(config_zid(byte).expect("the config's id"));
    let set = [id(0xc1), id(0xc2)];
    let nodes = TargetNodes::new(&set).expect("a set of nodes");
    listener.publish_on_wire_all(
        key,
        &WireKey::literal(),
        payload,
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion)
            .with_target_nodes(nodes),
    )
}

/// A listener, the two clients that dialled it (hosts `10.0.0.3` and `10.0.0.4`, zids `0xc1`
/// and `0xc2`), the keys each client heard on `demo/set/**`, and where each client's stream from
/// the listener is read, which `Sim::withhold_room` names.
struct TwoClients {
    listener: HandedSession,
    #[cfg_attr(
        not(feature = "transport-stats"),
        expect(dead_code, reason = "held for its sessions, which one test sends from")
    )]
    clients: [HandedSession; 2],
    heard: [Keys; 2],
    reads_at: [SocketAddr; 2],
    /// Where the listener is dialled.
    #[cfg(all(feature = "call-cause", not(wz_in_place)))]
    listener_endpoint: String,
}

impl TwoClients {
    fn up(sim: &Sim) -> Self {
        Self::up_under(sim, listener_policy, |_| {})
    }

    /// [`Self::up`] whose listener opens under `policy` with what `tune` states.
    fn up_under(
        sim: &Sim,
        policy: impl FnOnce(&crate::CoopConfig) -> wz_session_core::policy::SessionPolicy,
        tune: impl FnOnce(&mut super::Stated),
    ) -> Self {
        let (engine, endpoint) = world_listener_under(
            sim,
            SESSION_HOST,
            |config| {
                config.max_faces = 2;
                config.batch_size =
                    u16::try_from(super::SHORT_BATCH).expect("a batch a wire length holds");
                // A blocking put's wait, spent well within the lease, and the session kept past
                // an expiry of what its links owe: a client the listener sends nothing to closes
                // its link once the lease is out, and upstream's expiry closes the session, either
                // of which the put would find as a lost face rather than one short of room. Each
                // message is written as it is sent, so a link whose room is withheld owes its
                // stream, and a put waits on that stream's room. A lane holds one batch, as a link
                // of the arena does whatever its queue says, so the puts find no room where a link
                // has lanes of its own (`link-pipeline`) too.
                config.tx_queue.sizes = [1; wz_session_core::qos::Priority::NUM];
                config.tx_queue.wait_before_close_us = WAIT_US;
                config.tx_queue.expiry_keeps_session = true;
                config.tx_queue.no_progress_us = None;
                config.tx_queue.batching = false;
                tune(config);
            },
            policy,
        );
        let listener = sim.hand(engine);
        let clients = [
            world_client(sim, &endpoint, 3, 0xc1),
            world_client(sim, &endpoint, 4, 0xc2),
        ];
        let heard = [hearing(&clients[0]), hearing(&clients[1])];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let at: SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let reads_at = [3, 4].map(|last| {
            sim.dialled_from(host(last), at)
                .expect("the client dialled the listener")
        });
        Self {
            listener,
            clients,
            heard,
            reads_at,
            #[cfg(all(feature = "call-cause", not(wz_in_place)))]
            listener_endpoint: endpoint,
        }
    }

    /// The keys client `at` heard.
    fn keys(&self, at: usize) -> Vec<String> {
        self.heard[at].lock().unwrap().clone()
    }

    /// How many samples each client heard.
    fn heard(&self) -> [usize; 2] {
        [self.keys(0).len(), self.keys(1).len()]
    }

    /// A put of the listener's on `key` to both clients under `congestion`, with nothing for its
    /// own subscribers.
    fn put_to_both(&self, key: &str, congestion: CongestionControl) -> Result<usize, FanoutError> {
        self.put_bytes_to_both(key, congestion, b"v")
    }

    /// A blocking put of the listener's on `key` to the list of both clients, with nothing for its
    /// own subscribers, beside what `options` state.
    #[cfg(feature = "publish-reached-targets")]
    fn put_to_list_of_both(
        &self,
        key: &str,
        options: PublishOptions<'_>,
    ) -> Result<usize, FanoutError> {
        self.put_to_list_under(key, CongestionControl::Block, options)
    }

    /// [`Self::put_to_list_of_both`] under `congestion`.
    #[cfg(feature = "publish-reached-targets")]
    fn put_to_list_under(
        &self,
        key: &str,
        congestion: CongestionControl,
        options: PublishOptions<'_>,
    ) -> Result<usize, FanoutError> {
        let id = |byte| padded(config_zid(byte).expect("the config's id"));
        let list = [id(0xc1), id(0xc2)];
        let nodes = TargetNodes::reached(&list).expect("a list of nodes");
        self.listener.publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"v",
            &options
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion)
                .with_target_nodes(nodes),
        )
    }

    /// [`Self::put_to_both`] of `payload`.
    fn put_bytes_to_both(
        &self,
        key: &str,
        congestion: CongestionControl,
        payload: &[u8],
    ) -> Result<usize, FanoutError> {
        put_from(&self.listener, key, congestion, payload)
    }

    /// Blocking puts to both clients, each on a key of its own under `prefix`, until one is
    /// refused, at most [`PUT_AT_MOST`]: the keys of the puts answered as sent, and the key and
    /// refusal of the one refused.
    fn block_until_refused(&self, prefix: &str) -> (Vec<String>, Option<(String, FanoutError)>) {
        let mut answered = Vec::new();
        for n in 0..PUT_AT_MOST {
            let key = format!("{prefix}/{n}");
            match self.put_to_both(&key, CongestionControl::Block) {
                Ok(_) => answered.push(key),
                Err(refusal) => return (answered, Some((key, refusal))),
            }
        }
        (answered, None)
    }
}

/// A put to both clients, each of whose links promised it the one room it has, is heard by both
/// though another sender's put goes round both faces' send places between the asking and the
/// sending: nothing is held there (`Takes::judged_whole`), so nothing but the promise keeps that
/// room from a sender that comes between, which finds none on either link within its wait and is
/// dropped. The other put is made on the test's own thread, which holds nothing of the first's.
/// CONTROL: the same put, made where no link promised its room, takes it on both. Turned red by a
/// put to a set that asks its links whether they have room and keeps none of it
/// (`Session::promise_faces` giving its promises back), which finds both links full once it sends.
#[cfg(all(feature = "std", wz_face_places))]
#[test]
fn a_put_to_a_set_keeps_the_room_it_was_promised_from_a_sender_that_comes_between() {
    // Another sender's put to every face.
    fn between(session: &IpEngine) {
        let _ = session.publish_on_wire_all(
            "demo/set/between",
            &WireKey::literal(),
            b"v",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop),
        );
    }
    // Both links take nothing more, so each has room for the one message it then keeps.
    let stalled = |sim: &Sim| {
        let world = TwoClients::up(sim);
        for at in world.reads_at {
            sim.withhold_room(at);
        }
        world
    };
    let read_again = |sim: &Sim, world: &TwoClients| {
        for at in world.reads_at {
            sim.give_room(at);
        }
        sim.turns_to_rest();
        [world.keys(0), world.keys(1)]
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = stalled(&sim);
        between(&world.listener);
        let alone = ["demo/set/between"];
        assert_eq!(read_again(&sim, &world), [alone, alone], "CONTROL");
        drop((world, sim));

        let sim = Sim::new(seed);
        let world = stalled(&sim);
        let other = EngineHold::clone(world.listener.holder());
        let tried = Arc::new(AtomicUsize::new(0));
        let tries = Arc::clone(&tried);
        world.listener.takes.judged_whole.set(Box::new(move || {
            let before = other.takes.place_tries.load(Ordering::SeqCst);
            between(&other);
            let after = other.takes.place_tries.load(Ordering::SeqCst);
            tries.store(after - before, Ordering::SeqCst);
        }));
        // The room the other put lacks is promised and not owed, so it waits on no stream's room: a
        // wait nothing ends, which spends its bound of the world's clock here as a host's does.
        sim.spend_idle_waits();
        assert_eq!(
            world.put_to_both("demo/set/promised", CongestionControl::Drop),
            Ok(0)
        );
        assert!(
            tried.load(Ordering::SeqCst) >= 2,
            "CONTROL: the other put went round both places before the first was sent"
        );
        let promised = ["demo/set/promised"];
        assert_eq!(
            read_again(&sim, &world),
            [promised, promised],
            "each client the put its link promised room, and no put between"
        );
    });
}

/// A put to both clients longer than any link's ring holds is heard by both, blocking and
/// droppable: each link is asked for the room of the chain's first frame, and the put goes on to
/// the end of both chains. Turned red by a promise asked for every frame of the chain
/// (`SessionLinkActions::promise_frames`), which no link gives: the blocking put is refused as
/// expired and the droppable one dropped, with both links empty.
#[test]
fn a_put_to_a_set_longer_than_a_links_ring_is_heard_by_each() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        let long = super::longer_than_a_ring();
        let puts = [
            ("demo/set/long/block", CongestionControl::Block),
            ("demo/set/long/drop", CongestionControl::Drop),
        ];
        for (n, (key, congestion)) in puts.into_iter().enumerate() {
            assert_eq!(world.put_bytes_to_both(key, congestion, &long), Ok(0));
            sim.turns_until("both clients to hear the long put", || {
                world.heard() == [n + 1, n + 1]
            });
        }
        assert_eq!(world.keys(0), puts.map(|(key, _)| key.to_owned()));
        assert_eq!(world.keys(1), puts.map(|(key, _)| key.to_owned()));
    });
}

/// A put to both clients longer than a link's ring, the second client's connection lost while its
/// link holds the chain in the middle: the put goes on to the first client, which hears it whole
/// and a plain put after it, and is told it was taken in part, the second client having it never.
/// CONTROL: the connection was lost inside the put. Turned red by a lost link that ends the put
/// (`LinkLeg::send_under_promise_at`) or that the put hides (`Session::legs_left`).
#[test]
fn a_long_put_to_a_set_goes_on_to_the_others_when_a_link_is_lost_in_its_chain() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        let lost = world.reads_at[1];
        let watch = EngineHold::clone(world.listener.holder());
        let in_the_put = Arc::new(AtomicUsize::new(0));
        let inside = Arc::clone(&in_the_put);
        sim.cut_the_next_write(lost, 2 * super::SHORT_BATCH);
        sim.beside_withheld_room(move || {
            inside.fetch_add(1, Ordering::Relaxed);
            end_stream_beside(lost);
            for _ in 0..10_000 {
                if watch.faces_up() < 2 {
                    break;
                }
                turn_beside();
            }
            assert!(watch.faces_up() < 2, "CONTROL: the listener lost the face");
        });
        assert_eq!(
            world.put_bytes_to_both(
                "demo/set/long",
                CongestionControl::Block,
                &super::longer_than_a_ring()
            ),
            Err(FanoutError::LostInPart)
        );
        assert_eq!(
            in_the_put.load(Ordering::Relaxed),
            1,
            "CONTROL: the link was lost inside the put"
        );
        world
            .listener
            .publish_on_wire_all(
                "demo/set/after",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            )
            .expect("CONTROL: the first link carries a put after the long one");
        sim.turns_until("the first client to hear both puts", || {
            world.keys(0) == ["demo/set/long", "demo/set/after"]
        });
        sim.turns_to_rest();
        assert_eq!(world.heard(), [2, 0], "the lost client heard neither");
    });
}

/// A droppable put to both clients whose wait for its turn on one client's face's send place is
/// spent while another sender holds it is dropped on every face and its caller told, under the pico profile the tests' sessions
/// open with: the other client, whose place was free and whose link had room, hears nothing
/// either, while the CONTROL, the same put once the place is let go of, is heard by both. Turned
/// red by a set sent to the faces whose places were free (`NodesPass::Held` sent past), or by a
/// held place read as a lost face (`Session::faces_still_reached` dropped, answered
/// `NodesUnreached`).
#[cfg(all(debug_assertions, wz_face_places))]
#[test]
fn a_droppable_put_to_a_set_one_place_of_which_is_held_is_dropped_on_every_face() {
    use wz_session_core::session_init_params::HeldDrop;

    assert_eq!(
        super::client_config().tx_queue.held_drop,
        HeldDrop::DropAtOnce,
        "CONTROL: the tests' sessions drop at once"
    );
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up_under(&sim, listener_policy, |config| {
            config.tx_queue.wait_before_drop_us = 0;
        });
        let dropped = world
            .listener
            .holding_the_send_place_of(0, || {
                world.put_to_both("demo/set/held", CongestionControl::Drop)
            })
            .expect("a client's face holds its link at the first place");
        assert_eq!(
            dropped,
            Err(FanoutError::HeldConduit),
            "dropped on every face and told"
        );
        sim.turns_to_rest();
        assert_eq!(world.heard(), [0, 0], "neither client heard it");

        assert!(world
            .put_to_both("demo/set/free", CongestionControl::Drop)
            .is_ok());
        sim.turns_until("CONTROL: both clients to hear the put", || {
            world.heard() == [1, 1]
        });
        sim.turns_to_rest();
        assert_eq!(world.heard(), [1, 1], "each client once");
    });
}

/// Blocking puts to both clients while the first client's link takes nothing more: each put
/// answered as sent is heard by both once the first client reads again, and the put that found no
/// room on the first client's link is refused as expired once its wait is spent and heard by
/// neither, the second client, whose link had room throughout, among them. Turned red by a set
/// sent to the faces that had room (`SetVerdict::Short` read as a commit), or by an expiry
/// answered as sent.
#[test]
fn a_blocking_put_to_a_set_whose_wait_is_spent_is_heard_by_none() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        sim.withhold_room(world.reads_at[0]);
        let (answered, refused) = world.block_until_refused("demo/set/stalled");
        let (expired, refusal) = refused.expect("a put found no room within its wait");
        assert_eq!(refusal, FanoutError::Expired);
        assert!(
            !answered.is_empty(),
            "CONTROL: a put was sent before the link filled"
        );
        sim.give_room(world.reads_at[0]);
        sim.turns_until("both clients to hear every put answered as sent", || {
            world.heard() == [answered.len(), answered.len()]
        });
        sim.turns_to_rest();
        assert_eq!(world.keys(0), answered, "the stalled client");
        assert_eq!(
            world.keys(1),
            answered,
            "the client whose link had room heard none of the expired put ({expired})"
        );
    });
}

/// A put to both clients that finds no room on the first client's link is one dropped message of
/// the session's counters, whether the program made it, whose wait is spent, or a callback, which
/// waits for no room: a droppable one is told as a drop and a blocking one refused for room, each
/// counted once. Turned red by a callback's droppable put left uncounted
/// (`Session::nodes_answer`), or by one counted at its pass as well.
#[cfg(feature = "transport-stats")]
#[test]
fn a_put_to_a_set_with_no_room_is_counted_once_whoever_made_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        let answers: Arc<Mutex<Vec<Result<usize, FanoutError>>>> = Arc::default();
        let into = answers.clone();
        let listener = EngineHold::downgrade(world.listener.holder());
        world
            .listener
            .declare_entity_on_wire(
                "demo/ask",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let congestion = if sample.payload == b"drop" {
                            CongestionControl::Drop
                        } else {
                            CongestionControl::Block
                        };
                        let Some(listener) = listener.upgrade() else {
                            return;
                        };
                        let answer = put_from(&listener, "demo/set/called", congestion, b"v");
                        into.lock().unwrap().push(answer);
                    }),
                ),
            )
            .expect("the listener declares the subscriber");
        sim.turns_to_rest();
        sim.withhold_room(world.reads_at[0]);
        let (_, refused) = world.block_until_refused("demo/set/stalled");
        assert!(refused.is_some(), "CONTROL: the first client's link filled");
        let dropped = || world.listener.transport_stats().tx.n_dropped;
        let before = dropped();
        assert_eq!(
            world.put_to_both("demo/set/own", CongestionControl::Drop),
            Err(FanoutError::HeldConduit),
            "CONTROL: the program's own put finds no room"
        );
        assert_eq!(dropped() - before, 1, "CONTROL: the program's put, once");
        let asked: [(&[u8], FanoutError); 2] = [
            (b"drop", FanoutError::HeldConduit),
            (b"block", FanoutError::NoRoom),
        ];
        for (ask, told) in asked {
            let before = dropped();
            world.clients[1]
                .publish_on_wire_all(
                    "demo/ask",
                    &WireKey::literal(),
                    ask,
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("the second client's link has room");
            sim.turns_until("the callback's put to be answered", || {
                !answers.lock().unwrap().is_empty()
            });
            assert_eq!(answers.lock().unwrap().pop(), Some(Err(told)));
            assert_eq!(dropped() - before, 1, "a callback's put, once: {told:?}");
        }
    });
}

/// Blocking puts to the list of both clients while the first client's link takes nothing more: the
/// second client, whose link has room throughout, hears every one of them, those that found no room
/// on the first client's link within their wait among them, where a set sends none of those
/// ([`a_blocking_put_to_a_set_whose_wait_is_spent_is_heard_by_none`]). CONTROL: the first client
/// heard fewer. Turned red by a list sent under promises to every node or none.
#[cfg(feature = "publish-reached-targets")]
#[test]
fn a_blocking_put_to_a_list_reaches_the_node_whose_link_has_room() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        sim.withhold_room(world.reads_at[0]);
        let keys: Vec<String> = (0..PUT_AT_MOST)
            .map(|n| format!("demo/set/list/{n}"))
            .collect();
        for key in &keys {
            let _ = world.put_to_list_of_both(key, PublishOptions::put());
        }
        sim.give_room(world.reads_at[0]);
        sim.turns_until("the second client to hear every put", || {
            world.heard()[1] == keys.len()
        });
        sim.turns_to_rest();
        assert_eq!(world.keys(1), keys, "the client whose link had room");
        assert!(
            world.heard()[0] < keys.len(),
            "CONTROL: a put found no room on the stalled link"
        );
    });
}

/// One send of a put as its report was told it: its link's slot, the node at the link's far end and
/// what became of it.
#[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
type NotedSend = (
    Option<wz_session_core::link_restriction::LinkSlot>,
    Option<SessionZid>,
    wz_session_core::link_report::LinkOutcome,
);

/// What became of each send of a put.
#[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
#[derive(Debug, Default)]
struct Noted(Mutex<Vec<NotedSend>>);

#[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
impl wz_session_core::link_report::LinkReport for Noted {
    fn note(
        &self,
        slot: Option<wz_session_core::link_restriction::LinkSlot>,
        node: Option<&SessionZid>,
        outcome: wz_session_core::link_report::LinkOutcome,
    ) -> Option<usize> {
        let mut entries = self.0.lock().unwrap();
        entries.push((slot, node.copied(), outcome));
        Some(entries.len() - 1)
    }

    fn settle(&self, entry: usize, outcome: wz_session_core::link_report::LinkOutcome) {
        if let Some(noted) = self.0.lock().unwrap().get_mut(entry) {
            noted.2 = outcome;
        }
    }
}

#[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
impl Noted {
    /// What became of the one send to the client whose zid is `byte`.
    fn of(&self, byte: u8) -> wz_session_core::link_report::LinkOutcome {
        let zid = config_zid(byte).expect("the config's id");
        let entries = self.0.lock().unwrap();
        assert_eq!(entries.len(), 2, "one entry for each node: {entries:?}");
        entries
            .iter()
            .find(|(_, node, _)| *node == Some(zid))
            .expect("an entry for the client")
            .2
    }

    /// Every send noted, in the order it was.
    #[cfg(wz_kept_asks)]
    fn sends(&self) -> Vec<NotedSend> {
        self.0.lock().unwrap().clone()
    }
}

/// A publisher of the listener's on `KEY` whose bare puts ride by a put's default levels, blocking,
/// and what its writes ask of the listener's faces.
#[cfg(all(wz_kept_lists, wz_kept_reports))]
struct Publisher<'w> {
    listener: &'w IpEngine,
    _hold: wz_capi_port::KeyHold,
    filter: wz_capi_port::FilterId,
    facts: &'static wz_session_core::session_tables::FilterFacts,
}

#[cfg(all(wz_kept_lists, wz_kept_reports))]
impl<'w> Publisher<'w> {
    const KEY: &'static str = "demo/set/planned";

    fn of(sim: &Sim, listener: &'w IpEngine) -> Self {
        let params = PublishOptions::put()
            .with_congestion_control(CongestionControl::Block)
            .with_locality(Locality::Remote)
            .plain_put_params()
            .expect("a plain put");
        let facts = super::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
            &params,
        ));
        let (hold, filter) = super::plain_put::way_with(listener, Self::KEY, params, |filter| {
            sim.turns_until("the filter to open", || {
                !listener.write_filter_active(filter)
            });
        });
        sim.turns_to_rest();
        Self {
            listener,
            _hold: hold,
            filter,
            facts,
        }
    }

    /// A write of `body` that asks `nodes` and `report` of the faces, made as a door makes one,
    /// and how many of its kind were sent from a plan by it.
    fn put(
        &self,
        nodes: Option<TargetNodes<'_>>,
        report: Option<&Noted>,
        body: Option<&wz_session_core::publish_options::WriteBody<'_>>,
    ) -> (wz_capi_port::FilteredPut, usize) {
        use super::DoorPut;
        use wz_session_core::link_report::ReportRef;
        use wz_session_core::publish_options::{WriteAsks, WriteOwn};
        let asks = WriteAsks::NONE
            .with_nodes(nodes)
            .with_link_report(report.map(ReportRef::of));
        let own = WriteOwn {
            body,
            asks: (nodes.is_some() || report.is_some()).then_some(&asks),
            ..WriteOwn::NONE
        };
        let planned = || self.listener.takes.prepared.load(Ordering::SeqCst);
        let before = planned();
        let answer = self.listener.put_as_door(
            self.filter,
            b"v",
            wz_capi_port::FilteredWrite::Bare(self.facts, own),
        );
        (answer, planned() - before)
    }
}

/// A publisher that names nodes and asks a report of each send writes by its plan as one that asks
/// nothing does: its first write, to a list of one client and a node no face reaches, takes the
/// session, reaches that client alone and keeps the plan for every face, which the bare put after
/// it is sent by to both. A list of the other client, a delete that brings its body and a report of
/// every face are each sent from that plan, to the faces they name, noted by the slot, the node and
/// the outcome the options' way notes them by. Turned red by a plan kept for the faces of the list
/// that made it (`Reach::to_every_node`), by a list sent to every face of the plan
/// (`Session::narrow_kept`), by a report left empty or noted under no slot, or by asks that keep a
/// publisher from its plan.
#[cfg(all(wz_kept_lists, wz_kept_reports))]
#[test]
fn a_publishers_list_and_its_report_go_by_its_plan() {
    use wz_capi_port::FilteredPut;
    use wz_session_core::link_report::LinkOutcome;
    use wz_session_core::sample::SampleKind;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        let publisher = Publisher::of(&sim, &world.listener);
        let zid = |byte| config_zid(byte).expect("the config's id");
        let (x, y) = (padded(zid(0xc1)), padded(zid(0xc2)));
        let heard = |what: &str, count: [usize; 2]| {
            sim.turns_until(what, || world.heard() == count);
            sim.turns_to_rest();
            assert_eq!(world.heard(), count, "{what}");
        };
        let sent = || FilteredPut::Sent(Ok(0));
        let whole = Noted::default();
        let _ = world.put_to_list_of_both(
            "demo/set/options",
            PublishOptions::put().with_link_report(&whole),
        );
        heard("CONTROL: both clients the options' put", [1, 1]);
        let whole = whole.sends();
        let of = |byte| -> Vec<NotedSend> {
            let mut sends = whole.clone();
            sends.retain(|(_, node, _)| *node == Some(zid(byte)));
            assert_eq!(sends.len(), 1, "CONTROL: one send to each client");
            sends
        };

        let list = [x, [0xee; MAX_PEER_ID_BYTES]];
        let first = TargetNodes::reached(&list).expect("a list of nodes");
        let noted = Noted::default();
        assert_eq!(publisher.put(Some(first), Some(&noted), None), (sent(), 0));
        assert_eq!(noted.sends(), of(0xc1), "the one node reached");
        heard("the client of the list", [2, 1]);
        assert_eq!(publisher.put(None, None, None), (sent(), 1));
        heard("both clients the bare put", [3, 2]);

        let list = [y];
        let other = TargetNodes::reached(&list).expect("a list of nodes");
        let noted = Noted::default();
        assert_eq!(publisher.put(Some(other), Some(&noted), None), (sent(), 1));
        assert_eq!(noted.sends(), of(0xc2), "the plan's face the list names");
        heard("the other client", [3, 3]);
        assert_eq!(publisher.put(Some(first), None, None), (sent(), 1));
        heard("the first client, with no report", [4, 3]);

        let del = wz_session_core::publish_options::WriteBody {
            kind: SampleKind::Del,
            timestamp: None,
            encoding: None,
            source_info: None,
            attachment: None,
        };
        let noted = Noted::default();
        assert_eq!(publisher.put(None, Some(&noted), Some(&del)), (sent(), 1));
        assert_eq!(noted.sends(), whole, "a delete, on every face");
        assert!(whole.iter().all(|(_, _, came)| *came == LinkOutcome::Sent));
        heard("both clients the delete", [5, 4]);
    });
}

/// What the plan's way does not carry out is answered where it is judged: a list no node of which is
/// reached, and an empty one, `NodesUnreached` with nothing noted and nothing heard, plan or none; a
/// set sent to all of its nodes or none `NotPlain`, for its options. CONTROL: a bare put between
/// them is sent from the plan. Turned red by a list of no face sent to every one
/// (`Session::narrow_kept` answering an empty set), by one noted before it is refused, or by a set
/// sent as a list.
#[cfg(all(wz_kept_lists, wz_kept_reports))]
#[test]
fn a_publishers_list_that_reaches_none_and_a_set_are_not_sent_by_its_plan() {
    use wz_capi_port::FilteredPut;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        let publisher = Publisher::of(&sim, &world.listener);
        let nobody = [[0xee; MAX_PEER_ID_BYTES]];
        let lists = [&nobody[..], &[][..]];
        let both = [0xc1, 0xc2].map(|byte| padded(config_zid(byte).expect("the config's id")));
        for plans in 0..2 {
            for list in lists {
                let noted = Noted::default();
                let nodes = TargetNodes::reached(list).expect("a list of nodes");
                assert_eq!(
                    publisher.put(Some(nodes), Some(&noted), None),
                    (FilteredPut::Sent(unreached()), 0)
                );
                assert_eq!(noted.sends(), []);
            }
            let set = TargetNodes::new(&both).expect("a set of nodes");
            assert_eq!(
                publisher.put(Some(set), None, None),
                (FilteredPut::NotPlain, 0)
            );
            assert_eq!(
                publisher.put(None, None, None),
                (FilteredPut::Sent(Ok(0)), plans),
                "CONTROL: a bare put"
            );
        }
        sim.turns_until("CONTROL: both clients the bare puts", || {
            world.heard() == [2, 2]
        });
        sim.turns_to_rest();
        assert_eq!(world.heard(), [2, 2], "and nothing else");
    });
}

/// A list sent from the plan whose first client's link takes nothing more leaves that client's send
/// noted dropped once its wait is spent, and the other's sent, as the options' way does
/// ([`a_put_to_a_list_reports_each_nodes_send`]). Turned red by an entry settled by a link that had
/// no room (`ReportedLegs::settle_fate`).
#[cfg(all(wz_kept_lists, wz_kept_reports))]
#[test]
fn a_list_sent_by_a_plan_reports_the_link_that_had_no_room() {
    use wz_session_core::link_report::LinkOutcome;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        let publisher = Publisher::of(&sim, &world.listener);
        let both = [0xc1, 0xc2].map(|byte| padded(config_zid(byte).expect("the config's id")));
        let nodes = TargetNodes::reached(&both).expect("a list of nodes");
        let _ = publisher.put(None, None, None);
        let put = || {
            let noted = Noted::default();
            let (_, planned) = publisher.put(Some(nodes), Some(&noted), None);
            assert_eq!(planned, 1, "sent from the plan");
            (noted.of(0xc1), noted.of(0xc2))
        };
        assert_eq!(put(), (LinkOutcome::Sent, LinkOutcome::Sent), "CONTROL");
        sim.withhold_room(world.reads_at[0]);
        let mut last = (LinkOutcome::Sent, LinkOutcome::Sent);
        for _ in 0..PUT_AT_MOST {
            last = put();
            if last.0 != LinkOutcome::Sent {
                break;
            }
        }
        assert_eq!(last, (LinkOutcome::Dropped, LinkOutcome::Sent));
        sim.give_room(world.reads_at[0]);
    });
}

/// The node and the slot a plan's faces are named by are their link's now: once a client left and
/// another took its place, a list of the one that left reaches none and a list of the new one
/// reaches it alone, from the plan kept since. Turned red by a face that keeps the node of the link
/// it lost.
#[cfg(all(wz_kept_lists, wz_kept_reports))]
#[test]
fn a_list_sent_by_a_plan_follows_the_link_that_took_a_place() {
    use wz_capi_port::FilteredPut;
    use wz_session_core::link_report::LinkOutcome;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| config.max_faces = 2,
            listener_policy,
        );
        let listener = sim.hand(engine);
        let stays = world_client(&sim, &endpoint, 3, 0xc1);
        let leaves = world_client(&sim, &endpoint, 4, 0xc2);
        let heard = counting(&stays, "demo/set/**");
        let _left = counting(&leaves, "demo/set/**");
        sim.turns_until("both faces", || listener.faces_up() == 2);
        let publisher = Publisher::of(&sim, &listener);
        let _ = publisher.put(None, None, None);
        let id = |byte| [padded(config_zid(byte).expect("the config's id"))];
        let (gone, came) = (id(0xc2), id(0xc3));
        let list = |ids| TargetNodes::reached(ids).expect("a list of nodes");
        assert_eq!(
            publisher.put(Some(list(&gone)), None, None),
            (FilteredPut::Sent(Ok(0)), 1),
            "CONTROL: the plan's face"
        );

        drop(leaves);
        sim.turns_until("its face to go", || listener.faces_up() == 1);
        let new = world_client(&sim, &endpoint, 5, 0xc3);
        let new_heard = counting(&new, "demo/set/**");
        sim.turns_until("the new client's face", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let before = heard.load(Ordering::SeqCst);
        assert!(matches!(
            publisher.put(None, None, None).0,
            FilteredPut::Sent(Ok(0))
        ));
        assert_eq!(
            publisher.put(Some(list(&gone)), None, None),
            (FilteredPut::Sent(unreached()), 0),
            "the node that left"
        );
        let noted = Noted::default();
        assert_eq!(
            publisher.put(Some(list(&came)), Some(&noted), None),
            (FilteredPut::Sent(Ok(0)), 1)
        );
        let sends = noted.sends();
        assert_eq!(sends.len(), 1);
        assert_eq!(
            (sends[0].1, sends[0].2),
            (config_zid(0xc3), LinkOutcome::Sent)
        );
        sim.turns_until("the new client to hear both", || {
            new_heard.load(Ordering::SeqCst) == 2
        });
        sim.turns_to_rest();
        assert_eq!(new_heard.load(Ordering::SeqCst), 2);
        assert_eq!(
            heard.load(Ordering::SeqCst),
            before + 1,
            "the bare put alone"
        );
    });
}

/// A put to the list of both clients reports each of its sends by its node: both sent while both
/// links have room, and once the first client's link takes nothing more, that client's dropped and
/// the second's sent. Turned red by a list whose report is refused or left empty, or by one link's
/// want of room read as every link's.
#[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
#[test]
fn a_put_to_a_list_reports_each_nodes_send() {
    use wz_session_core::link_report::LinkOutcome;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        let put = |key: &str| {
            let noted = Noted::default();
            let _ = world.put_to_list_of_both(key, PublishOptions::put().with_link_report(&noted));
            (noted.of(0xc1), noted.of(0xc2))
        };
        assert_eq!(
            put("demo/set/room"),
            (LinkOutcome::Sent, LinkOutcome::Sent),
            "CONTROL: both links had room"
        );
        sim.withhold_room(world.reads_at[0]);
        let mut last = (LinkOutcome::Sent, LinkOutcome::Sent);
        for _ in 0..PUT_AT_MOST {
            last = put("demo/set/stalled");
            if last.0 != LinkOutcome::Sent {
                break;
            }
        }
        assert_eq!(last, (LinkOutcome::Dropped, LinkOutcome::Sent));
        sim.give_room(world.reads_at[0]);
    });
}

/// A put to the list of both clients that states a retry offers the stalled client's link again on
/// each further pass and the other's once, and reports each: the stalled client's dropped, the
/// other's sent, whose client hears the put once. Turned red by a retry whose passes note no face
/// (`Session::retry_on_faces`, `Session::retry_on_links`), or by one that offers the put again to
/// the link that took it.
#[cfg(all(
    wz_write_reports,
    feature = "publish-reached-targets",
    feature = "admission-retry"
))]
#[test]
fn a_retried_put_to_a_list_offers_again_only_the_link_with_no_room() {
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::link_report::LinkOutcome;
    use wz_session_core::policy::PublisherAdmissionRetry;

    const RETRY: AdmissionRetry = match AdmissionRetry::new(3, 1_000) {
        Ok(retry) => retry,
        Err(_) => panic!("a retry of three further passes"),
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let retrying = |config: &crate::CoopConfig| {
            let mut policy = listener_policy(config);
            policy
                .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                .expect("the test build's domain holds every value");
            policy
        };
        let world = TwoClients::up_under(&sim, retrying, |_| {});
        let pauses = || world.listener.takes.retry_pauses.load(Ordering::Relaxed);
        sim.withhold_room(world.reads_at[0]);
        let mut made = 0;
        let last = loop {
            let noted = Noted::default();
            let before = pauses();
            let answer = world.put_to_list_of_both(
                &format!("demo/set/retry/{made}"),
                PublishOptions::put()
                    .with_admission_retry(RETRY)
                    .with_link_report(&noted),
            );
            assert_eq!(answer, Ok(0), "a retry that found no room succeeds");
            made += 1;
            if pauses() != before || made == PUT_AT_MOST {
                break (pauses() - before, noted.of(0xc1), noted.of(0xc2));
            }
        };
        assert_eq!(
            last,
            (
                RETRY.attempts.get() as usize,
                LinkOutcome::Dropped,
                LinkOutcome::Sent
            )
        );
        sim.give_room(world.reads_at[0]);
        sim.turns_until("the second client to hear every put", || {
            world.heard()[1] == made
        });
        sim.turns_to_rest();
        assert_eq!(world.heard()[1], made, "each put once");
    });
}

/// A droppable put that states a retry, whose queue drops at once, is dropped on a link another send came
/// to wait for the room of in the put's pause: the room is that send's, as it is before a put's first
/// offer. The list's other link took the put and its report says each. CONTROL: with no such wait the
/// link takes the put on the pass after the pause. Turned red by a retry whose later offers ask no line
/// (`Session::leg_place_of`), which takes the room from the send that waits for it.
#[cfg(all(
    debug_assertions,
    wz_behind_waiters,
    wz_face_places,
    wz_write_reports,
    feature = "admission-retry",
    feature = "publish-reached-targets",
    feature = "query",
    feature = "queryable",
    feature = "std",
    feature = "threads"
))]
#[test]
fn a_retried_put_is_dropped_behind_a_wait_that_came_in_its_pause() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::link_report::LinkOutcome;
    use wz_session_core::policy::PublisherAdmissionRetry;

    each_seed(|seed| {
        for stands in [false, true] {
            let sim = Sim::new(seed);
            let retrying = |config: &crate::CoopConfig| {
                let mut policy = listener_policy(config);
                policy
                    .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                    .expect("the test build's domain holds every value");
                policy
            };
            let world = TwoClients::up_under(&sim, retrying, |config| {
                config.tx_queue.wait_before_drop_us = 0;
            });
            let pauses = || world.listener.takes.retry_pauses.load(Ordering::Relaxed);
            let put = || {
                let noted = Noted::default();
                let before = pauses();
                let retry = AdmissionRetry::new(3, 1_000).expect("further passes");
                let answer = world.put_to_list_under(
                    "demo/set/retry",
                    CongestionControl::Drop,
                    PublishOptions::put()
                        .with_admission_retry(retry)
                        .with_link_report(&noted),
                );
                let report = (noted.of(0xc1), noted.of(0xc2));
                (answer, pauses() - before, report)
            };
            let stalled = world.reads_at[0];
            sim.withhold_room(stalled);
            assert!(
                (0..PUT_AT_MOST).any(|_| put().1 > 0),
                "CONTROL: a put found the link full"
            );

            let beside = Box::into_raw(Box::new(EngineHold::clone(world.listener.holder())));
            // SAFETY: the hold lies in its box until this seed's wait was let go of, below.
            let session: &'static IpEngine = unsafe { &*beside };
            let waits = Rc::new(RefCell::new(None));
            let kept = Rc::clone(&waits);
            sim.beside_a_retry_pause(move || {
                room_again(stalled);
                *kept.borrow_mut() = stands.then(|| session.waiting_beside(&[0, 1]));
            });
            let last = put();
            drop(waits.take());
            // SAFETY: made by `Box::into_raw` above, and no borrow of it is left.
            drop(unsafe { Box::from_raw(beside) });
            let first = if stands {
                LinkOutcome::Dropped
            } else {
                LinkOutcome::Sent
            };
            assert_eq!(
                last,
                (Ok(0), 1, (first, LinkOutcome::Sent)),
                "seed {seed:#x}, another waits: {stands}"
            );
        }
    });
}

/// A put whose links all promised it room only on the last pass of its wait has longer chains to
/// bring to their end, so the pass that begins it is not its last. The first client's link takes
/// nothing more, so nothing but the passes' own answers ends the wait. CONTROL: a send that finds
/// room on the pass after has one. Turned red by a wait that ends once it is spent whatever its
/// last pass began (`SendWait::turned_to_the_end`), which leaves the rest of a chain unsent.
#[test]
fn a_put_begun_on_the_last_pass_of_its_wait_goes_on_past_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        sim.withhold_room(world.reads_at[0]);
        let (_, refused) = world.block_until_refused("demo/set/begun");
        assert!(refused.is_some(), "CONTROL: the link is full");
        assert_eq!(world.listener.passes_after_the_turn(1, 1), 1);
        assert_eq!(world.listener.passes_after_the_turn(1, 3), 3);
        // Read again before the sessions close: a close that waits for a full link's room holds its
        // session's lock, and the world's turns in that wait step the other sessions on this thread.
        sim.give_room(world.reads_at[0]);
    });
}

/// A blocking put to both clients longer than a link's ring, whose clients' connections are reset
/// while it waits for their links to take the rest of their chains: with one reset the put goes on
/// to the other client, which hears it whole, and is told it was taken in part; with both reset no
/// link took it, and it is answered the loss, where a put made once a node of the set is gone is
/// answered unreached.
/// CONTROL: the connections were reset inside the put. Turned red by a set's answer that is one
/// link's loss whatever the others took (`Session::nodes_answer` past `SendWait::answer`), or by one
/// that hides the reset link.
#[test]
fn a_long_put_to_a_set_is_sent_once_a_link_took_it_whichever_others_were_reset() {
    for resets in [&[1][..], &[0, 1][..]] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let world = TwoClients::up(&sim);
            let reset: Vec<SocketAddr> = resets.iter().map(|&at| world.reads_at[at]).collect();
            let left = world.reads_at.len() - reset.len();
            let watch = EngineHold::clone(world.listener.holder());
            let in_the_put = Arc::new(AtomicUsize::new(0));
            let inside = Arc::clone(&in_the_put);
            for &peer in &reset {
                sim.cut_the_next_write(peer, 2 * super::SHORT_BATCH);
            }
            sim.beside_withheld_room(move || {
                inside.fetch_add(1, Ordering::Relaxed);
                for &peer in &reset {
                    leave_stream_beside(peer, Leaves::Reset);
                }
                for _ in 0..10_000 {
                    if watch.faces_up() == left {
                        break;
                    }
                    turn_beside();
                }
                assert_eq!(watch.faces_up(), left, "CONTROL: the listener lost each");
            });
            let long = super::longer_than_a_ring();
            let put = |key| world.put_bytes_to_both(key, CongestionControl::Block, &long);
            let sent = put("demo/set/long");
            assert_eq!(
                in_the_put.load(Ordering::Relaxed),
                1,
                "CONTROL: the links were lost inside the put"
            );
            if left == 0 {
                assert_eq!(sent, Err(FanoutError::LinkLost), "no link took it");
            } else {
                assert_eq!(sent, Err(FanoutError::LostInPart), "one link took it");
                sim.turns_until("the client left to hear the put", || {
                    world.heard() == [1, 0]
                });
            }
            assert_eq!(
                put("demo/set/gone"),
                unreached(),
                "a node of the set is gone"
            );
            sim.turns_to_rest();
            assert_eq!(world.heard(), [left, 0], "nothing more was heard");
        });
    }
}

/// A blocking put to three clients waits for the room of two of their links, and in that wait one of
/// the two, or both, is reset while the other reads again: the put is taken in part, and its caller is
/// told each link that failed once, the first by its slot and by what ended it. So it is where the
/// listener was told of the loss before the put wakes, and where the put's own write meets the reset
/// first. CONTROL: the link was lost inside the wait, and
/// told of there in the first order alone. Turned red by a wait on several links that tells the loss
/// of one as a failure of a link unknown (`Session::note_went`), as one of the link that stood, or
/// twice (`SendWait::told_lost`), and by an end kept for one link of the session alone.
#[cfg(all(feature = "call-cause", not(wz_in_place)))]
#[test]
fn a_put_that_loses_one_of_the_links_it_waits_for_tells_that_link_and_its_end() {
    use wz_session_core::link::LinkCauseKind;
    use wz_session_core::link_restriction::LinkSlot;
    use wz_session_core::write_failure;

    let both: &[usize] = &[0, 1];
    let rows = [&both[..1], &both[1..], both]
        .into_iter()
        .flat_map(|lost| [(lost, true), (lost, false)]);
    for (lost, told_first) in rows {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let world = TwoClients::up_under(&sim, listener_policy, |config| config.max_faces = 3);
            let endpoint = world.listener_endpoint.clone();
            let _third = world_client(&sim, &endpoint, 5, 0xc3);
            sim.turns_until("the third face", || world.listener.faces_up() == 3);
            sim.turns_to_rest();
            let of = |at| lost.contains(&at);
            let [gone, stalled] = [true, false].map(|gone| {
                let ends = world.reads_at.iter().enumerate();
                ends.filter(|&(at, _)| of(at) == gone)
                    .map(|(_, &end)| end)
                    .collect::<Vec<_>>()
            });
            let left = 3 - lost.len();
            for at in world.reads_at {
                sim.withhold_room(at);
            }
            let watch = EngineHold::clone(world.listener.holder());
            let waited = Arc::new(AtomicUsize::new(0));
            let waits = Arc::clone(&waited);
            sim.beside_withheld_room(move || {
                waits.fetch_add(1, Ordering::Relaxed);
                for at in gone {
                    leave_stream_beside(at, Leaves::Reset);
                }
                for _ in 0..10_000 {
                    if !told_first || watch.faces_up() == left {
                        break;
                    }
                    turn_beside();
                }
                let up = if told_first { left } else { 3 };
                assert_eq!(watch.faces_up(), up, "CONTROL: what the listener was told");
                for at in stalled {
                    room_again(at);
                }
            });
            let put = || {
                write_failure::forget();
                world.listener.publish_on_wire_all(
                    "demo/set/three",
                    &WireKey::literal(),
                    b"v",
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Block),
                )
            };
            let refused = (0..PUT_AT_MOST).map(|_| put()).find(Result::is_err);
            let told = write_failure::take();
            assert_eq!(
                waited.load(Ordering::Relaxed),
                1,
                "CONTROL: the link was lost inside a wait for room"
            );
            assert_eq!(
                refused,
                Some(Err(FanoutError::LostInPart)),
                "lost {lost:?}, told first {told_first}"
            );
            let told = told.expect("the put tells the link that failed");
            let slot = LinkSlot::listener(0)
                .filter(|_| cfg!(feature = "link-sets"))
                .map(LinkSlot::get);
            assert_eq!(
                (told.links, told.slot, told.cause.kind),
                (lost.len() as u16, slot, LinkCauseKind::Reset),
                "lost {lost:?}, told first {told_first}, seed {seed:#x}"
            );
        });
    }
}

/// A blocking put to a set of two nodes, all of them or none, or to a list of the two, each that can be
/// reached, waits for the room of one's link, and in that wait the
/// connection of the other is reset: its caller is told the reset, whether the listener was told of it
/// before the put wakes or the put's own write meets it. CONTROL: the link was lost inside the wait.
/// Turned red by a set's lost face told as a link unknown, or not told at all.
#[cfg(all(feature = "call-cause", not(wz_in_place)))]
#[test]
fn a_put_to_a_set_that_loses_a_link_in_its_wait_tells_why_it_ended() {
    use wz_session_core::link::LinkCauseKind;
    use wz_session_core::link_restriction::LinkSlot;
    use wz_session_core::write_failure;

    let rows = [true, false]
        .into_iter()
        .flat_map(|told_first| [(told_first, false), (told_first, true)])
        .filter(|&(_, list)| !list || cfg!(feature = "publish-reached-targets"));
    for (told_first, list) in rows {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let world = TwoClients::up(&sim);
            let [stalled, lost] = world.reads_at;
            let watch = EngineHold::clone(world.listener.holder());
            let waited = Arc::new(AtomicUsize::new(0));
            let waits = Arc::clone(&waited);
            sim.withhold_room(stalled);
            // A link with room took the list's put before the wait, and is none it loses.
            if list {
                sim.withhold_room(lost);
            }
            sim.beside_withheld_room(move || {
                waits.fetch_add(1, Ordering::Relaxed);
                leave_stream_beside(lost, Leaves::Reset);
                for _ in 0..10_000 {
                    if !told_first || watch.faces_up() < 2 {
                        break;
                    }
                    turn_beside();
                }
                assert_eq!(watch.faces_up() < 2, told_first, "CONTROL: what was told");
                room_again(stalled);
            });
            write_failure::forget();
            let refused = (0..PUT_AT_MOST)
                .map(|_| {
                    #[cfg(feature = "publish-reached-targets")]
                    if list {
                        return world.put_to_list_of_both("demo/set/reset", PublishOptions::put());
                    }
                    world.put_to_both("demo/set/reset", CongestionControl::Block)
                })
                .find(Result::is_err);
            let told = write_failure::take();
            assert_eq!(waited.load(Ordering::Relaxed), 1, "CONTROL: lost in a wait");
            assert!(refused.is_some(), "told first {told_first}, list {list}");
            let slot = LinkSlot::listener(0)
                .filter(|_| cfg!(feature = "link-sets"))
                .map(LinkSlot::get);
            let told = told.map(|told| (told.links, told.slot, told.cause.kind));
            assert_eq!(
                told,
                Some((1, slot, LinkCauseKind::Reset)),
                "told first {told_first}, list {list}, seed {seed:#x}, {refused:?}"
            );
        });
    }
}

/// A blocking put to both clients waits for the first client's link's room, and while it waits
/// the second client's connection is lost and the first client reads again: the put is answered the
/// loss and heard by neither, the first client, whose link has room now, among them. Turned
/// red by a pass that sends to the faces left of the set once one was lost
/// (`SetVerdict::Missing` read as a commit, or `decide_set` reading only the faces asked), or by a
/// loss in the wait answered as a set no link reached.
#[test]
fn a_blocking_put_to_a_set_one_link_of_which_is_lost_in_its_wait_is_heard_by_none() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = TwoClients::up(&sim);
        let [stalled, lost] = world.reads_at;
        let watch = EngineHold::clone(world.listener.holder());
        let waited = Arc::new(AtomicUsize::new(0));
        let waits = Arc::clone(&waited);
        sim.withhold_room(stalled);
        sim.beside_withheld_room(move || {
            waits.fetch_add(1, Ordering::Relaxed);
            end_stream_beside(lost);
            for _ in 0..10_000 {
                if watch.faces_up() < 2 {
                    break;
                }
                turn_beside();
            }
            assert!(watch.faces_up() < 2, "CONTROL: the listener lost the face");
            room_again(stalled);
        });
        let (answered, refused) = world.block_until_refused("demo/set/lost");
        let (unsent, refusal) = refused.expect("a put waited for room");
        assert_eq!(
            waited.load(Ordering::Relaxed),
            1,
            "CONTROL: the link was lost inside a wait for room"
        );
        assert_eq!(refusal, FanoutError::LinkLost);
        assert_eq!(
            world.put_to_both("demo/set/after", CongestionControl::Block),
            unreached(),
            "CONTROL: the set of a put made after the loss is not reached"
        );
        assert!(
            !answered.is_empty(),
            "CONTROL: a put was sent before the link filled"
        );
        sim.give_room(stalled);
        sim.turns_until(
            "the first client to hear every put answered as sent",
            || world.heard()[0] == answered.len(),
        );
        sim.turns_to_rest();
        assert_eq!(
            world.keys(0),
            answered,
            "the client whose link had room again heard none of {unsent}"
        );
        assert!(
            world.keys(1).iter().all(|key| answered.contains(key)),
            "the lost client heard none of {unsent}"
        );
    });
}
