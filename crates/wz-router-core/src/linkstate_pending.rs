// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Pending-query return table (P4 routing, query-routing atom 3) — the
//! per-outbound-face map that lets a routed Query's `Response` / `ResponseFinal`
//! route BACK to the querier across the mesh.
//!
//! The wz analogue of zenoh's per-`FaceState` `pending_queries:
//! HashMap<RequestId, (Arc<Query>, CancellationToken)>` where `Query { src_face,
//! src_qid }` (`net/routing/dispatcher/face.rs:76` + `queries.rs:50-53`). When a
//! relay forwards a Query out a face it ALLOCATES a fresh local query id on THAT
//! face ([`allocate`](PendingQueries::allocate), bumping a per-face `next_qid`,
//! zenoh `insert_pending_query`) and records the RETURN mapping — `out qid` ->
//! the query's shared [`QueryFan`]. A `Response` arriving on that face carrying
//! that qid is then routed back: the relay rewrites the response's `request_id`
//! to the inbound rid recorded on the query's shared [`QueryFan`] and forwards it
//! to the recorded inbound face — the reverse of the forward hop, reconstructed
//! hop-by-hop from this table (NOT from the topology tree; the forward path is
//! the spanning tree, the return path is this pending state).
//!
//! ## Fan aggregation (the last-out final gate)
//!
//! One logical Query may fan to SEVERAL queryables (`QueryTarget::All` /
//! `AllComplete`, or BestMatching's fall-back-to-All): each outbound branch gets
//! its OWN per-face qid + pending entry, but the querier must receive exactly ONE
//! closing `ResponseFinal` — after the LAST branch finalizes, else the fastest
//! branch's final would terminate the querier's `get()` while the other branches'
//! replies are still in flight. zenoh expresses this with ONE `Arc<Query>` cloned
//! into every branch's pending entry (`compute_final_route`,
//! `dispatcher/queries.rs:221/236`) and an `Arc::into_inner` gate in
//! `finalize_pending_query` (`queries.rs:667-681`): only the branch whose removal
//! drops the LAST strong reference propagates the upstream final. wz mirrors that
//! with one [`Arc<QueryFan>`] shared by every branch of the fan, but decides the
//! last by a count of the fan's live holders kept in the fan, not by the strong
//! count of the `Arc`: the count starts at one, the hold of the routing call that
//! forwards the Query; each [`allocate`](PendingQueries::allocate) adds a branch;
//! each branch that ends takes one away; and the routing call takes its own away
//! with [`QueryFan::release`] once it has sent its branches. Whoever takes the
//! count to zero is the last and owes the querier the closing final, and only one
//! holder can, from any number of tasks. The strong count could not say it: a
//! final that arrives while the routing call is still sending (a link answers
//! within microseconds) finds the call's handle alive, is told it is not the last,
//! is absorbed, and the call then drops its handle with no branch left to send the
//! final, so the querier waits out its timeout. The count has no such window.
//! [`take`](PendingQueries::take) /
//! [`expired`](PendingQueries::expired) report `last == true` only when ending
//! that branch took the count to zero, and
//! [`remove_face`](PendingQueries::remove_face) returns the fans a face-down
//! DRAINED (zenoh `finalize_pending_queries`) so the caller can synthesize their
//! closing finals. The caller forwards every `Response` unconditionally and the
//! `ResponseFinal` only on `last`.
//!
//! Why remap the qid per hop (not carry the querier's rid verbatim): the qid is
//! LOCAL to a (relay, face) pair. Two queriers can pick the same rid; without a
//! per-face-unique local qid their pending entries would collide on a shared
//! relay face and a Response could route to the wrong querier. zenoh remaps at
//! every hop for exactly this reason; wz mirrors it.
//!
//! Lifecycle: [`allocate`](PendingQueries::allocate) on forward (the Query out a
//! face, recording a per-entry `deadline`) -> [`peek`](PendingQueries::peek) on
//! each `Response` (the entry stays alive for further replies) ->
//! [`take`](PendingQueries::take) on the `ResponseFinal` (which closes the BRANCH
//! and frees the entry; the QUERY closes when the last branch does). Two GC paths
//! reclaim an entry whose `ResponseFinal` never arrives:
//! [`remove_face`](PendingQueries::remove_face) drops a departed face's entries
//! whole (the forwarder's `deregister`), and
//! [`expired`](PendingQueries::expired) sweeps entries past their `deadline` (the
//! forwarder's `tick`, the wz form of zenoh's per-query `QueryCleanup` timeout,
//! `dispatcher/queries.rs:271-349`) so a queryable that crashes without a final
//! on a STILL-UP face cannot leak the entry forever.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::face::FaceId;
use crate::hash::LocalKeyMap;
use crate::tick::Tick;

