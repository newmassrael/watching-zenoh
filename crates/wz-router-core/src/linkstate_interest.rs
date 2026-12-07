// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Linkstate-peer interest table (P4 routing, step c3c-3 atom2) — which
//! PEERS are interested in which key expression, and (per peer) WHAT they
//! declared. ONE generic table type `LinkstatepeerInterest<V>`, instantiated
//! TWICE by the forwarder: once for subscriptions (`V = ()` — a
//! `DeclareSubscriber` carries no per-peer payload, the data-route filter) and
//! once for queryables (`V = `[`QueryableInfo`](wz_session_core::queryable_info::QueryableInfo)
//! — a `DeclareQueryable` carries `complete` / `distance`, the BestMatching
//! query-route input).
//!
//! The wz analogue of zenoh's per-`Resource` `linkstatepeer_subs:
//! HashSet<ZenohIdProto>` AND `linkstatepeer_qabls: HashMap<ZenohIdProto,
//! QueryableInfoType>` (`zenoh/src/net/routing/hat/peer/mod.rs`
//! @ `remote_qabls`). zenoh DELIBERATELY
//! uses a value-less `HashSet` for subs and a value-bearing `HashMap` for qabls,
//! because the queryable plane carries semantic per-peer state (completeness,
//! distance) that BestMatching reads and the subscription plane does not. This
//! type expresses BOTH as `HashMap<Zid, V>` per keyexpr — `V = ()` is morally a
//! set (a zero-size value), `V = QueryableInfo` is the value-bearing map — so the
//! shared register / withdraw / face-down-purge / wildcard-matching mechanics
//! live once, while the per-peer value differs by plane. The topology graph is
//! the pure [`wz_routing_graph::LinkstateNetwork`]; these interest tables are
//! SEPARATE structures the forwarder (the HAT analogue) owns alongside it.
//!
//! How it is driven: a sourced `DeclareSubscriber` / `DeclareQueryable` arriving
//! from the mesh [`register`](LinkstatepeerInterest::register)s the advertising
//! peer's interest (c3c-3 atom3); the route filter reads
//! [`interested_remote`](LinkstatepeerInterest::interested_remote) and feeds the
//! peer set to [`wz_routing_graph::LinkstateNetwork::directions_toward`] so a
//! Push (subs) / Query (qabls) is replicated only toward subtrees holding an
//! interested peer.
//!
//! VALUE-DIFF change-gate (zenoh-faithful, R311ul): `register` returns `true` on
//! a NEW peer OR a CHANGED value — mirroring zenoh's
//! peer-hat queryable registration gate `current.is_none() ||
//! current != qabl_info` (`zenoh/src/net/routing/hat/peer/queries.rs`
//! @ `fn register_queryable`). The forwarder
//! re-floods only on `true`, so a queryable that flips `complete: false -> true`
//! (e.g. a storage finishing its load) DOES re-propagate, while a redundant
//! re-declare of the same value does not loop. For `V = ()` the value never
//! differs, so the gate reduces to "new peer" — the prior subscription
//! behaviour, exactly.
//!
//! Single set, filter on read (zenoh-faithful): this node's OWN declaration is
//! registered into the SAME map under its own zid (zenoh
//! `register_linkstatepeer_*(.., tables.zid, ..)`); the "remote-only" view the
//! route needs is DERIVED by filtering self at read time
//! ([`interested_remote`](LinkstatepeerInterest::interested_remote)), not by a
//! second structure.
//!
//! Wildcard matching (c3c-3 B2): a lookup is the key-expression INTERSECTION of
//! the published key against every registered declaration keyexpr, via the
//! shared [`keyexpr_intersects`] scan SSOT. Still deferred (performance,
//! not correctness): zenoh folds declarations into a prefix RESOURCE TREE for
//! sublinear matching; wz does an O(declarations) scan per lookup.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use wz_routing_graph::{Versioned, Zid};
use wz_session_core::keyexpr_match::keyexpr_intersects;

use crate::hash::{RemoteKeyHasher, RemoteKeyMap, RemoteKeySet};

