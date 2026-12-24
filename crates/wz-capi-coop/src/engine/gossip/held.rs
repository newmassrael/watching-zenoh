// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's gossip held in the rows the session's open reserved (`wz_gossip_rows`): the
//! table over the node and face rows the session's plan lent ([`GossipRows`]), the nodes it names
//! to dial owed in a span of the same plan until the session's turn dials them
//! (`Session::carry_gossip`), and each list written in the room after them as it is sent.
//! Nothing of it is taken of the heap once the session is open
//! (`docs/design/gossip-fixed-rows.md`, step 4): a list a face reads is walked where its frame
//! lies, and what the table owes is written into the span from its rows.

use wz_router_core::gossip::rows::{
    owed_span_bytes, FaceSlotOf, HeldGossipStore, NodeSlot, NodeSlotOf, OwedSpan,
};
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::{At, Laid};

use super::*;
use crate::arena::GossipRowCounts;

/// The node rows of a session's gossip: the session's own and `MAX_GOSSIP_NODES` beside it.
pub(crate) const NODE_ROWS: usize = caps::MAX_GOSSIP_NODES + 1;
/// The locators a node row keeps.
pub(crate) const LOCATOR_ROWS: usize = caps::MAX_GOSSIP_LOCATORS;
/// The bytes of the span the gossip owes in, derived from its rows (`owed_span_bytes`).
pub(crate) const OWED_BYTES: usize = owed_span_bytes(NODE_ROWS, LOCATOR_ROWS);
/// A node row.
pub(crate) type NodeRowOf = NodeSlotOf<NODE_ROWS, LOCATOR_ROWS>;
/// A face row.
pub(crate) type FaceRowOf = FaceSlotOf<NODE_ROWS>;

type Nodes = BoundedVec<NodeRowOf, NODE_ROWS, crate::StatePolicy>;
/// The face rows: the dial role's face and each one `MAX_FACES` admits beside it.
type Faces = BoundedVec<FaceRowOf, { caps::MAX_FACES + 1 }, crate::StatePolicy>;
type OwedBytes = BoundedVec<u8, OWED_BYTES, crate::StatePolicy>;
pub(super) type Store = HeldGossipStore<Nodes, Faces, NODE_ROWS, LOCATOR_ROWS>;

/// The rows of a session's gossip as the open is given them: its node rows, its face rows and the
/// span it owes in, lent by the session's plan, or counted where the tables take their memory on
/// use, none holding a row until they are filled ([`Self::filled`]).
pub(crate) struct GossipRows {
    nodes: Nodes,
    faces: Faces,
    owed: OwedBytes,
    counts: GossipRowCounts,
}

impl GossipRows {
    /// The rows `counts` counts, made in `laid` from `at` as the plan laid them out
    /// (`ArenaPlan::lay_out`): the node rows, the face rows after them, then the span it owes in.
    #[cfg(not(wz_on_use))]
    pub(crate) fn laid(laid: &Laid, at: At, counts: GossipRowCounts) -> Self {
        let faces_at = at.past_rows(counts.nodes, core::mem::size_of::<NodeRowOf>());
        let owed_at = faces_at.past_rows(counts.faces, core::mem::size_of::<FaceRowOf>());
        Self {
            nodes: laid.table(at, counts.nodes),
            faces: laid.table(faces_at, counts.faces),
            owed: laid.table(owed_at, counts.owed_bytes),
            counts,
        }
    }

    /// The rows `counts` counts, each table taking its memory of the allocator as it is filled.
    #[cfg(wz_on_use)]
    pub(crate) fn counted(counts: GossipRowCounts) -> Self {
        Self {
            nodes: BoundedVec::counted(counts.nodes),
            faces: BoundedVec::counted(counts.faces),
            owed: BoundedVec::counted(counts.owed_bytes),
            counts,
        }
    }