/// One logical query's shared RETURN TARGET — the querier's inbound face + the
/// upstream rid every branch of the fan rewrites its replies back to. The wz
/// analogue of zenoh's `Query { src_face, src_qid }` (`dispatcher/queries.rs:50`),
/// shared across the fan's pending entries via `Arc` as zenoh clones one
/// `Arc<Query>` per branch. The fan's LAST branch is not read from the `Arc`'s
/// strong count (zenoh's `Arc::into_inner` gate, `queries.rs:670`, which is
/// sound there because the dispatcher drops its own handle BEFORE it sends the
/// branches) but from a count of live holders the fan keeps: one for the routing
/// call, one for each branch. Construct one per routed Query ([`QueryFan::new`]),
/// pass it to every [`allocate`](PendingQueries::allocate) of that Query's fan,
/// and call [`release`](Self::release) exactly once when the routing call has
/// sent its branches: it answers whether every branch had already ended, in
/// which case the routing call owes the querier the closing final itself.
#[derive(Debug)]
pub struct QueryFan {
    /// Live holders: the routing call's hold (until [`release`](Self::release))
    /// plus one for each branch allocated and not yet ended.
    live: AtomicUsize,
    /// The inbound face the forward Query arrived on — where replies route back.
    inbound: FaceId,
    /// The upstream rid to rewrite each reply's `request_id` back to.
    inbound_rid: wz_session_core::wire_id::RequestId,
    /// R2595 — the QoS the querier's Request arrived with: zenoh's
    /// `Query::src_qos`, which its `finalize_pending_query` stamps on the
    /// closing `ResponseFinal` and its `QueryCleanup` on the timeout reply.
    /// Held on the FAN rather than per branch because it is a property of the
    /// query, not of the branch that happens to answer or expire.
    src_qos: wz_session_core::sample::QosLevel,
    /// The key the querier's Request named by an id of the dictionary every node shares, when a
    /// reply on that key is to name it as the Request did (`shared-key-ids`). A fact of the
    /// query, held as long as the fan, so it ends with the query and needs no table of its own.
    #[cfg(feature = "shared-key-ids")]
    asked: Option<AskedKey>,
}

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

impl QueryFan {
    /// A new fan target for one routed Query — `Arc`-wrapped so each branch's
    /// [`allocate`](PendingQueries::allocate) shares it. The routing call holds
    /// the fan until it calls [`release`](Self::release) (see the type docs).
    pub fn new(
        inbound: FaceId,
        inbound_rid: wz_session_core::wire_id::RequestId,
        src_qos: wz_session_core::sample::QosLevel,
    ) -> Arc<Self> {
        Arc::new(Self::opened(inbound, inbound_rid, src_qos))
    }

    /// [`Self::new`] for a Request that named its key as `asked` says, which its replies on that
    /// key mirror (`shared-key-ids`).
    #[cfg(feature = "shared-key-ids")]
    pub fn asked(
        inbound: FaceId,
        inbound_rid: wz_session_core::wire_id::RequestId,
        src_qos: wz_session_core::sample::QosLevel,
        asked: Option<AskedKey>,
    ) -> Arc<Self> {
        Arc::new(Self {
            asked,
            ..Self::opened(inbound, inbound_rid, src_qos)
        })
    }

    /// The fan held by the routing call alone, with no key to mirror.
    fn opened(
        inbound: FaceId,
        inbound_rid: wz_session_core::wire_id::RequestId,
        src_qos: wz_session_core::sample::QosLevel,
    ) -> Self {
        Self {
            live: AtomicUsize::new(1),
            inbound,
            inbound_rid,
            src_qos,
            #[cfg(feature = "shared-key-ids")]
            asked: None,
        }
    }

    /// The routing call has sent its branches: take its hold away. `true` when
    /// that was the last holder, that is when every branch had already ended (or
    /// none was sent), and then the caller sends the closing final; `false` when a
    /// branch is still live, and the last of them to end will say it was the last.
    /// Exactly once per fan.
    #[must_use = "the routing call owes the querier the closing final when this is true"]
    pub fn release(&self) -> bool {
        self.holder_ended()
    }

    /// A branch of this Query was forwarded.
    fn branch_started(&self) {
        self.live.fetch_add(1, Ordering::AcqRel);
    }