/// Per-key-expression map of interested PEER zid -> the per-peer value `V` they
/// declared — the linkstate-peer interest table, instantiated once per interest
/// plane (`V = ()` subscriptions, `V = QueryableInfo` queryables). See the module
/// docs for the zenoh mapping, the value-diff change-gate, and the MVP scope.
#[derive(Debug, Clone)]
pub struct LinkstatepeerInterest<V> {
    /// declared keyexpr (a literal OR a `*`/`**` pattern) -> the peers that
    /// declared interest in it, each mapped to its declared value `V`. A key is
    /// present only while at least one peer is interested: the last peer's
    /// [`remove_peer`](Self::remove_peer) / [`withdraw`](Self::withdraw) prunes
    /// the entry. A lookup matches a published / queried key against these keys by
    /// keyexpr INTERSECTION (`matching_peers`), so a
    /// `demo/**` key attracts a `demo/data` lookup.
    ///
    /// R2908 — [`Versioned`], so every change to the table moves
    /// [`version`](Self::version) whichever method made it; a route cached
    /// against this table reads its freshness there.
    ///
    /// The keyexprs and the zids are the peers' to choose, so every map hashes under the keys of
    /// the router the table belongs to.
    by_key: Versioned<RemoteKeyMap<String, RemoteKeyMap<Zid, V>>>,
    /// How many `(keyexpr, peer)` registrations `by_key` holds, moved by each method that adds
    /// or drops one, so that [`count`](Self::count) reads it instead of walking every key.
    declarations: usize,
}

impl<V> LinkstatepeerInterest<V> {
    /// An empty interest table of the router whose keys are `hasher`.
    pub fn new(hasher: RemoteKeyHasher) -> Self {
        Self {
            by_key: Versioned::new(RemoteKeyMap::with_hasher(hasher)),
            declarations: 0,
        }
    }

    /// The keys of the router the table belongs to.
    fn remote_hasher(&self) -> RemoteKeyHasher {
        *self.by_key.hasher()
    }

    /// R2908 — a number that changes whenever the table may have: the
    /// freshness a route computed from it is checked against. It moves on
    /// any mutable access, including one that turns out to change nothing,
    /// so it can cost a recompute and never serve a stale route.
    pub fn version(&self) -> u64 {
        self.by_key.version()
    }

    /// Withdraw `peer`'s interest in ONE `keyexpr` — a sourced
    /// `UndeclareSubscriber` arriving from the mesh while the peer's face stays
    /// up (the per-keyexpr retraction, vs [`remove_peer`](Self::remove_peer)'s
    /// whole-peer face-down purge). Idempotent. Returns `true` if the peer WAS
    /// interested (a real change the caller re-propagates onward), `false`
    /// otherwise. The emptied key is pruned. Value-agnostic — a withdraw drops
    /// the peer regardless of `V`. Mirrors zenoh `unregister_peer_subscription`.
    pub fn withdraw(&mut self, keyexpr: &str, peer: &Zid) -> bool {
        let Some(peers) = self.by_key.get_mut(keyexpr) else {
            return false;
        };
        let removed = peers.remove(peer).is_some();
        if peers.is_empty() {
            self.by_key.remove(keyexpr);
        }
        if removed {
            self.declarations -= 1;
        }
        removed
    }

    /// Drop ALL of `peer`'s interests across every key — called from the
    /// forwarder's `deregister` when a peer's face goes down, so stale interest
    /// never keeps a departed subscriber / queryable armed in the route gate.
    /// Returns the number of keys the peer was dropped from; emptied keys are
    /// pruned. Mirrors zenoh's `pubsub_remove_node` / `queries_remove_node`
    /// link-down purge.
    pub fn remove_peer(&mut self, peer: &Zid) -> usize {
        self.remove_peer_keys(peer).len()
    }

    /// Drop ALL of `peer`'s interests, returning the KEYEXPRS it was dropped from
    /// — the value-carrying twin of [`remove_peer`](Self::remove_peer). The router
    /// forwarder's cross-tier advertisement is per-keyexpr, so a face-down /
    /// topology detach that removes a native must know WHICH keyexprs to
    /// re-evaluate for a stale self-advertisement (a whole-peer count is not
    /// enough — R311y125 lifecycle-symmetry). Emptied keys are pruned. The
    /// returned order is unspecified (HashMap iteration).
    pub fn remove_peer_keys(&mut self, peer: &Zid) -> Vec<String> {
        let mut dropped = Vec::new();
        self.by_key.retain(|key, peers| {
            if peers.remove(peer).is_some() {
                dropped.push(key.clone());
            }
            !peers.is_empty()
        });
        self.declarations -= dropped.len();
        dropped
    }

    /// The keyexprs any of `peers` holds — the set
    /// [`remove_peer_keys`](Self::remove_peer_keys) would drop them from, read
    /// WITHOUT dropping. The router forwarder reads it before a purge, so the
    /// propagate can compare each keyexpr's fold against the state the purge
    /// is about to change.
    pub fn keys_held_by(&self, peers: &[Zid]) -> RemoteKeySet<String> {
        let mut held = RemoteKeySet::with_hasher(self.remote_hasher());
        held.extend(
            self.by_key
                .iter()
                .filter(|(_key, holders)| peers.iter().any(|peer| holders.contains_key(peer)))
                .map(|(key, _holders)| key.clone()),
        );
        held
    }

