// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a get waits for of a node that says its life.

use super::*;
use crate::tests::group_start::{get, Heard};

/// A get and a liveliness get of the session's, on the key of the node's token, which only an end the
/// node says or its going ends within the test.
fn gets(world: &Hears) -> [Heard; 2] {
    const WAITS_MS: u32 = 60_000;
    let mut opts = wz_session_core::query_options::QueryOptions::get();
    opts.allowed_destination = wz_session_core::locality::Locality::Remote;
    opts.timeout_ms = WAITS_MS;
    [
        wz_capi_port::GetOf::Query(opts.ask()),
        wz_capi_port::GetOf::tokens(WAITS_MS),
    ]
    .map(|of| get(&world.session, OLD, of))
}

fn over(gets: &[Heard; 2]) -> [bool; 2] {
    gets.each_ref().map(|heard| heard.lock().unwrap().1)
}

/// The get a node left unanswered ends with the JOIN of its next life, wherever that comes from: the life
/// that heard it is over, and the next never heard it. The liveliness get is asked of the next one, and
/// ends as that answers. The CONTROLs are the same life's next JOIN, behind which both are owed still, and
/// the gets asked of the next life. Turned red by a get left to the lease of the address the life before
/// had, or to its own time (`GroupNotes::owes_no_more`), or by a liveliness get that is not asked again
/// (`GroupNotes::came_anew`).
///
/// A node that says no life may go on in the one it was in, at another address as at its own, where a JOIN
/// that states less may have come late, so its get is owed still. Turned red by a life that is only doubted
/// read as over.
#[test]
fn a_get_is_owed_nothing_by_a_life_that_is_over() {
    let mut wrong = Vec::new();
    for (at, named) in [
        (OLD_AT, true),
        (NEW_AT, true),
        (OLD_AT, false),
        (NEW_AT, false),
    ] {
        let (mut world, mut node) = settled_one(named);
        node.deaf = true;
        let before = gets(&world);
        world.passes(SOON_MS);
        node.beacons(&world);
        world.passes(SOON_MS);
        assert_eq!(over(&before), [false; 2], "CONTROL: {at}: owed still");
        // What it was deaf to is asked of it by nothing it hears from here on.
        world.takes_asked();
        node.starts_again(at);
        node.beacons(&world);
        world.passes(SOON_MS);
        let after = gets(&world);
        world.passes(SOON_MS);
        assert_eq!(over(&after), [false; 2], "CONTROL: {at}: of its life now");
        let of_life = over(&before);
        node.deaf = false;
        goes_on(&mut world, &mut node, BEACON_MS);
        assert_eq!(over(&after), [false, true], "CONTROL: {at}: it answers");
        if (of_life, over(&before)) != ([named, false], [named, true]) {
            wrong.push((at, named, of_life, over(&before)));
        }
        SessionDrive::close(&*world.session);
    }
    assert!(
        wrong.is_empty(),
        "where, whether it says its life, a get and one of the tokens over, and once it answered: {wrong:?}"
    );
}