    /// A holder (a branch, or the routing call) is done: whether it was the last.
    fn holder_ended(&self) -> bool {
        let before = self.live.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(before > 0, "a fan lost a holder it did not have");
        before == 1
    }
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
/// the fan held it. An exit that returns this cannot drop one of the three.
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

impl QueryFan {
    fn query_return(&self) -> QueryReturn {
        QueryReturn {
            face: self.inbound,
            rid: self.inbound_rid,
            qos: self.src_qos,
        }
    }
}

/// The pending-query return table — one `FacePending` per outbound face.
#[derive(Debug, Default)]
pub struct PendingQueries {
    /// out face -> that face's local-qid allocator + live return mappings. A
    /// face's slot lives from its first [`allocate`](Self::allocate) until
    /// [`remove_face`](Self::remove_face) (the face-down teardown) — NOT merely
    /// until its `returns` drain: the `next_qid` allocator is FACE-LIFETIME
    /// (zenoh's per-face `next_qid`, `dispatcher/face.rs:75`), so a qid handed
    /// out for a new query can never collide with a qid still riding a stale
    /// in-flight reply of a reaped/finalized earlier query on the same face.
    ///
    /// Keyed by the node's faces and, below, by the qids it minted: no remote chooses a key, so
    /// both maps hash by the fixed hasher.
    by_face: LocalKeyMap<FaceId, FacePending>,
}

/// One outbound face's pending state: a monotonic local-qid counter + the live
/// `local qid -> ` return mappings.
#[derive(Debug, Default)]
struct FacePending {
    /// The next local query id to hand out on this face (zenoh `next_qid`,
    /// `dispatcher/face.rs:75` — a FACE-LIFETIME field). Monotonic across the
    /// face's whole life, surviving `returns` drains; the first allocation is
    /// `1` (the pre-increment leaves `0` unused, a harmless reserved-looking
    /// sentinel). Resetting it on a drain would let a stale in-flight reply
    /// (e.g. from a queryable still answering a timed-out query) alias the NEXT
    /// query's qid and misroute into — or prematurely close — that query.
    next_qid: wz_session_core::wire_id::RequestId,
    /// local qid -> the return mapping + expiry to rewrite a Response /
    /// ResponseFinal carrying that qid back toward (and to time out if no final
    /// ever arrives).
    returns: LocalKeyMap<wz_session_core::wire_id::RequestId, PendingReturn>,
}

/// One live return mapping: the fan's shared return target (the `Arc` clone whose
/// drop-count gates the last-out final), plus the deadline past which this branch
/// is abandoned ([`expired`](PendingQueries::expired)).
#[derive(Debug)]
struct PendingReturn {
    /// The fan this branch belongs to — shared across the logical query's
    /// branches (zenoh's per-branch `Arc<Query>` clone).
    fan: Arc<QueryFan>,
    /// When this pending branch is abandoned if no `ResponseFinal` has arrived —
    /// `allocate`-time + the forwarder's query timeout (zenoh `QueryCleanup`'s
    /// `tokio::time::sleep(timeout)`), as a tick of the caller's clock.
    deadline: Tick,
}

/// A pending branch that has passed its deadline, returned by
/// [`expired`](PendingQueries::expired) so the forwarder can synthesize the
/// querier-ward timeout messages (zenoh `QueryCleanup::run`): the `Err` reply per
/// reaped branch, and — when `last` — the closing `ResponseFinal` that closes the
/// whole fan. The entry is already removed from the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpiredQuery {
    /// The out face the timed-out branch had been forwarded on (its local key).
    pub out_face: FaceId,
    /// The local qid that timed out on `out_face`.
    pub qid: wz_session_core::wire_id::RequestId,
    /// Where the timeout messages go and as what: the querier's face, rid and
    /// QoS (R2595 carried the QoS; R2906 made it the shared [`QueryReturn`]).
    pub to: QueryReturn,
    /// Whether this branch was the LAST of its fan (the last-out gate) —
    /// only then does the caller send the closing `ResponseFinal`; the `Err`
    /// reply goes per branch (zenoh runs one `QueryCleanup` per branch, each
    /// sending an Err, while `finalize_pending_query` gates the final last-out).
    pub last: bool,
}

impl PendingQueries {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocate a fresh local query id on `out_face` for one BRANCH of `fan`'s
    /// Query being forwarded there, recording the shared return mapping and the
    /// `deadline` past which the branch times out if no `ResponseFinal` arrives.
    /// Returns the new qid to stamp on the outbound Request. Mirrors zenoh
    /// `insert_pending_query`'s `next_qid.wrapping_add(1)` +
    /// `pending_queries.insert(qid, (query.clone(), ..))` followed by
    /// `QueryCleanup::spawn_query_clean_up_task` arming the timeout — the `Arc`
    /// clone here IS zenoh's per-branch `Arc<Query>` clone.
    pub fn allocate(
        &mut self,
        out_face: FaceId,
        fan: &Arc<QueryFan>,
        deadline: Tick,
    ) -> wz_session_core::wire_id::RequestId {
        // Counted before the branch can be answered: a final that finds the entry
        // finds the branch counted.
        fan.branch_started();
        let fp = self.by_face.entry(out_face).or_default();
        fp.next_qid = fp.next_qid.wrapping_add(1);
        let qid = fp.next_qid;
        fp.returns.insert(
            qid,
            PendingReturn {
                fan: fan.clone(),
                deadline,
            },
        );
        qid
    }

