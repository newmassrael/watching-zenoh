// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's gossip where the build grows with its peers (not `wz_gossip_rows`): the table over
//! a store that grows with the nodes and faces the peers add, the nodes it names to dial owed in
//! bytes that grow to hold every one until the session's turn dials them (`Session::carry_gossip`),
//! and each list written after them as it is sent. Nothing it owes is left unsent for want of room.

use alloc::vec::Vec;

use wz_router_core::gossip::rows::{GrowingGossipStore, Owed, OwedDials};

use super::*;

pub(super) type Store = GrowingGossipStore;

/// The bytes a session's gossip owes in: the dials it named, and room made after them for each list
/// as it is written to be sent.
pub(super) struct OwedSpace {
    bytes: Vec<u8>,
}

impl OwedSpace {
    /// Nothing owed.
    fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    /// `f` handed the bytes, after the dials owed.
    pub(super) fn with<R>(&mut self, f: impl FnOnce(&mut Owed<'_>) -> R) -> R {
        f(&mut Owed::growing(&mut self.bytes))
    }

    /// Whether any dial is owed.
    pub(super) fn owes(&self) -> bool {
        !self.bytes.is_empty()
    }

    /// The dials owed.
    pub(super) fn dials(&self) -> OwedDials<'_> {
        OwedDials::of(&self.bytes)
    }

    /// No dial is owed any longer, and the bytes go back.
    pub(super) fn clear(&mut self) {
        self.bytes = Vec::new();
    }
}

impl SessionGossip {
    /// The gossip of a session (`SessionGossip::over`) over a store that grows with its peers.
    pub(crate) fn of(zid: &[u8], whatami: WhatAmI, policy: Option<GossipPolicy>) -> Option<Self> {
        Self::over(
            zid,
            whatami,
            policy,
            GrowingGossipStore::new(),
            OwedSpace::new(),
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
