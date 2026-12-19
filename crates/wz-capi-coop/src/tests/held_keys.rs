// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keys the program's objects hold in the session's key arena: one block with the session's
//! own record of the same key, given back with the last holder, refused past the arena or past the
//! session's key bound, and shared and let go of after the session closed with no lock taken.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list, the router
//! the world's stand-in.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{
    DeclareRefusal, DeclareRequest, EntityOrder, FilterPlane, FilteredRequest, HeldDeclaration,
    HeldKey, InterestRule, KeyAsk, KeyHold, KeyNotHeld, OwnPrefix, Refusal, SessionApi,
    SessionDrive, SessionKeys, SubscriberSink, WireKey,
};
use wz_session_core::declare_form::RetractionKey;
use wz_session_core::key_arena::block_bytes;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::session_tables::{KeyexprRef, RowHoldRefused};
use wz_session_core::sink::SampleRef;
use wz_session_core::wire_id::ExprId;

use super::entity_tables::{lowered, open_under};
use super::sim::{each_seed, Sim, SimEngine};
use super::CatchAll;

/// The engine's key arena, which the cooperative engine always keeps.
fn keys(engine: &SimEngine) -> &dyn SessionKeys {
    engine
        .key_arena()
        .expect("the cooperative engine keeps a key arena")
}

/// `text` held in the engine's key arena, or why not.
fn hold(engine: &SimEngine, text: &str) -> Result<HeldKey, KeyNotHeld> {
    keys(engine)
        .key(KeyAsk::Hold(text))
        .map(|key| key.expect("a hold answers its key"))
}

/// Another holder of `key`'s block: a hold of its text, which the arena finds where it keeps it.
fn share(engine: &SimEngine, key: &HeldKey) -> HeldKey {
    hold(engine, key.as_str()).expect("a text the arena keeps is shared")
}

/// One more hold of `hold`'s declaration, taken at its row's count as a key's copy takes it, with
/// no lock of the session: `None` when the count holds as many as it can, and a hold of nothing for
/// a declaration no longer held.
fn copied(hold: &KeyHold) -> Option<KeyHold> {
    // SAFETY: the engine `hold` was taken of stands for each test that copies it.
    let Some((row, count)) = hold.row().zip(unsafe { hold.head() }) else {
        return Some(KeyHold::NONE);
    };
    match count.retain(row) {
        Ok(_) => {
            // SAFETY: the hold just taken is of a row the engine keeps where it is.
            Some(unsafe { KeyHold::taken(row, count) })
        }
        Err(RowHoldRefused::Full) => None,
        Err(RowHoldRefused::Released) => Some(KeyHold::NONE),
    }
}

/// Let go of `key`.
fn release(engine: &SimEngine, key: HeldKey) {
    assert!(matches!(keys(engine).key(KeyAsk::Release(key)), Ok(None)));
}

/// Counts its own drop.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A subscriber's callback that counts its drop in `dropped`.
fn sink(dropped: &Arc<AtomicUsize>) -> SubscriberSink {
    let guard = Dropped(dropped.clone());
    SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
        let _held = &guard;
    })
}

/// A held key reads back as its text and takes one block; a share takes none, and the block goes
/// back with the last holder.
#[test]
fn a_held_key_reads_back_and_its_last_holder_gives_the_block_back() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let before = engine.key_counts().used;
        let held = hold(&engine, "demo/held/one").expect("room for a key");
        assert_eq!(held.as_str(), "demo/held/one");
        let block = block_bytes("demo/held/one".len()).expect("a short key");
        assert_eq!(engine.key_counts().used, before + block);
        let shared = share(&engine, &held);
        assert_eq!(
            engine.key_counts().used,
            before + block,
            "a share takes no block"
        );
        release(&engine, held);
        assert_eq!(shared.as_str(), "demo/held/one", "the share still reads it");
        assert_eq!(engine.key_counts().used, before + block);
        release(&engine, shared);
        assert_eq!(
            engine.key_counts().used,
            before,
            "the last holder gave the block back"
        );
    });
}

/// A key the session's record keeps already is held in the record's block: the program's object
/// and the declaration take one block between them, and the hold keeps it when the declaration
/// goes.
#[test]
fn a_key_the_record_keeps_is_held_in_the_same_block() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let before = engine.key_counts().used;
        let declaration = engine
            .acquire_keyexpr("demo/held/shared")
            .expect("a declaration");
        let declared = engine.key_counts().used;
        assert_eq!(
            declared,
            before + block_bytes("demo/held/shared".len()).expect("a short key")
        );
        let held = hold(&engine, "demo/held/shared").expect("room for a key");
        assert_eq!(
            engine.key_counts().used,
            declared,
            "the record's block is shared"
        );
        declaration.release(&*engine);
        assert_eq!(
            held.as_str(),
            "demo/held/shared",
            "the hold keeps the block"
        );
        assert_eq!(engine.key_counts().used, declared);
        release(&engine, held);
        assert_eq!(engine.key_counts().used, before);
    });
}

/// A key the key arena has no room for is refused and counted, and takes nothing; a key past the
/// session's `MAX_KEYEXPR_BYTES` is refused as too long before any room is asked.
#[test]
fn a_key_past_the_arena_or_the_bound_is_refused_and_takes_nothing() {
    let block = block_bytes("demo/k/1".len()).expect("a short key");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, lowered(|l| l.select_key_arena_bytes(2 * block)));
        let first = hold(&engine, "demo/k/1").expect("room for one");
        let second = hold(&engine, "demo/k/2").expect("room for two");
        let full = engine.key_counts();
        assert_eq!(hold(&engine, "demo/k/3").err(), Some(KeyNotHeld::NoRoom));
        let refused = engine.key_counts();
        assert_eq!(refused.used, full.used, "a refusal takes nothing");
        assert_eq!(refused.refused, full.refused + 1, "and is counted");
        release(&engine, first);
        let third = hold(&engine, "demo/k/3").expect("the block given back takes it");
        release(&engine, second);
        release(&engine, third);
        // A stand-in serves one session: the next session dials one of its own at the address.
        drop(engine);
        drop(router);

        let _other = sim.stand_in(CatchAll::None);
        let bounded = open_under(
            &sim,
            lowered(|l| l.select_max_keyexpr_bytes(Quota::at_most(8))),
        );
        let asked = bounded.key_counts();
        assert_eq!(
            hold(&bounded, "demo/k/too/long").err(),
            Some(KeyNotHeld::TooLong)
        );
        assert_eq!(bounded.key_counts(), asked, "a key too long asks no room");
        assert!(hold(&bounded, "demo/k/1").is_ok(), "CONTROL");
    });
}

/// Holds let go of, and subscribers declared and undeclared, many times past what the key arena
/// holds at once, each take the room the one before gave back: none is refused, and the arena ends
/// as it began.
#[test]
fn holds_and_declarations_past_the_arena_leave_it_as_they_found_it() {
    let block = block_bytes("demo/c/0".len()).expect("a short key");
    // Room for one subscriber at a time: the engine's record and the application's table each
    // keep its key.
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, lowered(|l| l.select_key_arena_bytes(2 * block)));
        let before = engine.key_counts();
        let dropped = Arc::new(AtomicUsize::new(0));
        for round in 0..10 {
            let key = format!("demo/c/{round}");
            let held = hold(&engine, &key).expect("the room given back");
            release(&engine, held);
            let id = engine
                .declare_entity_on_wire(
                    &key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::EntityOrder::subscriber(Locality::Any, sink(&dropped)),
                )
                .expect("the room given back takes the subscriber")
                .id;
            engine.undeclare_entity(id);
        }
        let after = engine.key_counts();
        assert_eq!(after.used, before.used, "every block went back");
        assert_eq!(after.refused, before.refused, "none was refused");
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            10,
            "each callback let go of with its undeclaration"
        );
    });
}

