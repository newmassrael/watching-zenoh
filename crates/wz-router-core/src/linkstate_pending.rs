// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Pending-query return table (P4 routing, query-routing atom 3) — what lets a routed Query's
//! `Response` / `ResponseFinal` route BACK to the querier across the mesh.
//!
//! The wz analogue of zenoh's per-`FaceState` `pending_queries:
//! HashMap<RequestId, (Arc<Query>, CancellationToken)>` where `Query { src_face,
//! src_qid }` (`net/routing/dispatcher/face.rs:76` + `queries.rs:50-53`). When a
//! relay forwards a Query out a face it ALLOCATES a fresh local query id on THAT
//! face ([`allocate`](PendingQueries::allocate), bumping a per-face `next_qid`,
//! zenoh `insert_pending_query`) and keeps the BRANCH: the out face and that id name the query it
//! is of. A `Response` arriving on that face carrying that qid is then routed back: the relay
//! rewrites the response's `request_id` to the rid the query came in under and forwards it
//! to the face it came in on — the reverse of the forward hop, reconstructed
//! hop-by-hop from this table (NOT from the topology tree; the forward path is
//! the spanning tree, the return path is this pending state).
//!
//! ## Two tables of rows
//!
//! A query is a row, what is owed to its asker and how many still hold it, and a branch is a row
//! that names its query by the place of that row and is found by its out face and qid. Both lie in
//! rows named by place, so a query and its branches take no block of their own, and the rows of the
//! most asked at once serve every query after.
//!
//! ## One closing final
//!
//! One logical Query may fan to SEVERAL queryables (`QueryTarget::All` /
//! `AllComplete`, or BestMatching's fall-back-to-All): each outbound branch gets
//! its OWN per-face qid + row, but the querier must receive exactly ONE
//! closing `ResponseFinal` — after the LAST branch finalizes, else the fastest
//! branch's final would terminate the querier's `get()` while the other branches'
//! replies are still in flight. zenoh expresses this with ONE `Arc<Query>` cloned
//! into every branch's pending entry (`compute_final_route`,
//! `dispatcher/queries.rs:221/236`) and an `Arc::into_inner` gate in
//! `finalize_pending_query` (`queries.rs:667-681`): only the branch whose removal
//! drops the LAST strong reference propagates the upstream final. Here the query's row counts its
//! holders: one for the routing call that forwards the Query, from [`open`](PendingQueries::open)
//! to [`release`](PendingQueries::release), and one for each branch, from
//! [`allocate`](PendingQueries::allocate) to the branch's end. Whoever takes the count to zero is
//! the last and owes the querier the closing final. The routing call has to be one of them: a
//! link answers within microseconds, so a final can arrive while the call is still sending, and it
//! must be absorbed then, and the call told so when it lets go.
//! [`take`](PendingQueries::take) /
//! [`expired`](PendingQueries::expired) report `last == true` only when ending
//! that branch took the count to zero, and
//! [`remove_face`](PendingQueries::remove_face) returns the queries a face-down
//! DRAINED (zenoh `finalize_pending_queries`) so the caller can synthesize their
//! closing finals. The caller forwards every `Response` unconditionally and the
//! `ResponseFinal` only on `last`.
//!
//! ## The most branches
//!
//! A table that is told a number ([`limit_to`](PendingQueries::limit_to)) holds no more branches than
//! that. A query says when it opens how many it may take, and is refused then, before any of it is
//! sent, where that many are not free: a query sent to half of its queryables would answer its
//! asker with half of the replies and a final that says they are all. Upstream holds as many as its
//! memory does, and so does a table told no number.
//!
//! Why remap the qid per hop (not carry the querier's rid verbatim): the qid is
//! LOCAL to a (relay, face) pair. Two queriers can pick the same rid; without a
//! per-face-unique local qid their pending entries would collide on a shared
//! relay face and a Response could route to the wrong querier. zenoh remaps at
//! every hop for exactly this reason; wz mirrors it.
//!
//! Lifecycle: [`allocate`](PendingQueries::allocate) on forward (the Query out a
//! face) -> [`peek`](PendingQueries::peek) on
//! each `Response` (the branch stays alive for further replies) ->
//! [`take`](PendingQueries::take) on the `ResponseFinal` (which closes the BRANCH;
//! the QUERY closes when the last branch does). Two GC paths
//! reclaim a branch whose `ResponseFinal` never arrives:
//! [`remove_face`](PendingQueries::remove_face) drops a departed face's branches
//! whole (the forwarder's `deregister`), and
//! [`expired`](PendingQueries::expired) sweeps the branches of the queries past their `deadline`
//! (the forwarder's `tick`, the wz form of zenoh's per-query `QueryCleanup` timeout,
//! `dispatcher/queries.rs:271-349`) so a queryable that crashes without a final
//! on a STILL-UP face cannot leak the branch forever.

use alloc::vec::Vec;
use core::cell::Cell;

use wz_session_core::wire_id::{RequestId, RequestIdBits};

use crate::face::FaceId;
use crate::hash::LocalKeyMap;
use crate::rows::{Chained, Chains, Place, Rows};
use crate::tick::Tick;

/// The key a Request arrived under by an id of the dictionary every node shares: the id, the rest
/// of the key after it, its `M` bit, and the key it named whole. A reply on that key names it by
/// the same id and rest with the `M` bit turned, as a session's reply does
/// (`wz_session_core::shared_key_ids::reply_key`).
#[cfg(feature = "shared-key-ids")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedKey {
    /// The dictionary's id the Request named.
    pub id: wz_session_core::wire_id::ExprId,
    /// The rest of the key after the id, as the Request carried it.
    pub suffix: Option<alloc::string::String>,
    /// The Request's `M` bit: set when the id is in the querier's space.
    pub sender_mapping: bool,
    /// The key the Request named, whole.
    pub key: alloc::string::String,
}

