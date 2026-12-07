// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;

/// Each drop under way is counted until what its start handed back is dropped, and the releases
/// settle once the last is. The CONTROL is the fresh releases, settled. Turned red by a
/// `Releasing` whose drop does not count its drop down (the last assertion), or a `releasing`
/// that counts nothing (the one after the first drop).
#[test]
fn the_row_releases_count_each_drop_until_it_ends() {
    let releases = RowReleases::new();
    assert!(releases.settled(), "CONTROL: no drop under way");
    let (one, two) = (releases.releasing(), releases.releasing());
    drop(one);
    assert!(!releases.settled(), "the other drop is still under way");
    drop(two);
    assert!(releases.settled(), "the last drop ended");
}