    /// Every `(keyexpr, interested-peer, declared value)` triple, as an owned
    /// snapshot — the input to the tree-change re-advertise (c3c-3 debt A2). On a
    /// topology change the forwarder re-floods each entry's `DeclareSubscriber` /
    /// `DeclareQueryable` (sourced from the peer, CARRYING the value `V`) toward
    /// that peer's recomputed tree children. Owned (`String` / `Zid` / `V`
    /// clones) so the caller can re-flood without holding this table's borrow
    /// across a graph borrow. Value-bearing (R311uq): the re-advertise re-floods
    /// the keyexpr + source + per-peer `V`, so a queryable's completeness reaches
    /// a late-joining branch exactly as a steady-state re-flood does — the
    /// multi-hop QueryableInfo propagation. For `V = ()` (subs) the value is the
    /// zero-size unit.
    pub fn entries(&self) -> Vec<(String, Zid, V)>
    where
        V: Clone,
    {
        self.by_key
            .iter()
            .flat_map(|(key, peers)| peers.iter().map(move |(p, v)| (key.clone(), *p, v.clone())))
            .collect()
    }

    /// The total number of `(keyexpr, source-peer)` registrations across every
    /// key — the cardinality of [`entries`](Self::entries) WITHOUT its owned
    /// clone. The router forwarder's readiness witnesses
    /// (`RouterForwarder::mesh_subs_seen` / `RouterForwarder::queryables_seen` of the tokio
    /// engine's router)
    /// need only "how many declarations do I hold", not the declarations
    /// themselves, so they sum the per-key source counts directly instead of
    /// materialising (and immediately discarding via `.len()`) an owned
    /// `Vec<(String, Zid, V)>` of every keyexpr + zid + value clone.
    /// Value-agnostic (no `V: Clone` bound, unlike `entries`). Kept by the writes, so a
    /// reader pays nothing for the size of the table.
    pub fn count(&self) -> usize {
        self.declarations
    }

    /// The distinct peers whose declaration keyexpr INTERSECTS `target`,
    /// optionally excluding `exclude` (this node's own zid). Wildcard-aware via
    /// the shared [`keyexpr_intersects`] scan SSOT — an O(declarations)
    /// scan (the resource-tree fold for sublinear matching is a tracked
    /// deferral). Value-agnostic — returns the zids; the per-peer `V` is read via
    /// the value-aware accessors when BestMatching needs it.
    fn matching_peers(&self, target: &str, exclude: Option<&Zid>) -> Vec<Zid> {
        // A malformed target (an empty chunk, e.g. a trailing '/') matches no
        // peer: the shared `keyexpr_intersects` rejects it at the matcher.
        // Dedup peers across multiple matching keys via a `HashSet` (`Zid` is
        // `Copy + Hash`), not an O(matches^2) linear membership scan.
        let mut out: RemoteKeySet<Zid> = RemoteKeySet::with_hasher(self.remote_hasher());
        for (decl, peers) in self.by_key.iter() {
            if keyexpr_intersects(decl, target) {
                out.extend(peers.keys().filter(|p| exclude != Some(*p)).copied());
            }
        }
        out.into_iter().collect()
    }

    /// Every `(declaration-keyexpr, interested-peer, declared value V)` tuple
    /// whose declaration keyexpr INTERSECTS `target`, optionally excluding
    /// `exclude` (this node's own zid) — the VALUE-BEARING twin of
    /// `matching_peers`. BestMatching needs the per-peer
    /// `V` ([`QueryableInfo`](wz_session_core::queryable_info::QueryableInfo)) AND
    /// the matched DECLARATION keyexpr (to test query-inclusion), both of which
    /// the value-agnostic `matching_peers` / route filter
    /// discards. A peer that matches via several declarations yields one tuple
    /// PER declaration — no dedup (the per-declaration value is the point),
    /// mirroring zenoh's per-`(matched-resource, qabl)` iteration in
    /// query-route build (`zenoh/src/net/routing/hat/peer/queries.rs`
    /// @ `fn compute_query_route`), where each
    /// matched resource carries its own `QueryableInfoType` and its own
    /// includes-the-query verdict. Borrowed (`&str` / `&V`) — the BestMatching
    /// select consumes them under the same table borrow.
    ///
    /// Read by the region-hat forwarder only, so it exists with `routing-router-hat`.
    pub fn matching_entries(&self, target: &str, exclude: Option<&Zid>) -> Vec<(&str, Zid, &V)> {
        self.entries_matching(Some(target), exclude)
    }