/// After the session closed, a held key still reads, and letting it go gives nothing back; a key
/// asked for then, a hold of a text the arena keeps among them, is refused as the session's.
#[test]
fn a_closed_sessions_keys_are_read_and_let_go_of() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let held = hold(&engine, "demo/closed/key").expect("room for a key");
        SessionDrive::close(&*engine);
        assert_eq!(held.as_str(), "demo/closed/key");
        assert_eq!(
            hold(&engine, "demo/closed/key").err(),
            Some(KeyNotHeld::Closed),
            "a text the arena keeps is not held again"
        );
        let closed = engine.key_counts();
        release(&engine, held);
        assert_eq!(
            engine.key_counts().used,
            closed.used,
            "a closed session gives no block back"
        );
        assert_eq!(
            hold(&engine, "demo/closed/other").err(),
            Some(KeyNotHeld::Closed)
        );
    });
}

/// Two holds of one text, and a declaration of it, take one block between them, whichever came
/// first: the arena finds a text it keeps already whoever holds it. The block goes back with the
/// last of them.
#[test]
fn holds_of_one_text_share_its_block_whoever_holds_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let before = engine.key_counts().used;
        let first = hold(&engine, "demo/held/twice").expect("room for a key");
        let block = block_bytes("demo/held/twice".len()).expect("a short key");
        let second = hold(&engine, "demo/held/twice").expect("the same block");
        assert_eq!(
            engine.key_counts().used,
            before + block,
            "one block for both holds"
        );
        let declaration = engine
            .acquire_keyexpr("demo/held/twice")
            .expect("a declaration");
        assert_eq!(
            engine.key_counts().used,
            before + block,
            "the declaration finds the held block"
        );
        let other = hold(&engine, "demo/held/other").expect("room for a key");
        assert_eq!(
            engine.key_counts().used,
            before + block + block_bytes("demo/held/other".len()).expect("a short key"),
            "CONTROL: another text takes a block of its own"
        );
        release(&engine, first);
        declaration.release(&*engine);
        assert_eq!(second.as_str(), "demo/held/twice");
        release(&engine, second);
        release(&engine, other);
        assert_eq!(engine.key_counts().used, before, "every block went back");
    });
}

/// The holds of declarations the program has on an open session, row by row: what each row counts
/// past the session's own records of it (`Session::program_holds`). Asked before a close, which
/// retracts every count and with it what tells a hold no one gave back.
fn held_rows(engine: &SimEngine) -> Vec<(String, isize)> {
    engine.program_holds().expect("an open session")
}

/// How many holds of declarations the program has on an open session, over every row
/// ([`held_rows`]): no row counts fewer than the session's own records hold of it.
fn live_holds(engine: &SimEngine) -> isize {
    let rows = held_rows(engine);
    assert!(
        rows.iter().all(|(_, held)| *held > 0),
        "a row counts fewer holds than the records have of it: {rows:?}"
    );
    rows.iter().map(|(_, held)| held).sum()
}

/// A key that hands the session's record of its entity the hold it names makes that hold the
/// record's: the record takes none of its own and the holder lets it go unreturned, so the
/// declaration goes with the entity, by the row the holder named and not by a search of its id.
///
/// # Control
///
/// An engine that takes a hold of its own for a handed declaration, or one that names it
/// nowhere, reds the count of the program's holds or the assertion after the undeclaration (the
/// declaration outlives the entity); a `handed_over` that gives its hold back reds the count.
#[test]
fn a_record_takes_over_the_hold_its_key_hands_of_its_own_declaration() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/handed")
            .expect("room for a declaration");
        let handed = engine
            .acquire_keyexpr("demo/handed")
            .expect("one more hold of the same declaration");
        let id = crate::tests::held_mapping(&handed);
        let dropped = Arc::new(AtomicUsize::new(0));
        // SAFETY: the engine the hold was taken of stands for the test.
        let wire = unsafe { WireKey::literal().handing_own(&handed) };
        let sub = engine
            .declare_entity_on_wire(
                "demo/handed/**",
                wire,
                None,
                wz_capi_port::EntityOrder::subscriber(Locality::Any, sink(&dropped)),
            )
            .expect("declared")
            .id;
        handed.handed_over();
        program.release(&*engine);
        assert_eq!(live_holds(&engine), 0, "the handed hold left its holders");
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/handed".to_owned())],
            "the record holds the hold it was handed"
        );
        engine.undeclare_entity(sub);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "the declaration goes with the record's hold"
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "the sink was let go of");
    });
}

/// A declaration the session's rows name stays declared until the last of them goes, whatever
/// order the program lets go of its own key in: a subscriber whose key is named by it and one
/// whose retraction names it and one whose key states it as its own each hold it in the session's
/// one count, the keys they were declared on hold nothing, and the close meets a row that counts
/// the program's hold and the subscriber's alone. Turned red by a row that holds the declaration
/// its retraction names nowhere (gone at the first undeclaration), by one that ignores the
/// declaration its key states (gone at the second), by a key that takes a hold of its own (two
/// live after the declarations), by a hold not given back before the close (the row counts it),
/// and by a close that leaves a callback undropped.
#[test]
fn a_declaration_outlives_the_program_key_until_the_last_row_naming_it_goes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/holds")
            .expect("room for a declaration");
        let id = crate::tests::held_mapping(&program);
        let dropped = Arc::new(AtomicUsize::new(0));
        let named_by_key = engine
            .declare_entity_on_wire(
                "demo/holds/a",
                WireKey::aliased_tail(id, "/a".len()),
                Some(RetractionKey::declared(id, "/a")),
                wz_capi_port::EntityOrder::subscriber(Locality::Any, sink(&dropped)),
            )
            .expect("declared")
            .id;
        let named_by_retraction = engine
            .declare_entity_on_wire(
                "demo/holds/b",
                WireKey::literal(),
                Some(RetractionKey::declared(id, "/b")),
                wz_capi_port::EntityOrder::subscriber(Locality::Any, sink(&dropped)),
            )
            .expect("declared")
            .id;
        let named_as_own = engine
            .declare_entity_on_wire(
                "demo/holds/o",
                WireKey::literal().with_own(KeyexprRef::by_id(id)),
                None,
                wz_capi_port::EntityOrder::subscriber(Locality::Any, sink(&dropped)),
            )
            .expect("declared")
            .id;
        assert_eq!(live_holds(&engine), 1, "the program's hold alone");
        program.release(&*engine);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/holds".to_owned())],
            "the rows hold it past the program's release"
        );
        engine.undeclare_entity(named_by_key);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/holds".to_owned())],
            "the row whose retraction names it holds it still"
        );
        engine.undeclare_entity(named_by_retraction);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/holds".to_owned())],
            "the row whose key states it as its own holds it still"
        );
        engine.undeclare_entity(named_as_own);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "and lets it go with the last row"
        );

        let program = engine
            .acquire_keyexpr("demo/holds")
            .expect("room for a declaration");
        let again = crate::tests::held_mapping(&program);
        engine
            .declare_entity_on_wire(
                "demo/holds/c",
                WireKey::aliased_tail(again, "/c".len()),
                None,
                wz_capi_port::EntityOrder::subscriber(Locality::Any, sink(&dropped)),
            )
            .expect("declared");
        assert_eq!(
            held_rows(&engine),
            [("demo/holds".to_owned(), 1)],
            "the row counts the program's hold and the subscriber's alone"
        );
        SessionDrive::close(&*engine);
        program.release(&*engine);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            4,
            "each callback let go of with its row"
        );
    });
}