/// R2906 — where, and as what, anything owed to a query's asker goes back: the
/// querier's face, the rid IT minted, and the QoS its Request arrived with.
/// Upstream's `Query { src_face, src_qid, src_qos }`
/// (`zenoh/src/net/routing/dispatcher/queries.rs` @ `pub(crate) struct Query {`)
/// read whole.
///
/// It is ONE type because the table has four exits — a relayed `Response`
/// ([`peek`](PendingQueries::peek)), a relayed `ResponseFinal`
/// ([`take`](PendingQueries::take)), the face-down drain and the timeout sweep —
/// and upstream answers all four from the same `Query`. R2595 threaded the QoS
/// out of the last two as a tuple element and left the first two returning
/// `(face, rid)`, so the relays could not stamp the querier's QoS even though
/// the query held it. An exit that returns this cannot drop one of the three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryReturn {
    /// The face the Query arrived on — where every reply routes back.
    pub face: FaceId,
    /// The querier's own rid, stamped on every reply in place of the branch qid.
    pub rid: wz_session_core::wire_id::RequestId,
    /// The QoS the querier's Request arrived with: upstream's `Query::src_qos`,
    /// stamped on every reply, final and timeout Err.
    pub qos: wz_session_core::sample::QosLevel,
}

/// A pending branch that has passed its deadline, returned by
/// [`expired`](PendingQueries::expired) so the forwarder can synthesize the
/// querier-ward timeout messages (zenoh `QueryCleanup::run`): the `Err` reply per
/// reaped branch, and — when `last` — the closing `ResponseFinal` that closes the
/// whole query. The branch is already removed from the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpiredQuery {
    /// The out face the timed-out branch had been forwarded on (its local key).
    pub out_face: FaceId,
    /// The local qid that timed out on `out_face`.
    pub qid: wz_session_core::wire_id::RequestId,
    /// Where the timeout messages go and as what: the querier's face, rid and
    /// QoS (R2595 carried the QoS; R2906 made it the shared [`QueryReturn`]).
    pub to: QueryReturn,
    /// Whether this branch was the LAST of its query (the last-out gate) —
    /// only then does the caller send the closing `ResponseFinal`; the `Err`
    /// reply goes per branch (zenoh runs one `QueryCleanup` per branch, each
    /// sending an Err, while `finalize_pending_query` gates the final last-out).
    pub last: bool,
}

/// A query the routing call holds: made by [`PendingQueries::open`], named to
/// [`PendingQueries::allocate`] for each branch, and given back to
/// [`PendingQueries::release`] once every branch is sent, which the type lets happen once.
#[derive(Debug)]
#[must_use = "a query is held until it is released"]
pub struct OpenQuery {
    row: Place,
    /// Whether a branch of it was not sent for want of an id ([`PendingQueries::allocate`]).
    lacked_id: Cell<bool>,
}

impl OpenQuery {
    /// Whether a face it goes out by was not sent it, each id of the face's link being out: its
    /// asker is owed the reason before its end, which alone it would read as every answer there is.
    pub fn lacked_id(&self) -> bool {
        self.lacked_id.get()
    }
}

/// One query: what is owed to its asker, and who still holds it. The wz analogue of zenoh's
/// `Query { src_face, src_qid, src_qos }` (`dispatcher/queries.rs:50`).
#[derive(Debug, Clone)]
struct PendingQueryRow {
    to: QueryReturn,
    /// When its branches are abandoned if no `ResponseFinal` has arrived: the time the Query was
    /// routed and its timeout (zenoh `QueryCleanup`'s `tokio::time::sleep(timeout)`), as a tick
    /// of the caller's clock. One for the query, as upstream arms each branch with the one timeout
    /// the Query carries.
    deadline: Tick,
    /// Live holders: the routing call, until it lets go, and each branch not yet ended.
    live: u32,
    /// The branches the routing call may still take of the room it asked for.
    room: usize,
    /// The key the querier's Request named by an id of the dictionary every node shares, when a
    /// reply on that key is to name it as the Request did (`shared-key-ids`). A fact of the
    /// query, held as long as the row, so it ends with the query and needs no table of its own.
    #[cfg(feature = "shared-key-ids")]
    asked: Option<AskedKey>,
}

/// One branch: the query it is of, by the place of that row, and the face and the local qid it
/// went out by, which name it.
#[derive(Debug, Clone)]
struct BranchRow {
    query: Place,
    out_face: FaceId,
    qid: RequestId,
    next: Option<Place>,
}

/// The hash of the branch `qid` on `out_face`. This node makes both, the qids of a face one after
/// another, so consecutive ones fall in chains of their own and no remote chooses where.
fn branch_hash(out_face: FaceId, qid: RequestId) -> u32 {
    qid.wrapping_add((out_face.0 as u32).wrapping_mul(0x9E37_79B1))
}

impl Chained for BranchRow {
    fn hash(&self) -> u32 {
        branch_hash(self.out_face, self.qid)
    }

    fn next(&self) -> Option<Place> {
        self.next
    }

    fn set_next(&mut self, next: Option<Place>) {
        self.next = next;
    }
}

/// The pending-query return table. See the module documentation.
#[derive(Debug)]
pub struct PendingQueries {
    queries: Rows<PendingQueryRow>,
    branches: Rows<BranchRow>,
    /// The branches by out face and qid.
    by_name: Chains,
    /// The local query id each out face was given last (zenoh's per-face `next_qid`,
    /// `dispatcher/face.rs:75`). A FACE-LIFETIME field: it lives from the face's first
    /// [`allocate`](Self::allocate) until [`remove_face`](Self::remove_face), and not merely until
    /// its branches drain, so a stale in-flight reply (from a queryable still answering a timed-out
    /// query, say) can never alias the NEXT query's qid and misroute into, or prematurely close,
    /// that query. The first is `1`.
    ///
    /// Keyed by the node's faces: no remote chooses a key, so the map hashes by the fixed hasher.
    last_qid: LocalKeyMap<FaceId, RequestId>,
    /// The most branches held at once.
    most: usize,
    /// The branches the open queries may still take, a sum of their `room`.
    asked_for: usize,
}

impl Default for PendingQueries {
    fn default() -> Self {
        Self::new()
    }
}

