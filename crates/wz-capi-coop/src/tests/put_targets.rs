// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publish addressed to a set of nodes (`publish-targets`): judged once under the take that
//! decides it, sent to the face of each node of the set or to none, whatever room their links
//! have, and handed to the session's own subscribers once where the set names the session's own
//! node. A listener and the two clients that dialled it, in the simulated world under each seed of
//! its list: a client that stops reading is a stream whose room the world withholds, and a wait
//! for that room spends its whole bound of the session's clock.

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
    each_seed, end_stream_beside, room_again, turn_beside, HandedSession, IpEngine, Sim,
    SESSION_HOST,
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
            wz_capi_port::EntityOrder::subscriber(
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
fn padded(zid: SessionZid) -> [u8; MAX_PEER_ID_BYTES] {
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
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.keyexpr.to_owned());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// A listener, the two clients that dialled it (hosts `10.0.0.3` and `10.0.0.4`, zids `0xc1`
/// and `0xc2`), the keys each client heard on `demo/set/**`, and where each client's stream from
/// the listener is read, which `Sim::withhold_room` names.
struct TwoClients {
    listener: HandedSession,
    _clients: [HandedSession; 2],
    heard: [Keys; 2],
    reads_at: [SocketAddr; 2],
}

impl TwoClients {
    fn up(sim: &Sim) -> Self {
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
                // stream, and a put waits on that stream's room.
                config.tx_queue.wait_before_close_us = WAIT_US;
                config.tx_queue.expiry_keeps_session = true;
                config.tx_queue.no_progress_us = None;
                config.tx_queue.batching = false;
            },
            listener_policy,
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
            _clients: clients,
            heard,
            reads_at,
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

    /// [`Self::put_to_both`] of `payload`.
    fn put_bytes_to_both(
        &self,
        key: &str,
        congestion: CongestionControl,
        payload: &[u8],
    ) -> Result<usize, FanoutError> {
        let id = |byte| padded(config_zid(byte).expect("the config's id"));
        let set = [id(0xc1), id(0xc2)];
        let nodes = TargetNodes::new(&set).expect("a set of nodes");
        self.listener.publish_on_wire_all(
            key,
            &WireKey::literal(),
            payload,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion)
                .with_target_nodes(nodes),
        )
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
/// though another thread's put goes round both faces' send places between the asking and the
/// sending: no thread holds two faces' places, so nothing but the promise keeps that room from a
/// sender that comes between, which finds none on either link and waits. CONTROL: the same put of
/// the other thread, made where no link promised its room, takes it on both. Turned red by a put
/// to a set that asks its links whether they have room and keeps none of it
/// (`Session::promise_faces` giving its promises back), which finds both links full once it sends.
#[cfg(all(feature = "std", wz_face_places))]
#[test]
fn a_put_to_a_set_keeps_the_room_it_was_promised_from_a_sender_that_comes_between() {
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    // A bound of the machine's clock on what another thread does: one that waits on what never
    // comes fails the test rather than holding it.
    const BOUND: Duration = Duration::from_secs(20);
    // Another thread's put to every face, told once it ended.
    fn between(engine: EngineHold<IpEngine>) -> Receiver<()> {
        let (sent, ended) = channel();
        std::thread::spawn(move || {
            let _ = engine.publish_on_wire_all(
                "demo/set/between",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop),
            );
            let _ = sent.send(());
        });
        ended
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
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = stalled(&sim);
        let ended = between(EngineHold::clone(world.listener.holder()));
        assert_eq!(ended.recv_timeout(BOUND), Ok(()), "CONTROL: it was sent");
        read_again(&sim, &world);
        let alone = ["demo/set/between"];
        assert_eq!([world.keys(0), world.keys(1)], [alone, alone], "CONTROL");
        drop((world, sim));

        let sim = Sim::new(seed);
        let world = stalled(&sim);
        let other = EngineHold::clone(world.listener.holder());
        let (asks, asked) = channel();
        *world
            .listener
            .takes
            .judged_whole
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(move || {
            let tries = || other.takes.place_tries.load(Ordering::SeqCst);
            let (before, until) = (tries(), Instant::now() + BOUND);
            let ended = between(EngineHold::clone(&other));
            // Both faces' places, each tried once in the first round of the other put.
            while tries() < before + 2 && Instant::now() < until {
                std::thread::yield_now();
            }
            let _ = asks.send((tries() >= before + 2, ended));
        }));
        assert_eq!(
            world.put_to_both("demo/set/promised", CongestionControl::Drop),
            Ok(0)
        );
        let (tried, ended) = asked.try_recv().expect("the links promised their room");
        assert!(tried, "CONTROL: the other put went round both places first");
        read_again(&sim, &world);
        assert_eq!(ended.recv_timeout(BOUND), Ok(()), "the other put ended");
        sim.turns_to_rest();
        for at in 0..2 {
            let keys = world.keys(at);
            let times = keys.iter().filter(|key| *key == "demo/set/promised");
            assert_eq!(times.count(), 1, "client {at} heard {keys:?}");
        }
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
/// and a plain put after it, and is answered as sent, the second link being a lost one and not a
/// failure of the put. CONTROL: the connection was lost inside the put. Turned red by a lost link
/// that ends the put or fails it (`LinkLeg::send_under_promise_at`).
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
            Ok(0)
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

/// A droppable put to both clients made while another sender holds one client's face's send
/// place is dropped on every face and its caller told, under the pico profile the tests' sessions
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
        let world = TwoClients::up(&sim);
        let dropped = world
            .listener
            .holding_the_send_place_of(1, || {
                world.put_to_both("demo/set/held", CongestionControl::Drop)
            })
            .expect("a client's face holds its link at the first place past the dial role's");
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

/// A blocking put to both clients waits for the first client's link's room, and while it waits
/// the second client's connection is lost and the first client reads again: the put is answered
/// unreached and heard by neither, the first client, whose link has room now, among them. Turned
/// red by a pass that sends to the faces left of the set once one was lost
/// (`SetVerdict::Missing` read as a commit, or `decide_set` reading only the faces asked).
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
        assert_eq!(Err(refusal), unreached());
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