    /// The same tuples for an UNRESTRICTED interest — one carrying no keyexpr at
    /// all, i.e. with the wire's `R` flag clear
    /// (`commons/zenoh-protocol/src/network/interest.rs` @ `then the interest is restricted to the matching key expression, else it is for all key expressions`).
    /// EVERY declaration matches, which is upstream's own reading: its matcher is
    /// `res.is_none_or(|res| res.matches(token))`
    /// (`zenoh/src/net/routing/hat/peer/token.rs` @ `res.is_none_or`), so a `None`
    /// resource admits the whole table rather than none of it. The subscriber and the
    /// queryable matchers read the same way
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `res.is_none_or` and
    /// `zenoh/src/net/routing/hat/peer/queries.rs` @ `res.is_none_or`), so the three
    /// dumps of the region-hat forwarder take this accessor for a missing target.
    ///
    /// R2614 — wz used to answer such an interest with NOTHING, which is the
    /// opposite of upstream and not a narrower version of it. Neither reference
    /// EMITS one (zenoh derives `R` from `wire_expr.is_some()` and its liveliness
    /// GET always supplies one; pico sets `_Z_INTEREST_FLAG_RESTRICTED` explicitly
    /// at both of its liveliness sites), so this is reachable only from a peer
    /// that builds the message itself -- but wz is a drop-in for the node that
    /// ANSWERS, and upstream answers it.
    pub fn unrestricted_entries(&self, exclude: Option<&Zid>) -> Vec<(&str, Zid, &V)> {
        self.entries_matching(None, exclude)
    }

    /// The one traversal behind both accessors above. `target` is `Option` for
    /// exactly the reason upstream's `res` is: the absence of a keyexpr is a
    /// MATCHES-EVERYTHING, not a matches-nothing, and keeping the two arms in one
    /// function is what stops the unrestricted case drifting into a second,
    /// disagreeing definition of what a match is.
    fn entries_matching(
        &self,
        target: Option<&str>,
        exclude: Option<&Zid>,
    ) -> Vec<(&str, Zid, &V)> {
        let mut out: Vec<(&str, Zid, &V)> = Vec::new();
        for (decl, peers) in self.by_key.iter() {
            let matched = match target {
                None => true,
                Some(target) => keyexpr_intersects(decl, target),
            };
            if matched {
                out.extend(
                    peers
                        .iter()
                        .filter(|(peer, _value)| exclude != Some(*peer))
                        .map(|(peer, value)| (decl.as_str(), *peer, value)),
                );
            }
        }
        out
    }

    /// The peers interested in `keyexpr`, as a snapshot — every interested peer
    /// INCLUDING this node itself when it has a local declaration. Matches by
    /// keyexpr intersection. Order is unspecified.
    pub fn interested(&self, keyexpr: &str) -> Vec<Zid> {
        self.matching_peers(keyexpr, None)
    }

    /// The peers interested in `keyexpr` EXCLUDING `self_zid` — the snapshot the
    /// route filter passes to
    /// [`directions_toward`](wz_routing_graph::LinkstateNetwork::directions_toward).
    /// Mirrors zenoh's `remote_linkstatepeer_subs` (filter self at read time).
    pub fn interested_remote(&self, keyexpr: &str, self_zid: &Zid) -> Vec<Zid> {
        self.matching_peers(keyexpr, Some(self_zid))
    }

    /// Number of sources registered under the EXACT `keyexpr` (no wildcard
    /// intersection) — the per-keyexpr contributor count the router forwarder's
    /// cross-tier advertise/withdraw flip-gate reads: a native for the exact ke
    /// makes self ADVERTISE that ke into the opposite mesh only when it is the
    /// FIRST such source (`== 1` after register), and WITHDRAW only when the LAST
    /// leaves (`== 0` after removal). Exact (not `interested`/`interested_remote`,
    /// which are wildcard-aware for the DELIVERY route) because the advertisement
    /// mirrors zenoh's per-`Resource` cross-registration — self advertises the
    /// exact ke it learned, not a wildcard cover. Self is never a source here
    /// (derive-not-store: self is not inserted into a tier table), so no
    /// self-exclusion is needed.
    pub fn source_count(&self, keyexpr: &str) -> usize {
        self.by_key.get(keyexpr).map_or(0, |peers| peers.len())
    }

