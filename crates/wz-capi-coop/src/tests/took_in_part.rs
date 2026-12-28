// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A listener's write to two clients, one of whose links takes nothing more: a write that may not
//! be dropped is owed to each, so it is answered `FanoutError::TookInPart` once its wait for the
//! full link is spent, the client whose link has room hears it once, and the full link counts it
//! lost. One that may be dropped is answered as sent, as zenoh-pico answers it.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use wz_capi_port::{
    FanoutError, FilterId, FilterPlane, FilteredPut, KeyHold, SessionApi, SubscriberSink, WireKey,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::sink::SampleRef;

#[cfg(feature = "local-subscriber")]
use super::delivering_locally as listener_policy;
use super::listen::{host, world_client, world_listener_under};
use super::sim::{
    each_seed, leave_stream_beside, room_again, HandedSession, IpEngine, Leaves, Sim, SESSION_HOST,
};
#[cfg(not(feature = "local-subscriber"))]
use crate::engine::resolve_policy as listener_policy;

/// How long a write that may not be dropped waits for room in all, in microseconds.
const WAIT_US: u64 = 200_000;
/// How long one that may be dropped waits, in microseconds: [`WRITES_AT_MOST`] such waits are spent
/// within the lease.
const DROP_WAIT_US: u64 = 20_000;
/// The most writes made before one finds no room on the full link: its stream takes the first's
/// frame or owes it, and one after it asks for room it does not find.
const WRITES_AT_MOST: usize = 8;
/// The key every write of these tests is on.
const KEY: &str = "demo/part";

/// The payloads a subscriber heard, in order.
type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

fn hearing(session: &IpEngine) -> Heard {
    let heard = Heard::default();
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// How a write is made.
#[derive(Clone, Copy, Debug)]
enum Write {
    /// `z_put`.
    Put,
    /// `z_publisher_put`, with nothing of its own.
    Declared,
    /// `z_delete`.
    Delete,
    /// A put in several fragments.
    Fragments,
}

/// A listener and the two clients that dialled it, each with a subscriber on [`KEY`] as the
/// listener has.
struct World {
    listener: HandedSession,
    _clients: [HandedSession; 2],
    own: Heard,
    heard: [Heard; 2],
    /// Where each client's stream from the listener is read.
    reads_at: [SocketAddr; 2],
    /// The listener's publisher on [`KEY`], whose puts of no options of their own may not be
    /// dropped.
    publisher: FilterId,
    _key: KeyHold,
}

/// A write to every link and to the session's own subscribers.
fn options(congestion: CongestionControl) -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Any)
        .with_congestion_control(congestion)
}

impl World {
    fn up(sim: &Sim) -> Self {
        let (engine, endpoint) = world_listener_under(
            sim,
            SESSION_HOST,
            |config| {
                config.max_faces = 2;
                config.batch_size = 512;
                // The wait is spent well within the lease, so a link it was spent on stands; and
                // a lane holds one batch, each message written as it is sent, so a few writes
                // fill a link.
                config.tx_queue.sizes = [1; Priority::NUM];
                config.tx_queue.wait_before_close_us = WAIT_US;
                config.tx_queue.wait_before_drop_us = DROP_WAIT_US;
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
        let own = hearing(&listener);
        let key = listener
            .acquire_keyexpr(KEY)
            .expect("a session with ids left declares");
        let wire = WireKey::aliased(super::held_mapping(&key), None).at_row(key.row());
        let publisher = listener
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &wire,
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(KEY),
                    aggregate: false,
                }),
                Locality::Any,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        let params = options(CongestionControl::Block)
            .plain_put_params()
            .expect("a put with no options of its own is plain");
        listener.keep_write_filter_plain(
            publisher,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wire.declared(),
            )),
        );
        sim.turns_until("both clients' subscribers", || {
            listener.faces_up() == 2 && !listener.write_filter_active(publisher)
        });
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
            own,
            heard,
            reads_at,
            publisher,
            _key: key,
        }
    }

    /// The write `n` made as `write` says: what it carries and what it is answered.
    fn write(
        &self,
        write: Write,
        congestion: CongestionControl,
        n: usize,
    ) -> (Vec<u8>, Result<usize, FanoutError>) {
        let mut payload = format!("write {n}").into_bytes();
        let mut opts = options(congestion);
        match write {
            Write::Put => {}
            Write::Declared => {
                let put = super::put_by_door(&*self.listener, self.publisher, &payload, &opts).0;
                let FilteredPut::Sent(sent) = put else {
                    panic!("CONTROL: the clients' subscribers opened the filter");
                };
                return (payload, sent);
            }
            // A delete carries nothing.
            Write::Delete => {
                payload.clear();
                opts = PublishOptions::del()
                    .with_locality(Locality::Any)
                    .with_congestion_control(congestion);
            }
            Write::Fragments => payload.resize(1200, 0x5a),
        }
        let sent = self
            .listener
            .publish_on_wire_all(KEY, &WireKey::literal(), &payload, &opts);
        (payload, sent)
    }

    /// The messages the listener's links lost.
    #[cfg(feature = "link-facts")]
    fn lost(&self) -> u64 {
        SessionApi::session_link_counts(&*self.listener).messages_lost_this_life
    }
}

