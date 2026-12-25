// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key table the build is made with (`static-key-ids`) on the engine's links, in the
//! simulated world: read off the wire the router stand-in is sent and off what the stand-in's own
//! tables read. The stand-in is
//! a session of this same build, so it holds the same table and announces it in its InitAck: in a
//! build given a table (the session core's fixture,
//! `WZ_STATIC_KEY_IDS=src/static_key_ids/fixture_generated.rs`) the link agrees it, and in one
//! given none the table is empty, nothing is announced and nothing agreed.

use wz_capi_port::WireKey;
use wz_session_core::locality::Locality;
use wz_session_core::named_key::NamedKey;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::wire_id::ExprId;

#[cfg(wz_push_runs)]
use super::push_runs::{hear, repeats, Heard};
use super::sim::{Sim, SimEngine, StandIn};
use super::CatchAll;
#[cfg(wz_push_runs)]
use super::Command;

/// The world's seed: the test turns one world.
const SEED: u64 = 0x6b74;

/// A key the session core's fixture lists, under the id it gives it.
const LISTED: (&str, ExprId) = ("built/rig", 60996);

/// A key no table of the tree lists.
const UNLISTED: &str = "demo/unlisted";

/// A put on `key`, named whole by the program: how the router was sent its key (the id it was
/// named by and the text after it), and the key the router's catch-all subscriber heard it on.
fn put(
    sim: &Sim,
    router: &StandIn,
    engine: &SimEngine,
    key: &str,
) -> ((ExprId, Option<String>), String) {
    let (pushes, samples) = router.seen(|s| (s.pushes, s.samples.len()));
    engine
        .publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    sim.turns_until("the router to read the put", || {
        router.seen(|s| s.pushes > pushes && s.samples.len() > samples)
    });
    router.seen(|s| {
        (
            s.push_keys.last().cloned().expect("a push"),
            s.samples.last().expect("a sample").0.clone(),
        )
    })
}

/// On a link whose peer announced the build's table, a put's key the table lists goes as the
/// table's id alone, with no text and nothing declared for it, and the peer's tables read the id
/// back to the key, as its receive told them the link agreed; a key the table does not list goes
/// whole. In a build given no table the listed key goes whole too. The CONTROL is the table's own
/// answer for the key, which says which build this is. Turned red by a put that names its key
/// whole on an agreed link (`put_key_on_link` in the engine), by one that names a table id where
/// nothing was agreed, or by a receiver whose tables do not take the link's report
/// (`SlotObserverOf::dispatch_event_among`: the stand-in hears nothing).
#[test]
fn a_put_names_a_listed_key_by_the_tables_id_on_a_link_that_agreed_the_table() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config());
    assert_eq!(
        put(&sim, &router, &engine, UNLISTED),
        ((0, Some(UNLISTED.to_owned())), UNLISTED.to_owned()),
        "a key the table does not list goes whole"
    );
    let (key, id) = LISTED;
    // The environment that names the table to the build is the run's own (the leg's), so a run
    // that names one was built with it, and the leg given the fixture cannot pass on the branch
    // of a build given none.
    if std::env::var_os("WZ_STATIC_KEY_IDS").is_some() {
        assert!(
            NamedKey::by_key_table(key).is_some(),
            "CONTROL: a run that names a table was built with it"
        );
    }
    let (sent, heard) = put(&sim, &router, &engine, key);
    match NamedKey::by_key_table(key) {
        Some(listed) => {
            assert_eq!(
                listed.wire().id(),
                id,
                "CONTROL: the build was given the fixture's table"
            );
            assert_eq!(sent, (id, None), "the table's id alone");
        }
        None => assert_eq!(
            sent,
            (0, Some(key.to_owned())),
            "a build given no table names the key whole"
        ),
    }
    assert_eq!(heard, key, "the router reads the key it was sent");
}