    /// Whether `peer` is registered under the EXACT `keyexpr`: a registration of the pair would
    /// add no row to the table ([`count`](Self::count)), whatever value it carries.
    pub fn holds(&self, keyexpr: &str, peer: &Zid) -> bool {
        self.by_key
            .get(keyexpr)
            .is_some_and(|peers| peers.contains_key(peer))
    }

    /// The sources registered under the EXACT `keyexpr` — the listing twin of
    /// [`source_count`](Self::source_count), for a caller that decides per
    /// source rather than counting them (R2881: the router's token plane asks
    /// the inter-region filter once per origin). Order is unspecified.
    pub fn sources_of(&self, keyexpr: &str) -> Vec<Zid> {
        self.by_key
            .get(keyexpr)
            .map_or_else(Vec::new, |peers| peers.keys().copied().collect())
    }

    /// The declared VALUES of every source under the EXACT `keyexpr` — the
    /// value-bearing twin of [`source_count`](Self::source_count). The router
    /// forwarder folds these (with `QueryableInfo::merge`) into the MERGED
    /// `QueryableInfo` it advertises cross-tier for `keyexpr` — zenoh's
    /// `local_*_qabl_info` fold over the opposite-tier table (`queries.rs:67-133`).
    /// Exact (per-`Resource`), self-excluding by construction (self is never a
    /// source — derive-not-store). Owned clones so the caller folds without holding
    /// the table borrow.
    pub fn values_for(&self, keyexpr: &str) -> Vec<V>
    where
        V: Clone,
    {
        self.by_key
            .get(keyexpr)
            .map_or_else(Vec::new, |peers| peers.values().cloned().collect())
    }
}