    /// Every row filled, a node row and a face row holding nothing and the span zero, as the table
    /// made over them reads its rows: refused as memory the open could not be given where a table
    /// holds fewer than it counts (where the tables take their memory on use, the allocator
    /// refused them).
    pub(crate) fn filled(mut self) -> Result<Self, ArenaRefused> {
        while self.nodes.push_with(|| NodeSlot::Fresh) {}
        while self.faces.push_with(|| None) {}
        while self.owed.push_with(|| 0) {}
        let counts = self.counts;
        if self.nodes.len() == counts.nodes
            && self.faces.len() == counts.faces
            && self.owed.len() == counts.owed_bytes
        {
            return Ok(self);
        }
        let bytes = (counts
            .nodes
            .saturating_mul(core::mem::size_of::<NodeRowOf>()))
        .saturating_add(
            counts
                .faces
                .saturating_mul(core::mem::size_of::<FaceRowOf>()),
        )
        .saturating_add(counts.owed_bytes);
        Err(ArenaRefused::NoMemory { bytes })
    }
}

/// The span a session's gossip owes in, over the bytes the session's plan lent.
pub(super) type OwedSpace = OwedSpan<OwedBytes>;

impl SessionGossip {
    /// The gossip of a session (`SessionGossip::over`) over `rows`, filled: `None` besides for rows
    /// with none for the session's own node.
    pub(crate) fn of(
        zid: &[u8],
        whatami: WhatAmI,
        policy: Option<GossipPolicy>,
        rows: GossipRows,
    ) -> Option<Self> {
        let GossipRows {
            nodes, faces, owed, ..
        } = rows;
        Self::over(
            zid,
            whatami,
            policy,
            HeldGossipStore::new(nodes, faces),
            OwedSpace::over(owed),
        )
    }

    /// The gossip of a test's session over rows at the build's bounds.
    #[cfg(test)]
    pub(super) fn of_test(
        zid: &[u8],
        whatami: WhatAmI,
        policy: Option<GossipPolicy>,
    ) -> Option<Self> {
        Self::of(zid, whatami, policy, tests::rows())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(wz_on_use))]
    use alloc::vec::Vec;
    #[cfg(not(wz_on_use))]
    use core::mem::MaybeUninit;
    #[cfg(not(wz_on_use))]
    use core::ptr::NonNull;

    /// `N` rows of `T` that stand for the test's life, a table over them as the plan lends one.
    #[cfg(not(wz_on_use))]
    fn leaked<T, const N: usize>() -> BoundedVec<T, N, crate::StatePolicy> {
        let places: Vec<MaybeUninit<T>> = (0..N).map(|_| MaybeUninit::uninit()).collect();
        let at = NonNull::from(places.leak()).cast::<[MaybeUninit<T>; N]>();
        // SAFETY: `N` places of `T`, aligned for it, leaked so they stand for the test's life and
        // reached by the table alone.
        unsafe { BoundedVec::placed_over(at, N) }
    }

    /// The rows a session's open is given at the build's bounds, filled.
    pub(super) fn rows() -> GossipRows {
        let counts = GossipRowCounts {
            nodes: NODE_ROWS,
            faces: caps::MAX_FACES + 1,
            owed_bytes: OWED_BYTES,
        };
        #[cfg(not(wz_on_use))]
        let rows = GossipRows {
            nodes: leaked(),
            faces: leaked(),
            owed: leaked(),
            counts,
        };
        #[cfg(wz_on_use)]
        let rows = GossipRows::counted(counts);
        rows.filled().expect("the rows are held")
    }

    /// Rows are filled to every row they count, and rows that hold fewer than they count are
    /// memory the open could not be given. Turned red by a fill that stops short, or one that
    /// answers rows it did not hold.
    #[test]
    fn rows_are_filled_to_their_counts_or_refused() {
        let held = rows();
        assert_eq!(
            (held.nodes.len(), held.faces.len(), held.owed.len()),
            (NODE_ROWS, caps::MAX_FACES + 1, OWED_BYTES)
        );
        let short = GossipRows {
            counts: GossipRowCounts {
                nodes: NODE_ROWS + 1,
                ..held.counts
            },
            ..held
        };
        assert!(matches!(
            short.filled(),
            Err(ArenaRefused::NoMemory { bytes }) if bytes > OWED_BYTES
        ));
    }
}