/// A write that may not be dropped, made while the first client's link takes nothing more, is
/// answered as taken in part once its wait is spent and not before, whichever way it is made; the
/// second client hears it once, with every write before it, and so does the session's own
/// subscriber; the first client, which reads again, hears those answered as sent and not that one;
/// and the full link alone counts it lost. The CONTROL is a write answered as sent before the link
/// is full. Turned red by a failure another link's taking hides (`folded`), by one the session's
/// own subscribers' taking hides (`Session::put`), or by a told expiry the link does not count
/// (`answer_no_room`).
#[test]
fn a_write_that_may_not_be_dropped_is_told_that_a_standing_link_missed_it() {
    for write in [Write::Put, Write::Declared, Write::Delete, Write::Fragments] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let world = World::up(&sim);
            sim.withhold_room(world.reads_at[0]);
            let mut sent = Vec::new();
            let mut missed = None;
            for n in 0..WRITES_AT_MOST {
                let began_us = sim.clock().now_us();
                let (payload, answer) = world.write(write, CongestionControl::Block, n);
                if let Err(told) = answer {
                    missed = Some((payload, told, sim.clock().now_us() - began_us));
                    break;
                }
                sent.push(payload);
            }
            let at = format!("{write:?}, seed {seed:#x}");
            let (payload, told, took_us) = missed.unwrap_or_else(|| panic!("{at}: none told"));
            assert_eq!(told, FanoutError::TookInPart, "{at}");
            assert!(took_us >= WAIT_US, "{at}: told after {took_us} us");
            assert_eq!(world.listener.faces_up(), 2, "{at}: both links stand");
            #[cfg(feature = "link-facts")]
            assert_eq!(world.lost(), 1, "{at}: lost on the full link alone");
            let mut every = sent.clone();
            every.push(payload);
            sim.give_room(world.reads_at[0]);
            sim.turns_until("the second client to hear every write", || {
                world.heard[1].lock().unwrap().len() >= every.len()
            });
            sim.turns_to_rest();
            assert_eq!(*world.heard[1].lock().unwrap(), every, "{at}");
            if !matches!(write, Write::Fragments) {
                assert!(!sent.is_empty(), "CONTROL: {at}");
                assert_eq!(*world.heard[0].lock().unwrap(), sent, "{at}");
            }
            let own = world.own.lock().unwrap().clone();
            if cfg!(feature = "local-subscriber") {
                assert_eq!(own, every, "{at}: its own subscriber");
            } else {
                assert!(own.is_empty(), "{at}: a session handed nothing of its own");
            }
        });
    }
}

/// A write that may not be dropped, whose full link has room again within its wait, is answered as
/// sent and heard once by each client. The CONTROL is that the room came inside a wait. Turned red
/// by a pass that found no room kept as a miss once a later one took the write.
#[test]
fn a_write_whose_full_link_has_room_again_in_its_wait_is_sent() {
    for write in [Write::Put, Write::Fragments] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let world = World::up(&sim);
            let full = world.reads_at[0];
            sim.withhold_room(full);
            let waited = std::rc::Rc::new(core::cell::Cell::new(false));
            let inside = std::rc::Rc::clone(&waited);
            sim.beside_withheld_room(move || {
                inside.set(true);
                room_again(full);
            });
            let mut sent = Vec::new();
            while !waited.get() && sent.len() < WRITES_AT_MOST {
                let (payload, answer) = world.write(write, CongestionControl::Block, sent.len());
                assert!(answer.is_ok(), "{write:?}, seed {seed:#x}: {answer:?}");
                sent.push(payload);
            }
            assert!(waited.get(), "CONTROL: {write:?}, seed {seed:#x}");
            sim.turns_until("both clients to hear every write", || {
                (world.heard.iter()).all(|heard| heard.lock().unwrap().len() >= sent.len())
            });
            sim.turns_to_rest();
            for heard in &world.heard {
                assert_eq!(*heard.lock().unwrap(), sent, "{write:?}, seed {seed:#x}");
            }
        });
    }
}

/// A write that may be dropped, made while the first client's link takes nothing more, is answered
/// as sent each time, the second client hearing every one: what zenoh-pico answers a write any of
/// its peers took. The full link counts each it dropped, once. Turned red by a drop told as a miss
/// (`SendWait::failed_on`), or by one no link counts.
#[test]
fn a_write_that_may_be_dropped_is_sent_where_any_link_took_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = World::up(&sim);
        sim.withhold_room(world.reads_at[0]);
        for n in 0..WRITES_AT_MOST {
            let (_, answer) = world.write(Write::Put, CongestionControl::Drop, n);
            assert!(answer.is_ok(), "seed {seed:#x}, write {n}: {answer:?}");
        }
        sim.give_room(world.reads_at[0]);
        sim.turns_to_rest();
        assert_eq!(world.heard[1].lock().unwrap().len(), WRITES_AT_MOST);
        assert!(
            world.heard[0].lock().unwrap().len() < WRITES_AT_MOST,
            "CONTROL: the full link dropped some"
        );
        assert_eq!(world.listener.faces_up(), 2, "CONTROL: both links stand");
        #[cfg(feature = "link-facts")]
        assert_eq!(
            world.lost(),
            (WRITES_AT_MOST - world.heard[0].lock().unwrap().len()) as u64,
            "seed {seed:#x}: each dropped is lost once on the full link"
        );
    });
}

/// A write that may not be dropped, one of whose links was reset by its client, is answered as
/// sent where the other took it: the client's end is told by itself, and its link owes nothing.
/// Turned red by a lost link counted as a standing one that missed the write.
#[test]
fn a_write_one_link_of_which_was_reset_is_sent_where_the_other_took_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let world = World::up(&sim);
        leave_stream_beside(world.reads_at[0], Leaves::Reset);
        let (payload, answer) = world.write(Write::Put, CongestionControl::Block, 0);
        assert!(answer.is_ok(), "seed {seed:#x}: {answer:?}");
        sim.turns_to_rest();
        assert_eq!(*world.heard[1].lock().unwrap(), [payload]);
    });
}