impl PendingQueries {
    /// An empty table that holds as many branches as it is given.
    pub fn new() -> Self {
        Self {
            queries: Rows::new(),
            branches: Rows::new(),
            by_name: Chains::new(),
            last_qid: LocalKeyMap::default(),
            most: usize::MAX,
            asked_for: 0,
        }
    }

    /// Hold no more than `most` branches from here on.
    pub fn limit_to(&mut self, most: usize) {
        self.most = most;
    }

    /// The branches neither held nor asked for by an open query.
    fn free(&self) -> usize {
        self.most
            .saturating_sub(self.branches.len())
            .saturating_sub(self.asked_for)
    }

    /// Open a Query whose replies go back as `to` says, whose branches are abandoned at `deadline`
    /// and which goes out by at most `branches` of them. The routing call holds it until it
    /// releases it. `None`, and nothing kept, where that many branches are not free.
    pub fn open(&mut self, to: QueryReturn, deadline: Tick, branches: usize) -> Option<OpenQuery> {
        if branches > self.free() {
            return None;
        }
        self.asked_for += branches;
        let row = self.queries.insert(PendingQueryRow {
            to,
            deadline,
            live: 1,
            room: branches,
            #[cfg(feature = "shared-key-ids")]
            asked: None,
        });
        Some(OpenQuery {
            row,
            lacked_id: Cell::new(false),
        })
    }

    /// Keep that `query` named its key as `asked` says, which its replies on that key mirror
    /// (`shared-key-ids`).
    #[cfg(feature = "shared-key-ids")]
    pub fn keep_asked(&mut self, query: &OpenQuery, asked: AskedKey) {
        self.queries.at_mut(query.row).asked = Some(asked);
    }

    /// The routing call has sent the branches of `query`: take its hold away, and give back the
    /// room it asked for and did not use. `true` when
    /// that was the last holder, that is when every branch had already ended (or
    /// none was sent), and then the caller sends the closing final; `false` when a
    /// branch is still live, and the last of them to end will say it was the last.
    #[must_use = "the routing call owes the querier the closing final when this is true"]
    pub fn release(&mut self, query: OpenQuery) -> bool {
        let row = self.queries.at_mut(query.row);
        self.asked_for -= core::mem::take(&mut row.room);
        self.holder_ended(query.row)
    }

    /// A holder of the query at `place` (a branch, or the routing call) is done: whether it was the
    /// last, and then the row is gone.
    fn holder_ended(&mut self, place: Place) -> bool {
        let row = self.queries.at_mut(place);
        row.live -= 1;
        let last = row.live == 0;
        if last {
            self.queries.take(place);
        }
        last
    }

    /// Allocate a fresh local query id on `out_face` for one BRANCH of `query` being forwarded
    /// there. Returns the new qid to stamp on the outbound Request. Mirrors zenoh
    /// `insert_pending_query`'s `next_qid.wrapping_add(1)` +
    /// `pending_queries.insert(qid, (query.clone(), ..))`. `None`, and no branch, for one past what
    /// the query asked for where no other is free: two faces up at once to one node, which the
    /// route names once.
    ///
    /// The id is of the size `bits` the face's link agreed on, and none a branch out on that face
    /// still carries: upstream's counts past the size
    /// (`zenoh/src/net/routing/dispatcher/queries.rs` @
    /// `outface_mut.next_qid = outface_mut.next_qid.wrapping_add(1);`). `None` too once a branch
    /// carries each of them, which `query` keeps ([`OpenQuery::lacked_id`]).
    pub fn allocate(
        &mut self,
        out_face: FaceId,
        query: &OpenQuery,
        bits: RequestIdBits,
    ) -> Option<RequestId> {
        let Some(qid) = self.free_qid(out_face, bits) else {
            query.lacked_id.set(true);
            return None;
        };
        let spare = self.free() > 0;
        let row = self.queries.at_mut(query.row);
        if row.room > 0 {
            row.room -= 1;
            self.asked_for -= 1;
        } else if !spare {
            return None;
        }
        row.live += 1;
        self.last_qid.insert(out_face, qid);
        let place = self.branches.insert(BranchRow {
            query: query.row,
            out_face,
            qid,
            next: None,
        });
        self.by_name.enter(&mut self.branches, place);
        Some(qid)
    }

    /// The id after the last one given on `out_face`, of those of `bits` no branch there carries.
    fn free_qid(&self, out_face: FaceId, bits: RequestIdBits) -> Option<RequestId> {
        let mut qid = self.last_qid.get(&out_face).copied().unwrap_or(0);
        // One more than the branches held is past every id they carry, and the 0 stepped over.
        (0..self.branches.len().saturating_add(2)).find_map(|_| {
            qid = qid.wrapping_add(1) & bits.highest();
            (qid != 0 && self.branch(out_face, qid).is_none()).then_some(qid)
        })
    }

    /// Hold a query `out_faces` were sent before this table was made, each under the number `to`
    /// knows it by, as one whose routing call has sent its branches: the next query sent on each of
    /// them is numbered after it. Held whatever room is left: it is out already. Nothing for a query
    /// no face owes.
    pub fn take_over(&mut self, to: QueryReturn, deadline: Tick, out_faces: &[FaceId]) {
        if out_faces.is_empty() {
            return;
        }
        let query = self.queries.insert(PendingQueryRow {
            to,
            deadline,
            live: u32::try_from(out_faces.len()).unwrap_or(u32::MAX),
            room: 0,
            #[cfg(feature = "shared-key-ids")]
            asked: None,
        });
        for &out_face in out_faces {
            let last = self.last_qid.entry(out_face).or_default();
            *last = (*last).max(to.rid);
            let place = self.branches.insert(BranchRow {
                query,
                out_face,
                qid: to.rid,
                next: None,
            });
            self.by_name.enter(&mut self.branches, place);
        }
    }

    /// The branch `qid` on `out_face`, and its place.
    fn branch(&self, out_face: FaceId, qid: RequestId) -> Option<(Place, &BranchRow)> {
        self.by_name
            .find(&self.branches, branch_hash(out_face, qid), |row| {
                row.out_face == out_face && row.qid == qid
            })
    }

