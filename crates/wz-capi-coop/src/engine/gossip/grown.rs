// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's gossip where the build grows with its peers (not `wz_gossip_rows`): the table over
//! a store that grows with the nodes and faces the peers add, the nodes it names to dial owed in
//! bytes that grow to hold every one until the session's turn dials them (`Session::carry_gossip`),
//! and each list written after them as it is sent. Nothing it owes is left unsent for want of room.

use wz_router_core::gossip::rows::{GrowingGossipStore, GrownSpan};
use wz_router_core::heard_again::{HeardCell, HEARD};
use wz_session_core::bounded::Static;

use super::*;

pub(super) type Store = GrowingGossipStore;

/// The dials under way, a row for each the session may have at once.
pub(super) type DialRows = BoundedVec<Dialling, { caps::MAX_FACES + 1 }, Static>;

/// The room a session's gossip owes in.
pub(super) type OwedSpace = GrownSpan;

/// The cells of the ring of the publications the session heard, taken once at the open.
pub(super) type HeardCells = alloc::vec::Vec<HeardCell>;

impl SessionGossip {
    /// The gossip of a session (`SessionGossip::over`) over a store that grows with its peers.
    pub(crate) fn of(zid: &[u8], whatami: WhatAmI, policy: Option<GossipPolicy>) -> Option<Self> {
        Self::over(
            zid,
            whatami,
            policy,
            GrowingGossipStore::new(),
            OwedSpace::default(),
            DialRows::new_static(),
            || alloc::vec![HeardCell::default(); HEARD],
        )
    }

    /// The gossip of a test's session.
    #[cfg(test)]
    pub(super) fn of_test(
        zid: &[u8],
        whatami: WhatAmI,
        policy: Option<GossipPolicy>,
    ) -> Option<Self> {
        Self::of(zid, whatami, policy)
    }
}