/// A subscriber's row holds the declaration its key is named by for as long as it stands, and is
/// the one holder the subscriber has of it: the key it was declared on holds nothing, the
/// declaration outlives the program's hold while the subscriber stands, and it goes with the
/// subscriber once nothing else holds it. Turned red by a row that holds the declaration nowhere
/// (gone at the program's release).
#[test]
fn a_subscribers_row_is_the_one_holder_of_the_declaration_its_key_is_named_by() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/named")
            .expect("room for a declaration");
        let id = crate::tests::held_mapping(&program);
        let dropped = Arc::new(AtomicUsize::new(0));
        let subscriber = engine
            .declare_entity_on_wire(
                "demo/named/x",
                WireKey::aliased_tail(id, "/x".len()),
                None,
                wz_capi_port::EntityOrder::subscriber(Locality::Any, sink(&dropped)),
            )
            .expect("declared")
            .id;
        assert_eq!(
            live_holds(&engine),
            1,
            "the program's hold alone: the row holds the declaration"
        );
        program.release(&*engine);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/named".to_owned())],
            "the subscriber's row holds it past the program's release"
        );
        engine.undeclare_entity(subscriber);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "and lets it go with the subscriber"
        );
        assert_eq!(live_holds(&engine), 0, "no hold is live");
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the callback went with it"
        );
    });
}

/// A liveliness subscriber's row holds the declaration its Interest names the key by, as a
/// subscriber's does: the declaration outlives the program's hold while the subscriber stands, and
/// it goes with the subscriber once nothing else holds it. Turned red by a row given no
/// declaration in the tables (gone at the program's release).
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscribers_row_holds_the_declaration_its_interest_names() {
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/alive")
            .expect("room for a declaration");
        let id = crate::tests::held_mapping(&program);
        let subscriber = engine
            .declare_entity_on_wire(
                "demo/alive/**",
                WireKey::aliased_tail(id, "/**".len()),
                None,
                wz_capi_port::EntityOrder::liveliness_subscriber(
                    false,
                    wz_capi_port::LivelinessSink::shared(|_: LivelinessSample<'_>| {}),
                ),
            )
            .expect("the engine has liveliness")
            .id;
        assert_eq!(
            live_holds(&engine),
            1,
            "the program's hold alone: the row holds the declaration"
        );
        program.release(&*engine);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/alive".to_owned())],
            "the subscriber's row holds it past the program's release"
        );
        engine.undeclare_entity(subscriber);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "and lets it go with the subscriber"
        );
        assert_eq!(live_holds(&engine), 0, "no hold is live");
    });
}

/// A queryable's row holds the declaration its key is named by for as long as it stands, and is
/// the one holder the queryable has of it, and the declaration outlives the program's hold while
/// the queryable stands. A queryable the tables refuse holds nothing. Turned red by a row that
/// holds the declaration nowhere (gone at the program's release), and by a refusal that leaves a
/// hold in the count (the declaration still listed after the undeclaration).
#[cfg(feature = "queryable")]
#[test]
fn a_queryables_row_is_the_one_holder_of_the_declaration_its_key_is_named_by() {
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::QueryRef;

    let limits = lowered(|l| l.select_max_queryables(Quota::at_most(1)));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let program = engine
            .acquire_keyexpr("demo/named")
            .expect("room for a declaration");
        let id = crate::tests::held_mapping(&program);
        let dropped = Arc::new(AtomicUsize::new(0));
        let sink = || -> QueryableSink {
            let guard = Dropped(dropped.clone());
            QueryableSink::shared(
                move |_query: &QueryRef<'_>,
                      _row: wz_capi_port::QueryRow,
                      _queryable: wz_capi_port::QblId| {
                    let _held = &guard;
                },
            )
        };
        let declare = |rest: &str| {
            engine
                .declare_entity_on_wire(
                    &format!("demo/named{rest}"),
                    WireKey::aliased_tail(id, rest.len()),
                    None,
                    wz_capi_port::EntityOrder::queryable(Locality::Any, false, false, sink()),
                )
                .map(|declared| declared.id)
        };
        let queryable = declare("/x").expect("declared");
        assert_eq!(
            live_holds(&engine),
            1,
            "the program's hold alone: the row holds the declaration"
        );
        assert!(declare("/y").is_err(), "CONTROL: the one row is taken");
        assert_eq!(
            live_holds(&engine),
            1,
            "the refused queryable's key held nothing"
        );
        program.release(&*engine);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/named".to_owned())],
            "the queryable's row holds it past the program's release"
        );
        engine.undeclare_entity(queryable);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "and lets it go with the queryable"
        );
        assert_eq!(live_holds(&engine), 0, "no hold is live");
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            2,
            "the refused callback at once, the other with its row"
        );
    });
}

/// A hold gives itself back by the row it was taken in, not by its id: once its declaration went,
/// and a later declaration took the same id after the ids wrapped, giving it back lets go of
/// nothing. The hold that outlives its declaration is a second hold of a count of one, as a holder
/// is whose declaration another holder's going retracted. The ids are minted from the last, so
/// they wrap at the next declaration and the id comes again within as many as it is from 1.
/// Turned red by a hold given back by its id (`KeyHold::release` or
/// `KeyHolds::release_keyexpr` looking the id up), which retracts the new declaration.
#[test]
fn a_hold_whose_declaration_went_spares_the_one_that_took_its_id_again() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/held/old")
            .expect("room for a declaration");
        let old = crate::tests::held_mapping(&program);
        // SAFETY: the count is the program's hold's, at its row, which the engine keeps in place
        // while it stands, past this declaration's going.
        let outlived = unsafe {
            KeyHold::taken(
                program.row().expect("a hold the session took"),
                program.head().expect("the engine places its holds"),
            )
        };
        program.release(&*engine);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "CONTROL: the count of one went with the program's hold"
        );
        // The last id, then 1 onward: declarations made and let go of come to the id again. The
        // session is stepped with each, so what it sends the router is read as it goes.
        engine.expr_ids_from(ExprId::MAX);
        let again = (0..=old)
            .find_map(|_| {
                let hold = engine
                    .acquire_keyexpr("demo/held/new")
                    .expect("an id is free");
                let _ = SessionDrive::read(&*engine, false);
                if crate::tests::held_mapping(&hold) == old {
                    return Some(hold);
                }
                hold.release(&*engine);
                None
            })
            .expect("the id is minted again");
        outlived.release(&*engine);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(old, "demo/held/new".to_owned())],
            "the new declaration stands after the outlived hold went"
        );
        again.release(&*engine);
        assert!(engine.keyexpr_declarations().is_empty());
    });
}

/// A copy of a hold the session placed at its row is one more count there, taken with no lock of
/// the session and no new declaration; the copy's going leaves the declaration to the first
/// holder, whose going, the last, retracts it. Turned red by a copy that reaches the session for
/// its hold (a lock taken), by one that declares again (a second declaration), or by a copy whose
/// going lets the declaration go.
#[test]
fn a_copy_of_a_placed_hold_counts_at_its_row_with_no_lock_and_no_declaration() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/copy")
            .expect("room for a declaration");
        let id = crate::tests::held_mapping(&program);
        // SAFETY: the engine stands for the test, and the row while `program` holds it; the count is
        // last read before `program` is released.
        let count = unsafe { program.head() }.expect("the engine places its holds");
        let holds = count.holds();
        let locks = engine.takes.core.load(Ordering::SeqCst);
        let copy = copied(&program).expect("room for one more holder");
        assert_eq!(
            engine.takes.core.load(Ordering::SeqCst),
            locks,
            "no lock of the session is taken"
        );
        assert_eq!(count.holds(), holds + 1, "one more count at the row");
        assert_eq!(copy.row(), program.row(), "the copy names the same row");
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/copy".to_owned())],
            "and nothing new is declared"
        );
        copy.release(&*engine);
        assert_eq!(count.holds(), holds, "the copy gave its count back");
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/copy".to_owned())],
            "the first holder holds it still"
        );
        program.release(&*engine);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "the last holder retracts it"
        );
        assert_eq!(live_holds(&engine), 0, "no hold is live");
    });
}