    /// Look up the return target for a `Response` carrying `qid` on `out_face`,
    /// WITHOUT removing it — a query may yield several `Response`s before its
    /// `ResponseFinal`, so the branch stays alive (zenoh `route_send_response`
    /// reads `pending_queries.get`, it does not remove). `None` for an unknown
    /// qid (no such pending query — already finalized, timed out, or never sent).
    pub fn peek(&self, out_face: FaceId, qid: RequestId) -> Option<QueryReturn> {
        let (_, branch) = self.branch(out_face, qid)?;
        Some(self.queries[branch.query].to)
    }

    /// The key the Query a `Response` carrying `qid` on `out_face` answers named by an id of the
    /// dictionary (`shared-key-ids`), read as [`peek`](Self::peek) reads its return target.
    /// `None` for an unknown qid, or a Query that named its key otherwise.
    #[cfg(feature = "shared-key-ids")]
    pub fn asked(&self, out_face: FaceId, qid: RequestId) -> Option<&AskedKey> {
        let (_, branch) = self.branch(out_face, qid)?;
        self.queries[branch.query].asked.as_ref()
    }

    /// Take (remove) the branch a `ResponseFinal` carrying `qid` on
    /// `out_face` closes (zenoh
    /// `route_send_response_final` removes the pending entry). Returns the
    /// query's [`QueryReturn`] and `last`: `last` is `true` IFF ending this branch
    /// left the query no holder (zenoh's `Arc::into_inner` gate in
    /// `finalize_pending_query`, counted here, see the module docs), and only
    /// then must the caller forward the closing `ResponseFinal` upstream; a
    /// non-last final is ABSORBED (the querier still awaits the other branches,
    /// or the routing call, which will say so when it releases the query). The face's
    /// qids go on from where they were, so a later query on
    /// this face can never reuse a qid a stale in-flight reply still carries.
    /// `None` for an unknown qid (already closed / never sent).
    pub fn take(&mut self, out_face: FaceId, qid: RequestId) -> Option<(QueryReturn, bool)> {
        let (place, _) = self.branch(out_face, qid)?;
        let (_, to, last) = self.end_branch(place);
        Some((to, last))
    }

    /// End the branch at `place`: the branch, what is owed to its asker, and whether it was the
    /// last holder of its query.
    fn end_branch(&mut self, place: Place) -> (BranchRow, QueryReturn, bool) {
        self.by_name.unlink(&mut self.branches, place);
        let branch = self.branches.take(place);
        let to = self.queries[branch.query].to;
        let last = self.holder_ended(branch.query);
        (branch, to, last)
    }

    /// The places of the branches `ended` answers for, in the order of the places.
    fn branches_where(&self, ended: impl Fn(&BranchRow) -> bool) -> Vec<Place> {
        self.branches
            .iter()
            .filter(|(_, branch)| ended(branch))
            .map(|(place, _)| place)
            .collect()
    }

    /// End the branches of the query the asker on `asker` named `rid` that went out by the faces
    /// `unsent` names: what is owed to that asker where they were the last holders of the query.
    pub fn take_unsent(
        &mut self,
        asker: FaceId,
        rid: RequestId,
        unsent: impl Fn(FaceId) -> bool,
    ) -> Option<QueryReturn> {
        let mut over = None;
        for place in self.branches_where(|branch| {
            let to = &self.queries[branch.query].to;
            to.face == asker && to.rid == rid && unsent(branch.out_face)
        }) {
            let (_, to, last) = self.end_branch(place);
            over = last.then_some(to).or(over);
        }
        over
    }

    /// Drop ALL pending branches on a departed `face`, returning the queries this
    /// DRAINED — the [`QueryReturn`] of each whose LAST live
    /// branch died with this face, so the forwarder's `deregister` can synthesize
    /// the closing `ResponseFinal` that terminates the querier (zenoh
    /// `finalize_pending_queries` on face teardown drains the face's
    /// `pending_queries` through the same `finalize_pending_query` last-out gate,
    /// final only — no Err). A query with surviving branches on OTHER faces is NOT
    /// drained (those branches still answer). Branches on OTHER faces that pointed
    /// back to this one as their inbound target are left to self-heal — a reply
    /// toward the dead face simply drops at send — and to the timeout
    /// [`expired`](Self::expired).
    pub fn remove_face(&mut self, face: &FaceId) -> Vec<QueryReturn> {
        if self.last_qid.remove(face).is_none() {
            return Vec::new();
        }
        let mut drained = Vec::new();
        for place in self.branches_where(|branch| branch.out_face == *face) {
            let (_, to, last) = self.end_branch(place);
            if last {
                drained.push(to);
            }
        }
        drained
    }

    /// Reap every pending branch whose query's `deadline` is at or before `now`, removing
    /// it and returning the [`ExpiredQuery`] descriptors so the caller can route
    /// the timeout messages back to each querier (the `Err` per branch, the
    /// closing `ResponseFinal` only for a `last` branch). The forwarder's `tick`
    /// drives this on its coalescing cadence — the wz form of zenoh's per-query
    /// `QueryCleanup` timer (`dispatcher/queries.rs`): where zenoh arms one
    /// `tokio::time::sleep(timeout)` task per branch, wz sweeps the whole table
    /// each tick, so a branch is reaped within one tick window of its deadline
    /// rather than exactly at it (a coarser but allocation-free GC). A face's
    /// qids go on past the sweep, as past a [`take`](Self::take). The branches of one query
    /// expire in the same sweep, and exactly ONE of them reports `last`.
    pub fn expired(&mut self, now: Tick) -> Vec<ExpiredQuery> {
        self.branches_where(|branch| self.queries[branch.query].deadline <= now)
            .into_iter()
            .map(|place| {
                let (branch, to, last) = self.end_branch(place);
                ExpiredQuery {
                    out_face: branch.out_face,
                    qid: branch.qid,
                    to,
                    last,
                }
            })
            .collect()
    }

    /// Total live pending branches across every face — the work witness a test
    /// (or the [`expired`](Self::expired) timeout sweep) reads.
    pub fn len(&self) -> usize {
        self.branches.len()
    }

