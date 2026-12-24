// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's gossip where the build grows with its peers (not `wz_gossip_rows`): the table over
//! a store that grows with the nodes and faces the peers add, owing what it decides into bytes
//! that grow to hold every record, which the session's turn takes whole and carries out once the
//! session's lock is let go of (`Session::carry_gossip`). Nothing it owes is left unsent for
//! want of room.

use alloc::vec::Vec;

use wz_router_core::gossip::rows::{GrowingGossipStore, OwedRecords};

use super::*;

pub(super) type Store = GrowingGossipStore;

/// The bytes a session's gossip owes in, and whether a carrier holds the records owed before.
pub(super) struct OwedSpace {
    bytes: Vec<u8>,
    carrying: bool,
}

impl OwedSpace {
    /// Nothing owed, and no carrier.
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            carrying: false,
        }
    }

    /// `f` handed the bytes, after the records owed: whether `f` owed anything.
    pub(super) fn owe(&mut self, f: impl FnOnce(&mut Owed<'_>)) -> bool {
        let before = self.bytes.len();
        f(&mut Owed::growing(&mut self.bytes));
        self.bytes.len() > before
    }

    /// Whether anything is owed that no carrier holds.
    pub(super) fn owes(&self) -> bool {
        !self.bytes.is_empty()
    }

    /// Whether a carrier holds records it has not carried out yet.
    #[cfg(feature = "open-plan")]
    pub(super) fn carries(&self) -> bool {
        self.carrying
    }

    /// The records owed so far, handed to a carrier whole: none while another carrier holds its
    /// own, or when nothing is owed. What is owed meanwhile is owed after them.
    pub(super) fn begin_carry(&mut self) -> Option<Carried> {
        if self.carrying || self.bytes.is_empty() {
            return None;
        }
        self.carrying = true;
        Some(Carried {
            bytes: core::mem::take(&mut self.bytes),
        })
    }

    /// The records a carrier held are carried out: whether any were owed meanwhile.
    pub(super) fn end_carry(&mut self) -> bool {
        self.carrying = false;
        !self.bytes.is_empty()
    }
}

/// The records a carrier holds ([`SessionGossip::begin_carry`]).
pub(crate) struct Carried {
    bytes: Vec<u8>,
}

impl Carried {
    /// The records, in the order they were owed.
    pub(crate) fn records(&self) -> OwedRecords<'_> {
        OwedRecords::of(&self.bytes)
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