/// A hold kept apart as its parts, the row and the count's address, is the same hold again: it
/// names the declaration's id, read back at the count, and its row, and giving it back retracts the
/// declaration as the hold would have; a hold that names no count holds nothing and names no id.
/// Turned red by an id read at another place than the count's facts, or by parts that let the hold
/// go (the declaration retracted before the hold made again is given back).
#[test]
fn a_hold_kept_apart_as_its_parts_is_the_same_hold_again() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let other = engine
            .acquire_keyexpr("demo/parts/other")
            .expect("room for a declaration");
        let program = engine
            .acquire_keyexpr("demo/parts")
            .expect("room for a declaration");
        let (id, row, at) = (
            crate::tests::held_mapping(&program),
            program.row(),
            program.row_address(),
        );
        assert_ne!(at, 0, "CONTROL: the engine places its holds");
        let (kept_row, head) = program.into_parts();
        assert_eq!((kept_row, head), (row, at));
        assert_eq!(
            engine.keyexpr_declarations().len(),
            2,
            "parts kept apart let nothing go"
        );
        // SAFETY: the parts are the hold's, made a hold again once, on an engine that stands.
        let again = unsafe { KeyHold::from_parts(kept_row, head) };
        assert_eq!(
            crate::tests::held_mapping(&again),
            id,
            "the id is read back at the count"
        );
        assert_eq!(again.row(), row);
        again.release(&*engine);
        assert!(
            engine
                .keyexpr_declarations()
                .iter()
                .all(|(_, key)| key != "demo/parts"),
            "giving it back retracted the declaration"
        );
        // SAFETY: a hold that names no count reads nothing.
        let none = unsafe { KeyHold::from_parts(None, 0) };
        assert_eq!((crate::tests::held_mapping(&none), none.row()), (0, None));
        none.outlived_its_session();
        other.release(&*engine);
        assert_eq!(live_holds(&engine), 0, "no hold is live");
    });
}

/// A copy of a hold made after the close takes no count: the close retracted the count where the
/// row lies, so the copy holds nothing and names no row, and the holder's own going gives nothing
/// back, each judged by the row's word with no reach of the session. Turned red by a close that
/// leaves the counts as they were (the copy holds the row and its count).
#[test]
fn a_copy_of_a_hold_made_after_the_close_holds_no_count() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/copy/closed")
            .expect("room for a declaration");
        // SAFETY: the engine stands for the test, and neither the close nor a release after it
        // removes the row.
        let count = unsafe { program.head() }.expect("the engine places its holds");
        assert_eq!(
            count.holds(),
            1,
            "CONTROL: open, the program's hold is counted"
        );
        assert_eq!(
            held_rows(&engine),
            [("demo/copy/closed".to_owned(), 1)],
            "and no other hold is left to the close"
        );
        SessionDrive::close(&*engine);
        assert_eq!(count.holds(), 0, "the close retracted the count");
        let copy = copied(&program).expect("a copy past the close is not refused");
        assert_eq!(copy.row(), None, "the copy holds nothing");
        assert_eq!(count.holds(), 0, "and took no count");
        copy.release(&*engine);
        program.release(&*engine);
        assert_eq!(
            count.holds(),
            0,
            "a hold given back after the close takes none"
        );
    });
}

/// A subscriber's request on `keyexpr` with `own` as its own declaration's cover and `held` as
/// the caller's declaration, announced on its literal and retracted naming its key, its callback
/// counting its drop in `dropped`.
fn subscriber_request<'a>(
    keyexpr: &'a str,
    own: OwnPrefix,
    held: Option<HeldDeclaration>,
    dropped: &Arc<AtomicUsize>,
) -> DeclareRequest<'a> {
    DeclareRequest {
        keyexpr,
        own,
        held,
        announced: true,
        retracts_naming_key: true,
        links: wz_session_core::link_restriction::EntityLinks::ANY,
        order: EntityOrder::subscriber(Locality::Any, sink(dropped)),
    }
}

/// One request declares the entity's own key up to its non-wild prefix and the entity on it, and
/// the entity's row takes over the hold the key step took: no hold is left live, the key the
/// declaration answers names the prefix's declaration, and the declaration goes with the entity.
///
/// # Control
///
/// A key step that keeps its hold past the row (`settle` releasing nothing, or the row taking a
/// hold of its own) reds the tally or leaves the declaration after the undeclaration; one that
/// declares the whole key reds the declared text.
#[test]
fn a_request_declares_the_entitys_own_key_and_its_row_takes_over_the_hold() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let dropped = Arc::new(AtomicUsize::new(0));
        let declared = engine
            .declare_entity(subscriber_request(
                "demo/req/**",
                OwnPrefix::NonWild,
                None,
                &dropped,
            ))
            .expect("declared");
        let declarations = engine.keyexpr_declarations();
        assert_eq!(declarations.len(), 1, "the own key's one declaration");
        let (id, text) = &declarations[0];
        assert_eq!(text, "demo/req", "up to the non-wild prefix");
        assert_eq!(live_holds(&engine), 0, "the row took the key step's hold");
        let (_, mapping, covers) = crate::tests::lent_of(
            engine
                .entity_key_loan(declared.id)
                .expect("the row's words"),
        );
        assert_eq!(
            (mapping, covers),
            (*id, "demo/req".len()),
            "the key is lent with its own declaration"
        );
        engine.undeclare_entity(declared.id);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "the declaration goes with the subscriber"
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "the sink was let go of");
    });
}

/// A caller whose key is the declaration the entity's own would be names it: nothing is declared
/// again and the row takes a hold of its own, so the declaration outlives the caller's hold while
/// the entity stands. One that covers less than the entity's own is not its own, and the entity's
/// is declared.
///
/// # Control
///
/// A request that declares beside the caller's declaration reds the first list; a row that holds
/// the caller's declaration nowhere loses it at the caller's release; one that takes the caller's
/// for a whole key it does not cover reds the second list.
#[test]
fn a_callers_declaration_that_covers_the_prefix_is_the_entitys_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/own")
            .expect("room for a declaration");
        let id = crate::tests::held_mapping(&program);
        let held = HeldDeclaration {
            declaration: KeyexprRef {
                id,
                row: program.row(),
            },
            prefix_len: "demo/own".len(),
        };
        let dropped = Arc::new(AtomicUsize::new(0));
        let named = engine
            .declare_entity(subscriber_request(
                "demo/own/**",
                OwnPrefix::NonWild,
                Some(held),
                &dropped,
            ))
            .expect("declared")
            .id;
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/own".to_owned())],
            "nothing declared beside the caller's"
        );
        assert_eq!(live_holds(&engine), 1, "the caller's hold alone");
        program.release(&*engine);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/own".to_owned())],
            "the row holds it past the caller's release"
        );

        let whole = engine
            .declare_entity(subscriber_request(
                "demo/own/x",
                OwnPrefix::Whole,
                Some(held),
                &dropped,
            ))
            .expect("declared")
            .id;
        let texts: Vec<String> = engine
            .keyexpr_declarations()
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(
            texts,
            ["demo/own", "demo/own/x"],
            "the whole key is declared"
        );
        engine.undeclare_entity(named);
        engine.undeclare_entity(whole);
        assert!(engine.keyexpr_declarations().is_empty());
        assert_eq!(live_holds(&engine), 0, "no hold is live");
        assert_eq!(dropped.load(Ordering::SeqCst), 2);
    });
}