    /// Whether the table holds no pending branches. (A drained face's
    /// last qid may still be kept — it is face-lifetime and
    /// does not count as pending work.)
    pub fn is_empty(&self) -> bool {
        self.branches.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(n: u64) -> FaceId {
        FaceId(n)
    }

    /// A far-future deadline for tests that exercise the non-timeout lifecycle —
    /// every branch stays live across the test.
    fn never(base: Tick) -> Tick {
        after(base, 3_600_000)
    }

    /// `base` moved on by `by` ticks.
    fn after(base: Tick, by: u64) -> Tick {
        Tick(base.0 + by)
    }

    /// Where the replies of a query of the DEFAULT QoS go. These
    /// tests are about the last-out accounting, not about what the query asked
    /// for, so they name the QoS once here;
    /// `a_query_carries_its_qos_out_through_every_exit` is the case that varies it.
    fn to(face: FaceId, rid: RequestId) -> QueryReturn {
        QueryReturn {
            face,
            rid,
            qos: wz_session_core::sample::QosLevel::DEFAULT,
        }
    }

    /// A query of `branches` branches at most, still held by the routing call.
    fn open(
        pq: &mut PendingQueries,
        to: QueryReturn,
        deadline: Tick,
        branches: usize,
    ) -> OpenQuery {
        pq.open(to, deadline, branches).expect("room")
    }

    /// A query whose routing call sent it out by each of `outs` and let go of it: the qid of
    /// each branch. `the_routing_call_*` are the cases that keep the hold.
    fn sent(
        pq: &mut PendingQueries,
        to: QueryReturn,
        deadline: Tick,
        outs: &[FaceId],
    ) -> Vec<RequestId> {
        let query = open(pq, to, deadline, outs.len());
        let qids = outs
            .iter()
            .map(|out| {
                pq.allocate(*out, &query, RequestIdBits::Wide)
                    .expect("room")
            })
            .collect();
        assert!(!pq.release(query), "its branches are live");
        qids
    }

    /// [`sent`] by one face.
    fn sent_one(
        pq: &mut PendingQueries,
        to: QueryReturn,
        deadline: Tick,
        out: FaceId,
    ) -> RequestId {
        sent(pq, to, deadline, &[out])[0]
    }

    #[test]
    fn allocate_hands_out_monotonic_per_face_qids_from_one() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        // First allocation on a face is qid 1 (pre-increment leaves 0 unused).
        assert_eq!(sent_one(&mut pq, to(face(0), 100), t, face(10)), 1);
        assert_eq!(sent_one(&mut pq, to(face(0), 101), t, face(10)), 2);
        // A DIFFERENT out face has its own independent counter.
        assert_eq!(sent_one(&mut pq, to(face(0), 200), t, face(11)), 1);
        assert_eq!(pq.len(), 3);
    }

