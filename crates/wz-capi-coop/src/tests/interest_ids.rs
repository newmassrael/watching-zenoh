// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the ids a session asks its Interests under cost on the wire, read off the bytes each end
//! of a stream of the simulated world (`tests::sim`) writes: a liveliness snapshot's Interest, the
//! tokens a router answers it with and the Final that ends it, and the Interest each liveliness
//! subscriber asks, in the order the session numbers them. Each runs under each seed of its list,
//! and prints what it read, for a run with `--nocapture` to report.

use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use wz_capi_port::{LivelinessSink, ReplyCallback, WireKey};
use wz_codecs::vle::zint_len;
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::reply_sink::ReplyRef;

use super::sim::{each_seed, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT};
use super::{CatchAll, Command, ROUTER_ZID};
use crate::EngineHold;

/// The keys of the tokens the router holds, each as long as the others, so each token's answer
/// takes as many bytes as another's.
const KEYS: [&str; 8] = [
    "demo/ids/k0",
    "demo/ids/k1",
    "demo/ids/k2",
    "demo/ids/k3",
    "demo/ids/k4",
    "demo/ids/k5",
    "demo/ids/k6",
    "demo/ids/k7",
];

/// The key the liveliness subscribers ask about.
const ASKED_KEY: &str = "demo/ids/**";

/// What a snapshot's callback saw: how many tokens it was handed, and whether it was dropped.
#[derive(Default)]
struct Leg {
    tokens: usize,
    ended: bool,
}

/// Owned by the snapshot's callback, so it is marked ended when the callback is dropped.
struct Ends(Arc<Mutex<Leg>>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.lock().unwrap().ended = true;
    }
}

/// A router stand-in on TCP and a client session of `sim` that dials it, the link up. The opening
/// draws the session's zid, so it numbers its entities and Interests from 1: one that opens under a
/// zid it was given counts from a drawn place (`entities_from`), whose ids are of any length.
fn linked(sim: &Sim) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let mut config = sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]);
    config.asks.zid = None;
    let engine = sim.open_ip(config);
    sim.rest(&engine);
    (router, engine)
}

/// Ask `engine` which tokens are alive on [`ASKED_KEY`], and what its callback sees.
fn snapshot(engine: &EngineHold<IpEngine>) -> Arc<Mutex<Leg>> {
    let leg = Arc::new(Mutex::new(Leg::default()));
    let ends = Ends(leg.clone());
    let callback = ReplyCallback::shared(move |_: &ReplyRef<'_>| {
        ends.0.lock().unwrap().tokens += 1;
    });
    let issued = engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            ASKED_KEY,
            &WireKey::literal(),
            wz_capi_port::GetOf::tokens(0),
        ),
        None,
        callback,
    );
    assert_eq!(issued, Ok(1), "one leg: the link's peer");
    leg
}

/// The bytes the host `sim` records wrote on its streams so far.
fn written(sim: &Sim) -> usize {
    sim.recorded_writes().iter().map(Vec::len).sum()
}

/// One snapshot of a router that holds `held` tokens on the asked key, in a world of `seed` that
/// records what the host `from` writes: the bytes `from` wrote from the ask to the snapshot's end,
/// and the Interest id the router read.
fn snapshot_written(seed: u64, held: usize, from: IpAddr) -> (usize, u64) {
    let sim = Sim::new(seed);
    sim.record_writes_from(from);
    let (router, engine) = linked(&sim);
    for (id, key) in (10..).zip(KEYS.iter().take(held)) {
        router.send(Command::HoldToken(id, key));
    }
    sim.reads_until(&engine, "the router to hold its tokens", || {
        router.seen(|s| s.held == held)
    });
    sim.rest(&engine);
    let before = written(&sim);
    let leg = snapshot(&engine);
    sim.reads_until(&engine, "the snapshot to end", || leg.lock().unwrap().ended);
    sim.rest(&engine);
    assert_eq!(
        leg.lock().unwrap().tokens,
        held,
        "each token held is handed"
    );
    let id = router
        .seen(|s| s.interest_ids.last().copied())
        .expect("the router read the snapshot's Interest");
    (written(&sim) - before, id)
}

