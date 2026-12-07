// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's gossip held in the rows the session's open reserved (`wz_gossip_rows`):
//! `wz-router-core`'s [`GossipTable`] over the node and face rows the session's plan lent
//! ([`GossipRows`]), owing what it decides into a span of the same plan, which the session's turn
//! reads and carries out once the session's lock is let go of (`CoopEngine::carry_gossip`).
//! Nothing of it is taken of the heap once the session is open
//! (`docs/design/gossip-fixed-rows.md`, step 4): a list a face reads is walked where its frame
//! lies, and what the table owes is written into the span from its rows.

use core::fmt::Display;
use core::ptr::NonNull;

use wz_router_core::gossip::rows::{
    owed_span_bytes, FaceSlotOf, GossipCounts, GossipTable, HeldGossipStore, NodeSlot, NodeSlotOf,
    Owed, OwedRecords,
};
use wz_router_core::gossip::GossipPolicy;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::TableLender;
use wz_session_core::bounded::{BoundedVec, Static};

use super::*;
use crate::arena::GossipRowCounts;
use wz_session_core::caps;

/// The node rows of a session's gossip: the session's own and `MAX_GOSSIP_NODES` beside it.
pub(crate) const NODE_ROWS: usize = caps::MAX_GOSSIP_NODES + 1;
/// The locators a node row keeps.
pub(crate) const LOCATOR_ROWS: usize = caps::MAX_GOSSIP_LOCATORS;
/// The most face rows a session's gossip holds: the dial role's face and each one `MAX_FACES`
/// admits beside it.
pub(crate) const FACE_ROWS: usize = caps::MAX_FACES + 1;
/// The bytes of the span the gossip owes in, derived from its rows (`owed_span_bytes`).
pub(crate) const OWED_BYTES: usize = owed_span_bytes(NODE_ROWS, LOCATOR_ROWS);
/// A node row.
pub(crate) type NodeRowOf = NodeSlotOf<NODE_ROWS, LOCATOR_ROWS>;
/// A face row.
pub(crate) type FaceRowOf = FaceSlotOf<NODE_ROWS>;