    /// A face whose link agreed on eight-bit request ids is sent none past them: an id comes round
    /// again after every other, past those a branch still carries, and a branch is refused once each
    /// is carried, taking none of its query's room. CONTROL: a face that agreed on 32 bits is
    /// numbered past 255. Turned red by a count that is not cut, or cut onto a waiting branch's.
    #[test]
    fn a_face_is_sent_no_request_id_past_the_size_its_link_agreed_on() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let many = pq.open(to(face(3), 1), t, 600).expect("room");
        let eight = |pq: &mut PendingQueries| pq.allocate(face(10), &many, RequestIdBits::Eight);
        for qid in 1..=255 {
            assert_eq!(eight(&mut pq), Some(qid));
        }
        assert_eq!(eight(&mut pq), None, "a branch carries each");
        let (wide, room) = (face(11), 600 - 255);
        for qid in 1..=room {
            let given = pq.allocate(wide, &many, RequestIdBits::Wide);
            assert_eq!(given, Some(qid), "CONTROL: the refusal took no room");
        }
        for qid in [7, 9] {
            assert!(pq.take(face(10), qid).is_some());
        }
        let more = pq.open(to(face(3), 2), t, 2).expect("room");
        let again = [(); 2].map(|()| pq.allocate(face(10), &more, RequestIdBits::Eight));
        assert_eq!(again, [Some(7), Some(9)]);
        assert!(!pq.release(more));
        assert!(!pq.release(many));
    }

    #[test]
    fn peek_returns_the_mapping_without_removing() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let qid = sent_one(&mut pq, to(face(3), 99), t, face(10));
        // Peek twice: the branch survives (a query may yield several Responses).
        assert_eq!(pq.peek(face(10), qid), Some(to(face(3), 99)));
        assert_eq!(pq.peek(face(10), qid), Some(to(face(3), 99)));
        assert_eq!(pq.len(), 1, "peek does not consume");
        // A qid on the wrong face, or an unknown qid, has no mapping.
        assert_eq!(pq.peek(face(11), qid), None);
        assert_eq!(pq.peek(face(10), 999), None);
    }

    #[test]
    fn take_removes_the_mapping_and_the_face_allocator_survives() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        // Two INDEPENDENT single-branch queries on one out face.
        let q1 = sent_one(&mut pq, to(face(3), 99), t, face(10));
        let q2 = sent_one(&mut pq, to(face(4), 77), t, face(10));
        // Take q1: returns its mapping (last — a single-branch query), leaves q2.
        assert_eq!(pq.take(face(10), q1), Some((to(face(3), 99), true)));
        assert_eq!(pq.peek(face(10), q1), None, "a taken branch is gone");
        assert_eq!(pq.peek(face(10), q2), Some(to(face(4), 77)), "q2 survives");
        // A second take of the same qid is a no-op.
        assert_eq!(pq.take(face(10), q1), None);
        // Taking the last branch drains the face's branches...
        assert_eq!(pq.take(face(10), q2), Some((to(face(4), 77), true)));
        assert!(pq.is_empty(), "no pending branches remain");
        assert!(pq.queries.is_empty(), "nor a query without one");
        // ...but the face's qid ALLOCATOR survives the drain (face-lifetime,
        // zenoh next_qid): the next query continues the sequence.
        assert_eq!(
            sent_one(&mut pq, to(face(3), 55), t, face(10)),
            3,
            "the allocator did not reset to 1 on the drain"
        );
    }

    #[test]
    fn qids_stay_monotonic_across_a_timeout_drain() {
        // The stale-reply aliasing regression: a query whose branch is REAPED (its
        // queryable may still be answering!) drains the face — the next query on
        // that face must get a FRESH qid, never the reaped one, else the old
        // queryable's late Response/Final would misroute into (and could
        // prematurely close) the new query.
        let mut pq = PendingQueries::new();
        let base = Tick(1_000);
        let q1 = sent_one(&mut pq, to(face(3), 99), base, face(10));
        assert_eq!(q1, 1);
        let reaped = pq.expired(base); // deadline <= now: reaped, face drained
        assert_eq!(reaped.len(), 1);
        let q2 = sent_one(&mut pq, to(face(3), 100), never(base), face(10));
        assert_ne!(q2, q1, "a reaped qid is never reused for the next query");
        assert_eq!(q2, 2, "the allocator continued monotonically");
    }

    #[test]
    fn a_query_reports_last_only_on_the_final_branch() {
        // The last-out final gate (zenoh Arc::into_inner): a Query fanned to TWO
        // out faces closes only when BOTH branches finalize — the first take is
        // NOT last (the final is absorbed), the second IS (the final propagates).
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let qids = sent(&mut pq, to(face(3), 99), t, &[face(10), face(11)]);
        assert_eq!(
            pq.take(face(10), qids[0]),
            Some((to(face(3), 99), false)),
            "first branch's final is absorbed (the other branch is still live)"
        );
        assert_eq!(
            pq.take(face(11), qids[1]),
            Some((to(face(3), 99), true)),
            "the LAST branch's final closes the query"
        );
        assert!(pq.is_empty());
    }

    #[test]
    fn a_query_the_routing_call_still_holds_is_not_ended_by_its_last_branch() {
        // The order that left a get waiting out its timeout: the link answers
        // while the routing call is still sending, so the branch's final comes
        // BEFORE the call has let go of the query. The final is absorbed, as the
        // call may still send a branch, and the call, which finds no branch
        // left, is the one that owes the querier the closing final.
        let mut pq = PendingQueries::new();
        let query = open(&mut pq, to(face(3), 99), never(Tick(0)), 1);
        let qid = pq
            .allocate(face(10), &query, RequestIdBits::Wide)
            .expect("room");
        assert_eq!(
            pq.take(face(10), qid),
            Some((to(face(3), 99), false)),
            "the final is absorbed while the routing call holds the query"
        );
        assert!(pq.release(query), "the call finds every branch ended");
    }

    #[test]
    fn a_query_with_no_branch_is_over_when_the_call_lets_go() {
        let mut pq = PendingQueries::new();
        let query = open(&mut pq, to(face(3), 99), never(Tick(0)), 0);
        assert!(pq.release(query));
        assert!(pq.queries.is_empty());
    }

    #[test]
    fn exactly_one_holder_of_a_query_is_the_last_in_every_order() {
        // A routing call and two branches end in each of the six orders: the
        // querier is owed one closing final, so one of the three says it is the
        // last, whichever it is. Every holder ends through `&mut self`, so the
        // orders of the threads that end them are these.
        #[derive(Clone, Copy, PartialEq)]
        enum End {
            Call,
            Branch(usize),
        }
        use End::{Branch, Call};
        let orders = [
            [Call, Branch(0), Branch(1)],
            [Call, Branch(1), Branch(0)],
            [Branch(0), Call, Branch(1)],
            [Branch(1), Call, Branch(0)],
            [Branch(0), Branch(1), Call],
            [Branch(1), Branch(0), Call],
        ];
        for order in orders {
            let mut pq = PendingQueries::new();
            let query = open(&mut pq, to(face(3), 99), never(Tick(0)), 2);
            let qids = [10, 11].map(|out| {
                pq.allocate(face(out), &query, RequestIdBits::Wide)
                    .expect("room")
            });
            let mut held = Some(query);
            let lasts: Vec<bool> = order
                .iter()
                .map(|end| match end {
                    Call => pq.release(held.take().expect("released once")),
                    Branch(i) => {
                        let out = face(10 + *i as u64);
                        pq.take(out, qids[*i]).expect("live").1
                    }
                })
                .collect();
            assert_eq!(lasts, [false, false, true], "the third to end closes it");
            assert!(pq.is_empty() && pq.queries.is_empty());
        }
    }

    #[test]
    fn remove_face_drops_every_pending_on_that_face_only() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        sent_one(&mut pq, to(face(3), 1), t, face(10));
        sent_one(&mut pq, to(face(3), 2), t, face(10));
        sent_one(&mut pq, to(face(4), 1), t, face(11));
        let mut drained = pq.remove_face(&face(10));
        assert_eq!(pq.peek(face(10), 1), None, "face 10's branches dropped");
        assert_eq!(pq.peek(face(10), 2), None);
        assert_eq!(
            pq.peek(face(11), 1),
            Some(to(face(4), 1)),
            "face 11 untouched"
        );
        // Both dropped branches were their query's only one -> both drained (their
        // queriers are owed a closing final).
        // Sorted by the pair that identifies a drained query; `QosLevel` carries
        // no ordering of its own (a raw QoS byte does not sort meaningfully —
        // the priority field runs the other way).
        drained.sort_by_key(|r| (r.face, r.rid));
        assert_eq!(drained, vec![to(face(3), 1), to(face(3), 2)]);
        // Removing an absent face is a no-op.
        assert!(pq.remove_face(&face(99)).is_empty());
        assert_eq!(pq.len(), 1);
    }

    #[test]
    fn remove_face_drains_only_queries_whose_last_branch_died() {
        // A query spanning faces 10 and 11: face 10's departure leaves the branch
        // on face 11 answering (NOT drained); face 11's later departure drains
        // it (the querier is owed the closing final exactly once).
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        sent(&mut pq, to(face(3), 99), t, &[face(10), face(11)]);
        assert!(
            pq.remove_face(&face(10)).is_empty(),
            "the query survives on face 11 -> not drained"
        );
        assert_eq!(
            pq.remove_face(&face(11)),
            vec![to(face(3), 99)],
            "the last branch's face-down drains the query"
        );
        assert!(pq.is_empty());
    }

    /// The branches of one asker's query that went out by the faces named end, and the query with the
    /// last of them alone. Turned red by a branch of another query on those faces, under the same id
    /// of another asker's too, ended with them.
    #[test]
    fn take_unsent_ends_the_named_branches_of_one_query_alone() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        sent(&mut pq, to(face(3), 99), t, &[face(10), face(11), face(12)]);
        sent_one(&mut pq, to(face(3), 98), t, face(10));
        sent_one(&mut pq, to(face(4), 99), t, face(10));
        let refused = |out: FaceId| out == face(10) || out == face(11);
        assert_eq!(pq.take_unsent(face(3), 99, refused), None, "12 answers yet");
        assert_eq!(pq.len(), 3, "12's, and the two other queries'");
        assert_eq!(pq.take_unsent(face(3), 99, refused), None, "ended already");
        assert_eq!(
            pq.take_unsent(face(3), 99, |out| out == face(12)),
            Some(to(face(3), 99)),
            "the last to go ends the query"
        );
        assert_eq!(pq.len(), 2);
    }

    #[test]
    fn expired_reaps_only_branches_past_the_deadline() {
        let mut pq = PendingQueries::new();
        let base = Tick(1_000);
        let soon = after(base, 10);
        let late = after(base, 60000);
        // Two independent single-branch queries on the same face with DIFFERENT
        // deadlines, one on another face.
        let q_soon = sent_one(&mut pq, to(face(3), 99), soon, face(10));
        let q_late = sent_one(&mut pq, to(face(4), 88), late, face(10));
        let q_other = sent_one(&mut pq, to(face(5), 77), soon, face(11));
        assert_eq!(pq.len(), 3);

        // A sweep BEFORE any deadline reaps nothing.
        assert!(pq.expired(base).is_empty(), "nothing past its deadline yet");
        assert_eq!(pq.len(), 3);

        // A sweep AFTER `soon` (but before `late`) reaps the two soon branches,
        // keeping the late one.
        let mut reaped = pq.expired(after(base, 20));
        reaped.sort_by_key(|e| (e.out_face.0, e.qid));
        assert_eq!(
            reaped,
            vec![
                ExpiredQuery {
                    out_face: face(10),
                    qid: q_soon,
                    to: to(face(3), 99),
                    last: true, // its query's only branch
                },
                ExpiredQuery {
                    out_face: face(11),
                    qid: q_other,
                    to: to(face(5), 77),
                    last: true,
                },
            ],
        );
        assert_eq!(pq.peek(face(10), q_soon), None, "soon branch reaped");
        assert_eq!(
            pq.peek(face(10), q_late),
            Some(to(face(4), 88)),
            "late branch survives"
        );
        assert_eq!(pq.peek(face(11), q_other), None, "other-face soon reaped");
        assert_eq!(pq.len(), 1);

        // A deadline exactly at `now` counts as expired (`<=`).
        let reaped = pq.expired(late);
        assert_eq!(
            reaped.len(),
            1,
            "the late branch reaps at its exact deadline"
        );
        assert!(pq.is_empty(), "the table drains to empty");
    }

    #[test]
    fn expired_marks_exactly_one_branch_of_a_query_last() {
        // Two branches of ONE query expiring in the SAME sweep: the querier is owed
        // one Err per branch but exactly ONE closing final — precisely one of the
        // reaped descriptors reports `last`.
        let mut pq = PendingQueries::new();
        let base = Tick(1_000);
        let soon = after(base, 10);
        sent(&mut pq, to(face(3), 99), soon, &[face(10), face(11)]);
        let reaped = pq.expired(after(base, 20));
        assert_eq!(reaped.len(), 2, "both branches reaped");
        assert_eq!(
            reaped.iter().filter(|e| e.last).count(),
            1,
            "exactly one branch closes the query"
        );
        assert!(pq.is_empty());
    }

    /// R2595 / R2906 — the query's QoS goes out through ALL FOUR
    /// exits: the relayed Response (`peek`), the relayed final (`take`), the
    /// timeout sweep and the face-down drain. Upstream answers every one of them
    /// from `Query::src_qos`. R2595 wrote this test over the last two only, and
    /// the first two were exactly the ones that did not carry it.
    ///
    /// A NON-DEFAULT QoS, deliberately: at DEFAULT this test would pass against
    /// an exit that invented the value.
    #[test]
    fn a_query_carries_its_qos_out_through_every_exit() {
        use wz_session_core::qos::{CongestionControl, Priority};
        use wz_session_core::sample::QosLevel;
        let asked = QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, true);
        assert_ne!(asked, QosLevel::DEFAULT);
        let owed = |face: FaceId, rid: RequestId| QueryReturn {
            face,
            rid,
            qos: asked,
        };
        let mut pq = PendingQueries::new();
        let base = Tick(1_000);
        let soon = after(base, 10);

        // Exits 1 and 2 — the relayed Response, then the relayed final.
        let qid = sent_one(&mut pq, owed(face(2), 55), never(base), face(12));
        assert_eq!(
            pq.peek(face(12), qid),
            Some(owed(face(2), 55)),
            "a relayed Response is owed the query's QoS"
        );
        assert_eq!(
            pq.take(face(12), qid),
            Some((owed(face(2), 55), true)),
            "a relayed final is owed the query's QoS"
        );

        // Exit 3 — the timeout sweep.
        sent_one(&mut pq, owed(face(3), 99), soon, face(10));
        let reaped = pq.expired(after(base, 20));
        assert_eq!(reaped.len(), 1);
        assert_eq!(
            reaped[0].to,
            owed(face(3), 99),
            "the sweep carries the query's QoS"
        );

        // Exit 4 — the face-down drain.
        sent_one(&mut pq, owed(face(4), 77), never(base), face(11));
        assert_eq!(
            pq.remove_face(&face(11)),
            vec![owed(face(4), 77)],
            "the drain carries the query's QoS"
        );
    }

    /// A query that asks for more branches than are free is refused whole and keeps nothing; one
    /// that asks for what is free opens. What a routing call asked for and did not send by is free
    /// again once it lets go, and a branch's row once the branch ends. Turned red by a table that
    /// counts the branches held and not those asked for, or a release that keeps its room.
    #[test]
    fn a_query_whose_branches_are_not_free_is_refused_before_it_is_sent() {
        let mut pq = PendingQueries::new();
        pq.limit_to(4);
        let t = never(Tick(0));
        let first = open(&mut pq, to(face(3), 1), t, 3);
        assert!(pq.open(to(face(3), 2), t, 2).is_none(), "one is free");
        assert_eq!(
            (pq.len(), pq.queries.len()),
            (0, 1),
            "nothing of it is kept"
        );
        let second = open(&mut pq, to(face(3), 2), t, 1);
        assert!(pq.open(to(face(3), 3), t, 1).is_none(), "none is free");
        let none = open(&mut pq, to(face(3), 4), t, 0);
        assert!(pq.release(none), "one that goes nowhere needs none");

        let qid = pq
            .allocate(face(10), &first, RequestIdBits::Wide)
            .expect("asked for");
        assert!(!pq.release(first), "a branch is live");
        assert!(pq.release(second));
        let third = open(&mut pq, to(face(3), 5), t, 3);
        assert!(
            pq.open(to(face(3), 6), t, 1).is_none(),
            "one held, three asked for"
        );
        assert!(pq.release(third));
        assert!(pq.take(face(10), qid).is_some());
        assert_eq!(pq.free(), 4, "every row is free again");
    }

    /// A branch past what its query asked for takes a row that is free, and none that another
    /// query asked for. Turned red by one that takes it whatever is free.
    #[test]
    fn a_branch_past_what_was_asked_for_takes_only_a_free_row() {
        let mut pq = PendingQueries::new();
        pq.limit_to(3);
        let t = never(Tick(0));
        let query = open(&mut pq, to(face(3), 1), t, 1);
        let other = open(&mut pq, to(face(3), 2), t, 1);
        assert!(
            pq.allocate(face(10), &query, RequestIdBits::Wide).is_some(),
            "asked for"
        );
        assert!(
            pq.allocate(face(11), &query, RequestIdBits::Wide).is_some(),
            "free"
        );
        assert_eq!(
            pq.allocate(face(12), &query, RequestIdBits::Wide),
            None,
            "the other's"
        );
        assert_eq!(
            pq.allocate(face(12), &other, RequestIdBits::Wide),
            Some(1),
            "and no qid was spent"
        );
        assert_eq!(pq.len(), 3);
        assert!(!pq.release(query) && !pq.release(other));
    }

    /// A query asked while no more wait than have waited before takes nothing of the heap, from its
    /// opening to its last branch's end: every allocation is refused meanwhile, and one made would
    /// end the test binary. Turned red by a table that gives its rows back as it empties, or by a
    /// query or a branch in a block of its own.
    #[test]
    fn a_query_no_wider_than_the_ones_before_takes_nothing_of_the_heap() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let outs = [face(10), face(11)];
        for (out, qid) in outs.iter().zip(sent(&mut pq, to(face(3), 1), t, &outs)) {
            assert!(pq.take(*out, qid).is_some());
        }
        assert!(pq.is_empty() && pq.queries.is_empty());
        let ended = crate::test_heap::refused(|| {
            let query = pq.open(to(face(3), 2), t, outs.len())?;
            let first = pq.allocate(outs[0], &query, RequestIdBits::Wide)?;
            let second = pq.allocate(outs[1], &query, RequestIdBits::Wide)?;
            let early = pq.release(query);
            let owed = pq.peek(outs[0], first)?;
            Some((
                early,
                owed.rid,
                pq.take(outs[0], first)?.1,
                pq.take(outs[1], second)?.1,
            ))
        });
        assert_eq!(ended, Some((false, 2, false, true)));
    }

    /// What one more query that waits takes of the heap, from the 64th to the 512th: its row and its
    /// branch's, and no block of its own.
    #[cfg(feature = "router")]
    #[test]
    fn a_waiting_query_takes_no_block_of_its_own() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let mut ask = |from: u32, until: u32| {
            crate::test_heap::kept_by(|| {
                for rid in from..until {
                    let query = pq.open(to(face(3), rid), t, 1).expect("room");
                    assert!(pq.allocate(face(10), &query, RequestIdBits::Wide).is_some());
                    assert!(!pq.release(query));
                }
            })
            .1
        };
        ask(0, 64);
        let (blocks, bytes) = ask(64, 512);
        println!("a waiting query: {blocks} blocks and {bytes} bytes for 448");
        assert!(blocks * 4 < 448, "{blocks} blocks for 448 queries");
    }

    /// Many branches of many faces, ended in an order of their own, each answer for the query they
    /// are of. Turned red by a branch found by its qid or its face alone, or left in its chain.
    #[test]
    fn every_branch_answers_for_its_own_query_among_many() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let mut live = Vec::new();
        for rid in 0..200 {
            let outs = [face(u64::from(rid % 7)), face(100 + u64::from(rid % 3))];
            let qids = sent(&mut pq, to(face(50), rid), t, &outs);
            live.extend(outs.into_iter().zip(qids).map(|(out, qid)| (out, qid, rid)));
        }
        for step in [3, 2, 1] {
            let (ended, left): (Vec<_>, Vec<_>) = live
                .into_iter()
                .enumerate()
                .partition(|(n, _)| n % step == 0);
            for (_, (out, qid, rid)) in ended {
                assert_eq!(pq.take(out, qid).map(|(owed, _)| owed.rid), Some(rid));
                assert_eq!(pq.peek(out, qid), None);
            }
            live = left.into_iter().map(|(_, branch)| branch).collect();
            for (out, qid, rid) in &live {
                assert_eq!(pq.peek(*out, *qid), Some(to(face(50), *rid)));
            }
        }
        assert!(pq.is_empty() && pq.queries.is_empty());
    }
}