/// A key that opens wild declares nothing and the entity stands on its literal.
///
/// # Control
///
/// A key step that declares an empty prefix reds the list.
#[test]
fn a_request_whose_key_opens_wild_declares_no_key() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let dropped = Arc::new(AtomicUsize::new(0));
        let declared = engine
            .declare_entity(subscriber_request(
                "**/x",
                OwnPrefix::NonWild,
                None,
                &dropped,
            ))
            .expect("declared");
        assert!(engine.keyexpr_declarations().is_empty(), "nothing declared");
        let (text, mapping, covers) = crate::tests::lent_of(
            engine
                .entity_key_loan(declared.id)
                .expect("the row's words"),
        );
        assert_eq!(
            (text.as_str(), mapping, covers),
            ("**/x", 0, 0),
            "no declaration names the key"
        );
        engine.undeclare_entity(declared.id);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    });
}

/// A refused request holds nothing and leaves nothing declared, its callback let go of, and says
/// which step refused it: a key past a row of the session and a closed session at the key, before
/// anything is declared; a full table at the entity, its key's declaration given back.
///
/// # Control
///
/// A refused entity whose key step keeps its hold reds the list after the refusal (the second
/// key's declaration left); a key too long that is declared before the refusal reds the tally;
/// a subscriber undeclared whose hold is not given back reds the rows before the close; a refusal
/// read at the wrong step reds the match.
#[test]
fn a_refused_request_holds_nothing_and_names_the_step_that_refused_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_subscriptions(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let dropped = Arc::new(AtomicUsize::new(0));

        let longest = wz_session_core::caps::MAX_KEYEXPR_BYTES;
        let too_long = "k".repeat(longest + 1);
        assert_eq!(
            engine
                .declare_entity(subscriber_request(
                    &too_long,
                    OwnPrefix::Whole,
                    None,
                    &dropped
                ))
                .err(),
            Some(DeclareRefusal::Key(Refusal::KeyTooLong))
        );
        assert!(engine.keyexpr_declarations().is_empty(), "nothing declared");
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "its sink let go of");

        let first = engine
            .declare_entity(subscriber_request(
                "demo/one/**",
                OwnPrefix::NonWild,
                None,
                &dropped,
            ))
            .expect("the one row")
            .id;
        let refused = engine.declare_entity(subscriber_request(
            "demo/two/**",
            OwnPrefix::NonWild,
            None,
            &dropped,
        ));
        assert!(
            matches!(refused, Err(DeclareRefusal::Entity(_))),
            "the table refused the entity: {refused:?}"
        );
        let texts: Vec<String> = engine
            .keyexpr_declarations()
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(
            texts,
            ["demo/one"],
            "the refused key's declaration went back"
        );
        assert_eq!(live_holds(&engine), 0, "no hold is live");
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            2,
            "the refused sink let go of"
        );
        engine.undeclare_entity(first);
        assert_eq!(
            held_rows(&engine),
            [],
            "no hold is left to the close, of the refused or the one that stood"
        );

        SessionDrive::close(&*engine);
        assert_eq!(
            engine
                .declare_entity(subscriber_request(
                    "demo/closed/**",
                    OwnPrefix::NonWild,
                    None,
                    &dropped
                ))
                .err(),
            Some(DeclareRefusal::Key(Refusal::Closed))
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 4, "every sink let go of");
    });
}

/// A key past the session's own `MAX_KEYEXPR_BYTES`, lowered under the build's, is refused at the
/// key step though its non-wild prefix is short enough to declare: nothing is declared or sent, and
/// its callback is let go of; a key of the session's bound is declared. The CONTROL is that key.
///
/// # Control
///
/// A key step that holds the key to the build's bound declares the prefix and refuses at the
/// entity, which reds the step the refusal names and the declarations the peer saw.
#[test]
fn a_key_past_the_sessions_bound_is_refused_before_its_prefix_is_declared() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_keyexpr_bytes(Quota::at_most(8)));
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let dropped = Arc::new(AtomicUsize::new(0));
        let before = router.seen(|s| s.declares);

        assert_eq!(
            engine
                .declare_entity(subscriber_request(
                    "demo/*/123456789",
                    OwnPrefix::NonWild,
                    None,
                    &dropped
                ))
                .err(),
            Some(DeclareRefusal::Key(Refusal::KeyTooLong))
        );
        sim.rest(&engine);
        assert!(engine.keyexpr_declarations().is_empty(), "nothing declared");
        assert_eq!(router.seen(|s| s.declares), before, "nothing was sent");
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "its sink let go of");
        assert_eq!(live_holds(&engine), 0, "no hold is live");

        let at = engine
            .declare_entity(subscriber_request(
                "demo/*/1",
                OwnPrefix::NonWild,
                None,
                &dropped,
            ))
            .expect("CONTROL: a key of the session's bound is declared");
        engine.undeclare_entity(at.id);
    });
}

/// A token's request declares its whole key and announces it there, answering no key; a
/// liveliness subscriber's declares its whole key too. Each row takes over the hold and lets the
/// declaration go with the entity.
///
/// # Control
///
/// A token or a liveliness subscriber declared up to its non-wild prefix reds its declared text;
/// a row that keeps no hold of it loses the declaration before the undeclaration is checked.
#[cfg(feature = "liveliness")]
#[test]
fn a_tokens_and_a_liveliness_subscribers_requests_declare_their_whole_keys() {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let token = engine
            .declare_entity(DeclareRequest {
                keyexpr: "demo/tok/*",
                own: OwnPrefix::Whole,
                held: None,
                announced: false,
                retracts_naming_key: true,
                links: wz_session_core::link_restriction::EntityLinks::ANY,
                order: EntityOrder::token(),
            })
            .expect("the engine has liveliness");
        let subscriber = engine
            .declare_entity(DeclareRequest {
                keyexpr: "demo/ls/**",
                own: OwnPrefix::Whole,
                held: None,
                announced: false,
                retracts_naming_key: false,
                links: wz_session_core::link_restriction::EntityLinks::ANY,
                order: EntityOrder::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(|_: LivelinessSample<'_>| {}),
                ),
            })
            .expect("the engine has liveliness");
        let texts: Vec<String> = engine
            .keyexpr_declarations()
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(texts, ["demo/tok/*", "demo/ls/**"], "each whole key");
        assert_eq!(live_holds(&engine), 0, "each row took its key's hold");
        engine.undeclare_entity(token.id);
        engine.undeclare_entity(subscriber.id);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "each declaration went with its entity"
        );
    });
}

/// A queryable's request declares its key's non-wild prefix and announces the queryable on it;
/// the row holds it until the queryable goes.
///
/// # Control
///
/// A queryable declared on its whole key reds the declared text; a key step whose hold the row
/// does not take over reds the tally.
#[cfg(feature = "queryable")]
#[test]
fn a_queryables_request_declares_its_non_wild_prefix() {
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::QueryRef;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let queryable = engine
            .declare_entity(DeclareRequest {
                keyexpr: "demo/qr/*/x",
                own: OwnPrefix::NonWild,
                held: None,
                announced: false,
                retracts_naming_key: true,
                links: wz_session_core::link_restriction::EntityLinks::ANY,
                order: EntityOrder::queryable(
                    Locality::Any,
                    false,
                    false,
                    QueryableSink::shared(
                        |_query: &QueryRef<'_>,
                         _row: wz_capi_port::QueryRow,
                         _queryable: wz_capi_port::QblId| {},
                    ),
                ),
            })
            .expect("the engine has queryables");
        let texts: Vec<String> = engine
            .keyexpr_declarations()
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(texts, ["demo/qr"], "up to the non-wild prefix");
        assert_eq!(live_holds(&engine), 0, "the row took the key step's hold");
        engine.undeclare_entity(queryable.id);
        assert!(engine.keyexpr_declarations().is_empty());
    });
}