type Nodes = BoundedVec<NodeRowOf, NODE_ROWS, crate::StatePolicy>;
type Faces = BoundedVec<FaceRowOf, FACE_ROWS, crate::StatePolicy>;
type OwedBytes = BoundedVec<u8, OWED_BYTES, crate::StatePolicy>;
type Store = HeldGossipStore<Nodes, Faces, NODE_ROWS, LOCATOR_ROWS>;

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
    /// The rows `counts` counts, lent by `lend` in the order the plan laid them out
    /// (`ArenaPlan::lay_out`).
    #[cfg(not(wz_on_use))]
    pub(crate) fn lent(lend: &mut TableLender<'_>, counts: GossipRowCounts) -> Self {
        Self {
            nodes: lend.table(counts.nodes),
            faces: lend.table(counts.faces),
            owed: lend.table(counts.owed_bytes),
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
struct OwedSpan {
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
unsafe impl Send for OwedSpan {}
// SAFETY: as `Send`: a shared span hands out no bytes, every access taking `&mut self`.
unsafe impl Sync for OwedSpan {}

impl OwedSpan {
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
}

/// The records a carrier reads ([`SessionGossip::begin_carry`]).
pub(super) struct Carried {
    at: NonNull<u8>,
    len: usize,
}

impl Carried {
    /// The records, read where the gossip wrote them.
    ///
    /// # Safety
    /// The span stands, and nothing writes the records, until the carrier ends its carry
    /// ([`SessionGossip::end_carry`]): the gossip writes only past them.
    pub(super) unsafe fn records(&self) -> OwedRecords<'_> {
        // SAFETY: the caller's: the first `len` bytes of the span, written by nothing meanwhile.
        OwedRecords::of(unsafe { core::slice::from_raw_parts(self.at.as_ptr(), self.len) })
    }
}

/// The gossip of one session where what the peers add is held to the build's rows: its table, the
/// span it owes in, and the nodes a dial of the session's gossip is under way to.
pub(crate) struct SessionGossip {
    table: GossipTable<Store>,
    owed: OwedSpan,
    /// The node each dial still under way reaches, with the face it was dialled as: a node the
    /// table names again while its face has not come up is not dialled a second time. A dial is a
    /// face, so the faces' rows hold every one.
    dialling: BoundedVec<(SessionZid, FaceId), FACE_ROWS, Static>,
}

impl SessionGossip {
    /// The gossip of a session with zid `zid` and role `whatami` under `policy`, as the ABI
    /// resolved it from its configuration, over `rows`, filled: `None` for a session that does
    /// not gossip (no policy), for a client, which is a leaf no node is introduced to (the ABIs
    /// resolve a client's policy to none, as zenoh's client runs no gossip), for a zid the table
    /// cannot hold, and for rows with none for the session's own node.
    pub(crate) fn of(
        zid: &[u8],
        whatami: WhatAmI,
        policy: Option<GossipPolicy>,
        rows: GossipRows,
    ) -> Option<Self> {
        if whatami == WhatAmI::Client {
            return None;
        }
        let GossipRows {
            nodes, faces, owed, ..
        } = rows;
        let table: GossipTable<Store> =
            GossipTable::with_policy(HeldGossipStore::new(nodes, faces), zid, whatami, policy?)?;
        Some(Self {
            table,
            owed: OwedSpan::over(owed),
            dialling: BoundedVec::new_static(),
        })
    }

    /// `f` handed the table and the span past the records a carrier reads: whether `f` owed
    /// anything.
    fn owe(&mut self, f: impl FnOnce(&mut GossipTable<Store>, &mut Owed<'_>)) -> bool {
        let start = self.owed.carried;
        // SAFETY: the bytes from `carried` to the span's end lie in the span and are reached by
        // nothing but this call: a carrier reads only the records before `carried`, and every
        // other access is made under the session's lock, which this call runs under.
        let rest = unsafe {
            core::slice::from_raw_parts_mut(self.owed.at.as_ptr().add(start), self.owed.len - start)
        };
        let mut owed = Owed::resume(rest, self.owed.used - start);
        f(&mut self.table, &mut owed);
        let used = start + owed.used();
        let grew = used > self.owed.used;
        self.owed.used = used;
        grew
    }

    /// The face `face` came up to the node `who` names, this session reachable at
    /// `locators`, its listeners as bound: whether the table owed anything to carry out.
    /// The locators are set at each face, so a port bound after the open rides the next list.
    pub(super) fn face_up<D: Display>(
        &mut self,
        face: FaceId,
        who: &GossipFace,
        locators: impl IntoIterator<Item = D>,
    ) -> bool {
        self.table.set_self_locators(locators);
        // The node the face reached is held now: a dial still under way to it is not waited on.
        if let Some(zid) = who.zid() {
            self.dialling.retain(|(dialled, _)| dialled != zid);
        }
        self.owe(|table, owed| table.face_up(face, who.seen(), owed))
    }

    /// The face `face` went down, and with it the node at its far end and a dial it was.
    pub(super) fn face_down(&mut self, face: FaceId) {
        self.table.face_down(face);
        self.dialling.retain(|(_, dialled)| *dialled != face);
    }

    /// `record`, a record the face `face` read, walked where it lies: whether the table owed
    /// anything to carry out. A record that is not a topology list, and one from a face the table
    /// holds no link for, is none of gossip's.
    pub(super) fn heard(&mut self, face: FaceId, record: &InPlaceRecord<'_, '_>) -> bool {
        let Some(oam) = record.oam() else {
            return false;
        };
        self.owe(|table, owed| table.inbound(face, oam, owed))
    }

    /// Whether anything the table owed is still to be carried out, past what a carrier reads.
    pub(super) fn owes(&self) -> bool {
        self.owed.used > self.owed.carried
    }

    /// The records owed so far, for the session's turn to carry out with the session's lock let
    /// go of: none while another carrier reads its own, or when nothing is owed. The table writes
    /// past them until the carrier ends its carry ([`Self::end_carry`]).
    pub(super) fn begin_carry(&mut self) -> Option<Carried> {
        if self.owed.carried != 0 || self.owed.used == 0 {
            return None;
        }
        self.owed.carried = self.owed.used;
        Some(Carried {
            at: self.owed.at,
            len: self.owed.used,
        })
    }

    /// The records a carrier read are carried out: those owed meanwhile move to the span's start.
    /// Whether any are owed.
    pub(super) fn end_carry(&mut self) -> bool {
        let carried = core::mem::take(&mut self.owed.carried);
        let rest = self.owed.used - carried;
        // SAFETY: both runs lie in the span, which nothing else reaches now: the carrier is done,
        // and this runs under the session's lock.
        unsafe {
            core::ptr::copy(
                self.owed.at.as_ptr().add(carried),
                self.owed.at.as_ptr(),
                rest,
            );
        }
        self.owed.used = rest;
        rest != 0
    }

    /// Whether the node `zid` is to be dialled now: not while a dial of this gossip to it is under
    /// way, a dial whose face `stands` still holds. A face that is no longer held ended its dial
    /// without coming up (a refused or unreachable endpoint), and the node may be dialled again.
    pub(super) fn wants_dial(&mut self, zid: &[u8], stands: impl Fn(FaceId) -> bool) -> bool {
        self.dialling.retain(|(_, face)| stands(*face));
        !self
            .dialling
            .iter()
            .any(|(dialled, _)| dialled.as_slice() == zid)
    }

    /// A dial to the node `zid` was begun as the face `face`. A dial is a face the session
    /// admits, so the rows hold every one under way.
    pub(super) fn dialled(&mut self, zid: &[u8], face: FaceId) {
        if let Ok(zid) = SessionZid::new(zid) {
            let _ = self.dialling.push((zid, face));
        }
    }

    /// The graph this session holds, as the text an admin space answers a `linkstate` query with.
    pub(crate) fn graph_text(&self) -> String {
        let mut text = String::new();
        self.table.write_graph(&mut text);
        text
    }

    /// What the table's bounds refused so far.
    pub(crate) fn counts(&self) -> GossipCounts {
        self.table.counts()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use alloc::string::ToString;
    use alloc::vec;
    use alloc::vec::Vec;
    #[cfg(not(wz_on_use))]
    use core::mem::MaybeUninit;
    use sce_forge_runtime::codec::SceCursor;
    use wz_codecs::linkstate_list::LinkstateListView;
    use wz_codecs::whatami::WhatAmIMatcher;
    use wz_router_core::gossip::rows::OwedRecord;

    const WIRE_PEER: u8 = 1;

    fn zid(n: u8) -> Vec<u8> {
        vec![n; 16]
    }

    fn peer(n: u8) -> GossipFace {
        GossipFace {
            zid: Some(SessionZid::new(&zid(n)).expect("a zid")),
            whatami_wire: Some(WIRE_PEER),
            remote_bound: None,
        }
    }

    fn shipped() -> Option<GossipPolicy> {
        Some(GossipPolicy::shipped(WhatAmI::Peer))
    }

    fn locators(n: u8) -> Vec<String> {
        vec![alloc::format!("tcp/10.0.0.{n}:7447")]
    }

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
    fn rows() -> GossipRows {
        let counts = GossipRowCounts {
            nodes: NODE_ROWS,
            faces: FACE_ROWS,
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

    fn gossip(n: u8, policy: Option<GossipPolicy>) -> SessionGossip {
        SessionGossip::of(&zid(n), WhatAmI::Peer, policy, rows()).expect("a peer")
    }

    /// What a carrier reads of `g`, each list with its face and each dial with its zid and
    /// locators, its carry ended.
    fn carry(g: &mut SessionGossip) -> (Vec<(u64, Vec<u8>)>, Vec<(Vec<u8>, Vec<String>)>) {
        let mut lists = Vec::new();
        let mut dials = Vec::new();
        if let Some(carried) = g.begin_carry() {
            // SAFETY: nothing writes the span until the carry ends below.
            for record in unsafe { carried.records() } {
                match record {
                    OwedRecord::List { face, list } => lists.push((face, list.to_vec())),
                    OwedRecord::Dial(dial) => dials.push((
                        dial.zid().to_vec(),
                        dial.locators().map(ToString::to_string).collect(),
                    )),
                }
            }
            let _ = g.end_carry();
        }
        (lists, dials)
    }

    /// `list` read on the face `face` of `g` where its bytes lie, as a record's OAM hands it.
    fn hear(g: &mut SessionGossip, face: u64, list: &[u8]) -> bool {
        let view = LinkstateListView::decode(&mut SceCursor::new(list)).expect("a list");
        g.owe(|table, owed| table.received(face, &view, owed))
    }

    /// Sessions' gossip and the faces between them, each list a face is owed carried to the other
    /// end as a session's turn carries it, until none owes anything.
    struct Mesh {
        nodes: Vec<(u8, SessionGossip)>,
        /// (node, face) -> the (node, face) at the other end.
        wires: BTreeMap<(usize, u64), (usize, u64)>,
        next_face: u64,
        /// What each node was named to dial, in the order it was named.
        dialled: Vec<(usize, Vec<u8>, Vec<String>)>,
    }

    impl Mesh {
        fn new() -> Self {
            Self {
                nodes: Vec::new(),
                wires: BTreeMap::new(),
                next_face: 0,
                dialled: Vec::new(),
            }
        }

        fn node(&mut self, n: u8, policy: Option<GossipPolicy>) -> usize {
            self.nodes.push((n, gossip(n, policy)));
            self.nodes.len() - 1
        }

        fn link(&mut self, a: usize, b: usize) {
            let (fa, fb) = (self.next_face, self.next_face + 1);
            self.next_face += 2;
            self.wires.insert((a, fa), (b, fb));
            self.wires.insert((b, fb), (a, fa));
            let (na, nb) = (self.nodes[a].0, self.nodes[b].0);
            let _ = self.nodes[a].1.face_up(fa, &peer(nb), locators(na));
            let _ = self.nodes[b].1.face_up(fb, &peer(na), locators(nb));
            self.settle();
        }

        fn settle(&mut self) {
            for _ in 0..100 {
                if !self.nodes.iter().any(|(_, g)| g.owes()) {
                    return;
                }
                let owed: Vec<_> = self.nodes.iter_mut().map(|(_, g)| carry(g)).collect();
                for (from, (lists, dials)) in owed.into_iter().enumerate() {
                    self.dialled.extend(
                        dials
                            .into_iter()
                            .map(|(zid, locators)| (from, zid, locators)),
                    );
                    for (face, list) in lists {
                        let Some(&(to, at)) = self.wires.get(&(from, face)) else {
                            continue;
                        };
                        let _ = hear(&mut self.nodes[to].1, at, &list);
                    }
                }
            }
            panic!("the mesh does not settle");
        }

        fn dials_of(&self, node: usize) -> Vec<(&[u8], &[String])> {
            self.dialled
                .iter()
                .filter(|(who, _, _)| *who == node)
                .map(|(_, zid, locators)| (zid.as_slice(), locators.as_slice()))
                .collect()
        }
    }

    /// A session gossips only with a policy, in a role other than a client's, under a zid the
    /// table holds and over rows that hold its own node. Turned red by an `of` that keeps a
    /// client's or a policy-less session's gossip, or one made over rows of no node.
    #[test]
    fn a_session_gossips_only_with_a_policy_as_a_peer_or_router() {
        let router = Some(GossipPolicy::shipped(WhatAmI::Router));
        let client = Some(GossipPolicy::shipped(WhatAmI::Client));
        assert!(SessionGossip::of(&zid(1), WhatAmI::Peer, shipped(), rows()).is_some());
        assert!(SessionGossip::of(&zid(1), WhatAmI::Router, router, rows()).is_some());
        assert!(
            SessionGossip::of(&zid(1), WhatAmI::Peer, None, rows()).is_none(),
            "no policy, no gossip"
        );
        assert!(
            SessionGossip::of(&zid(1), WhatAmI::Client, client, rows()).is_none(),
            "a client is a leaf"
        );
        assert!(
            SessionGossip::of(&[0; 16], WhatAmI::Peer, shipped(), rows()).is_none(),
            "a zid the table cannot hold"
        );
    }

    /// Rows are filled to every row they count, and rows that hold fewer than they count are
    /// memory the open could not be given. Turned red by a fill that stops short, or one that
    /// answers rows it did not hold.
    #[test]
    fn rows_are_filled_to_their_counts_or_refused() {
        let held = rows();
        assert_eq!(
            (held.nodes.len(), held.faces.len(), held.owed.len()),
            (NODE_ROWS, FACE_ROWS, OWED_BYTES)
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

    /// A face that comes up is owed its list, carried once: a second carrier finds nothing while
    /// the first reads, and once the carry ends nothing is owed. A face with no zid is held and
    /// told nothing. Turned red by an `end_carry` that leaves what was carried, or a
    /// `begin_carry` that hands the same records to two carriers.
    #[test]
    fn a_new_face_is_owed_its_list_once() {
        let mut hub = gossip(1, shipped());
        assert!(
            !hub.owes(),
            "CONTROL: nothing is owed before a face comes up"
        );
        let anonymous = GossipFace {
            zid: None,
            whatami_wire: Some(WIRE_PEER),
            remote_bound: None,
        };
        assert!(
            !hub.face_up(9, &anonymous, locators(1)),
            "a face with no zid is told nothing"
        );
        assert!(!hub.owes());

        assert!(hub.face_up(10, &peer(2), locators(1)));
        assert!(hub.owes());
        let carried = hub.begin_carry().expect("the list is owed");
        assert!(hub.begin_carry().is_none(), "one carrier at a time");
        // SAFETY: nothing writes the span until the carry ends below.
        let faces: Vec<u64> = unsafe { carried.records() }
            .map(|record| match record {
                OwedRecord::List { face, .. } => face,
                OwedRecord::Dial(_) => panic!("no node to dial"),
            })
            .collect();
        assert_eq!(faces, [10], "the new face alone is told");
        assert!(!hub.end_carry(), "nothing was owed meanwhile");
        assert!(!hub.owes(), "what was carried is carried out once");
        assert!(hub.begin_carry().is_none());
    }

    /// What the table owes while a carrier reads is written past the records it reads, which do
    /// not change, and is owed once the carry ends, alone. Turned red by an `owe` that writes over
    /// the carried records, or an `end_carry` that drops what was owed meanwhile.
    #[test]
    fn what_is_owed_while_a_carrier_reads_is_kept_past_its_records() {
        let mut hub = gossip(1, shipped());
        assert!(hub.face_up(10, &peer(2), locators(1)));
        let carried = hub.begin_carry().expect("the list is owed");
        // SAFETY: the table writes past the carried records only, which this reads.
        let before: Vec<u8> = unsafe { carried.records() }
            .flat_map(|record| match record {
                OwedRecord::List { list, .. } => list.to_vec(),
                OwedRecord::Dial(_) => Vec::new(),
            })
            .collect();
        assert!(
            hub.face_up(11, &peer(3), locators(1)),
            "the second face is owed"
        );
        assert!(hub.owes(), "past what the carrier reads");
        // SAFETY: as above.
        let after: Vec<u8> = unsafe { carried.records() }
            .flat_map(|record| match record {
                OwedRecord::List { list, .. } => list.to_vec(),
                OwedRecord::Dial(_) => Vec::new(),
            })
            .collect();
        assert_eq!(after, before, "the carried records are left alone");
        assert!(hub.end_carry(), "what was owed meanwhile is owed still");
        let (lists, _) = carry(&mut hub);
        assert_eq!(
            lists.iter().map(|(face, _)| *face).collect::<Vec<_>>(),
            [11],
            "the second face's list alone, moved to the span's start"
        );
    }

    /// Two sessions that each hold a face to a third are named to each other by it, each at the
    /// locators the other set as its face came up. Turned red by a `face_up` that sets no
    /// locators, or a carry that loses a record.
    #[test]
    fn a_hub_names_the_two_sessions_that_hold_a_face_to_it() {
        let mut mesh = Mesh::new();
        let hub = mesh.node(1, shipped());
        let b = mesh.node(2, shipped());
        let c = mesh.node(3, shipped());
        mesh.link(b, hub);
        mesh.link(c, hub);
        let named = |node, other: u8| {
            mesh.dials_of(node)
                .iter()
                .any(|(dialled, at)| *dialled == zid(other).as_slice() && *at == locators(other))
        };
        assert!(named(b, 3), "B dials C where C is: {:?}", mesh.dials_of(b));
        assert!(named(c, 2), "C dials B where B is: {:?}", mesh.dials_of(c));
        assert!(mesh.dials_of(hub).is_empty(), "the hub holds both already");
    }

    /// A policy whose autoconnect names nobody names no node to dial, while the other end, under
    /// the shipped policy, is still named the first. Turned red by gossip that dials past its
    /// policy.
    #[test]
    fn a_policy_that_autoconnects_to_nobody_names_no_node() {
        let mut policy = GossipPolicy::shipped(WhatAmI::Peer);
        policy.autoconnect = WhatAmIMatcher::empty();
        let mut mesh = Mesh::new();
        let hub = mesh.node(1, shipped());
        let b = mesh.node(2, Some(policy));
        let c = mesh.node(3, shipped());
        mesh.link(b, hub);
        mesh.link(c, hub);
        assert!(mesh.dials_of(b).is_empty(), "{:?}", mesh.dials_of(b));
        assert!(
            mesh.dials_of(c)
                .iter()
                .any(|(dialled, _)| *dialled == zid(2).as_slice()),
            "CONTROL: the shipped policy dials"
        );
    }

    /// A node a dial is under way to is not dialled again while that dial's face stands; once the
    /// face is no longer held, or went down, or a face came up to the node, it may be. Turned red
    /// by a `wants_dial` that keeps an entry whose face is gone, or one that never refuses.
    #[test]
    fn a_node_is_dialled_once_while_its_dial_stands() {
        let mut g = gossip(1, shipped());
        assert!(
            g.wants_dial(&zid(5), |_| true),
            "CONTROL: nothing under way"
        );
        g.dialled(&zid(5), 40);
        assert!(!g.wants_dial(&zid(5), |face| face == 40), "the dial stands");
        assert!(g.wants_dial(&zid(6), |face| face == 40), "another node");
        assert!(g.wants_dial(&zid(5), |_| false), "the dial's face is gone");

        g.dialled(&zid(5), 41);
        g.face_down(41);
        assert!(g.wants_dial(&zid(5), |_| true), "the dial's face went down");

        g.dialled(&zid(5), 42);
        let _ = g.face_up(43, &peer(5), locators(1));
        assert!(
            g.wants_dial(&zid(5), |_| true),
            "the node came up on another face"
        );
    }

    /// The face that went down is forgotten: the graph holds the session's own node alone again.
    /// Turned red by a `face_down` that does not tell the table.
    #[test]
    fn a_face_that_went_down_is_forgotten() {
        let mut g = gossip(1, shipped());
        let _ = g.face_up(10, &peer(2), locators(1));
        assert_eq!(
            g.graph_text().matches("label").count(),
            2,
            "CONTROL: two nodes"
        );
        g.face_down(10);
        let without = g.graph_text();
        assert_eq!(without.matches("label").count(), 1, "{without}");
    }
}
