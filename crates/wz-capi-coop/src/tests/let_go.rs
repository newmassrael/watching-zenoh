// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a hold's let-go writes (`CoreGuard::letting_go`): nothing where what the write filters'
//! verdicts and the session's own due are read off stands as the last let-go that wrote them left
//! it, and both where it moved, counted through the engine's test seam
//! (`Session::let_goes_written`). Each test runs in the simulated world (`tests::sim`): what the
//! session read is the script's, and no clock or thread of the host is waited on.

use wz_capi_port::{FilterPlane, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;

use super::sim::Sim;
use super::{CatchAll, Command};
use crate::engine::BetweenLetGoes;

/// The seed every test here runs on: the session's and the stand-in's entropy.
const SEED: u64 = 0x5eed_1e70;

/// Each part of what a let-go reads, moved alone in the memo the last writing let-go left, has the
/// next let-go write: every part the build reads is compared. Turned red by a part left out of
/// `Declarations::verdicts_unmoved` or `Timing::due_unmoved`.
#[test]
fn a_let_go_writes_again_where_any_one_part_moved() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let parts = BetweenLetGoes::parts();
    assert!(parts >= 5, "the verdicts' five parts at least: {parts}");
    for part in 0..parts {
        assert_eq!(
            engine.let_goes_written(BetweenLetGoes::PartMoved(part)),
            1,
            "part {part} moved alone"
        );
    }
    // CONTROL: the same two let-goes with nothing moved write nothing.
    assert_eq!(engine.let_goes_written(BetweenLetGoes::Nothing), 0);
}

/// A let-go right after another, with nothing moved between them, writes nothing. Turned red by a
/// let-go that publishes and writes the due whatever it reads (`LetGoInputs` compared no more).
#[test]
fn a_let_go_after_a_hold_that_moved_nothing_writes_nothing() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    assert_eq!(engine.let_goes_written(BetweenLetGoes::Nothing), 0);
}

/// A write of the faces' peer tables moves what the verdicts and the due are read off, so the
/// let-go after it writes both. Turned red by `LetGoInputs` leaving out the count of those writes.
#[test]
fn a_let_go_after_the_faces_were_written_writes_again() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    assert_eq!(engine.let_goes_written(BetweenLetGoes::FacesWritten), 1);
}

/// A write of a filter's row asks the next let-go to publish whatever it reads
/// (`EngineHalf::republish`), and it does. Turned red by a `republish` that forgets the verdicts'
/// memo and leaves the let-go's.
#[test]
fn a_let_go_asked_to_publish_writes_again() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    assert_eq!(engine.let_goes_written(BetweenLetGoes::Republished), 1);
}

/// The verdicts' memo forgotten with the let-go's left as it was: the let-go reads its inputs
/// unmoved and writes nothing, and the tests' check of such a let-go finds the verdicts
/// unpublished. Turned red by that check missing (`CoreGuard::check_let_go_skipped`).
#[test]
#[should_panic(expected = "left verdicts unpublished")]
fn a_let_go_that_skips_a_publish_it_was_asked_for_is_caught() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let _ = engine.let_goes_written(BetweenLetGoes::VerdictsForgotten);
}

/// A peer's declaration on a key no write filter of the session meets moves nothing the filters'
/// verdicts or their listeners are read off, so the faces' tables are not marked written for it
/// and the let-go after it publishes nothing again; one on a filter's key is. The CONTROL is the
/// declaration on the second filter's key, which opens it and is the one write counted. Each wait
/// is for what the session read, never for a time: the router reads both filters' Interests
/// before it is told to declare, so its answers lie ahead of every declaration on the link, and
/// the first filter opening is the barrier past which the engine has read them. Turned red by a
/// Declare's dispatch that marks the tables written whatever the record moved
/// (`Dispatch::dispatch_declare_record` handing the face out as written), and, in a build with
/// liveliness, by the read of a Declare's token marking them (`registry::lend_token`).
#[test]
fn a_peers_declaration_on_a_key_no_filter_meets_marks_nothing_written() {
    let marked = writes_marked_with([Command::DeclareSubscriber(2, "demo/let-go/elsewhere")]);
    assert_eq!(
        marked, 1,
        "the declaration on the second filter's key alone marks the faces' tables written"
    );
}

/// A peer's declaration of a key alone moves no row its write filters' verdicts are read off, so
/// it marks the faces' tables written no more than a subscriber on a key no filter meets, though
/// the key is a filter's own. The CONTROL is the same declaration on the filter's key, of a
/// subscriber, which is the one write counted. Turned red by a key's record
/// handed on to the declaration planes (`SlotObserverOf::dispatch_declare_record`), which take it
/// as one of no plane's kind.
#[cfg(feature = "push")]
#[test]
fn a_peers_key_declaration_marks_nothing_written() {
    let marked = writes_marked_with([
        Command::DeclareKeyexpr(8, SECOND),
        Command::DeclareKeyexpr(9, "demo/let-go/elsewhere"),
    ]);
    assert_eq!(
        marked, 1,
        "the subscriber on the second filter's key alone marks the faces' tables written"
    );
}

/// The key of the filter whose opening is the barrier before `writes_marked_with` counts.
const FIRST: &str = "demo/let-go/first";
/// The key of the filter whose opening ends what `writes_marked_with` counts.
const SECOND: &str = "demo/let-go/second";

/// How often the faces' tables are marked written while a session with a write filter on
/// [`FIRST`], open, and one on [`SECOND`] reads `declared` and then a subscriber on [`SECOND`].
fn writes_marked_with(declared: impl IntoIterator<Item = Command>) -> u64 {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let filter = |key: &'static str| {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(key),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id
    };
    let (first, second) = (filter(FIRST), filter(SECOND));
    sim.steps_until(&engine, 0, "the router to read both Interests", || {
        router.seen(|s| s.interests) >= 2
    });
    router.send(Command::DeclareSubscriber(1, FIRST));
    sim.steps_until(&engine, 0, "the first filter to open", || {
        !engine.write_filter_active(first)
    });
    let before = engine.faces_written();
    for command in declared {
        router.send(command);
    }
    router.send(Command::DeclareSubscriber(3, SECOND));
    sim.steps_until(&engine, 0, "the second filter to open", || {
        !engine.write_filter_active(second)
    });
    engine.faces_written() - before
}
