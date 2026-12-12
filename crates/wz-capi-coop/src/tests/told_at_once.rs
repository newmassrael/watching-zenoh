// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session of one face and one thread tells its peer of its declarations as it makes them
//! (`wz_told_at_once`), over a link that has no room: the change waits where it is made, and a link
//! that makes none within the wait ends, so nothing is kept to be told later.

use std::cell::Cell;
use std::rc::Rc;

use wz_capi_port::{EntityRow, PeerLists, Refusal, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, room_again, room_for_one_write, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{config_zid, CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// How long a message that may not be dropped waits for room, in microseconds.
const WAIT_US: u64 = 2_000_000;
/// The most blocking publishes made before one waits for room: the stream takes the first's frame
/// or owes it, and the one after it asks for room.
const FILL_AT_MOST: usize = 4;

/// A client that sends each message as it is made, rested on its link to a stand-in, which has
/// room still.
fn opened(sim: &Sim) -> (StandIn, EngineHold<IpEngine>) {
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let config = sim.config();
    let client = sim.open_ip(CoopConfig {
        zid: config_zid(0xbe),
        tx_queue: TxQueueConf {
            wait_before_close_us: WAIT_US,
            no_progress_us: None,
            expiry_keeps_session: true,
            batching: false,
            ..config.tx_queue
        },
        endpoints: vec![format!("tcp/{STAND_IN_AT}")],
        ..config
    });
    sim.rest(&client);
    (peer, client)
}

/// Have the link of `client` take nothing more, and fill it with blocking publishes until one
/// waits for room, which the link gives it for that one write. CONTROL: one waited.
fn fill(sim: &Sim, client: &EngineHold<IpEngine>) {
    sim.withhold_room(STAND_IN_AT);
    let filled = waits(sim);
    for _ in 0..FILL_AT_MOST {
        let _ = client.publish_on_wire_all(
            "demo/stall",
            &WireKey::literal(),
            b"blocking",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        if filled.get() {
            return;
        }
    }
    panic!("CONTROL: a blocking publish waited for room within {FILL_AT_MOST}");
}

/// The next wait for room is given it for one write: set once that wait ran.
fn waits(sim: &Sim) -> Rc<Cell<bool>> {
    let waited = Rc::new(Cell::new(false));
    let set = Rc::clone(&waited);
    sim.beside_withheld_room(move || {
        set.set(true);
        room_for_one_write(STAND_IN_AT);
    });
    waited
}

/// A subscriber on `keyexpr` that hears nothing the test reads.
fn subscribe(client: &IpEngine, keyexpr: &str) -> Result<EntityRow, Refusal> {
    subscribe_to(client, keyexpr, Locality::Any)
}

/// [`subscribe`], to the traffic `origin` admits.
fn subscribe_to(client: &IpEngine, keyexpr: &str, origin: Locality) -> Result<EntityRow, Refusal> {
    client
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                origin,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .map(|declared| declared.id)
}

/// How many declarations and retractions `peer` was told.
fn told(peer: &StandIn) -> usize {
    peer.seen(|seen| seen.declares)
}

/// A declaration and a retraction whose link has no room for them wait for it where they are made,
/// and the peer is told each once. CONTROL: each waited. Turned red by a change dropped for want of
/// room (`at_once::send`), or by one told before its link's room was asked.
#[test]
fn a_change_with_no_room_waits_for_it_and_is_told_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client) = opened(&sim);
        let mut row = None;
        for retracts in [false, true] {
            sim.give_room(STAND_IN_AT);
            sim.rest(&client);
            let before = told(&peer);
            fill(&sim, &client);
            let waited = waits(&sim);
            if let Some(row) = row.take().filter(|_| retracts) {
                client.undeclare_entity(row);
            } else {
                row = Some(subscribe(&client, "demo/stall/s").expect("a declaration"));
            }
            assert!(waited.get(), "CONTROL: the change waited (seed {seed:#x})");
            sim.give_room(STAND_IN_AT);
            sim.rest(&client);
            assert_eq!(
                told(&peer) - before,
                1,
                "the peer is told the change once, a retraction {retracts} (seed {seed:#x})"
            );
        }
    });
}

