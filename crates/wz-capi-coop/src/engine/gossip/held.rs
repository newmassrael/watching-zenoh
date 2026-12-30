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
use wz_router_core::heard_again::{HeardCell, HEARD};
use wz_session_core::bounded::{At, Laid, UnmadeTable};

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
/// The dials under way, whose rows the open leaves as they are lent.
pub(crate) type DialRows = BoundedVec<Dialling, { caps::MAX_FACES + 1 }, crate::StatePolicy>;
/// The bytes of a dial's row.
pub(crate) const DIAL_BYTES: usize = core::mem::size_of::<Dialling>();
/// Those rows, no table made over them.
type UnmadeDials = UnmadeTable<Dialling, { caps::MAX_FACES + 1 }>;
/// The cells of the ring of the publications the session heard.
pub(super) type HeardCells = BoundedVec<HeardCell, HEARD, crate::StatePolicy>;
pub(super) type Store = HeldGossipStore<Nodes, Faces, NODE_ROWS, LOCATOR_ROWS>;

/// The rows of a session's gossip as the open is given them: its node rows, its face rows, the cells
/// of the ring of the publications it heard, the span it owes in and its dials', lent by the session's plan, or
/// counted where the tables take their memory on use, none holding a row until they are filled
/// ([`Self::filled`]).
pub(crate) struct GossipRows {
    nodes: Nodes,
    faces: Faces,
    heard: HeardCells,
    owed: OwedBytes,
    dials: UnmadeDials,
    counts: GossipRowCounts,
}

impl GossipRows {
    /// The rows `counts` counts, made in `laid` from `at` as the plan laid them out
    /// (`ArenaPlan::lay_out`): the node rows, the face rows after them, the ring's cells, the
    /// span it owes in, then the dials'.
    pub(crate) fn laid(laid: &Laid, at: At, counts: GossipRowCounts) -> Self {
        let faces_at = at.past_rows(counts.nodes, core::mem::size_of::<NodeRowOf>());
        let heard_at = faces_at.past_rows(counts.faces, core::mem::size_of::<FaceRowOf>());
        let owed_at = heard_at.past_rows(HEARD, core::mem::size_of::<HeardCell>());
        let dials_at = owed_at.past_rows(counts.owed_bytes, 1);
        Self {
            nodes: laid.table(at, counts.nodes),
            faces: laid.table(faces_at, counts.faces),
            heard: laid.table(heard_at, HEARD),
            owed: laid.table(owed_at, counts.owed_bytes),
            dials: laid.unmade(dials_at, DialRows::ROWS),
            counts,
        }
    }

    /// Every row filled, a node row, a face row and a cell holding nothing and the span zero, as the table
    /// made over them reads its rows; the dials' are the table's to fill, a row for each dial. The plan laid out the rows it counts, so the tables take them
    /// all.
    pub(crate) fn filled(mut self) -> Self {
        while self.nodes.push_with(|| NodeSlot::Fresh) {}
        while self.faces.push_with(|| None) {}
        while self.heard.push_with(HeardCell::default) {}
        while self.owed.push_with(|| 0) {}
        debug_assert!(
            self.nodes.len() == self.counts.nodes
                && self.faces.len() == self.counts.faces
                && self.heard.len() == HEARD
                && self.owed.len() == self.counts.owed_bytes,
            "the plan laid out every row it counts"
        );
        self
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
            nodes,
            faces,
            heard,
            owed,
            dials,
            ..
        } = rows;
        Self::over(
            zid,
            whatami,
            policy,
            HeldGossipStore::new(nodes, faces),
            OwedSpace::over(owed),
            dials.table(),
            || heard,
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
    use alloc::vec::Vec;
    use core::mem::MaybeUninit;
    use core::ptr::NonNull;
    use wz_session_core::bounded::{Arena, TableLender};

    /// `N` rows of `T` that stand for the test's life, a table over them as the plan lends one.
    fn leaked<T, const N: usize>() -> BoundedVec<T, N, crate::StatePolicy> {
        let places: Vec<MaybeUninit<T>> = (0..N).map(|_| MaybeUninit::uninit()).collect();
        let at = NonNull::from(places.leak()).cast::<[MaybeUninit<T>; N]>();
        // SAFETY: `N` places of `T`, aligned for it, leaked so they stand for the test's life and
        // reached by the table alone.
        unsafe { BoundedVec::placed_over(at, N) }
    }

    /// The rows of a table of `N` rows of `T` that stand for the test's life, as the plan lends them.
    fn unmade<T, const N: usize>() -> UnmadeTable<T, N> {
        let bytes = Arena::table_bytes::<T>(N).expect("within the address space");
        let base = NonNull::from(alloc::vec![0_u128; bytes.div_ceil(16)].leak()).cast::<u8>();
        // SAFETY: the words are on an arena's alignment, leaked so they stand for the test's life
        // and reached by the table alone.
        let mut arena = unsafe { Arena::over(base, bytes) };
        let mut lend = TableLender::new(&mut arena);
        let rows = lend.unmade(N);
        assert_eq!(lend.finish(), Ok(()), "CONTROL: the rows fit their span");
        rows
    }

    /// The rows a session's open is given at the build's bounds, filled.
    pub(super) fn rows() -> GossipRows {
        let counts = GossipRowCounts {
            nodes: NODE_ROWS,
            faces: caps::MAX_FACES + 1,
            owed_bytes: OWED_BYTES,
        };
        let rows = GossipRows {
            nodes: leaked(),
            faces: leaked(),
            heard: leaked(),
            owed: leaked(),
            dials: unmade(),
            counts,
        };
        rows.filled()
    }

    /// Rows are filled to every row they count. Turned red by a fill that stops short.
    #[test]
    fn rows_are_filled_to_their_counts() {
        let held = rows();
        assert_eq!(
            (
                held.nodes.len(),
                held.faces.len(),
                held.heard.len(),
                held.owed.len()
            ),
            (NODE_ROWS, caps::MAX_FACES + 1, HEARD, OWED_BYTES)
        );
    }
}
