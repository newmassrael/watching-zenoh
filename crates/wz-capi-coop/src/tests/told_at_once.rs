// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session that keeps nothing of what its peers were told tells them of its declarations as
//! it makes them (`wz_told_at_once`), over a link that has no room: the change waits where it is
//! made, and a link that makes none within the wait ends, so nothing is kept to be told later.

use std::cell::Cell;
use std::rc::Rc;

use wz_capi_port::{EntityRow, PeerLists, Refusal, SessionApi, SubscriberSink, WireKey};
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
/// (`at_once::send`), or by one waited for again where the wait made before the operation's take
/// was spent on it (`Legs::after_waits`).
#[test]
fn a_declaration_whose_link_makes_no_room_is_refused_and_ends_the_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_peer, client) = opened(&sim);
        fill(&sim, &client);
        let since = sim.clock().now_us();
        let declared = subscribe(&client, "demo/stall/s");
        let waited_us = sim.clock().now_us() - since;
        assert!(
            waited_us >= WAIT_US,
            "CONTROL: the declaration waited (seed {seed:#x})"
        );
        assert!(
            waited_us < 2 * WAIT_US,
            "the wait is made once, for {waited_us} us (seed {seed:#x})"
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

/// The keys the naming tests declare, in the order a replay tells them.
const NAMED: [&str; 2] = ["demo/n/1", "demo/n/2"];

/// A client that dials its stand-in again, with each of [`NAMED`] declared and told: the stand-in,
/// the client, and the holds.
fn opened_naming(sim: &Sim) -> (StandIn, EngineHold<IpEngine>, Vec<wz_capi_port::KeyHold>) {
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let client = sim.open_ip(CoopConfig {
        zid: config_zid(0xbd),
        endpoints: vec![format!("tcp/{STAND_IN_AT}")],
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..sim.config()
    });
    sim.rest(&client);
    let holds = NAMED
        .iter()
        .map(|key| {
            client
                .acquire_keyexpr(key)
                .expect("room for a key expression declaration")
        })
        .collect();
    sim.rest(&client);
    (peer, client, holds)
}

/// A blocking put on `key`, named by the declaration `id`, and where the build asks, a get on it
/// named the same way.
fn writes_named(client: &IpEngine, id: wz_session_core::wire_id::ExprId, key: &str) {
    client
        .publish_on_wire_all(
            key,
            &WireKey::aliased(id, None),
            b"named",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        )
        .expect("a put the link carries");
    #[cfg(feature = "query")]
    assert_eq!(
        client.get(
            wz_capi_port::GetAsk {
                keyexpr: key,
                wire: &WireKey::aliased(id, None),
                of: wz_capi_port::GetOf::Query(&super::get::remote_get().ask()),
            },
            None,
            wz_capi_port::ReplyCallback::shared(|_: &wz_session_core::reply_sink::ReplyRef<'_>| {}),
        ),
        Ok(1),
        "a get the link carries"
    );
}

/// How `peer` was sent the key of each put, and that each get's was sent the same.
fn names_of(peer: &StandIn) -> Vec<(wz_session_core::wire_id::ExprId, Option<String>)> {
    peer.seen(|seen| {
        #[cfg(feature = "query")]
        assert_eq!(
            seen.request_wire, seen.push_keys,
            "a get names its key as the put before it"
        );
        seen.push_keys.clone()
    })
}

/// A put and a get made once a new link is up and before its replay told the peer anything, the
/// window an operation of another thread or of a callback falls into, name their key whole, so the
/// peer reads them; once the replay told it the declaration they name it. CONTROLS: the first
/// link, told the declaration, is sent it by its id, and the writes were made in that window.
/// Turned red by a key named by a declaration the link's replay has not told
/// (`Replays::told_every_link`).
#[test]
fn a_write_made_before_a_new_links_replay_names_its_key_whole() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client, holds) = opened_naming(&sim);
        let id = holds[1].mapping_id();
        writes_named(&client, id, NAMED[1]);
        sim.rest(&client);
        assert_eq!(
            names_of(&peer),
            [(id, None)],
            "CONTROL: a link told the declaration is sent its id (seed {seed:#x})"
        );
        drop(peer);
        sim.reads_until(&client, "the link to be lost", || client.faces_up() == 0);
        let made = Arc::new(AtomicBool::new(false));
        let session = EngineHold::downgrade(&client);
        *client
            .takes
            .after_bring_up
            .lock()
            .expect("no test hook panicked") = Some(Box::new({
            let made = Arc::clone(&made);
            move || {
                if let Some(client) = session.upgrade() {
                    writes_named(&client, id, NAMED[1]);
                    made.store(true, Ordering::SeqCst);
                }
            }
        }));
        let next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        sim.steps_with_time(&client, 10, "the replay to tell every key", || {
            next.seen(|seen| seen.keyexprs.len()) == NAMED.len()
        });
        sim.rest(&client);
        assert!(
            made.load(Ordering::SeqCst),
            "CONTROL: the writes were made before the replay (seed {seed:#x})"
        );
        writes_named(&client, id, NAMED[1]);
        sim.rest(&client);
        assert_eq!(
            names_of(&next),
            [(0, Some(NAMED[1].to_owned())), (id, None)],
            "whole before the replay, by its id after it (seed {seed:#x})"
        );
        assert_eq!(
            next.seen(|seen| seen.undeclared_pushes.clone()),
            [],
            "no put named a declaration the peer was not told (seed {seed:#x})"
        );
        for hold in holds {
            hold.release(&*client);
        }
    });
}