/// A request for a publisher declares its whole key, takes the entity's id, then its write filter,
/// whose row takes over the hold the key step took: no hold is left live, the key and the wire
/// name the whole key's declaration, the filter's Interest takes the id after the entity's, and
/// the declaration goes with the filter.
///
/// # Control
///
/// A filter whose row takes a hold of its own, or a key step that keeps its hold, reds the tally
/// or leaves the declaration after the undeclaration; an id taken after the filter's reds the
/// order; a key declared up to its non-wild prefix reds the declared text.
#[test]
fn a_filtered_request_declares_the_whole_key_and_its_filter_takes_over_the_hold() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let key = "demo/pub/*";
        let declared = engine
            .declare_filtered(publisher_request(key, None))
            .expect("declared");
        let declarations = engine.keyexpr_declarations();
        assert_eq!(declarations.len(), 1, "the own key's one declaration");
        let (id, text) = &declarations[0];
        assert_eq!(text, key, "the whole key");
        assert_eq!(
            live_holds(&engine),
            0,
            "the filter's row took the key step's hold"
        );
        assert_eq!(declared.own.id, *id);
        let (_, mapping, covers) = crate::tests::lent_of(declared.loan);
        assert_eq!(
            (mapping, covers),
            (*id, key.len()),
            "the key is lent with its own declaration"
        );
        let next = engine.next_entity_id().expect("ids left");
        assert!(
            next > declared.entity + 1,
            "the entity's id was taken before its filter's Interest"
        );
        assert!(
            engine.write_filter_active(declared.filter),
            "nothing matches yet"
        );
        engine.undeclare_write_filter(declared.filter);
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "the declaration goes with the filter"
        );
        assert_eq!(live_holds(&engine), 0);
    });
}

/// A caller whose key is the whole key's declaration names it: nothing is declared again and the
/// filter's row takes a hold of its own, so the declaration outlives the caller's hold while the
/// filter stands.
///
/// # Control
///
/// A request that declares beside the caller's reds the list; a row that holds the caller's
/// declaration nowhere loses it at the caller's release.
#[test]
fn a_callers_declaration_of_the_whole_key_is_the_filtered_entitys_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/pub/own")
            .expect("room for a declaration");
        let id = crate::tests::held_mapping(&program);
        let held = HeldDeclaration {
            declaration: KeyexprRef {
                id,
                row: program.row(),
            },
            prefix_len: "demo/pub/own".len(),
        };
        let declared = engine
            .declare_filtered(publisher_request("demo/pub/own", Some(held)))
            .expect("declared");
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/pub/own".to_owned())],
            "nothing declared beside the caller's"
        );
        assert_eq!(declared.own.id, id);
        program.release(&*engine);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/pub/own".to_owned())],
            "the row holds it past the caller's release"
        );
        engine.undeclare_write_filter(declared.filter);
        assert!(engine.keyexpr_declarations().is_empty());
        assert_eq!(live_holds(&engine), 0, "no hold is live");
    });
}

/// A filtered request is refused at its key before its filter: a key past a row of the session
/// is the key's refusal even where the filter is one this build keeps no row of, which a key the
/// session holds meets next, by name, with nothing declared. A build whose filters keep the peers
/// declares that filter instead.
///
/// # Control
///
/// The filter's build read before the key reds the first match with the filter's refusal.
#[test]
fn a_filtered_requests_key_is_refused_before_its_unbuilt_filter() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let local = |keyexpr| FilteredRequest {
            destination: Locality::SessionLocal,
            ..publisher_request(keyexpr, None)
        };
        let too_long = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
        assert_eq!(
            engine.declare_filtered(local(&too_long)).err(),
            Some(DeclareRefusal::Key(Refusal::KeyTooLong))
        );
        let held = engine.declare_filtered(local("demo/pub/local"));
        if wz_session_core::session_tables::WRITE_FILTERS_KEEP_PEERS {
            assert!(
                held.is_ok(),
                "a build whose filters keep the peers declares it"
            );
        } else {
            assert_eq!(held.err(), Some(DeclareRefusal::Entity(Refusal::NotBuilt)));
            assert!(engine.keyexpr_declarations().is_empty(), "nothing declared");
        }
    });
}

/// A filtered request that names a dialect is declared on its key's canonical form, kept where
/// the session keeps its keys under the take that declares it: the key the entity is lent reads
/// the form, which takes what the form's own text declared as it is takes and is shared by it,
/// no room kept for the text; a text with no form is refused at its key, nothing declared or
/// kept. Turned red by a dialect the engine leaves unread (`EngineHalf::declare_row`), which
/// declares the text as given, or a form kept apart from the block that keeps it. A build without
/// the outbound key gate reads no dialect (`carried_form`).
#[test]
#[cfg(feature = "outbound-key-canon")]
fn a_filtered_key_named_in_a_dialect_is_declared_on_its_canon_form() {
    use wz_session_core::keyexpr_canon::KeyexprDialect;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let canon = |keyexpr| FilteredRequest {
            canon: Some(KeyexprDialect::Pico),
            ..publisher_request(keyexpr, None)
        };
        let lent = |words| crate::tests::lent_of(words).0;
        let before = engine.key_counts().used;
        assert_eq!(
            engine.declare_filtered(canon("demo//canon")).err(),
            Some(DeclareRefusal::Key(Refusal::KeyTooLong))
        );
        assert!(engine.keyexpr_declarations().is_empty(), "nothing declared");
        assert_eq!(engine.key_counts().used, before, "nothing kept");
        let given = engine
            .declare_filtered(publisher_request("demo/*/canon", None))
            .expect("a filter with room");
        let as_given = engine.key_counts().used;
        engine.undeclare_write_filter(given.filter);
        assert_eq!(engine.key_counts().used, before, "CONTROL: given back");
        let form = engine
            .declare_filtered(canon("demo/$*$*/canon"))
            .expect("a filter with room");
        assert_eq!(lent(form.loan), "demo/*/canon");
        assert_eq!(
            engine.key_counts().used,
            as_given,
            "the form takes what its own text takes"
        );
        let given = engine
            .declare_filtered(publisher_request("demo/*/canon", None))
            .expect("a filter with room");
        assert_eq!(lent(given.loan), "demo/*/canon");
        assert_eq!(
            engine.key_counts().used,
            as_given,
            "the form's own text shares its block"
        );
        engine.undeclare_write_filter(given.filter);
        engine.undeclare_write_filter(form.filter);
        assert_eq!(engine.key_counts().used, before);
    });
}

/// A request's key is refused before its entity of a kind this build keeps no row of: a key past
/// a row of the session is the key's refusal, which a key the session holds meets next as the
/// entity's, by name, with nothing declared and each callback let go of with its refusal.
///
/// # Control
///
/// The entity's kind read before the key reds the first match with the entity's refusal.
#[cfg(not(feature = "queryable"))]
#[test]
fn a_requests_key_is_refused_before_its_unbuilt_kind() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let dropped = Arc::new(AtomicUsize::new(0));
        let too_long = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
        assert_eq!(
            engine
                .declare_entity(unbuilt_queryable(&too_long, &dropped))
                .err(),
            Some(DeclareRefusal::Key(Refusal::KeyTooLong))
        );
        assert_eq!(
            engine
                .declare_entity(unbuilt_queryable("demo/nq", &dropped))
                .err(),
            Some(DeclareRefusal::Entity(Refusal::NotBuilt))
        );
        assert!(engine.keyexpr_declarations().is_empty(), "nothing declared");
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            2,
            "each callback goes with its refusal"
        );
    });
}

/// A queryable's request on `keyexpr` with its own declaration of the key's non-wild prefix,
/// its callback counting its drop in `dropped`: a kind a build without queryables keeps no row of.
#[cfg(not(feature = "queryable"))]
fn unbuilt_queryable<'a>(keyexpr: &'a str, dropped: &Arc<AtomicUsize>) -> DeclareRequest<'a> {
    let guard = Dropped(dropped.clone());
    let sink = wz_capi_port::QueryableSink::shared(
        move |_query: &wz_session_core::query_sink::QueryRef<'_>,
              _row: wz_capi_port::QueryRow,
              _queryable: wz_capi_port::QblId| {
            let _held = &guard;
        },
    );
    DeclareRequest {
        keyexpr,
        own: OwnPrefix::NonWild,
        held: None,
        announced: false,
        retracts_naming_key: true,
        links: wz_session_core::link_restriction::EntityLinks::ANY,
        order: EntityOrder::queryable(Locality::Remote, false, false, sink),
    }
}