/// A liveliness subscriber of `engine` on [`ASKED_KEY`], with `history` as given.
fn liveliness_subscriber(engine: &EngineHold<IpEngine>, history: bool) -> wz_capi_port::EntityRow {
    engine
        .declare_entity_on_wire(
            ASKED_KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::liveliness_subscriber(
                history,
                LivelinessSink::shared(|_: LivelinessSample<'_>| {}),
            ),
        )
        .expect("the session declares its liveliness subscriber")
        .id
}

/// A snapshot's exchange, of 0, 1 and 8 tokens: what the session writes to ask it, what the router
/// writes to answer it, and the id both carry, which every reply and the Final repeat. The ask is
/// one size whatever the router holds. Printed: the id and its bytes, the bytes of the ask, of
/// the answer of each count, and of one token's answer.
#[test]
fn a_snapshots_exchange_carries_its_id_in_every_message() {
    each_seed(|seed| {
        let rows: Vec<_> = [0, 1, 8]
            .into_iter()
            .map(|held| {
                let (asked, id) = snapshot_written(seed, held, SESSION_HOST);
                let (answered, again) = snapshot_written(seed, held, STAND_IN_AT.ip());
                assert_eq!(id, again, "seed {seed:#x}: one world, one id");
                (held, asked, answered, id)
            })
            .collect();
        let id = rows[0].3;
        assert_eq!(
            id, 1,
            "seed {seed:#x}: the session's first id, as its first entity's would be"
        );
        assert!(
            rows.iter().all(|row| row.3 == id && row.1 == rows[0].1),
            "seed {seed:#x}: the first snapshot of a world is asked alike: {rows:?}"
        );
        println!(
            "seed {seed:#x}: snapshot id {id:#x} ({} B); ask {} B; answer {} / {} / {} B for \
             0 / 1 / 8 tokens; one token {} B",
            zint_len(id),
            rows[0].1,
            rows[0].2,
            rows[1].2,
            rows[2].2,
            rows[1].2 - rows[0].2,
        );
    });
}

/// The Interest of each of 200 liveliness subscribers, declared and retracted in turn: the id the
/// router read for the 1st, 64th, 128th and 200th, and its bytes. Each id is new: a retracted
/// subscriber's is not asked under again. Printed: the four ids and their bytes.
#[test]
fn each_liveliness_subscriber_asks_under_an_id_of_its_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = linked(&sim);
        let mut ids = Vec::new();
        for _ in 0..200 {
            let before = router.seen(|s| s.interest_ids.len());
            let row = liveliness_subscriber(&engine, false);
            sim.reads_until(&engine, "the subscriber's Interest", || {
                router.seen(|s| s.interest_ids.len() > before)
            });
            ids.push(router.seen(|s| s.interest_ids[before]));
            engine.undeclare_entity(row);
            sim.reads_until(&engine, "the subscriber's Final", || {
                router.seen(|s| s.interest_ids.len() > before + 1)
            });
        }
        let mut distinct = ids.clone();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(distinct.len(), ids.len(), "seed {seed:#x}: {ids:?}");
        let read: Vec<_> = [1, 64, 128, 200]
            .into_iter()
            .map(|nth| (nth, ids[nth - 1], zint_len(ids[nth - 1])))
            .collect();
        println!("seed {seed:#x}: (nth, id, bytes) {read:?}");
    });
}

/// A snapshot asked while a liveliness subscriber's Interest stands on the link is asked under
/// another id, and ends with the token it is answered: the router's answer to the subscriber's
/// Interest ends nothing of the snapshot. Turned red by a snapshot id drawn from a count of its
/// own beside the one the subscribers' ids are drawn from (zenoh-pico's
/// `_liveliness_query_id`, `vendor/zenoh-pico/src/session/liveliness.c` @
/// `uint32_t id = zn->_liveliness_query_id++;`, beside `_z_get_entity_id`), whose first id is
/// the first subscriber's: a Final of the subscriber's Interest then ends the snapshot
/// (`_z_liveliness_process_declare_final`).
#[test]
fn a_snapshot_and_a_standing_subscriber_are_asked_under_two_ids() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = linked(&sim);
        router.send(Command::HoldToken(10, KEYS[0]));
        sim.reads_until(&engine, "the router to hold its token", || {
            router.seen(|s| s.held == 1)
        });
        let _subscriber = liveliness_subscriber(&engine, true);
        sim.reads_until(&engine, "the subscriber's Interest", || {
            router.seen(|s| s.interests == 1)
        });
        let leg = snapshot(&engine);
        sim.reads_until(&engine, "the snapshot to end", || leg.lock().unwrap().ended);
        let ids = router.seen(|s| s.interest_ids.clone());
        assert_eq!(ids.len(), 2, "seed {seed:#x}: two Interests: {ids:?}");
        assert_ne!(ids[0], ids[1], "seed {seed:#x}: one id for two Interests");
        assert_eq!(
            leg.lock().unwrap().tokens,
            1,
            "seed {seed:#x}: the snapshot is handed its token before its end"
        );
    });
}