    /// Look up the return target for a `Response` carrying `qid` on `out_face`,
    /// WITHOUT removing it — a query may yield several `Response`s before its
    /// `ResponseFinal`, so the entry stays alive (zenoh `route_send_response`
    /// reads `pending_queries.get`, it does not remove). `None` for an unknown
    /// qid (no such pending query — already finalized, timed out, or never sent).
    pub fn peek(
        &self,
        out_face: FaceId,
        qid: wz_session_core::wire_id::RequestId,
    ) -> Option<QueryReturn> {
        self.by_face
            .get(&out_face)
            .and_then(|fp| fp.returns.get(&qid))
            .map(|r| r.fan.query_return())
    }

    /// The key the Query a `Response` carrying `qid` on `out_face` answers named by an id of the
    /// dictionary (`shared-key-ids`), read as [`peek`](Self::peek) reads its return target.
    /// `None` for an unknown qid, or a Query that named its key otherwise.
    #[cfg(feature = "shared-key-ids")]
    pub fn asked(
        &self,
        out_face: FaceId,
        qid: wz_session_core::wire_id::RequestId,
    ) -> Option<&AskedKey> {
        self.by_face
            .get(&out_face)
            .and_then(|fp| fp.returns.get(&qid))
            .and_then(|r| r.fan.asked.as_ref())
    }

    /// Take (remove) the return mapping for a `ResponseFinal` carrying `qid` on
    /// `out_face` — the final closes this BRANCH and frees the entry (zenoh
    /// `route_send_response_final` removes the pending entry). Returns the
    /// fan's [`QueryReturn`] and `last`: `last` is `true` IFF ending this branch
    /// left the fan no holder (zenoh's `Arc::into_inner` gate in
    /// `finalize_pending_query`, counted here, see the module docs), and only
    /// then must the caller forward the closing `ResponseFinal` upstream; a
    /// non-last final is ABSORBED (the querier still awaits the other branches,
    /// or the routing call, which will say so when it releases the fan). The face's
    /// slot (its `next_qid` allocator) SURVIVES a drain — it is face-lifetime,
    /// freed only by [`remove_face`](Self::remove_face) — so a later query on
    /// this face can never reuse a qid a stale in-flight reply still carries.
    /// `None` for an unknown qid (already closed / never sent).
    pub fn take(
        &mut self,
        out_face: FaceId,
        qid: wz_session_core::wire_id::RequestId,
    ) -> Option<(QueryReturn, bool)> {
        let fp = self.by_face.get_mut(&out_face)?;
        let entry = fp.returns.remove(&qid);
        entry.map(|r| {
            let to = r.fan.query_return();
            let last = r.fan.holder_ended();
            (to, last)
        })
    }

    /// Drop ALL pending branches on a departed `face`, returning the fans this
    /// DRAINED — the [`QueryReturn`] of each fan whose LAST live
    /// branch died with this face, so the forwarder's `deregister` can synthesize
    /// the closing `ResponseFinal` that terminates the querier (zenoh
    /// `finalize_pending_queries` on face teardown drains the face's
    /// `pending_queries` through the same `finalize_pending_query` last-out gate,
    /// final only — no Err). A fan with surviving branches on OTHER faces is NOT
    /// drained (those branches still answer). Entries on OTHER faces that pointed
    /// back to this one as their inbound target are left to self-heal — a reply
    /// toward the dead face simply drops at send — and to the per-branch timeout
    /// [`expired`](Self::expired).
    pub fn remove_face(&mut self, face: &FaceId) -> Vec<QueryReturn> {
        let Some(fp) = self.by_face.remove(face) else {
            return Vec::new();
        };
        let mut drained = Vec::new();
        for (_qid, ret) in fp.returns {
            // R2595 — the QoS is carried out with the rid: the drained fan's
            // terminator must read as its query did.
            let to = ret.fan.query_return();
            if ret.fan.holder_ended() {
                drained.push(to);
            }
        }
        drained
    }