/// A subscriber of the session's own traffic is told to the peer neither as it is declared nor as
/// it goes, and one that takes the peer's is told both. The CONTROL is the second. Turned red by a
/// retraction of a row the peer was not told (`remove_row`).
#[test]
fn a_subscriber_of_the_sessions_own_traffic_is_told_to_no_peer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client) = opened(&sim);
        for (origin, changes) in [(Locality::SessionLocal, 0), (Locality::Any, 2)] {
            let before = told(&peer);
            let row = subscribe_to(&client, "demo/own", origin).expect("a declaration");
            client.undeclare_entity(row);
            sim.rest(&client);
            assert_eq!(
                told(&peer) - before,
                changes,
                "a subscriber of {origin:?} (seed {seed:#x})"
            );
        }
    });
}

/// A declaration whose link makes no room within the wait is refused, a client's whole, and its
/// link ends, so a peer that was not told of a change is never left holding the link. CONTROL: the
/// declaration took its whole wait. Turned red by a link kept past a change it was not told
/// (`at_once::send`).
#[test]
fn a_declaration_whose_link_makes_no_room_is_refused_and_ends_the_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_peer, client) = opened(&sim);
        fill(&sim, &client);
        let since = sim.clock().now_us();
        let declared = subscribe(&client, "demo/stall/s");
        assert!(
            sim.clock().now_us() - since >= WAIT_US,
            "CONTROL: the declaration waited (seed {seed:#x})"
        );
        assert_eq!(
            declared,
            Err(Refusal::ExceedsCapacity),
            "the client's one link refused it (seed {seed:#x})"
        );
        sim.reads_until(&client, "the link to end", || {
            client.peer_identities().is_empty()
        });
    });
}

/// A turn of a paced replay that its link has no room for waits for it on the reader, the link
/// kept, and the peer is told every row once. CONTROL: a send waited, and the build reaches a
/// pace. Turned red by a turn that ends its link as a change made on the reader does
/// (`at_once::resynced` reading no replay under way), which would end each next link too.
#[test]
fn a_replays_turn_with_no_room_waits_for_it_and_keeps_the_link() {
    const ROWS: [&str; 3] = ["demo/r/1", "demo/r/2", "demo/r/3"];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let config = sim.config();
        let client = sim.open_ip(CoopConfig {
            zid: config_zid(0xbf),
            tx_queue: TxQueueConf {
                wait_before_close_us: WAIT_US,
                no_progress_us: None,
                expiry_keeps_session: true,
                batching: false,
                ..config.tx_queue
            },
            endpoints: vec![format!("tcp/{STAND_IN_AT}")],
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        });
        sim.rest(&client);
        for key in ROWS {
            subscribe(&client, key).expect("a declaration");
        }
        sim.rest(&client);
        drop(peer);
        sim.reads_until(&client, "the link to be lost", || client.faces_up() == 0);
        client
            .set_replay_pacing(ReplayPacing::new(1, 200))
            .expect("CONTROL: the build reaches a pace");
        let next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        sim.steps_with_time(&client, 10, "the link to be dialled again", || {
            client.faces_up() == 1
        });
        sim.withhold_room(STAND_IN_AT);
        let waited = Rc::new(Cell::new(false));
        let set = Rc::clone(&waited);
        sim.beside_withheld_room(move || {
            set.set(true);
            room_again(STAND_IN_AT);
        });
        sim.steps_with_time(&client, 10, "the replay to tell every row", || {
            next.seen(|seen| seen.subscribers.len()) == ROWS.len()
        });
        assert!(
            waited.get(),
            "CONTROL: a send waited for room (seed {seed:#x})"
        );
        assert_eq!(client.faces_up(), 1, "the link is kept (seed {seed:#x})");
        sim.give_room(STAND_IN_AT);
        sim.rest(&client);
        assert_eq!(
            next.seen(|seen| seen.subscribers.len()),
            ROWS.len(),
            "the peer is told each row once (seed {seed:#x})"
        );
        assert_eq!(client.faces_up(), 1, "the link stands (seed {seed:#x})");
    });
}