/// A refused filtered request holds nothing and leaves nothing declared, and says which step
/// refused it: a key past a row of the session and a closed session at the key; no id left at the
/// id, its key's declaration given back; a table at its bound at the filter, likewise. A
/// declaration another holder keeps stands through each refusal.
///
/// # Control
///
/// An id step that keeps the key step's hold, or a refused filter that does, reds the list after
/// the refusal; a filter undeclared whose hold is not given back reds the rows before the close; a
/// refusal read at the wrong step reds its match.
#[test]
fn a_refused_filtered_request_holds_nothing_and_names_the_step_that_refused_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_publishers(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);

        let too_long = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
        assert_eq!(
            engine
                .declare_filtered(publisher_request(&too_long, None))
                .err(),
            Some(DeclareRefusal::Key(Refusal::KeyTooLong))
        );
        assert!(engine.keyexpr_declarations().is_empty(), "nothing declared");

        engine.entity_ids_from(None);
        assert_eq!(
            engine
                .declare_filtered(publisher_request("demo/pub/id", None))
                .err(),
            Some(DeclareRefusal::Id)
        );
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "the refused key's declaration went back"
        );
        engine.entity_ids_from(Some(7));

        let first = engine
            .declare_filtered(publisher_request("demo/pub/one", None))
            .expect("the one filter");
        let refused = engine.declare_filtered(publisher_request("demo/pub/two", None));
        assert_eq!(
            refused.err(),
            Some(DeclareRefusal::Entity(Refusal::TableFull)),
            "the table refused the filter"
        );
        let texts: Vec<String> = engine
            .keyexpr_declarations()
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(
            texts,
            ["demo/pub/one"],
            "the refused key's declaration went back"
        );
        assert_eq!(live_holds(&engine), 0, "no hold is live");
        engine.undeclare_write_filter(first.filter);
        assert_eq!(
            held_rows(&engine),
            [],
            "no hold is left to the close, of the refused or the one that stood"
        );

        SessionDrive::close(&*engine);
        assert_eq!(
            engine
                .declare_filtered(publisher_request("demo/pub/closed", None))
                .err(),
            Some(DeclareRefusal::Key(Refusal::Closed))
        );
    });
}

/// A filter that finds no id left for an Interest it asks no peer is refused after its row was
/// made, and gives back only the hold its row took of its own: a hold the caller handed goes back
/// to the caller, which gives it back once, so a declaration another holder keeps stands.
///
/// # Control
///
/// An engine that lets the handed hold go with the refused row, besides the caller's giving it
/// back, retracts the declaration the program still holds and reds the list.
#[test]
fn a_filter_refused_for_want_of_an_id_leaves_a_handed_hold_with_its_caller() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/pub/n")
            .expect("room for a declaration");
        let hold = engine
            .acquire_keyexpr("demo/pub/n")
            .expect("one more hold of the same declaration");
        let id = crate::tests::held_mapping(&hold);
        // SAFETY: the engine the hold was taken of stands for the test.
        let wire = unsafe {
            WireKey::aliased_tail(id, 0)
                .at_row(hold.row())
                .handing_own(&hold)
        };
        engine.entity_ids_from(None);
        let refused = engine.declare_write_filter(
            FilterPlane::Subscribers,
            "demo/pub/n",
            &wire,
            None,
            Locality::Remote,
            None,
        );
        assert_eq!(refused.err(), Some(Refusal::NoEntityId));
        hold.release(&*engine);
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/pub/n".to_owned())],
            "the program's hold is the one left"
        );
        program.release(&*engine);
        assert!(engine.keyexpr_declarations().is_empty());
    });
}

/// A filter whose rule asks while some peer is a router asks its Interest only where the session's
/// peer is one, read as the filter is declared; one that always asks asks of a peer that is not a
/// router too, which is the CONTROL that such a peer is asked at all. Turned red by a filter that
/// asks whatever its peers are, or by one that asks nothing of a router (`Asking::asks` in
/// `SessionTables::declare`, `router_among`).
#[test]
fn a_filter_asked_while_a_router_peer_asks_only_where_its_peer_is_a_router() {
    use super::sim::STAND_IN_AT;
    use super::ROUTER_ZID;
    use wz_session_core::WhatAmI;

    let request = |keyexpr, interest| FilteredRequest {
        interest,
        ..publisher_request(keyexpr, None)
    };
    for (whatami, routed) in [(WhatAmI::Router, true), (WhatAmI::Peer, false)] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, whatami, CatchAll::None);
            let engine = sim.open(sim.config());
            sim.rest(&engine);
            let before = peer.seen(|s| s.interests);
            engine
                .declare_filtered(request("demo/w/r", InterestRule::WhileRouterPeer))
                .expect("a filter with room");
            engine
                .declare_filtered(request("demo/w/a", InterestRule::Aggregated))
                .expect("a filter with room");
            sim.rest(&engine);
            assert_eq!(
                peer.seen(|s| s.interests) - before,
                if routed { 2 } else { 1 },
                "a peer that is a {whatami:?}"
            );
        });
    }
}

/// A filtered declaration leaves the filter's row keeping what the entity's handle reads, before it
/// answers: the entity's id in the row's facts, the plain way the request states, and the words
/// the key is lent in, which the answer names. A request stating no way leaves the row the general
/// one, which is the CONTROL that the way kept is the request's. Turned red by a
/// `Session::declare_filtered` that writes no id, keeps no way, or names other words.
#[test]
fn a_filtered_declaration_keeps_its_id_and_its_plain_way_in_its_row() {
    use wz_session_core::publish_options::PublishOptions;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a put with no options of its own is plain");
        let stated = engine
            .declare_filtered(FilteredRequest {
                plain: Some(wz_session_core::publish_options::QosLevels::of_plain(
                    &params,
                )),
                ..publisher_request("demo/plain/stated", None)
            })
            .expect("a filter with room");
        let general = engine
            .declare_filtered(publisher_request("demo/plain/general", None))
            .expect("a filter with room");
        assert_eq!(engine.filter_key_loan(stated.filter), Some(stated.loan));
        let facts = engine
            .filter_facts(stated.filter)
            .expect("the filter's facts");
        // SAFETY: the words lie in the filter's row, which stands, and nothing else reads them.
        let written = unsafe { *facts.as_ptr() };
        assert_eq!(written, [stated.entity], "the entity's id");
        let kept = |filter: wz_capi_port::FilterId| {
            engine.read_tables(|tables| {
                core::num::NonZeroU32::new(filter)
                    .and_then(wz_session_core::session_tables::WriteFilterHandle::from_bits)
                    .and_then(|handle| tables.write_filter(handle))
                    .and_then(|row| row.plain().map(|_| row.filter_facts().levels()))
            })
        };
        assert_eq!(
            kept(stated.filter),
            Some(wz_session_core::publish_options::QosLevels::of_plain(
                &params
            )),
            "the stated way"
        );
        assert_eq!(kept(general.filter), None, "CONTROL: none stated");
    });
}