    /// Reap every pending branch whose `deadline` is at or before `now`, removing
    /// it and returning the [`ExpiredQuery`] descriptors so the caller can route
    /// the timeout messages back to each querier (the `Err` per branch, the
    /// closing `ResponseFinal` only for a `last` branch). The forwarder's `tick`
    /// drives this on its coalescing cadence — the wz form of zenoh's per-query
    /// `QueryCleanup` timer (`dispatcher/queries.rs`): where zenoh arms one
    /// `tokio::time::sleep(timeout)` task per branch, wz sweeps the whole table
    /// each tick, so a branch is reaped within one tick window of its deadline
    /// rather than exactly at it (a coarser but allocation-free GC). A face's
    /// `next_qid` allocator survives the sweep (face-lifetime, like
    /// [`take`](Self::take)). When SEVERAL branches of one fan expire in the
    /// same sweep, exactly ONE of them reports `last` (whichever removal drops
    /// the fan's final reference).
    pub fn expired(&mut self, now: Tick) -> Vec<ExpiredQuery> {
        // Phase 1: collect the victims under a shared borrow (the `Arc::into_inner`
        // last-out accounting needs owned removal, which `retain` cannot express).
        let mut victims: Vec<(FaceId, wz_session_core::wire_id::RequestId)> = Vec::new();
        for (&out_face, fp) in &self.by_face {
            for (&qid, ret) in &fp.returns {
                if ret.deadline <= now {
                    victims.push((out_face, qid));
                }
            }
        }
        // Phase 2: remove each through the take path, which computes the
        // per-branch `last` flag (the face's allocator slot survives) and, since
        // R2906, answers the whole `QueryReturn` — QoS included — so the fan's
        // QoS no longer has to be read ahead of the take under the shared borrow.
        let mut reaped = Vec::with_capacity(victims.len());
        for (out_face, qid) in victims {
            if let Some((to, last)) = self.take(out_face, qid) {
                reaped.push(ExpiredQuery {
                    out_face,
                    qid,
                    to,
                    last,
                });
            }
        }
        reaped
    }

    /// Total live pending branches across every face — the work witness a test
    /// (or the [`expired`](Self::expired) timeout sweep) reads.
    pub fn len(&self) -> usize {
        self.by_face.values().map(|fp| fp.returns.len()).sum()
    }

    /// Whether the table holds no pending branches. (A drained face's
    /// `next_qid` allocator slot may still be alive — it is face-lifetime and
    /// does not count as pending work.)
    pub fn is_empty(&self) -> bool {
        self.by_face.values().all(|fp| fp.returns.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(n: u64) -> FaceId {
        FaceId(n)
    }

    /// A far-future deadline for tests that exercise the non-timeout lifecycle —
    /// every entry stays live across the test.
    fn never(base: Tick) -> Tick {
        after(base, 3_600_000)
    }

    /// `base` moved on by `by` ticks.
    fn after(base: Tick, by: u64) -> Tick {
        Tick(base.0 + by)
    }

    /// R2595 — a fan at the DEFAULT query QoS, whose routing call has let go of
    /// it already, as upstream's has by the time it sends its branches. These
    /// tests are about the last-out accounting, not about what the query asked
    /// for, so they name the QoS once here;
    /// `the_fan_carries_its_querys_qos_out_through_every_exit` is the case that
    /// varies it, and `a_fan_the_routing_call_still_holds_*` the cases that keep
    /// the hold.
    fn fan(inbound: FaceId, rid: wz_session_core::wire_id::RequestId) -> Arc<QueryFan> {
        let fan = QueryFan::new(inbound, rid, wz_session_core::sample::QosLevel::DEFAULT);
        assert!(fan.release(), "a fan with no branch is over when let go");
        fan
    }

    /// The [`QueryReturn`] a [`fan`] at the DEFAULT query QoS answers with.
    fn to(face: FaceId, rid: wz_session_core::wire_id::RequestId) -> QueryReturn {
        QueryReturn {
            face,
            rid,
            qos: wz_session_core::sample::QosLevel::DEFAULT,
        }
    }

    #[test]
    fn allocate_hands_out_monotonic_per_face_qids_from_one() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        // First allocation on a face is qid 1 (pre-increment leaves 0 unused).
        assert_eq!(pq.allocate(face(10), &fan(face(0), 100), t), 1);
        assert_eq!(pq.allocate(face(10), &fan(face(0), 101), t), 2);
        // A DIFFERENT out face has its own independent counter.
        assert_eq!(pq.allocate(face(11), &fan(face(0), 200), t), 1);
        assert_eq!(pq.len(), 3);
    }

    #[test]
    fn peek_returns_the_mapping_without_removing() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let qid = pq.allocate(face(10), &fan(face(3), 99), t);
        // Peek twice: the entry survives (a query may yield several Responses).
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
        let q1 = pq.allocate(face(10), &fan(face(3), 99), t);
        let q2 = pq.allocate(face(10), &fan(face(4), 77), t);
        // Take q1: returns its mapping (last — a single-branch fan), leaves q2.
        assert_eq!(pq.take(face(10), q1), Some((to(face(3), 99), true)));
        assert_eq!(pq.peek(face(10), q1), None, "taken entry is gone");
        assert_eq!(pq.peek(face(10), q2), Some(to(face(4), 77)), "q2 survives");
        // A second take of the same qid is a no-op.
        assert_eq!(pq.take(face(10), q1), None);
        // Taking the last entry drains the face's branches...
        assert_eq!(pq.take(face(10), q2), Some((to(face(4), 77), true)));
        assert!(pq.is_empty(), "no pending branches remain");
        // ...but the face's qid ALLOCATOR survives the drain (face-lifetime,
        // zenoh next_qid): the next query continues the sequence.
        assert_eq!(
            pq.allocate(face(10), &fan(face(3), 55), t),
            3,
            "the allocator did not reset to 1 on the drain"
        );
    }