/// Pushes named by ids of the build's table that take turns have each key told once, and then are handed
/// with none told again, as many as the names a link's read keeps, each heard on the key the table gives
/// its id: a subscriber more on one of them has every key told anew and reaches both rows, and once it is
/// gone the names stand as before. An id its peer declares another key is read by that one from there
/// on. The CONTROL is that each was handed as a repeat. Red on an id of the table told at each message, on a name kept past a move of the rows or past a declaration, and on a
/// row read at another's place.
#[cfg(wz_push_runs)]
#[test]
fn the_tables_ids_take_turns_with_each_key_told_once() {
    /// The row that heard each Push and the key it heard it on, in order.
    type Told = Vec<(u8, String)>;
    use std::sync::atomic::Ordering;
    const TURNS: usize = 14;
    let table = &wz_session_core::static_key_ids::BUILT;
    let given = std::env::var_os("WZ_STATIC_KEY_IDS").is_some();
    assert!(
        !given || table.len() >= TURNS,
        "CONTROL: a run that names a table was built with it"
    );
    let mut places = [false; 16];
    // The keys of no wildcard, which one subscriber more on one of them does not meet.
    let mut ids: Vec<(ExprId, &'static str)> =
        table.iter().filter(|(_, key)| !key.contains('*')).collect();
    ids.sort_unstable();
    ids.retain(|(id, _)| !std::mem::replace(&mut places[usize::from(*id) % 16], true));
    ids.truncate(TURNS);
    if ids.is_empty() {
        return;
    }
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open_ip(sim.config());
    let heard = Heard::default();
    // The row each key reaches is not the first, so a place read wrong is another's.
    hear(&engine, &heard, b'z', "demo/none");
    hear(&engine, &heard, b'a', "built/**");
    hear(&engine, &heard, b'd', "demo/d");
    let kept = ids[0].1;
    router.send(Command::PushBatch(kept, 2));
    sim.reads_until(&engine, "the first two", || {
        heard.lock().unwrap().len() == 2
    });
    let mut told = vec![(b'a', kept.to_owned()); 2];
    let turn = |told: &mut Told, rows: &dyn Fn(ExprId, &str) -> Told| {
        let named = engine.takes.keys_named.load(Ordering::SeqCst);
        let before = repeats(&engine);
        router.send(Command::PushNamed(
            ids.iter().map(|(id, _)| (*id, None)).collect(),
        ));
        for (id, key) in &ids {
            told.extend(rows(*id, key));
        }
        sim.reads_until(&engine, "the frame", || {
            heard.lock().unwrap().len() >= told.len()
        });
        let each: Vec<_> = heard
            .lock()
            .unwrap()
            .iter()
            .map(|(row, key, _)| (*row, key.clone()))
            .collect();
        assert_eq!(each, *told);
        assert_eq!(repeats(&engine) - before, ids.len(), "CONTROL: repeats");
        engine.takes.keys_named.load(Ordering::SeqCst) - named
    };
    let alone = |_: ExprId, key: &str| vec![(b'a', key.to_owned())];
    let (second, both) = (ids[1].0, ids[1].1);
    assert_eq!(turn(&mut told, &alone), TURNS, "each is told");
    assert_eq!(turn(&mut told, &alone), 0, "each is known");
    let more = hear(&engine, &heard, b'b', both);
    let two = |id: ExprId, key: &str| {
        let rows: &[u8] = if id == second { b"ab" } else { b"a" };
        rows.iter().map(|row| (*row, key.to_owned())).collect()
    };
    // A list of the rows is asked again for the first key's by its name kept, the session for none.
    let moved = TURNS - usize::from(cfg!(wz_pushes_apart));
    assert_eq!(turn(&mut told, &two), moved, "the rows moved");
    let _ = engine.undeclare_entity(more);
    assert_eq!(turn(&mut told, &alone), moved, "and moved again");
    assert_eq!(turn(&mut told, &alone), 0, "each is known");
    router.send(Command::DeclareKeyexpr(second, "demo/d"));
    let other = |id: ExprId, key: &str| {
        if id == second {
            vec![(b'd', "demo/d".to_owned())]
        } else {
            alone(id, key)
        }
    };
    let declared = turn(&mut told, &other);
    assert_eq!(declared, TURNS, "a declaration may name any of them anew");
    let again = if cfg!(wz_pushes_apart) { 0 } else { 1 };
    assert_eq!(
        turn(&mut told, &other),
        again,
        "a declared id is read by its plan"
    );
}
