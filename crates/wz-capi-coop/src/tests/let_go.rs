// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a hold's let-go writes (`CoreGuard::letting_go`): nothing where what the write filters'
//! verdicts and the session's own due are read off stands as the last let-go that wrote them left
//! it, and both where it moved, counted through the engine's test seam
//! (`Session::let_goes_written`).

use super::{open, CatchAll, Router};
use crate::engine::BetweenLetGoes;

/// A let-go right after another, with nothing moved between them, writes nothing. Turned red by a
/// let-go that publishes and writes the due whatever it reads (`LetGoInputs` compared no more).
#[test]
fn a_let_go_after_a_hold_that_moved_nothing_writes_nothing() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    assert_eq!(engine.let_goes_written(BetweenLetGoes::Nothing), 0);
}

/// A write of the faces' peer tables moves what the verdicts and the due are read off, so the
/// let-go after it writes both. Turned red by `LetGoInputs` leaving out the count of those writes.
#[test]
fn a_let_go_after_the_faces_were_written_writes_again() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    assert_eq!(engine.let_goes_written(BetweenLetGoes::FacesWritten), 1);
}

/// A write of a filter's row asks the next let-go to publish whatever it reads
/// (`EngineHalf::republish`), and it does. Turned red by a `republish` that forgets the verdicts'
/// memo and leaves the let-go's.
#[test]
fn a_let_go_asked_to_publish_writes_again() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    assert_eq!(engine.let_goes_written(BetweenLetGoes::Republished), 1);
}

/// The verdicts' memo forgotten with the let-go's left as it was: the let-go reads its inputs
/// unmoved and writes nothing, and the tests' check of such a let-go finds the verdicts
/// unpublished. Turned red by that check missing (`CoreGuard::check_let_go_skipped`).
#[test]
#[should_panic(expected = "left verdicts unpublished")]
fn a_let_go_that_skips_a_publish_it_was_asked_for_is_caught() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let _ = engine.let_goes_written(BetweenLetGoes::VerdictsForgotten);
}