    #[test]
    fn qids_stay_monotonic_across_a_timeout_drain() {
        // The stale-reply aliasing regression: a query whose entry is REAPED (its
        // queryable may still be answering!) drains the face — the next query on
        // that face must get a FRESH qid, never the reaped one, else the old
        // queryable's late Response/Final would misroute into (and could
        // prematurely close) the new query.
        let mut pq = PendingQueries::new();
        let base = Tick(1_000);
        let q1 = pq.allocate(face(10), &fan(face(3), 99), base);
        assert_eq!(q1, 1);
        let reaped = pq.expired(base); // deadline <= now: reaped, face drained
        assert_eq!(reaped.len(), 1);
        let q2 = pq.allocate(face(10), &fan(face(3), 100), never(base));
        assert_ne!(q2, q1, "a reaped qid is never reused for the next query");
        assert_eq!(q2, 2, "the allocator continued monotonically");
    }

    #[test]
    fn a_fan_take_reports_last_only_on_the_final_branch() {
        // The last-out final gate (zenoh Arc::into_inner): a Query fanned to TWO
        // out faces closes only when BOTH branches finalize — the first take is
        // NOT last (the final is absorbed), the second IS (the final propagates).
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let fan = fan(face(3), 99);
        let qa = pq.allocate(face(10), &fan, t);
        let qb = pq.allocate(face(11), &fan, t);
        drop(fan); // the caller's handle drops; only the entries keep it alive
        assert_eq!(
            pq.take(face(10), qa),
            Some((to(face(3), 99), false)),
            "first branch's final is absorbed (the other branch is still live)"
        );
        assert_eq!(
            pq.take(face(11), qb),
            Some((to(face(3), 99), true)),
            "the LAST branch's final closes the fan"
        );
        assert!(pq.is_empty());
    }

