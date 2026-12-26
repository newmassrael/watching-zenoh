// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The library's door to the width of the process's read team (`wz_capi_coop::name_read_team`),
//! read in a process of its own: the width is the process's, and the first start of a read that
//! gives faces to the owners lays their places for the width then, so a test beside it in one
//! process could lay them narrower first. The places laid after a start are held by the pool's
//! own tests, on a pool each test makes (`engine::owners::tests`).

#![cfg(all(feature = "read-team", wz_owners))]

use wz_test_panics as _;

use core::num::NonZeroUsize;

use wz_capi_coop::{name_read_team, read_team_width, ReadTeamRefused};
use wz_session_core::caps::MOST_RECEIVE_OWNERS;

/// Before any start, the door refuses a width past the owners the build holds, with that most,
/// and keeps the width named before; the build's most itself is taken. CONTROL: the most is
/// named and read back. Turned red by a door that narrows a width past the most to it, a refusal
/// that names the places of no pool laid, or a refused width that is kept.
#[test]
fn a_width_past_the_builds_owners_is_refused_at_the_door_before_any_start() {
    assert_eq!(
        name_read_team(NonZeroUsize::new(MOST_RECEIVE_OWNERS)),
        Ok(()),
        "CONTROL: the build's most"
    );
    assert_eq!(read_team_width(), MOST_RECEIVE_OWNERS);
    assert_eq!(
        name_read_team(NonZeroUsize::new(MOST_RECEIVE_OWNERS + 1)),
        Err(ReadTeamRefused {
            named: MOST_RECEIVE_OWNERS + 1,
            most: MOST_RECEIVE_OWNERS,
        })
    );
    assert_eq!(
        read_team_width(),
        MOST_RECEIVE_OWNERS,
        "the width named before is kept"
    );
    assert_eq!(name_read_team(None), Ok(()));
}