/// A filtered declaration stating a plain way takes the session's lock as often as a subscriber's
/// declaration: the row's id, its plain way and the words its key is lent in are written as the
/// tables put the row, under the one take that declares it. The CONTROL is the plain way read back,
/// so the take counted is one that kept it. Turned red by a `Session::declare_filtered` that keeps
/// any of them under a take of its own.
#[test]
fn a_filtered_declaration_keeps_its_row_under_the_take_that_declares_it() {
    use wz_session_core::publish_options::PublishOptions;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let dropped = Arc::new(AtomicUsize::new(0));
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a put with no options of its own is plain");
        let (subscribing, subscriber) = takes_of(&engine, || {
            engine.declare_entity(subscriber_request(
                "demo/take/s",
                OwnPrefix::Whole,
                None,
                &dropped,
            ))
        });
        let subscriber = subscriber.expect("declared").id;
        let (publishing, publisher) = takes_of(&engine, || {
            engine.declare_filtered(FilteredRequest {
                plain: Some(wz_session_core::publish_options::QosLevels::of_plain(
                    &params,
                )),
                ..publisher_request("demo/take/p", None)
            })
        });
        let publisher = publisher.expect("a filter with room");
        let kept = engine.read_tables(|tables| {
            core::num::NonZeroU32::new(publisher.filter)
                .and_then(wz_session_core::session_tables::WriteFilterHandle::from_bits)
                .and_then(|handle| tables.write_filter(handle))
                .and_then(|row| row.plain().map(|_| row.filter_facts().levels()))
        });
        assert_eq!(
            kept,
            Some(wz_session_core::publish_options::QosLevels::of_plain(
                &params
            )),
            "CONTROL: the way kept"
        );
        assert_eq!(publishing, subscribing, "no take of its own for the row");
        engine.undeclare_write_filter(publisher.filter);
        engine.undeclare_entity(subscriber);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    });
}

/// A publisher's request on `keyexpr`, a client's: it always asks, for an aggregated answer.
fn publisher_request(keyexpr: &str, held: Option<HeldDeclaration>) -> FilteredRequest<'_> {
    FilteredRequest {
        keyexpr,
        held,
        plane: FilterPlane::Subscribers,
        interest: InterestRule::Aggregated,
        destination: Locality::Remote,
        schema: None,
        links: wz_session_core::link_restriction::EntityLinks::ANY,
        node: None,
        plain: None,
        canon: None,
    }
}

/// How often `declare` took the session's lock, and what it answered.
fn takes_of<T>(engine: &SimEngine, declare: impl FnOnce() -> T) -> (usize, T) {
    let before = engine.takes.core.load(Ordering::SeqCst);
    let declared = declare();
    (engine.takes.core.load(Ordering::SeqCst) - before, declared)
}

/// A request that declares its entity's own key takes the session's lock as often as one whose key
/// the caller's declaration names already: the key's declaration and the entity's are made under
/// one take, so the key step takes none of its own, and the entity's row holds the declaration.
///
/// # Control
///
/// The request on the caller's declaration declares no key, which the list shows. A key step made
/// under a take of its own (the port's two-take body, `declare_request::declare`) reds the
/// equality.
#[test]
fn a_request_declares_its_key_and_its_entity_under_one_take_of_the_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let dropped = Arc::new(AtomicUsize::new(0));
        let program = engine
            .acquire_keyexpr("demo/named")
            .expect("room for a declaration");
        let held = HeldDeclaration {
            declaration: KeyexprRef {
                id: crate::tests::held_mapping(&program),
                row: program.row(),
            },
            prefix_len: "demo/named".len(),
        };
        let (named, on_held) = takes_of(&engine, || {
            engine.declare_entity(subscriber_request(
                "demo/named/**",
                OwnPrefix::NonWild,
                Some(held),
                &dropped,
            ))
        });
        let on_held = on_held.expect("declared").id;
        assert_eq!(
            engine.keyexpr_declarations().len(),
            1,
            "CONTROL: nothing declared beside the caller's"
        );
        let (declaring, on_own) = takes_of(&engine, || {
            engine.declare_entity(subscriber_request(
                "demo/own/**",
                OwnPrefix::NonWild,
                None,
                &dropped,
            ))
        });
        let on_own = on_own.expect("declared").id;
        let texts: Vec<String> = engine
            .keyexpr_declarations()
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(texts, ["demo/named", "demo/own"], "its own key declared");
        assert_eq!(declaring, named, "the key step took no take of its own");
        assert_eq!(live_holds(&engine), 1, "the caller's hold alone");
        engine.undeclare_entity(on_own);
        engine.undeclare_entity(on_held);
        program.release(&*engine);
        assert!(engine.keyexpr_declarations().is_empty());
        assert_eq!(dropped.load(Ordering::SeqCst), 2);
    });
}

/// A filtered request that declares its whole key takes the session's lock as often as one whose
/// key the caller's declaration names: the key, the entity's id and the write filter are made under
/// one take, and the id taken between the two still comes before the filter's Interest's.
///
/// # Control
///
/// The request on the caller's declaration declares no key. A key step under a take of its own
/// reds the equality; an id taken after the filter's reds the order.
#[test]
fn a_filtered_request_declares_its_key_its_id_and_its_filter_under_one_take() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let program = engine
            .acquire_keyexpr("demo/pub/named")
            .expect("room for a declaration");
        let held = HeldDeclaration {
            declaration: KeyexprRef {
                id: crate::tests::held_mapping(&program),
                row: program.row(),
            },
            prefix_len: "demo/pub/named".len(),
        };
        let (named, on_held) = takes_of(&engine, || {
            engine.declare_filtered(publisher_request("demo/pub/named", Some(held)))
        });
        let on_held = on_held.expect("declared");
        let (declaring, on_own) = takes_of(&engine, || {
            engine.declare_filtered(publisher_request("demo/pub/own", None))
        });
        let on_own = on_own.expect("declared");
        assert_eq!(declaring, named, "the key step took no take of its own");
        assert_eq!(
            engine.keyexpr_declarations().len(),
            2,
            "its own key declared beside the caller's"
        );
        let next = engine.next_entity_id().expect("ids left");
        assert!(
            next > on_own.entity + 1,
            "the entity's id was taken before its filter's Interest"
        );
        engine.undeclare_write_filter(on_own.filter);
        engine.undeclare_write_filter(on_held.filter);
        program.release(&*engine);
        assert!(engine.keyexpr_declarations().is_empty());
        assert_eq!(live_holds(&engine), 0, "no hold is live");
    });
}

/// A request refused at its entity after its key was declared under the same take gives the key's
/// hold back there: the declaration a caller holds besides stands, the one the step made alone
/// goes. Here a session of one subscriber row refuses the second on a key the caller holds too.
///
/// # Control
///
/// A refusal that gives back no hold leaves the step's declaration (the second list); one that
/// gives back a hold it did not take retracts the caller's (the first).
#[test]
fn a_refused_entity_gives_back_only_the_hold_its_key_step_took() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_subscriptions(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let dropped = Arc::new(AtomicUsize::new(0));
        let first = engine
            .declare_entity(subscriber_request(
                "demo/one/**",
                OwnPrefix::NonWild,
                None,
                &dropped,
            ))
            .expect("the one row")
            .id;
        let program = engine
            .acquire_keyexpr("demo/two")
            .expect("room for a declaration");
        let refused = engine.declare_entity(subscriber_request(
            "demo/two/**",
            OwnPrefix::NonWild,
            None,
            &dropped,
        ));
        assert!(
            matches!(refused, Err(DeclareRefusal::Entity(_))),
            "the table refused the entity: {refused:?}"
        );
        let texts = |engine: &SimEngine| -> Vec<String> {
            engine
                .keyexpr_declarations()
                .into_iter()
                .map(|(_, text)| text)
                .collect()
        };
        assert_eq!(
            texts(&engine),
            ["demo/one", "demo/two"],
            "the caller's declaration stands"
        );
        program.release(&*engine);
        assert_eq!(
            texts(&engine),
            ["demo/one"],
            "the step's own hold went back with the refusal"
        );
        engine.undeclare_entity(first);
        assert!(engine.keyexpr_declarations().is_empty());
        assert_eq!(live_holds(&engine), 0, "no hold is live");
        assert_eq!(dropped.load(Ordering::SeqCst), 2, "both sinks let go of");
    });
}