    #[test]
    fn a_single_branch_fan_the_call_let_go_is_last_at_its_only_take() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let fan = fan(face(3), 99);
        let qa = pq.allocate(face(10), &fan, t);
        assert_eq!(
            pq.take(face(10), qa),
            Some((to(face(3), 99), true)),
            "a single-branch fan is last at its only take"
        );
    }

    #[test]
    fn a_fan_the_routing_call_still_holds_is_not_ended_by_its_last_branch() {
        // The order that left a get waiting out its timeout: the link answers
        // while the routing call is still sending, so the branch's final comes
        // BEFORE the call has let go of the fan. The final is absorbed, as the
        // call may still send a branch, and the call, which finds no branch
        // left, is the one that owes the querier the closing final.
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let fan = QueryFan::new(face(3), 99, wz_session_core::sample::QosLevel::DEFAULT);
        let qa = pq.allocate(face(10), &fan, t);
        assert_eq!(
            pq.take(face(10), qa),
            Some((to(face(3), 99), false)),
            "the final is absorbed while the routing call holds the fan"
        );
        assert!(fan.release(), "the call finds every branch ended");
    }

    #[test]
    fn a_fan_the_routing_call_lets_go_of_first_is_ended_by_its_last_branch() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let fan = QueryFan::new(face(3), 99, wz_session_core::sample::QosLevel::DEFAULT);
        let qa = pq.allocate(face(10), &fan, t);
        assert!(!fan.release(), "a branch is still live");
        assert_eq!(
            pq.take(face(10), qa),
            Some((to(face(3), 99), true)),
            "the last branch to end closes the fan"
        );
    }

    #[test]
    fn a_fan_with_no_branch_is_over_when_the_call_lets_go() {
        let fan = QueryFan::new(face(3), 99, wz_session_core::sample::QosLevel::DEFAULT);
        assert!(fan.release());
    }

    #[test]
    fn exactly_one_holder_of_a_fan_is_the_last_in_every_order() {
        // A routing call and two branches end in each of the six orders: the
        // querier is owed one closing final, so one of the three says it is the
        // last, whichever it is.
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
            let t = never(Tick(0));
            let fan = QueryFan::new(face(3), 99, wz_session_core::sample::QosLevel::DEFAULT);
            let qids = [
                pq.allocate(face(10), &fan, t),
                pq.allocate(face(11), &fan, t),
            ];
            let mut lasts = 0;
            for end in order {
                lasts += match end {
                    Call => usize::from(fan.release()),
                    Branch(i) => {
                        let out = face(10 + i as u64);
                        usize::from(pq.take(out, qids[i]).is_some_and(|(_, last)| last))
                    }
                };
            }
            assert_eq!(lasts, 1, "one holder closes the fan");
            assert!(pq.is_empty());
        }
    }

    #[test]
    fn a_branch_ending_on_another_task_and_the_call_letting_go_close_a_fan_once() {
        // The two sides that race in the router: a face's task takes the branch
        // for the final it received while the routing call lets go of the fan.
        // Whichever is later says it is the last, never both and never neither.
        use std::sync::{Barrier, Mutex};
        for _ in 0..2000 {
            let pq = Mutex::new(PendingQueries::new());
            let t = never(Tick(0));
            let fan = QueryFan::new(face(3), 99, wz_session_core::sample::QosLevel::DEFAULT);
            let qid = pq.lock().unwrap().allocate(face(10), &fan, t);
            let start = Barrier::new(2);
            let (by_face, by_call) = std::thread::scope(|scope| {
                let face_task = scope.spawn(|| {
                    start.wait();
                    pq.lock()
                        .unwrap()
                        .take(face(10), qid)
                        .is_some_and(|(_, last)| last)
                });
                let call = scope.spawn(|| {
                    start.wait();
                    fan.release()
                });
                (face_task.join().unwrap(), call.join().unwrap())
            });
            assert!(by_face != by_call, "exactly one of them closes the fan");
        }
    }

    #[test]
    fn remove_face_drops_every_pending_on_that_face_only() {
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        pq.allocate(face(10), &fan(face(3), 1), t);
        pq.allocate(face(10), &fan(face(3), 2), t);
        pq.allocate(face(11), &fan(face(4), 1), t);
        let drained = pq.remove_face(&face(10));
        assert_eq!(pq.peek(face(10), 1), None, "face 10's entries dropped");
        assert_eq!(pq.peek(face(10), 2), None);
        assert_eq!(
            pq.peek(face(11), 1),
            Some(to(face(4), 1)),
            "face 11 untouched"
        );
        // Both dropped entries were single-branch fans -> both drained (their
        // queriers are owed a closing final).
        // Sorted by the pair that identifies a drained fan; `QosLevel` carries
        // no ordering of its own (a raw QoS byte does not sort meaningfully —
        // the priority field runs the other way).
        let mut drained = drained;
        drained.sort_by_key(|r| (r.face, r.rid));
        assert_eq!(drained, vec![to(face(3), 1), to(face(3), 2)]);
        // Removing an absent face is a no-op.
        assert!(pq.remove_face(&face(99)).is_empty());
        assert_eq!(pq.len(), 1);
    }

    #[test]
    fn remove_face_drains_only_fans_whose_last_branch_died() {
        // A fan spanning faces 10 and 11: face 10's departure leaves the branch
        // on face 11 answering (NOT drained); face 11's later departure drains
        // it (the querier is owed the closing final exactly once).
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let fan = fan(face(3), 99);
        pq.allocate(face(10), &fan, t);
        pq.allocate(face(11), &fan, t);
        drop(fan);
        assert!(
            pq.remove_face(&face(10)).is_empty(),
            "the fan survives on face 11 -> not drained"
        );
        assert_eq!(
            pq.remove_face(&face(11)),
            vec![to(face(3), 99)],
            "the last branch's face-down drains the fan"
        );
        assert!(pq.is_empty());
    }

    #[test]
    fn expired_reaps_only_entries_past_the_deadline() {
        let mut pq = PendingQueries::new();
        let base = Tick(1_000);
        let soon = after(base, 10);
        let late = after(base, 60000);
        // Two independent single-branch queries on the same face with DIFFERENT
        // deadlines, one on another face.
        let q_soon = pq.allocate(face(10), &fan(face(3), 99), soon);
        let q_late = pq.allocate(face(10), &fan(face(4), 88), late);
        let q_other = pq.allocate(face(11), &fan(face(5), 77), soon);
        assert_eq!(pq.len(), 3);

        // A sweep BEFORE any deadline reaps nothing.
        assert!(pq.expired(base).is_empty(), "nothing past its deadline yet");
        assert_eq!(pq.len(), 3);

        // A sweep AFTER `soon` (but before `late`) reaps the two soon entries and
        // prunes the face that those emptied (face 11), keeping the late one.
        let mut reaped = pq.expired(after(base, 20));
        reaped.sort_by_key(|e| (e.out_face.0, e.qid));
        assert_eq!(
            reaped,
            vec![
                ExpiredQuery {
                    out_face: face(10),
                    qid: q_soon,
                    to: to(face(3), 99),
                    last: true, // single-branch fan
                },
                ExpiredQuery {
                    out_face: face(11),
                    qid: q_other,
                    to: to(face(5), 77),
                    last: true,
                },
            ],
        );
        assert_eq!(pq.peek(face(10), q_soon), None, "soon entry reaped");
        assert_eq!(
            pq.peek(face(10), q_late),
            Some(to(face(4), 88)),
            "late entry survives"
        );
        assert_eq!(pq.peek(face(11), q_other), None, "other-face soon reaped");
        assert_eq!(pq.len(), 1);

        // A deadline exactly at `now` counts as expired (`<=`).
        let reaped = pq.expired(late);
        assert_eq!(
            reaped.len(),
            1,
            "the late entry reaps at its exact deadline"
        );
        assert!(pq.is_empty(), "the table drains to empty");
    }

    #[test]
    fn expired_marks_exactly_one_branch_of_a_fan_last() {
        // Two branches of ONE fan expiring in the SAME sweep: the querier is owed
        // one Err per branch but exactly ONE closing final — precisely one of the
        // reaped descriptors reports `last`.
        let mut pq = PendingQueries::new();
        let base = Tick(1_000);
        let soon = after(base, 10);
        let fan = fan(face(3), 99);
        pq.allocate(face(10), &fan, soon);
        pq.allocate(face(11), &fan, soon);
        drop(fan);
        let reaped = pq.expired(after(base, 20));
        assert_eq!(reaped.len(), 2, "both branches reaped");
        assert_eq!(
            reaped.iter().filter(|e| e.last).count(),
            1,
            "exactly one branch closes the fan"
        );
        assert!(pq.is_empty());
    }

    /// R2595 / R2906 — the fan carries its QUERY's QoS out through ALL FOUR
    /// exits: the relayed Response (`peek`), the relayed final (`take`), the
    /// timeout sweep and the face-down drain. Upstream answers every one of them
    /// from `Query::src_qos`. R2595 wrote this test over the last two only, and
    /// the first two were exactly the ones that did not carry it.
    ///
    /// A NON-DEFAULT QoS, deliberately: at DEFAULT this test would pass against
    /// an exit that invented the value.
    #[test]
    fn the_fan_carries_its_querys_qos_out_through_every_exit() {
        use wz_session_core::qos::{CongestionControl, Priority};
        use wz_session_core::sample::QosLevel;
        let asked = QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, true);
        assert_ne!(asked, QosLevel::DEFAULT);
        let owed = |face: FaceId, rid: wz_session_core::wire_id::RequestId| QueryReturn {
            face,
            rid,
            qos: asked,
        };

        // Exits 1 and 2 — the relayed Response, then the relayed final.
        let mut pq = PendingQueries::new();
        let t = never(Tick(0));
        let answering = QueryFan::new(face(2), 55, asked);
        let qid = pq.allocate(face(12), &answering, t);
        assert!(!answering.release(), "a branch is still live");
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
        let mut pq = PendingQueries::new();
        let base = Tick(1_000);
        let soon = after(base, 10);
        let expiring = QueryFan::new(face(3), 99, asked);
        pq.allocate(face(10), &expiring, soon);
        assert!(!expiring.release(), "a branch is still live");
        let reaped = pq.expired(after(base, 20));
        assert_eq!(reaped.len(), 1);
        assert_eq!(
            reaped[0].to,
            owed(face(3), 99),
            "the sweep carries the query's QoS"
        );

        // Exit 4 — the face-down drain.
        let mut pq = PendingQueries::new();
        let departing = QueryFan::new(face(4), 77, asked);
        pq.allocate(face(11), &departing, t);
        assert!(!departing.release(), "a branch is still live");
        assert_eq!(
            pq.remove_face(&face(11)),
            vec![owed(face(4), 77)],
            "the drain carries the query's QoS"
        );
    }
}
