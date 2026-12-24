// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's gossip held in the rows the session's open reserved (`wz_gossip_rows`): the
//! table over the node and face rows the session's plan lent ([`GossipRows`]), owing what it
//! decides into a span of the same plan, which the session's turn reads and carries out once the
//! session's lock is let go of (`Session::carry_gossip`).
//! Nothing of it is taken of the heap once the session is open
//! (`docs/design/gossip-fixed-rows.md`, step 4): a list a face reads is walked where its frame
//! lies, and what the table owes is written into the span from its rows.

use core::ptr::NonNull;

use wz_router_core::gossip::rows::{
    owed_span_bytes, FaceSlotOf, HeldGossipStore, NodeSlot, NodeSlotOf, OwedRecords,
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

/// The span a session's gossip owes in: its records from the first byte to `used`, those before
/// `carried` read by the session's turn with the session's lock let go of, those after written by
/// the table under it. The span's table is reached only through `at` once it is made, so the read
/// and the writes reach two runs of bytes apart.
pub(super) struct OwedSpace {
    /// The span's table, held for the session's life.
    _bytes: OwedBytes,
    at: NonNull<u8>,
    len: usize,
    used: usize,
    /// Where the records a carrier reads end; zero while none does.
    carried: usize,
}

// SAFETY: the span owns its bytes through its table, which nothing else reaches; the records a
// carrier reads on another thread are written by nothing until it ends its carry, and every other
// access is made under the session's lock (`SessionGossip::begin_carry`).
unsafe impl Send for OwedSpace {}
// SAFETY: as `Send`: a shared span hands out no bytes, every access taking `&mut self`.
unsafe impl Sync for OwedSpace {}

impl OwedSpace {
    /// The span over `bytes`, owing nothing.
    fn over(mut bytes: OwedBytes) -> Self {
        let len = bytes.len();
        let at = NonNull::from(&mut *bytes).cast::<u8>();
        Self {
            _bytes: bytes,
            at,
            len,
            used: 0,
            carried: 0,
        }
    }

    /// `f` handed the span past the records a carrier reads: whether `f` owed anything.
    pub(super) fn owe(&mut self, f: impl FnOnce(&mut Owed<'_>)) -> bool {
        let start = self.carried;
        // SAFETY: the bytes from `carried` to the span's end lie in the span and are reached by
        // nothing but this call: a carrier reads only the records before `carried`, and every
        // other access is made under the session's lock, which this call runs under.
        let rest = unsafe {
            core::slice::from_raw_parts_mut(
                self.at.as_ptr().add(start),
                self.len.saturating_sub(start),
            )
        };
        let mut owed = Owed::resume(rest, self.used.saturating_sub(start));
        f(&mut owed);
        let used = start.saturating_add(owed.used());
        let grew = used > self.used;
        self.used = used;
        grew
    }

    /// Whether anything is owed past what a carrier reads.
    pub(super) fn owes(&self) -> bool {
        self.used > self.carried
    }

    /// Whether a carrier reads records it has not carried out yet.
    #[cfg(feature = "open-plan")]
    pub(super) fn carries(&self) -> bool {
        self.carried != 0
    }

    /// The records owed so far, for a carrier: none while another reads its own, or when nothing
    /// is owed. The table owes past them until the carrier ends its carry.
    pub(super) fn begin_carry(&mut self) -> Option<Carried> {
        if self.carried != 0 || self.used == 0 {
            return None;
        }
        self.carried = self.used;
        Some(Carried {
            at: self.at,
            len: self.used,
        })
    }

    /// The records a carrier read are carried out: those owed meanwhile move to the span's start.
    /// Whether any are owed.
    pub(super) fn end_carry(&mut self) -> bool {
        let carried = core::mem::take(&mut self.carried);
        let rest = self.used.saturating_sub(carried);
        // SAFETY: both runs lie in the span, which nothing else reaches now: the carrier is done,
        // and this runs under the session's lock.
        unsafe {
            core::ptr::copy(self.at.as_ptr().add(carried), self.at.as_ptr(), rest);
        }
        self.used = rest;
        rest != 0
    }
}

/// The records a carrier reads ([`SessionGossip::begin_carry`]).
pub(crate) struct Carried {
    at: NonNull<u8>,
    len: usize,
}

impl Carried {
    /// The records, read where the gossip wrote them.
    ///
    /// # Safety
    /// The span stands, and nothing writes the records, until the carrier ends its carry
    /// ([`SessionGossip::end_carry`]): the gossip writes only past them.
    pub(crate) unsafe fn records(&self) -> OwedRecords<'_> {
        // SAFETY: the caller's: the first `len` bytes of the span, written by nothing meanwhile.
        OwedRecords::of(unsafe { core::slice::from_raw_parts(self.at.as_ptr(), self.len) })
    }
}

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