impl<V: PartialEq> LinkstatepeerInterest<V> {
    /// Record that `peer` declared interest in `keyexpr` with value `value` — a
    /// sourced `DeclareSubscriber` (`V = ()`) / `DeclareQueryable` (`V =
    /// QueryableInfo`) from the mesh, or a re-declare. Returns `true` if this was
    /// a real CHANGE — a NEW peer, OR an existing peer whose value DIFFERS — and
    /// `false` for a redundant re-declare of the same value. The VALUE-DIFF gate
    /// (not just new-peer) is zenoh's peer-hat queryable registration:
    /// `current.is_none() || current != qabl_info`
    /// (`zenoh/src/net/routing/hat/peer/queries.rs` @ `fn register_queryable`),
    /// so a queryable flipping `complete`
    /// re-propagates. For `V = ()` the value never differs, so this is the prior
    /// "new peer only" subscription gate exactly. The caller re-floods only on
    /// `true` (the loop-bounding change-gate).
    pub fn register(&mut self, keyexpr: &str, peer: Zid, value: V) -> bool {
        use hashbrown::hash_map::Entry;
        let hasher = self.remote_hasher();
        match self
            .by_key
            .entry(keyexpr.to_owned())
            .or_insert_with(|| RemoteKeyMap::with_hasher(hasher))
            .entry(peer)
        {
            Entry::Vacant(slot) => {
                slot.insert(value);
                self.declarations += 1;
                true
            }
            Entry::Occupied(mut slot) => {
                if *slot.get() == value {
                    false
                } else {
                    slot.insert(value);
                    true
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::queryable_info::QueryableInfo;

    fn zid(b: u8) -> Zid {
        Zid::from_slice(&[b, b, b, b])
    }

    /// The keys of a router of these tests.
    fn keys() -> RemoteKeyHasher {
        RemoteKeyHasher::new(0x15e7_0001, 0x15e7_0002)
    }

    /// The table, the map a key's peers are made in and the sets it answers with hash under the
    /// keys of the router that built it: the keyexprs and the zids are the peers' to choose.
    #[test]
    fn every_map_of_the_table_hashes_under_the_routers_keys() {
        use core::hash::BuildHasher;
        let mut table = subs();
        assert!(table.register("demo/a", zid(1), ()));
        let probe = "demo/probe";
        assert_eq!(
            table.by_key.hasher().hash_one(probe),
            keys().hash_one(probe)
        );
        let peers = table.by_key.get("demo/a").expect("the key is held");
        assert_eq!(peers.hasher().hash_one(probe), keys().hash_one(probe));
        let held = table.keys_held_by(&[zid(1)]);
        assert!(held.contains("demo/a"));
        assert_eq!(held.hasher().hash_one(probe), keys().hash_one(probe));
        let other = RemoteKeyHasher::new(0x15e7_0001, 0x15e7_0003);
        assert_ne!(peers.hasher().hash_one(probe), other.hash_one(probe));
    }

    // A subscription-plane table (V = ()), the common case the route filter uses.
    fn subs() -> LinkstatepeerInterest<()> {
        LinkstatepeerInterest::new(keys())
    }

    /// A pair is held from its registration to its withdrawal, and a registration of a held pair
    /// leaves the count where it was: what a router's declaration limit reads as no new row.
    #[test]
    fn a_pair_is_held_until_it_is_withdrawn_and_holding_it_adds_no_row() {
        let mut subs = subs();
        assert!(!subs.holds("demo/a", &zid(0xAA)));
        subs.register("demo/a", zid(0xAA), ());
        assert!(subs.holds("demo/a", &zid(0xAA)));
        assert!(
            !subs.holds("demo/a", &zid(0xBB)),
            "another source of the key"
        );
        assert!(
            !subs.holds("demo/b", &zid(0xAA)),
            "another key of the source"
        );
        let before = subs.count();
        subs.register("demo/a", zid(0xAA), ());
        assert_eq!(subs.count(), before, "a held pair adds no row");
        subs.withdraw("demo/a", &zid(0xAA));
        assert!(!subs.holds("demo/a", &zid(0xAA)));
    }

    #[test]
    fn register_is_idempotent_and_reports_change() {
        let mut subs = subs();
        assert!(
            subs.register("demo/data", zid(0xAA), ()),
            "first interest is a change"
        );
        assert!(
            !subs.register("demo/data", zid(0xAA), ()),
            "re-declaring the same peer is a no-op"
        );
        assert!(
            subs.register("demo/data", zid(0xBB), ()),
            "a second distinct peer is a change"
        );
        let mut got = subs.interested("demo/data");
        got.sort();
        assert_eq!(got, vec![zid(0xAA), zid(0xBB)]);
    }

    #[test]
    fn register_re_floods_on_a_value_change_not_just_a_new_peer() {
        // The R311ul value-diff change-gate (zenoh queries.rs:268): a queryable
        // that flips `complete` re-propagates. The subscription `V = ()` gate
        // never sees a value change, so it reduces to new-peer (covered above).
        let mut qabls: LinkstatepeerInterest<QueryableInfo> = LinkstatepeerInterest::new(keys());
        let incomplete = QueryableInfo {
            complete: false,
            distance: 0,
        };
        let complete = QueryableInfo {
            complete: true,
            distance: 0,
        };
        assert!(
            qabls.register("demo/q", zid(0xCC), incomplete),
            "new peer -> change",
        );
        assert!(
            !qabls.register("demo/q", zid(0xCC), incomplete),
            "same value -> NO change (no re-flood loop)",
        );
        assert!(
            qabls.register("demo/q", zid(0xCC), complete),
            "complete flipped false->true -> CHANGE (must re-flood)",
        );
        assert!(
            !qabls.register("demo/q", zid(0xCC), complete),
            "same complete value again -> no change",
        );
    }

    #[test]
    fn matching_entries_yields_the_per_peer_value_for_best_matching() {
        // The value-bearing accessor BestMatching reads (atom 3): each matching
        // (declaration, peer) pair WITH its stored QueryableInfo, one tuple PER
        // declaration (no peer dedup — the per-declaration completeness is what
        // the select needs), self excluded.
        let mut qabls: LinkstatepeerInterest<QueryableInfo> = LinkstatepeerInterest::new(keys());
        let complete = QueryableInfo {
            complete: true,
            distance: 0,
        };
        let incomplete = QueryableInfo {
            complete: false,
            distance: 0,
        };
        qabls.register("demo/**", zid(0xAA), complete); // wildcard, complete
        qabls.register("demo/q", zid(0xBB), incomplete); // literal, incomplete
        let me = zid(0x05);
        qabls.register("demo/q", me, complete); // self — excluded below

        let mut got: Vec<(String, Zid, QueryableInfo)> = qabls
            .matching_entries("demo/q", Some(&me))
            .into_iter()
            .map(|(decl, peer, info)| (decl.to_owned(), peer, *info))
            .collect();
        got.sort_by_key(|(_decl, peer, _info)| *peer);
        assert_eq!(
            got,
            vec![
                ("demo/**".to_owned(), zid(0xAA), complete),
                ("demo/q".to_owned(), zid(0xBB), incomplete),
            ],
            "the wildcard (complete) and the literal (incomplete) declarations both \
             match demo/q with their OWN per-peer value; the self declaration is excluded",
        );
        assert!(
            qabls.matching_entries("other/key", None).is_empty(),
            "a non-intersecting target matches no declaration",
        );
    }

    #[test]
    fn a_literal_subscription_stays_exact() {
        let mut subs = subs();
        subs.register("demo/data", zid(0xAA), ());
        assert_eq!(subs.interested("demo/data"), vec![zid(0xAA)]);
        assert!(
            subs.interested("demo/other").is_empty(),
            "a sibling key has no interest"
        );
        assert!(
            subs.interested("demo").is_empty(),
            "a prefix key does not match a literal subscription"
        );
    }

    #[test]
    fn a_wildcard_subscription_attracts_a_concrete_publish() {
        let mut subs = subs();
        subs.register("demo/**", zid(0xAA), ());
        subs.register("demo/*", zid(0xBB), ());
        subs.register("other/**", zid(0xCC), ());
        let mut got = subs.interested("demo/data");
        got.sort();
        assert_eq!(
            got,
            vec![zid(0xAA), zid(0xBB)],
            "demo/** and demo/* cover demo/data; other/** does not"
        );
        assert_eq!(
            subs.interested("demo/a/b"),
            vec![zid(0xAA)],
            "only ** spans the extra chunk"
        );
        assert_eq!(
            subs.interested_remote("demo/data", &zid(0xAA)),
            vec![zid(0xBB)],
            "wildcard match minus the self subscriber AA"
        );
    }

    #[test]
    fn a_peer_matching_via_two_patterns_appears_once() {
        let mut subs = subs();
        subs.register("demo/**", zid(0xAA), ());
        subs.register("demo/data", zid(0xAA), ());
        assert_eq!(
            subs.interested("demo/data"),
            vec![zid(0xAA)],
            "peer AA matches both keys but appears once"
        );
    }

    #[test]
    fn remove_peer_drops_interest_across_all_keys() {
        let mut subs = subs();
        subs.register("a", zid(0xAA), ());
        subs.register("b", zid(0xAA), ());
        subs.register("b", zid(0xBB), ());
        let dropped = subs.remove_peer(&zid(0xAA));
        assert_eq!(dropped, 2, "peer AA was interested in both keys");
        assert!(
            subs.interested("a").is_empty(),
            "sole-subscriber key 'a' pruned"
        );
        assert_eq!(
            subs.interested("b"),
            vec![zid(0xBB)],
            "shared key 'b' survives with the remaining peer"
        );
        assert_eq!(subs.remove_peer(&zid(0xAA)), 0, "no-op for an absent peer");
    }

    #[test]
    fn withdraw_removes_one_key_and_reports_change() {
        let mut subs = subs();
        subs.register("a", zid(0xAA), ());
        subs.register("b", zid(0xAA), ());
        assert!(subs.withdraw("a", &zid(0xAA)), "peer was interested in 'a'");
        assert!(
            subs.interested("a").is_empty(),
            "sole-subscriber key 'a' pruned"
        );
        assert_eq!(
            subs.interested("b"),
            vec![zid(0xAA)],
            "co-subscribed key 'b' survives",
        );
    }

    #[test]
    fn withdraw_keeps_a_co_interested_peer() {
        let mut subs = subs();
        subs.register("k", zid(0xAA), ());
        subs.register("k", zid(0xBB), ());
        assert!(subs.withdraw("k", &zid(0xAA)));
        assert_eq!(
            subs.interested("k"),
            vec![zid(0xBB)],
            "key 'k' survives with the remaining peer BB",
        );
    }

    #[test]
    fn withdraw_is_idempotent_for_absent_interest() {
        let mut subs = subs();
        subs.register("k", zid(0xAA), ());
        assert!(!subs.withdraw("k", &zid(0xBB)), "BB never declared 'k'");
        assert!(
            !subs.withdraw("other", &zid(0xAA)),
            "no interest in an unknown key",
        );
        assert!(subs.withdraw("k", &zid(0xAA)), "AA's real interest removed");
        assert!(
            subs.interested("k").is_empty(),
            "sole subscriber pruned the key"
        );
        assert!(
            !subs.withdraw("k", &zid(0xAA)),
            "key already pruned -> no change"
        );
    }

    #[test]
    fn subscriptions_snapshots_every_keyexpr_peer_pair() {
        let mut subs = subs();
        subs.register("demo/a", zid(0xAA), ());
        subs.register("demo/a", zid(0xBB), ());
        subs.register("demo/b", zid(0xAA), ());
        let mut got = subs.entries();
        got.sort();
        // Value-bearing (R311uq): the subscription value is the unit ().
        let mut want = vec![
            ("demo/a".to_owned(), zid(0xAA), ()),
            ("demo/a".to_owned(), zid(0xBB), ()),
            ("demo/b".to_owned(), zid(0xAA), ()),
        ];
        want.sort();
        assert_eq!(got, want);
        assert!(
            LinkstatepeerInterest::<()>::new(keys())
                .entries()
                .is_empty(),
            "an empty table yields no entries"
        );
    }

    #[test]
    fn entries_carry_the_per_peer_queryable_info() {
        // R311uq — entries() is value-bearing so the tree-change re-advertise can
        // carry a queryable's completeness onto a late-joining branch.
        let mut qabls: LinkstatepeerInterest<QueryableInfo> = LinkstatepeerInterest::new(keys());
        let complete = QueryableInfo {
            complete: true,
            distance: 0,
        };
        qabls.register("demo/q", zid(0xAA), complete);
        assert_eq!(
            qabls.entries(),
            vec![("demo/q".to_owned(), zid(0xAA), complete)],
            "the entry carries the peer's QueryableInfo, not just the (key, peer) pair",
        );
    }

    #[test]
    fn count_totals_every_keyexpr_peer_pair_without_cloning() {
        // count() is the cardinality of entries() (B-d): the readiness witnesses
        // need only "how many declarations", so they must NOT clone every
        // (keyexpr, zid, value) triple just to read its length.
        let mut subs = subs();
        assert_eq!(subs.count(), 0, "an empty table holds nothing");
        subs.register("demo/a", zid(0xAA), ());
        subs.register("demo/a", zid(0xBB), ()); // same key, second peer
        subs.register("demo/b", zid(0xAA), ()); // second key, first peer again
        assert_eq!(
            subs.count(),
            3,
            "three (keyexpr, peer) registrations across two keys",
        );
        assert_eq!(
            subs.count(),
            subs.entries().len(),
            "count() is exactly entries().len(), minus the owned clone",
        );
        assert!(
            subs.withdraw("demo/a", &zid(0xAA)),
            "AA drops out of demo/a"
        );
        assert_eq!(
            subs.count(),
            2,
            "a per-key withdraw removes one registration"
        );
        subs.remove_peer(&zid(0xAA)); // drops the remaining demo/b:AA
        assert_eq!(
            subs.count(),
            1,
            "the sole survivor is demo/a:BB after AA is purged everywhere",
        );
    }

    #[test]
    fn count_moves_on_a_new_or_gone_peer_only() {
        let mut qabls: LinkstatepeerInterest<QueryableInfo> = LinkstatepeerInterest::new(keys());
        let incomplete = QueryableInfo {
            complete: false,
            distance: 0,
        };
        let complete = QueryableInfo {
            complete: true,
            distance: 0,
        };
        assert!(qabls.register("demo/q", zid(0xAA), incomplete));
        assert!(
            qabls.register("demo/q", zid(0xAA), complete),
            "a changed value is a change"
        );
        assert_eq!(qabls.count(), 1, "but not a second registration");
        assert!(!qabls.register("demo/q", zid(0xAA), complete));
        assert_eq!(qabls.count(), 1, "nor is a redundant re-declare");
        assert!(
            !qabls.withdraw("demo/q", &zid(0xBB)),
            "BB never declared it"
        );
        assert!(!qabls.withdraw("demo/r", &zid(0xAA)), "nor AA another key");
        assert_eq!(qabls.count(), 1, "a withdraw of nothing drops nothing");
        assert!(qabls.remove_peer_keys(&zid(0xBB)).is_empty());
        assert_eq!(qabls.count(), 1, "a purge of an unknown peer drops nothing");
        assert_eq!(qabls.remove_peer_keys(&zid(0xAA)).len(), 1);
        assert_eq!(qabls.count(), 0, "the purge dropped the one registration");
    }

    #[test]
    fn interested_remote_filters_out_self() {
        let mut subs = subs();
        let me = zid(0x05);
        subs.register("k", me, ());
        subs.register("k", zid(0xAA), ());
        let mut all = subs.interested("k");
        all.sort();
        assert_eq!(
            all,
            vec![zid(0x05), zid(0xAA)],
            "interested() is the single set: self + remote"
        );
        assert_eq!(
            subs.interested_remote("k", &me),
            vec![zid(0xAA)],
            "interested_remote() drops self, keeps the remote peer",
        );
        subs.register("self-only", me, ());
        assert!(
            subs.interested_remote("self-only", &me).is_empty(),
            "a self-only subscription yields no remote direction",
        );
    }

    #[test]
    fn a_trailing_slash_target_matches_no_peer() {
        let mut subs = subs();
        subs.register("demo/**", zid(0xAA), ());
        assert!(
            subs.interested("demo/data/").is_empty(),
            "a trailing-slash target intersects no subscription",
        );
        assert_eq!(
            subs.interested("demo/data"),
            vec![zid(0xAA)],
            "the well-formed key still matches the `**` subscription",
        );
    }
}