/// While a paced replay is under way a put and a get name their key whole, whether or not the
/// replay has reached its declaration, and by the declaration once the replay ended. CONTROL: the
/// peer was told the first key alone when they were made. Turned red by a naming that asks
/// whether the link is up and not whether its replay ended (`Replays::told_every_link`).
#[test]
fn a_write_amid_a_paced_replay_names_its_key_whole() {
    if !ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client, holds) = opened_naming(&sim);
        let [first, second] = [0, 1].map(|at: usize| holds[at].mapping_id());
        drop(peer);
        sim.reads_until(&client, "the link to be lost", || client.faces_up() == 0);
        client
            .set_replay_pacing(ReplayPacing::new(1, 200))
            .expect("CONTROL: the build reaches a pace");
        let next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        sim.steps_with_time(&client, 10, "the replay's first turn", || {
            next.seen(|seen| !seen.keyexprs.is_empty())
        });
        assert_eq!(
            next.seen(|seen| seen.keyexprs.clone()),
            [u64::from(first)],
            "CONTROL: the replay told the first key alone (seed {seed:#x})"
        );
        writes_named(&client, first, NAMED[0]);
        writes_named(&client, second, NAMED[1]);
        sim.steps_with_time(&client, 10, "the replay's second turn", || {
            next.seen(|seen| seen.keyexprs.len()) == NAMED.len()
        });
        writes_named(&client, second, NAMED[1]);
        sim.rest(&client);
        assert_eq!(
            names_of(&next),
            [
                (0, Some(NAMED[0].to_owned())),
                (0, Some(NAMED[1].to_owned())),
                (second, None)
            ],
            "whole until the replay ended, by its id after it (seed {seed:#x})"
        );
        assert_eq!(
            next.seen(|seen| seen.undeclared_pushes.clone()),
            [],
            "no put named a declaration the peer was not told (seed {seed:#x})"
        );
        for hold in holds {
            hold.release(&*client);
        }
    });
}

/// The second stand-in's address, beside `STAND_IN_AT`.
#[cfg(all(wz_in_place, feature = "listen"))]
const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::V4(std::net::SocketAddrV4::new(
    std::net::Ipv4Addr::new(10, 0, 0, 4),
    7447,
));

/// A peer session rested on a face to each of two stand-ins, the first at `STAND_IN_AT`.
#[cfg(all(wz_in_place, feature = "listen"))]
fn opened_twice(sim: &Sim) -> ([StandIn; 2], EngineHold<IpEngine>) {
    let first = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let second = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
    let config = sim.config();
    let session = sim.open_ip(CoopConfig {
        whatami: wz_session_core::WhatAmI::Peer,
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
    session
        .attach_face(&format!("tcp/{SECOND_AT}"))
        .expect("the second stand-in is dialled");
    sim.steps_until(&session, 0, "both faces to be up", || {
        session.faces_up() == 2
    });
    sim.rest(&session);
    ([first, second], session)
}

/// A declaration and its retraction each reach every face's peer once, though the first's link has
/// no room as each is made and is waited for; and the wait holds no reader from the session, where
/// another thread can read it. CONTROL: each change waited. Turned red by a change told to the
/// first face alone (`at_once::declared`, `at_once::retracted`), or by one that waits with the
/// session's lock held.
#[cfg(all(wz_in_place, feature = "listen"))]
#[test]
fn a_change_is_told_to_every_face_though_one_waits_for_room() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peers, session) = opened_twice(&sim);
        let mut row = None;
        for retracts in [false, true] {
            sim.give_room(STAND_IN_AT);
            sim.rest(&session);
            let before = peers.each_ref().map(told);
            fill(&sim, &session);
            let waited = Rc::new(Cell::new(None));
            let set = Rc::clone(&waited);
            #[cfg(wz_send_lock)]
            let beside = EngineHold::clone(&session);
            sim.beside_withheld_room(move || {
                #[cfg(wz_send_lock)]
                set.set(Some(beside.lock_is_free()));
                #[cfg(not(wz_send_lock))]
                set.set(Some(true));
                room_for_one_write(STAND_IN_AT);
            });
            if let Some(row) = row.take().filter(|_| retracts) {
                session.undeclare_entity(row);
            } else {
                row = Some(subscribe(&session, "demo/stall/s").expect("a declaration"));
            }
            assert_eq!(
                waited.get(),
                Some(true),
                "CONTROL: the change waited, the session's lock free where a thread may ask for \
                 it (seed {seed:#x})"
            );
            sim.give_room(STAND_IN_AT);
            sim.rest(&session);
            let after = peers.each_ref().map(told);
            assert_eq!(
                [after[0] - before[0], after[1] - before[1]],
                [1, 1],
                "each peer is told the change once, a retraction {retracts} (seed {seed:#x})"
            );
        }
    });
}

/// A declaration one face's link makes no room for within the wait ends that link alone: it stands,
/// and the other face's peer is told it. CONTROL: the wait was spent. Turned red by a declaration
/// taken back for one peer's refusal, or by a link kept though its peer was told nothing
/// (`at_once::send`).
#[cfg(all(wz_in_place, feature = "listen"))]
#[test]
fn a_face_that_makes_no_room_is_ended_and_the_others_are_told() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peers, session) = opened_twice(&sim);
        fill(&sim, &session);
        let before = told(&peers[1]);
        let since = sim.clock().now_us();
        subscribe(&session, "demo/stall/s").expect("a peer's declaration stands");
        let waited_us = sim.clock().now_us() - since;
        assert!(
            (WAIT_US..2 * WAIT_US).contains(&waited_us),
            "CONTROL: the wait is made once, for {waited_us} us (seed {seed:#x})"
        );
        sim.reads_until(&session, "the full link to end", || session.faces_up() == 1);
        sim.rest(&session);
        assert_eq!(
            told(&peers[1]) - before,
            1,
            "the other peer is told it once (seed {seed:#x})"
        );
    });
}
