// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FUTURE-mode declare-interest store (R311y146 subs; R311y150 generalized to
//! queryables) — the per-forwarder record of which CLIENT faces declared a FUTURE
//! (`f()`) `Interest`, and which declarations wz has already pushed back to them.
//!
//! ## Why this exists
//!
//! A zenoh(-pico) PUBLISHER/QUERIER keeps a WRITE-FILTER that drops its own
//! puts/gets locally until it receives a matching `DeclareSubscriber`/
//! `DeclareQueryable` (pico `net/filtering.c`). Its declare-`Interest` is
//! `RESTRICTED | CURRENT | AGGREGATE | FUTURE` for a client (`filtering.c:231-234`).
//! The CURRENT part is answered by the forwarder's `respond_to_interest` current
//! dump; the FUTURE part means: when a matching subscriber/queryable is LEARNED
//! LATER, PROACTIVELY push a declaration to the publisher/querier so its filter
//! deactivates — closing the pub-BEFORE-sub / querier-BEFORE-queryable hole (an
//! empty current dump would otherwise leave the filter armed forever).
//!
//! wz previously DROPPED the FUTURE bit (`respond_to_interest` early-returned on
//! `!interest.c()` and never read `f()`); this store is the FUTURE half.
//!
//! ## The value parameter `V` (subs vs queryables)
//!
//! The SUBSCRIBER plane is presence-only: a `DeclareSubscriber` carries no value,
//! so once pushed it is never re-pushed (`V = ()`, [`FutureSubStore`]). The
//! QUERYABLE plane is VALUE-AWARE: a `DeclareQueryable` carries a [`QueryableInfo`]
//! (`complete` + `distance`), and a `Z_QUERY_TARGET_ALL_COMPLETE` querier's filter
//! deactivates only on a `msg->is_complete` reply (`filtering.c:206`). So when the
//! FOLDED completeness of a matched keyexpr flips `false -> true`, wz must RE-push
//! the same declaration id carrying the new value (zenoh
//! `linkstate_peer/queries.rs:180-198` `current.unwrap().1 != info`, reusing
//! `current.0`) — else the ALL_COMPLETE querier black-holes. `V = QueryableInfo`
//! ([`FutureQablStore`]) makes [`pushes_for_new`](FutureInterestStore::pushes_for_new)
//! re-emit on a value change; `V = ()` degenerates to presence-only (a `()` value
//! never differs, so the qabl re-push logic is provably inert for subs).
//!
//! The pushed value MUST be the RE-FOLDED merged info (the fold over every matching
//! queryable source — zenoh's `local_qabl_info`), NOT a single source's raw info:
//! pushing a second source's incomplete info while a complete source is still
//! present would DOWNGRADE the querier's view (`merge` is OR-complete) and re-arm
//! an ALL_COMPLETE filter. The forwarder recomputes the fold at each push site.
//!
//! ## The zenoh mapping (bundled per face on purpose)
//!
//! - `ClientFutureInterests::interests` = zenoh's per-`FaceState`
//!   `remote_interests` (the interests a face declared), filtered to FUTURE
//!   declare interests. Keyed by the soliciting `interest_id` so an inbound
//!   `Interest(Final)` (pico sends one on every publisher/querier drop —
//!   `net/primitives.c:_z_remove_interest`) removes exactly one.
//! - `ClientFutureInterests::pushed` = zenoh's `face_hat.local_subs` /
//!   `local_qabls` (`reply keyexpr -> (decl id, last-declared value, aggregate)`). Seeded by
//!   the current dump and by every FUTURE push; read for the value-diff re-push
//!   decision and to keep the `(decl_id, peer)` a pico write-filter target is keyed
//!   on (`filtering.c:202`) consistent for the deferred undeclare-push.
//!
//! Two parallel `FaceId`-keyed maps can drift apart; the two live in ONE per-face
//! struct so a single [`FutureInterestStore::purge_face`] on `deregister` covers
//! both — and the sub and qabl stores are ONE generic type, so the invariant is
//! enforced once for both planes (mirroring the y144 `emit_current_interest_replies`
//! `<V>` lift, which already unifies the sub/qabl current-dump emit on this same
//! `V=() / V=QueryableInfo` split).
//!
//! ## Deferred: match-all + undeclare-push
//!
//! A match-all (`r()==false`) future interest is NOT stored — the current dump
//! defers match-all, and storing it would push every new declaration with no
//! current-dump parity; pico always sets RESTRICTED so this is not a live gap.
//!
//! The undeclare-push (a declaration WITHDRAWN clears `pushed` + re-arms the filter,
//! zenoh `propagate_forget_simple_subscription/_queryable`) is a SEPARATE unit
//! (R311y151). It reaches every face `pushed` names, whether or not an interest of the face is
//! still live: ending an interest keeps what was declared to the face (see
//! [`remove_interest`](FutureInterestStore::remove_interest)).
//!
//! ## Persistent, and written only where it changes
//!
//! The store is part of the router's tables, which the `snapshot` value of the
//! `routing-table-sharing` policy copies as a version and writes as the next one
//! (`docs/router-table-snapshots.md`, phase 6). Every map in it is a
//! `PersistentMap`, so a copy shares the store and a write copies the path to what it
//! changes. The walkers that answer a declaration or a withdrawal therefore read first and
//! then write only the faces they push to or forget on: writing through every face, as a
//! mutable walk does, would copy every face of a shared version.
//!
//! ## Indexed by keyexpr
//!
//! A walker does not try every face. Every interest is indexed under its target and every
//! pushed reply under its keyexpr (`KeyexprIndex`, a persistent trie of chunks), and a
//! declaration or a withdrawal reads from the index the faces whose interests or replies may
//! meet its keyexpr, then refines each with the exact matcher the full scan used. Trying every
//! face made each declaration cost as many tries as faces were up: an interest took 152 us at
//! 2,048 faces and takes 1 to 3 us with the index (`docs/router-table-snapshots.md`, section
//! 6.4). The faces a walker yields come in face order.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::keyexpr_match::keyexpr_intersects_text;
use wz_session_core::queryable_info::QueryableInfo;

use crate::face::FaceId;
use crate::hash::RemoteKeyHasher;
use crate::keyexpr_index::KeyexprIndex;
use crate::persistent_map::{AssignedKeyMap, PersistentMap};

/// The subscriber-plane store: presence-only (no value), so a pushed
/// `DeclareSubscriber` is never re-pushed.
pub type FutureSubStore = FutureInterestStore<()>;

/// The queryable-plane store: value-aware over [`QueryableInfo`], so a completeness
/// flip `false -> true` re-pushes the same id carrying the new (folded) value.
pub type FutureQablStore = FutureInterestStore<QueryableInfo>;

/// One CLIENT face's declared FUTURE interest: the RESOLVED literal target keyexpr
/// and whether the interest is AGGREGATE (a match reply is keyed on the interest
/// keyexpr, not the concrete declaration — pico matches an aggregate interest's
/// replies by keyexpr EQUALITY). Value-agnostic: the same shape for subs and qabls
/// (the value lives on the `ClientFutureInterests::pushed` side, not here).
#[derive(Debug, Clone)]
struct FutureInterest {
    target: String,
    aggregate: bool,
}

/// What a face was told for one reply keyexpr: one entry of upstream's `local_subs` /
/// `local_qabls` / `local_tokens`.
#[derive(Debug, Clone, Copy)]
struct Declared<V> {
    /// The decl id the face was told the reply under.
    id: u64,
    /// The value last declared with it.
    value: V,
    /// Whether the reply was declared for an aggregate interest, and so stands for everything
    /// its keyexpr meets. Kept with the entry because the entry outlives the interest: upstream
    /// keeps an aggregated resource, and what it aggregates, after the interest that made it ends
    /// (`zenoh/src/net/routing/dispatcher/local_resources.rs` @ `fn remove_simple_resource(`).
    aggregate: bool,
}

/// Which ROLE a face holds this store's entry under, and therefore whether the
/// push paths may reach it.
///
/// R2694 — upstream keeps ONE `remote_interests` per face and scopes its pushing
/// elsewhere; this enum is how wz says the same thing in one table. Before it,
/// mesh-face interests lived in a SECOND record beside this one, and the
/// duplicate lifecycle is what broke: that record could neither remove on
/// `Interest(Final)` nor replace on a re-declare, because it had thrown the
/// interest id away. Folding it in here makes all three of those operations the
/// ones this type already implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterestOrigin {
    /// A CLIENT face. Push paths reach it: zenoh pushes future declarations to
    /// `whatami == Client` faces, which is what those paths implement.
    Client,
    /// A MESH face, recorded for ADMIN REPORTING ONLY (§5.23's `publisher` /
    /// `querier` legs).
    ///
    /// ⛔ Push paths must NOT reach it. The mesh plane is already serviced by
    /// `flood_to_tree_children`, so pushing here would emit a DUPLICATE
    /// declaration — which is why this is a role tag rather than a widening of
    /// the admission's `is_client` gate. Fixing a REPORT by changing the data
    /// plane is the trade this distinction exists to refuse.
    Mesh,
    /// A face of a region the pin's PEER hat serves on a ROUTER node's south side: a peer of a
    /// group the node is the gateway of. Push paths reach it, as for a client, and for the same
    /// reason: the pin's peer hat sends a face a declaration only when the face is north-bound or
    /// holds a matching interest
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn maybe_propagate_subscriber`). A face
    /// north of the node is told unasked, and is not kept here.
    ///
    /// It differs from a [`Client`](Self::Client) in what a push may carry: the peers of one
    /// region are linked to one another and told what each declares there, so a declaration
    /// that a peer of the region made is never pushed to another face of the same region (the
    /// `reaches` filter of [`FutureInterestStore::pushes_for_new_in`]).
    PeerHat,
}

impl InterestOrigin {
    /// Whether the push paths may reach a face held under this role.
    fn is_pushed_to(self) -> bool {
        matches!(self, Self::Client | Self::PeerHat)
    }
}

/// One face's FUTURE interests + the declarations already pushed to it. See
/// the module docs for the zenoh mapping. `V` is `()` for subs, [`QueryableInfo`]
/// for queryables.
#[derive(Debug, Clone)]
struct FaceFutureInterests<V> {
    /// Whether the push paths may reach this face — see [`InterestOrigin`].
    origin: InterestOrigin,
    /// Declared FUTURE interests, keyed by the soliciting `interest_id`.
    interests: PersistentMap<u64, FutureInterest>,
    /// What was declared to this face, by reply keyexpr (zenoh `face_hat.local_subs` /
    /// `local_qabls`). Seeded by the current dump (get-or-alloc, so a redundant re-declare
    /// REUSES the id) and by each FUTURE push, and emptied only by a retraction or by the face
    /// going down: the face holds each entry as a row until it is retracted, whether or not an
    /// interest still asks. The value drives the re-push decision (a change re-pushes the SAME
    /// id).
    pushed: PersistentMap<String, Declared<V>>,
    /// Per-face monotonic decl-id source. Ids start at 1 (0 is a NON-future
    /// current-dump reply id and pico's declarations-propagation sentinel, so any
    /// interned id is `>= 1`) and are not recycled while the entry lives. The entry is dropped
    /// only once the face holds no interest and nothing declared, so an id the face may still
    /// hold a row under is never handed out again.
    next_id: u64,
}

impl<V> FaceFutureInterests<V> {
    /// A face's empty entry, its maps hashing under the router's `hasher`: the interest ids and
    /// the reply keyexprs are the client's to choose. `Client` is the ROLE an entry starts in
    /// because it is the one the push paths may reach: a face whose role was never stated must
    /// not silently become admin-only and lose its pushes.
    fn new(hasher: RemoteKeyHasher) -> Self {
        Self {
            origin: InterestOrigin::Client,
            interests: PersistentMap::with_hasher(hasher),
            pushed: PersistentMap::with_hasher(hasher),
            next_id: 0,
        }
    }
}

impl<V: Copy + PartialEq> FaceFutureInterests<V> {
    /// Whether the face holds no interest and was told nothing: an entry that carries nothing
    /// and is dropped.
    fn is_idle(&self) -> bool {
        self.interests.is_empty() && self.pushed.is_empty()
    }

    /// The id `reply_ke` was declared to this face under, when it was declared with `value`
    /// already: whether interning it would push.
    fn interned_as(&self, reply_ke: &str, value: V) -> Option<u64> {
        self.pushed
            .get(reply_ke)
            .and_then(|declared| (declared.value == value).then_some(declared.id))
    }

    /// [`interned_as`](Self::interned_as), when interning would also record nothing: the
    /// answer [`intern`](Self::intern) gives without writing anything.
    fn settled_as(&self, reply_ke: &str, value: V) -> Option<u64> {
        let aggregate = self.asks_aggregate(reply_ke);
        self.pushed.get(reply_ke).and_then(|declared| {
            (declared.value == value && (declared.aggregate || !aggregate)).then_some(declared.id)
        })
    }

    /// Get-or-allocate the decl id for `reply_ke` carrying `value`, returning
    /// `(id, should_push)`. `should_push` is `true` when the reply ke is NEW (first
    /// declaration) or its value CHANGED (a value-aware re-push, same id, updated
    /// value); `false` when the same value was already declared (dedup). For
    /// `V = ()` a value never changes, so `should_push == is_new` — presence-only,
    /// the subscriber behavior. A dedup writes nothing, unless an aggregate interest of the
    /// face now asks for a reply that was not declared as one, which it records.
    fn intern(&mut self, reply_ke: &str, value: V) -> (u64, bool) {
        if let Some(id) = self.settled_as(reply_ke, value) {
            return (id, false);
        }
        let aggregate = self.asks_aggregate(reply_ke);
        match self.pushed.get_mut(reply_ke) {
            Some(declared) => {
                let changed = declared.value != value;
                declared.value = value;
                declared.aggregate |= aggregate;
                (declared.id, changed)
            }
            None => {
                self.next_id += 1;
                let id = self.next_id;
                self.pushed.insert(
                    reply_ke.to_owned(),
                    Declared {
                        id,
                        value,
                        aggregate,
                    },
                );
                (id, true)
            }
        }
    }

    /// The reply keyexprs this face's interests want for a newly-learned `new_ke`, each
    /// tagged with whether it aggregates. A key that one interest aggregates and another
    /// asks for as a resource is the aggregate, so that it is folded once.
    fn reply_kes_for(&self, new_ke: &str) -> Vec<(String, bool)> {
        let mut reply_kes: Vec<(String, bool)> = Vec::new();
        for interest in self.interests.values() {
            if keyexpr_intersects_text(new_ke, &interest.target) {
                let reply_ke = if interest.aggregate {
                    interest.target.as_str()
                } else {
                    new_ke
                };
                match reply_kes.iter_mut().find(|(ke, _)| ke == reply_ke) {
                    Some((_, aggregate)) => *aggregate |= interest.aggregate,
                    None => reply_kes.push((reply_ke.to_owned(), interest.aggregate)),
                }
            }
        }
        reply_kes
    }

    /// Whether `reply_ke` is the target of an aggregate interest this face holds now.
    fn asks_aggregate(&self, reply_ke: &str) -> bool {
        self.interests
            .values()
            .any(|interest| interest.aggregate && interest.target == reply_ke)
    }

    /// Whether the reply `reply_ke` stands for everything its keyexpr meets: it was declared
    /// for an aggregate interest, which stays so after the interest ends, or an aggregate
    /// interest of this face asks for it now.
    fn aggregates(&self, reply_ke: &str) -> bool {
        self.pushed
            .get(reply_ke)
            .is_some_and(|declared| declared.aggregate)
            || self.asks_aggregate(reply_ke)
    }
}

/// The per-forwarder FUTURE-mode declare-interest store — the wz analogue of
/// zenoh's per-`FaceState` `remote_interests` + `face_hat.local_subs`/`local_qabls`,
/// keyed by [`FaceId`]. Both forwarders (router + peer) own one per plane
/// ([`FutureSubStore`] + [`FutureQablStore`]); the store logic is shared here.
///
/// Holds BOTH roles — see [`InterestOrigin`]. The push paths walk only the
/// `Client` ones, through the single private `push_faces` filter.
#[derive(Debug, Clone)]
pub struct FutureInterestStore<V> {
    by_face: AssignedKeyMap<FaceId, FaceFutureInterests<V>>,
    /// Every stored interest, `(face, interest id)`, under its target: the faces a declaration
    /// may meet an interest of, found without trying every face's interests (see the module
    /// documentation). Written with a face's `interests`, always.
    by_target: KeyexprIndex<(FaceId, u64)>,
    /// Every pushed reply keyexpr, `(face, reply keyexpr)`, under that keyexpr: what a
    /// withdrawal may un-back, found the same way. Written with a face's `pushed`, always.
    by_reply: KeyexprIndex<(FaceId, String)>,
    /// The keys of the router the store belongs to, which a face's entry is made with.
    hasher: RemoteKeyHasher,
}

impl<V> FutureInterestStore<V> {
    /// An empty store of the router whose keys are `hasher`.
    pub fn new(hasher: RemoteKeyHasher) -> Self {
        Self {
            by_face: AssignedKeyMap::default(),
            by_target: KeyexprIndex::new(hasher),
            by_reply: KeyexprIndex::new(hasher),
            hasher,
        }
    }

    /// How many interests the store holds, of every face and every role: the rows a node's limit
    /// on the future interests it holds counts.
    pub fn interests(&self) -> usize {
        self.by_target.len()
    }

    /// Whether `face` holds an interest under `interest_id`: storing one under it again replaces
    /// it and adds no row.
    pub fn holds_interest(&self, face: FaceId, interest_id: u64) -> bool {
        self.by_face
            .get(&face)
            .is_some_and(|state| state.interests.contains_key(&interest_id))
    }

    /// `face`'s entry, for writing, made empty first if the face holds none.
    fn face_entry(&mut self, face: FaceId) -> &mut FaceFutureInterests<V>
    where
        V: Clone,
    {
        let hasher = self.hasher;
        self.by_face
            .get_mut_or_insert_with(face, || FaceFutureInterests::new(hasher))
    }
}

impl<V: Copy + PartialEq> FutureInterestStore<V> {
    /// The entries of `faces` the PUSH paths may reach — the filter
    /// [`pushes_for_new`](Self::pushes_for_new),
    /// [`forgets_for_withdrawn`](Self::forgets_for_withdrawn) and
    /// [`re_pushes_for_withdrawn`](Self::re_pushes_for_withdrawn) share. Each finds in an index
    /// the faces it may concern, reads through this what to change, and then writes the faces it
    /// chose (see the module documentation).
    ///
    /// ⛔ THOSE THREE MUST GO THROUGH THIS, never `by_face` directly, and
    /// `by_face` is private so that they can be made to. A fourth push walker
    /// added later reaches for this by construction — which is the point: the
    /// role filter lives in ONE place instead of being an `if` each caller has
    /// to remember. Forgetting it would put a mesh face on a push path and emit
    /// duplicate declarations onto a plane `flood_to_tree_children` already
    /// serves, which is a DATA-plane fault, strictly worse than the reporting
    /// gap this whole arrangement exists to close.
    fn push_faces_among(
        &self,
        faces: impl IntoIterator<Item = FaceId>,
    ) -> impl Iterator<Item = (FaceId, &FaceFutureInterests<V>)> {
        faces.into_iter().filter_map(|face| {
            let state = self
                .by_face
                .get(&face)
                .expect("a face an index names holds an entry");
            state.origin.is_pushed_to().then_some((face, state))
        })
    }

    /// The faces holding an interest whose target may intersect `keyexpr`, each once, in order:
    /// the index's candidates, which the caller refines with the exact matcher.
    fn faces_asking_about(&self, keyexpr: &str) -> Vec<FaceId> {
        // Every declaration and withdrawal asks, and most nodes hold no future interest.
        if self.by_target.is_empty() {
            return Vec::new();
        }
        let mut faces: Vec<FaceId> = self
            .by_target
            .intersecting(keyexpr)
            .into_iter()
            .map(|(face, _)| *face)
            .collect();
        faces.sort_unstable();
        faces.dedup();
        faces
    }

    /// The `(face, reply keyexpr)` pushes whose reply keyexpr may intersect `keyexpr`, in order:
    /// the index's candidates, which the caller refines with the exact matcher.
    fn pushes_about(&self, keyexpr: &str) -> Vec<(FaceId, String)> {
        if self.by_reply.is_empty() {
            return Vec::new();
        }
        let mut pushes: Vec<(FaceId, String)> = self
            .by_reply
            .intersecting(keyexpr)
            .into_iter()
            .cloned()
            .collect();
        pushes.sort_unstable();
        pushes
    }

    /// Intern `reply_ke` with `value` on `face` ([`FaceFutureInterests::intern`]), indexing the
    /// reply keyexpr when it is new to the face.
    fn intern_at(&mut self, face: FaceId, reply_ke: &str, value: V) -> (u64, bool) {
        let state = self.face_entry(face);
        let fresh = !state.pushed.contains_key(reply_ke);
        let interned = state.intern(reply_ke, value);
        if fresh {
            let indexed = self.by_reply.insert(reply_ke, (face, reply_ke.to_owned()));
            debug_assert!(indexed, "a reply new to the face is new to the index");
        }
        interned
    }

    /// Forget the push of `reply_ke` to `face`, with its index entry, returning the id it was
    /// declared under. A face left with no interest and nothing declared is dropped.
    fn forget_at(&mut self, face: FaceId, reply_ke: &str) -> Option<u64> {
        let state = self.by_face.get_mut(&face)?;
        let declared = state.pushed.remove(reply_ke)?;
        let idle = state.is_idle();
        let unindexed = self.by_reply.remove(reply_ke, &(face, reply_ke.to_owned()));
        debug_assert!(unindexed, "a held reply is indexed");
        if idle {
            self.drop_face(face);
        }
        Some(declared.id)
    }

    /// Record `face`'s interest `interest_id` in `target`, under `origin` when one is given, and
    /// index it; a re-declare of the same id replaces the interest and its index entry.
    fn store_with(
        &mut self,
        face: FaceId,
        interest_id: u64,
        target: String,
        aggregate: bool,
        origin: Option<InterestOrigin>,
    ) {
        let indexed = target.clone();
        let state = self.face_entry(face);
        if let Some(origin) = origin {
            state.origin = origin;
        }
        let replaced = state
            .interests
            .insert(interest_id, FutureInterest { target, aggregate });
        if let Some(old) = replaced {
            self.by_target.remove(&old.target, &(face, interest_id));
        }
        self.by_target.insert(&indexed, (face, interest_id));
    }

    /// Drop `face`'s entry with every index entry it holds, saying whether it held one.
    fn drop_face(&mut self, face: FaceId) -> bool {
        let Some(state) = self.by_face.remove(&face) else {
            return false;
        };
        for (interest_id, interest) in state.interests.iter() {
            self.by_target
                .remove(&interest.target, &(face, *interest_id));
        }
        for reply_ke in state.pushed.keys() {
            self.by_reply.remove(reply_ke, &(face, reply_ke.clone()));
        }
        true
    }

    /// Record a CLIENT face's FUTURE interest for `target` (a resolved literal; a
    /// match-all interest is not stored — see the module docs). Keyed by
    /// `interest_id`; a re-declare of the same id is last-wins.
    pub fn store_interest(
        &mut self,
        face: FaceId,
        interest_id: u64,
        target: String,
        aggregate: bool,
    ) {
        self.store_with(face, interest_id, target, aggregate, None);
    }

    /// Record a MESH face's FUTURE interest, for ADMIN REPORTING ONLY (R2694).
    ///
    /// Identical bookkeeping to [`store_interest`](Self::store_interest) — same
    /// `interest_id` key, so the same last-wins replace and the same
    /// [`remove_interest`](Self::remove_interest) teardown apply — and it differs
    /// ONLY in the role it stamps, which keeps the face off every push path.
    ///
    /// ⚠ A SEPARATE METHOD rather than a `bool` on the one above, deliberately:
    /// `store_interest(face, id, t, agg, true)` tells a reader nothing at the
    /// call site, and the call sites are exactly where the distinction has to be
    /// obvious. The two admissions sit a dozen lines apart in the same function.
    pub fn store_reporting_only_interest(
        &mut self,
        face: FaceId,
        interest_id: u64,
        target: String,
        aggregate: bool,
    ) {
        self.store_with(
            face,
            interest_id,
            target,
            aggregate,
            Some(InterestOrigin::Mesh),
        );
    }

    /// Record the FUTURE interest of a face of a south PEER-hat region of a router node. Same
    /// bookkeeping as [`store_interest`](Self::store_interest); the role it stamps is
    /// [`InterestOrigin::PeerHat`], which lets the push paths reach the face with the one
    /// restriction that role carries.
    pub fn store_peer_hat_interest(
        &mut self,
        face: FaceId,
        interest_id: u64,
        target: String,
        aggregate: bool,
    ) {
        self.store_with(
            face,
            interest_id,
            target,
            aggregate,
            Some(InterestOrigin::PeerHat),
        );
    }

    /// Get-or-allocate the decl id the CURRENT-dump reply of a FUTURE interest
    /// carries for `reply_ke` (with the folded `value`), seeding `pushed` so a later
    /// FUTURE push of the same ke dedups (subs) or re-pushes on a value change
    /// (qabls). Always returns an id (the current dump reports the declaration
    /// whether or not the id is new). Call only after
    /// [`store_interest`](Self::store_interest) for the same face; an existing
    /// entry's id is reused (redundant re-declare stays idempotent on pico), and its
    /// stored value is REFRESHED to `value` so the seed matches what the dump emitted.
    pub fn intern_current_reply(&mut self, face: FaceId, reply_ke: &str, value: V) -> u64 {
        if let Some(id) = self
            .by_face
            .get(&face)
            .and_then(|state| state.settled_as(reply_ke, value))
        {
            return id;
        }
        self.intern_at(face, reply_ke, value).0
    }

    /// A newly-learned declaration `new_ke` sourced at `origin` (`None` for a
    /// self-originated local declaration, which has no inbound face) — return the
    /// `(face, reply keyexpr, decl id, value)` FUTURE pushes to emit: one per stored
    /// interest whose target INTERSECTS `new_ke`, on a face other than `origin`,
    /// whose reply keyexpr (the interest ke for an aggregate interest, else
    /// `new_ke`) is NEW to that face OR whose value CHANGED.
    ///
    /// `value_of(reply_ke)` yields the value to declare for a given reply keyexpr —
    /// for the queryable plane this MUST be the RE-FOLDED merged [`QueryableInfo`]
    /// over ALL current matching queryables for THAT reply keyexpr (zenoh's
    /// `local_qabl_info`), which differs between an aggregate reply (folded over the
    /// whole interest target) and a concrete reply (folded for `new_ke`) — passing a
    /// single source's raw info would DOWNGRADE an aggregate reply and re-arm an
    /// ALL_COMPLETE filter. For the subscriber plane it is `|_| ()`. Interns each
    /// reply ke (updating the stored value), so a second matching interest on the
    /// same face and any later declaration for the same ke with the same value dedup.
    /// The caller builds the unsolicited `DeclareSubscriber`/`DeclareQueryable(id,
    /// reply_ke, value)` (interest_id `None`, no `I` flag) and sends it to `face`.
    /// `value_of(reply_ke, dest_face)` receives the DESTINATION face so a
    /// queryable-plane fold can EXCLUDE that face's own co-hosted queryable (zenoh's
    /// `local_qabl_info(res, dst_face)` is per-destination, and the wz current dump
    /// likewise excludes the requesting face) — so the CURRENT-dump seed and this
    /// later push are like-for-like and a querier that co-hosts a matching queryable
    /// gets no spurious re-push. The subscriber plane ignores both args (`|_, _, _| ()`).
    pub fn pushes_for_new<F: Fn(&str, FaceId, bool) -> V>(
        &mut self,
        new_ke: &str,
        origin: Option<FaceId>,
        value_of: F,
    ) -> Vec<(FaceId, String, u64, V)> {
        self.pushes_for_new_in(new_ke, origin, |_, _| true, value_of)
    }

    /// [`pushes_for_new`](Self::pushes_for_new) for the faces `reaches` admits, given the face
    /// and the role it is held under. The caller states what the store cannot know: which
    /// region a face is in, so that a declaration made in a region served by the peer hat is
    /// not pushed to another face of it, and which faces a derived declaration of one region
    /// is meant for.
    pub fn pushes_for_new_in<
        R: Fn(FaceId, InterestOrigin) -> bool,
        F: Fn(&str, FaceId, bool) -> V,
    >(
        &mut self,
        new_ke: &str,
        origin: Option<FaceId>,
        reaches: R,
        value_of: F,
    ) -> Vec<(FaceId, String, u64, V)> {
        // Read: the reply kes each face that may hold a matching interest wants and the value
        // each would carry, kept only where interning would push (a new reply ke or a changed
        // value). `reply_kes_for` is the exact match over the face's own interests.
        let mut to_push: Vec<(FaceId, String, V)> = Vec::new();
        for (face, state) in self.push_faces_among(self.faces_asking_about(new_ke)) {
            if origin == Some(face) {
                continue; // never echo a declaration back to the face that sourced it
            }
            if !reaches(face, state.origin) {
                continue;
            }
            for (reply_ke, aggregate) in state.reply_kes_for(new_ke) {
                let value = value_of(&reply_ke, face, aggregate);
                if state.interned_as(&reply_ke, value).is_none() {
                    to_push.push((face, reply_ke, value));
                }
            }
        }
        // Write: only the faces pushed to.
        let mut out = Vec::with_capacity(to_push.len());
        for (face, reply_ke, value) in to_push {
            let (id, should_push) = self.intern_at(face, &reply_ke, value);
            debug_assert!(should_push, "the read kept only what interning pushes");
            out.push((face, reply_ke, id, value));
        }
        out
    }

    /// Remove a FUTURE interest by `interest_id` on `face` — an inbound
    /// `Interest(Final)`. Returns `true` if one was removed.
    ///
    /// Ending an interest removes the interest and nothing else: what was declared to the face
    /// (`pushed`) and the face's id counter stay, even when it was the face's last interest.
    /// The face still holds a row for each declaration it was told, and is told its
    /// retraction when the declaration is withdrawn, as upstream's broker hat removes only
    /// the remote interest
    /// (`zenoh/src/net/routing/hat/broker/interests.rs` @ `fn unregister_interest(`) and
    /// retracts whatever its record of declarations holds, asked for or not
    /// (`zenoh/src/net/routing/hat/broker/pubsub.rs` @ `fn maybe_unpropagate_subscriber(`).
    /// Dropping the record with the last interest would leave the face holding a row no
    /// retraction ever reaches, and would let a later declaration reuse an id the face still
    /// holds. A later interest of the face is answered under the ids already declared, by its
    /// current dump ([`intern_current_reply`](Self::intern_current_reply)).
    ///
    /// The face entry goes once it holds no interest and nothing declared, here or when its
    /// last declaration is retracted ([`forgets_for_withdrawn`](Self::forgets_for_withdrawn)),
    /// and in full when the face goes down ([`purge_face`](Self::purge_face)).
    pub fn remove_interest(&mut self, face: FaceId, interest_id: u64) -> bool {
        // Read first, so that an id the face does not hold writes nothing unless the face
        // holds nothing at all, which drops it.
        let Some(held) = self.by_face.get(&face) else {
            return false;
        };
        if !held.interests.contains_key(&interest_id) {
            if held.is_idle() {
                self.drop_face(face);
            }
            return false;
        }
        let Some(state) = self.by_face.get_mut(&face) else {
            return false;
        };
        let Some(removed) = state.interests.remove(&interest_id) else {
            return false;
        };
        let idle = state.is_idle();
        self.by_target.remove(&removed.target, &(face, interest_id));
        if idle {
            self.drop_face(face);
        }
        true
    }

    /// A declaration for `withdrawn_ke` was WITHDRAWN (R311y151 undeclare-push) —
    /// return the `(face, reply keyexpr, decl id)` UNDECLARE pushes to emit and
    /// REMOVE their now-stale `pushed` entries: one per pushed reply ke that
    /// `withdrawn_ke` could have backed (they INTERSECT) AND is NO LONGER backed
    /// (`!still_backed(reply_ke)`). The caller must run this AFTER the withdrawn
    /// declaration is removed from its routing table, so `still_backed` reflects the
    /// post-withdrawal state (a reply ke backed by ANOTHER declaration must return
    /// `true` and NOT be undeclared — the aggregate multi-backer case). The caller
    /// builds an unsolicited `Undeclare{Subscriber,Queryable}(id)` (interest_id
    /// `None`) and sends it to `face`; clearing `pushed` re-arms the pico write-filter
    /// AND lets a later re-declaration of the ke re-push. A face is told the retraction
    /// whether or not an interest of it is still live, since it holds the row until told
    /// ([`remove_interest`](Self::remove_interest)); a face left with no interest and
    /// nothing declared is dropped here. Value-agnostic — an
    /// undeclare drops the entry regardless of `V` (the qabl value-downgrade on a
    /// PARTIAL withdrawal, where the reply ke stays backed, is a separate unit —
    /// [`re_pushes_for_withdrawn`](Self::re_pushes_for_withdrawn), R311y153 — NOT
    /// touched here, since this method is value-agnostic).
    ///
    /// `still_backed(reply_ke, aggregate)` is told whether the reply ke was declared for, or
    /// is now the target of, an aggregate interest of the face: only such a reply stands for
    /// everything its target meets, so it alone stays backed by a declaration that merely
    /// intersects it. A reply for a resource is backed while something is declared on that
    /// very key.
    pub fn forgets_for_withdrawn<B: Fn(&str, bool) -> bool>(
        &mut self,
        withdrawn_ke: &str,
        still_backed: B,
    ) -> Vec<(FaceId, String, u64)> {
        self.forgets_for_withdrawn_in(withdrawn_ke, |_| true, still_backed)
    }

    /// [`forgets_for_withdrawn`](Self::forgets_for_withdrawn) for the faces `reaches` admits:
    /// the retraction of what self advertised into one region, which the faces of that region
    /// alone were told, and which is backed by what the OTHER regions hold, so the caller's
    /// `still_backed` is that region's.
    pub fn forgets_for_withdrawn_in<R: Fn(FaceId) -> bool, B: Fn(&str, bool) -> bool>(
        &mut self,
        withdrawn_ke: &str,
        reaches: R,
        still_backed: B,
    ) -> Vec<(FaceId, String, u64)> {
        // Read: the pushed reply kes the withdrawal could have un-backed (the withdrawn ke
        // intersects the reply ke) that are now unbacked, by face.
        let mut to_forget: Vec<(FaceId, String)> = Vec::new();
        for (face, reply_ke) in self.pushes_about(withdrawn_ke) {
            let Some((_, state)) = self.push_faces_among([face]).next() else {
                continue;
            };
            if !reaches(face) {
                continue;
            }
            if keyexpr_intersects_text(withdrawn_ke, &reply_ke)
                && !still_backed(&reply_ke, state.aggregates(&reply_ke))
            {
                to_forget.push((face, reply_ke));
            }
        }
        // Write: only the faces forgotten on.
        let mut out = Vec::with_capacity(to_forget.len());
        for (face, reply_ke) in to_forget {
            if let Some(id) = self.forget_at(face, &reply_ke) {
                out.push((face, reply_ke, id));
            }
        }
        out
    }

    /// The faces a withdrawal of `withdrawn_ke` must still be TOLD about although
    /// nothing was ever declared to them for it: a push-reachable face, not in
    /// `announced` (the faces [`forgets_for_withdrawn`](Self::forgets_for_withdrawn)
    /// already retracted by id), holding a FUTURE interest whose target
    /// INTERSECTS `withdrawn_ke`.
    ///
    /// Upstream's `maybe_unpropagate_token` has two arms: the id the face was
    /// declared the token under, else, for a face with a matching token interest
    /// and no such id, a one-shot `UndeclareToken` carrying the keyexpr
    /// (`zenoh/src/net/routing/hat/broker/token.rs` @ `fn maybe_unpropagate_token`,
    /// the `Token has never been declared on this face` branch). The second arm is
    /// reachable: a FUTURE-only interest is answered by no current dump, so a token
    /// that predates it was never interned into `pushed`. Only the token plane has
    /// the arm upstream; the caller is the token withdrawal.
    ///
    /// Read-only, and it walks the same `Client` role the push paths do.
    pub fn unannounced_withdrawals(&self, withdrawn_ke: &str, announced: &[FaceId]) -> Vec<FaceId> {
        self.unannounced_withdrawals_in(withdrawn_ke, announced, |_, origin| {
            origin == InterestOrigin::Client
        })
    }

    /// [`unannounced_withdrawals`](Self::unannounced_withdrawals) for the faces `reaches` admits,
    /// given the face and the role it is held under: the withdrawal of what self advertised into
    /// one region, which the asking faces of that region alone are told.
    pub fn unannounced_withdrawals_in<R: Fn(FaceId, InterestOrigin) -> bool>(
        &self,
        withdrawn_ke: &str,
        announced: &[FaceId],
        reaches: R,
    ) -> Vec<FaceId> {
        self.faces_asking_about(withdrawn_ke)
            .into_iter()
            .filter(|face| {
                let state = self
                    .by_face
                    .get(face)
                    .expect("a face the index names holds an entry");
                reaches(*face, state.origin)
                    && !announced.contains(face)
                    && state
                        .interests
                        .values()
                        .any(|interest| keyexpr_intersects_text(withdrawn_ke, &interest.target))
            })
            .collect()
    }

    /// After a withdrawal, RE-PUSH the value-aware DOWNGRADE — the value-aware twin of
    /// [`forgets_for_withdrawn`](Self::forgets_for_withdrawn) (case c, R311y153). For
    /// each STILL-PRESENT pushed reply ke that INTERSECTS `withdrawn_ke`, re-fold via
    /// `value_of` and, if the value CHANGED, emit `(face, reply keyexpr, decl id,
    /// new_value)` carrying the SAME interned id — the caller re-declares
    /// `DeclareQueryable(id, reply_ke, new_value)` so pico updates the `(decl_id, peer)`
    /// write-filter target in place. Call AFTER
    /// [`forgets_for_withdrawn`](Self::forgets_for_withdrawn) (the FULLY-unbacked reply
    /// kes are removed first, so the survivors this scans are still-backed) AND AFTER
    /// the withdrawn declaration left its routing table (so `value_of` re-folds the
    /// POST-withdrawal survivors). `value_of(reply_ke, dest_face)` receives the
    /// ITERATING face as `dest` — exactly as [`pushes_for_new`](Self::pushes_for_new) —
    /// so a per-destination fold excludes that face's own co-hosted declaration
    /// like-for-like (see `merged_qabl_info` of the tokio engine's router).
    ///
    /// Inert for `V = ()` — a `()` value never differs, so the SUBSCRIBER plane never
    /// downgrades (a `DeclareSubscriber` carries no value; only
    /// [`FutureQablStore`]'s `undeclare_push`
    /// drives this). Iterates `pushed` (the reply kes ALREADY declared to the face —
    /// zenoh `face_hat.local_qabls`), NOT `interests` (that is
    /// [`pushes_for_new`](Self::pushes_for_new)'s ingest domain): only an
    /// already-declared id can be downgraded in place. `intern`'s value-diff is the
    /// analogue of zenoh's `register_router_queryable` -> `propagate_simple_queryable`
    /// re-declare gate `current.unwrap().1 != info` (hat/router/queries.rs:255, reusing
    /// the same id `current.map(|c| c.0)` at :274-276), which fires on a partial
    /// node-removal via the `register_router_queryable(local_router_qabl_info)` call at
    /// queries.rs:930-940.
    pub fn re_pushes_for_withdrawn<F: Fn(&str, FaceId, bool) -> V>(
        &mut self,
        withdrawn_ke: &str,
        value_of: F,
    ) -> Vec<(FaceId, String, u64, V)> {
        // Read: the still-present pushed reply kes intersecting `withdrawn_ke` whose
        // re-folded value differs from the one declared — the same read-then-write shape
        // as `pushes_for_new`.
        let mut to_re_push: Vec<(FaceId, String, V)> = Vec::new();
        for (face, reply_ke) in self.pushes_about(withdrawn_ke) {
            let Some((_, state)) = self.push_faces_among([face]).next() else {
                continue;
            };
            if !keyexpr_intersects_text(withdrawn_ke, &reply_ke) {
                continue;
            }
            let value = value_of(&reply_ke, face, state.aggregates(&reply_ke));
            if state.interned_as(&reply_ke, value).is_none() {
                to_re_push.push((face, reply_ke, value));
            }
        }
        // Write: only the faces re-pushed to.
        let mut out = Vec::with_capacity(to_re_push.len());
        for (face, reply_ke, value) in to_re_push {
            let (id, changed) = self.intern_at(face, &reply_ke, value);
            debug_assert!(changed, "the read kept only the values that changed");
            out.push((face, reply_ke, id, value));
        }
        out
    }

    /// Drop ALL of a face's future-interest state — the `deregister` face-down
    /// purge. Returns `true` if the face held any.
    pub fn purge_face(&mut self, face: FaceId) -> bool {
        self.drop_face(face)
    }

    /// Every stored FUTURE interest as `(declaring face, target keyexpr)` — the
    /// read the `publisher` / `querier` admin legs fold (§5.23
    /// `adminspace-introspection-handlers`). Upstream answers those two legs from
    /// exactly this fact and no other: `sourced_publishers` walks
    /// `face_hat(face).remote_interests` and keeps the resources whose interest
    /// carries the plane's option bit
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn sourced_publishers`),
    /// which is what this store holds per plane.
    ///
    /// ⚠ It reads `interests`, NOT
    /// `pushed`. The two are easy to confuse because they are neighbours on the
    /// same struct, and they answer OPPOSITE questions: `interests` is what the
    /// face ASKED FOR (upstream's `remote_interests`) and `pushed` is what this
    /// node DECLARED BACK to it (upstream's `face_hat.local_subs`). A publisher
    /// leg folded from `pushed` would report this node's own declarations as the
    /// remote's publishers.
    ///
    /// ⚠ NOT deduplicated: a face holding two interests in the same target yields
    /// its zid twice, exactly as upstream's `remote_interests.values()` push does.
    /// The admin fold dedups per bucket after bucketing, which is where one SOURCE
    /// is decided, so collapsing here would silently pre-empt that decision.
    ///
    /// Yields BOTH roles, each tagged with its [`InterestOrigin`], because the
    /// admin fold needs exactly that to bucket: a `Client` face is a `clients`
    /// source and a `Mesh` face a `peers` one. Upstream draws the same line by
    /// which HAT owns the face — the broker hat pushes `.clients`, the peer hat
    /// `.peers` — so the tag is this store's way of carrying a fact wz has no
    /// hats to carry for it.
    pub fn iter_interests(&self) -> impl Iterator<Item = (FaceId, &str, InterestOrigin)> + '_ {
        self.by_face.iter().flat_map(|(face, state)| {
            let origin = state.origin;
            state
                .interests
                .values()
                .map(move |i| (*face, i.target.as_str(), origin))
        })
    }

    /// Test-only: number of faces holding any future state.
    ///
    /// `pub(crate)` rather than module-private because the forwarder's admin
    /// tests read it as a CONTROL: the `publisher` leg records a mesh face for
    /// reporting only, and "the push store did not gain that face" is the
    /// assertion that separates that repair from a widened `is_client`.
    #[cfg(test)]
    pub fn face_count(&self) -> usize {
        self.by_face.len()
    }

    /// Test-only: require both indexes to hold exactly what the face entries hold.
    #[cfg(test)]
    fn assert_indexed(&self) {
        let mut interests = 0;
        let mut pushed = 0;
        for (face, state) in self.by_face.iter() {
            for (id, interest) in state.interests.iter() {
                assert!(self.by_target.contains(&interest.target, &(*face, *id)));
                interests += 1;
            }
            for reply_ke in state.pushed.keys() {
                assert!(self.by_reply.contains(reply_ke, &(*face, reply_ke.clone())));
                pushed += 1;
            }
        }
        assert_eq!(
            self.by_target.len(),
            interests,
            "an interest indexed and not held"
        );
        assert_eq!(self.by_reply.len(), pushed, "a reply indexed and not held");
    }

    /// Test-only: number of stored interests on `face`.
    #[cfg(test)]
    fn interest_count(&self, face: FaceId) -> usize {
        self.by_face.get(&face).map_or(0, |s| s.interests.len())
    }

    /// Test-only: number of reply keyexprs pushed to `face`.
    #[cfg(test)]
    fn pushed_count(&self, face: FaceId) -> usize {
        self.by_face.get(&face).map_or(0, |s| s.pushed.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::keyexpr_match::keyexpr_intersects;

    fn face(n: u64) -> FaceId {
        FaceId(n)
    }

    /// The keys of a router of these tests.
    fn keys() -> RemoteKeyHasher {
        RemoteKeyHasher::new(0xf07e_0001, 0xf07e_0002)
    }

    /// The entry the store makes for a face hashes its interest ids and its reply keyexprs under
    /// the keys of the router that built the store: both are the client's to choose.
    #[test]
    fn a_faces_entry_hashes_under_the_routers_keys() {
        use core::hash::BuildHasher;
        let mut store = FutureSubStore::new(keys());
        store.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let pushes = store.pushes_for_new("demo/a", None, |_, _, _| ());
        assert_eq!(pushes.len(), 1, "the interest is pushed to");
        let entry = store
            .by_face
            .get(&face(1))
            .expect("the face holds an entry");
        let probe = "demo/probe";
        assert_eq!(
            entry.interests.hasher().hash_one(probe),
            keys().hash_one(probe)
        );
        assert_eq!(
            entry.pushed.hasher().hash_one(probe),
            keys().hash_one(probe)
        );
        let other = RemoteKeyHasher::new(0xf07e_0001, 0xf07e_0003);
        assert_ne!(entry.pushed.hasher().hash_one(probe), other.hash_one(probe));
    }

    /// The rows the store holds are its interests, one per face and id whatever the role it is
    /// held under; storing an id the face holds again replaces it and adds none.
    #[test]
    fn the_store_counts_one_row_per_interest_a_face_holds() {
        let mut s = FutureSubStore::new(keys());
        assert_eq!(s.interests(), 0);
        assert!(!s.holds_interest(face(1), 7));
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        s.store_peer_hat_interest(face(2), 7, "demo/a".to_owned(), false);
        s.store_reporting_only_interest(face(3), 1, "demo/b".to_owned(), false);
        assert_eq!(s.interests(), 3);
        assert!(s.holds_interest(face(1), 7));
        assert!(!s.holds_interest(face(1), 8), "another id of the face");
        s.store_interest(face(1), 7, "other/**".to_owned(), false);
        assert_eq!(s.interests(), 3, "a replaced interest is no new row");
        assert!(s.remove_interest(face(1), 7));
        assert!(!s.holds_interest(face(1), 7));
        assert!(s.purge_face(face(2)));
        assert_eq!(s.interests(), 1);
    }

    /// A store with no interest pushes nothing for a declaration, before any interest and after
    /// the last one ended, and forgets nothing for a withdrawal but what it declared.
    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn a_store_with_no_interest_pushes_nothing_and_forgets_only_what_it_declared() {
        let mut store = FutureQablStore::new(keys());
        let info = |_: &str, _: FaceId, _: bool| QueryableInfo::DEFAULT;
        assert!(store.pushes_for_new("demo/a", None, info).is_empty());
        assert!(store
            .forgets_for_withdrawn("demo/a", |_, _| false)
            .is_empty());
        store.store_interest(face(1), 7, "demo/**".to_owned(), false);
        let pushed = store.pushes_for_new("demo/a", None, info);
        assert_eq!(pushed.len(), 1, "the interest is pushed to: {pushed:?}");
        assert!(store.remove_interest(face(1), 7));
        assert!(store.pushes_for_new("demo/b", None, info).is_empty());
        let forgets = store.forgets_for_withdrawn("demo/a", |_, _| false);
        assert_eq!(
            forgets,
            [(face(1), "demo/a".to_owned(), pushed[0].2)],
            "what was declared is retracted after the interest ended"
        );
        assert!(store
            .forgets_for_withdrawn("demo/a", |_, _| false)
            .is_empty());
        assert_eq!(store.face_count(), 0, "a face holding nothing is gone");
        store.assert_indexed();
    }

    // ── SUBSCRIBER plane (V = ()): the R311y146 presence-only behavior, unchanged
    // by the R311y150 generic lift (a `()` value never differs, so the re-push logic
    // is inert — these prove the specialization is behavior-preserving). ──────────

    #[test]
    fn pub_before_sub_pushes_the_first_later_sub_with_a_non_zero_id() {
        // The raison d'être: an interest arrives with NO matching sub (empty
        // current dump seeds nothing), then a sub is learned later -> exactly one
        // push, id >= 1.
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let pushes = s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ());
        assert_eq!(pushes.len(), 1, "one push to the interest holder");
        let (f, reply_ke, id, ()) = &pushes[0];
        assert_eq!(*f, face(1));
        assert_eq!(
            reply_ke, "demo/**",
            "aggregate reply keyed on the interest ke"
        );
        assert!(
            *id >= 1,
            "a future push carries a non-zero decl id, got {id}"
        );
    }

    #[test]
    fn non_aggregate_reply_is_keyed_on_the_concrete_sub_ke() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), false);
        let pushes = s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ());
        assert_eq!(pushes.len(), 1);
        assert_eq!(
            pushes[0].1, "demo/data",
            "non-aggregate replies with the concrete ke"
        );
    }

    #[test]
    fn a_second_sub_for_an_aggregate_interest_dedups() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let first = s.pushes_for_new("demo/a", Some(face(9)), |_, _, _| ());
        assert_eq!(first.len(), 1);
        let second = s.pushes_for_new("demo/b", Some(face(9)), |_, _, _| ());
        assert!(
            second.is_empty(),
            "a second sub under the same aggregate ke needs no new declare (filter already off)",
        );
    }

    #[test]
    fn a_non_matching_sub_pushes_nothing() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        assert!(
            s.pushes_for_new("other/key", Some(face(9)), |_, _, _| ())
                .is_empty(),
            "a sub outside the interest target is not pushed",
        );
    }

    #[test]
    fn a_sub_sourced_by_the_interest_holder_is_not_echoed() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        assert!(
            s.pushes_for_new("demo/data", Some(face(1)), |_, _, _| ())
                .is_empty(),
            "never push a declaration back to the face that sourced it",
        );
    }

    #[test]
    fn current_dump_seed_dedups_the_later_matching_push() {
        // A sub that existed at interest time is reported by the current dump
        // (intern_current_reply seeds `pushed`); a later re-learn of the SAME
        // aggregate ke must not double-declare.
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let seeded_id = s.intern_current_reply(face(1), "demo/**", ());
        assert!(seeded_id >= 1);
        assert!(
            s.pushes_for_new("demo/late", Some(face(9)), |_, _, _| ())
                .is_empty(),
            "the aggregate reply ke was already seeded by the current dump",
        );
    }

    #[test]
    fn two_interests_same_target_share_one_push() {
        // Two publishers on the same key -> two interests, one aggregate target ->
        // a single declaration covers both (pico fires every matching filter).
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/x".to_owned(), true);
        s.store_interest(face(1), 8, "demo/x".to_owned(), true);
        let pushes = s.pushes_for_new("demo/x", Some(face(9)), |_, _, _| ());
        assert_eq!(
            pushes.len(),
            1,
            "one reply ke -> one push, not one-per-interest"
        );
    }

    #[test]
    fn two_faces_each_get_their_own_push() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        s.store_interest(face(2), 3, "demo/**".to_owned(), true);
        let mut pushes = s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ());
        pushes.sort_by_key(|(f, _, _, _)| f.0);
        assert_eq!(pushes.len(), 2);
        assert_eq!(pushes[0].0, face(1));
        assert_eq!(pushes[1].0, face(2));
    }

    #[test]
    fn interest_final_removes_one_interest_and_stops_its_future_pushes() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        assert!(
            s.remove_interest(face(1), 7),
            "the stored interest is removed"
        );
        assert!(
            s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ())
                .is_empty(),
            "a removed interest attracts no further pushes",
        );
        assert!(!s.remove_interest(face(1), 7), "removing again is a no-op");
    }

    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn interest_final_of_the_last_interest_keeps_what_was_declared() {
        // Removing the LAST interest (the publisher dropped) keeps the declaration the face
        // was told: the face still holds it, and a later publisher on the face is answered
        // under the same id by its current dump, as upstream's record of declarations
        // outlives the interest.
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let pushed = s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ());
        assert_eq!(s.pushed_count(face(1)), 1);
        assert!(s.remove_interest(face(1), 7));
        assert_eq!(s.interest_count(face(1)), 0);
        assert_eq!(
            s.pushed_count(face(1)),
            1,
            "what was declared outlives the last interest"
        );
        s.store_interest(face(1), 9, "demo/**".to_owned(), true);
        assert_eq!(
            s.intern_current_reply(face(1), "demo/**", ()),
            pushed[0].2,
            "the new publisher's current dump names the id the face holds"
        );
        assert!(
            s.pushes_for_new("demo/late", Some(face(9)), |_, _, _| ())
                .is_empty(),
            "a later sub under the declared aggregate needs no new declaration"
        );
        s.assert_indexed();
    }

    #[test]
    fn interest_final_of_one_of_several_keeps_pushed_for_the_rest() {
        // Removing ONE of several interests keeps `pushed` — a shared reply ke may
        // still back a live publisher — and so does removing the last.
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        s.store_interest(face(1), 8, "other/**".to_owned(), true);
        let _ = s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ());
        assert_eq!(s.pushed_count(face(1)), 1);
        assert!(s.remove_interest(face(1), 7));
        assert_eq!(s.interest_count(face(1)), 1, "interest 8 remains");
        assert_eq!(
            s.pushed_count(face(1)),
            1,
            "pushed kept while an interest remains"
        );
        assert!(s.remove_interest(face(1), 8));
        assert_eq!(
            s.pushed_count(face(1)),
            1,
            "pushed kept after the last interest"
        );
        assert_eq!(s.face_count(), 1, "the face is kept while it holds a row");
    }

    #[test]
    fn purge_face_drops_everything_for_a_face() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        s.store_interest(face(2), 3, "other/**".to_owned(), true);
        assert!(s.purge_face(face(1)));
        assert_eq!(s.face_count(), 1, "only face 2 remains");
        assert!(
            s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ())
                .is_empty(),
            "the purged face attracts no push",
        );
        assert!(!s.purge_face(face(1)), "purging an absent face is a no-op");
    }

    #[test]
    fn ids_start_at_one_and_advance_within_a_face_lifetime() {
        // Ids start at 1 (0 is reserved for a non-future current reply + pico's
        // declarations-propagation sentinel) and advance per distinct reply ke while
        // the face entry lives. (The entry goes only once every id it handed out was
        // retracted, so a fresh entry's ids collide with no row the face holds.)
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), false);
        let a = s.pushes_for_new("demo/a", Some(face(9)), |_, _, _| ());
        let b = s.pushes_for_new("demo/b", Some(face(9)), |_, _, _| ());
        assert_eq!(a[0].2, 1, "first alloc is 1 (0 is reserved)");
        assert_eq!(b[0].2, 2, "second distinct ke gets a fresh id");
    }

    // ── What was declared to a face outlives the interest that asked for it. ─────────────

    /// A declaration pushed to a face whose only interest then ended is retracted when it is
    /// withdrawn: the face still holds the row it was told, as a client of upstream's broker
    /// hat does.
    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn a_declaration_is_retracted_after_the_interest_that_asked_for_it_ended() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/key".to_owned(), false);
        let pushed = s.pushes_for_new("demo/key", Some(face(9)), |_, _, _| ());
        assert_eq!(pushed, [(face(1), "demo/key".to_owned(), 1_u64, ())]);
        assert!(s.remove_interest(face(1), 7));
        assert_eq!(s.interest_count(face(1)), 0);
        let forgets = s.forgets_for_withdrawn("demo/key", |_, _| false);
        assert_eq!(
            forgets,
            [(face(1), "demo/key".to_owned(), 1_u64)],
            "the face is told the retraction of the row it holds"
        );
        s.assert_indexed();
    }

    /// An id the face may still hold a row under is not handed out again: a declaration made
    /// after the face's last interest ended and another began takes the next id.
    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn a_face_whose_interest_ended_is_not_given_an_id_it_still_holds() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), false);
        let first = s.pushes_for_new("demo/a", Some(face(9)), |_, _, _| ());
        assert_eq!(first[0].2, 1);
        assert!(s.remove_interest(face(1), 7));
        s.store_interest(face(1), 8, "demo/**".to_owned(), false);
        let second = s.pushes_for_new("demo/b", Some(face(9)), |_, _, _| ());
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].2, 2, "id 1 is still the face's row for demo/a");
        assert_eq!(
            s.forgets_for_withdrawn("demo/a", |_, _| false),
            [(face(1), "demo/a".to_owned(), 1_u64)],
            "the earlier row keeps its own id"
        );
        s.assert_indexed();
    }

    /// The face entry goes once it holds no interest and nothing declared, whichever of the two
    /// empties last; ending an interest the face never held drops nothing; and the face-down
    /// purge still drops the entry whole.
    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn a_face_holding_nothing_is_dropped_and_the_purge_drops_everything() {
        let mut s = FutureSubStore::new(keys());
        // Nothing declared: the end of its only interest drops it.
        s.store_interest(face(1), 7, "demo/**".to_owned(), false);
        assert!(s.remove_interest(face(1), 7));
        assert_eq!(s.face_count(), 0, "a face that was told nothing goes");
        // Declared, then the interest ended: kept until the retraction of its last row.
        s.store_interest(face(1), 7, "demo/**".to_owned(), false);
        let _ = s.pushes_for_new("demo/a", Some(face(9)), |_, _, _| ());
        assert!(s.remove_interest(face(1), 7));
        assert_eq!(s.face_count(), 1, "a face holding a row is kept");
        assert_eq!(s.forgets_for_withdrawn("demo/a", |_, _| false).len(), 1);
        assert_eq!(s.face_count(), 0, "the retraction of its last row drops it");
        s.assert_indexed();
        // An end of an interest the face does not hold leaves the rows it holds.
        s.store_interest(face(1), 7, "demo/**".to_owned(), false);
        let _ = s.pushes_for_new("demo/a", Some(face(9)), |_, _, _| ());
        assert!(s.remove_interest(face(1), 7));
        assert!(
            !s.remove_interest(face(1), 99),
            "an id never held ends nothing"
        );
        assert_eq!(s.pushed_count(face(1)), 1, "and drops no row");
        // The face goes down.
        assert!(s.purge_face(face(1)));
        assert_eq!(s.face_count(), 0);
        assert!(
            s.forgets_for_withdrawn("demo/a", |_, _| false).is_empty(),
            "a purged face is told nothing"
        );
        s.assert_indexed();
    }

    /// A reply declared for an aggregate interest stays an aggregate after the interest ends,
    /// so a withdrawal that leaves something else under it does not retract it; and a reply
    /// first declared for a resource becomes an aggregate once an aggregate interest is
    /// answered with it.
    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn a_reply_declared_for_an_aggregate_interest_stays_one_after_the_interest_ends() {
        // The forwarder's backing rule, with `demo/b` still declared: an aggregate reply is
        // backed by anything under it, a reply for a resource only by its own key.
        let backed = |reply_ke: &str, aggregate: bool| aggregate || reply_ke == "demo/b";
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let _ = s.pushes_for_new("demo/a", Some(face(9)), |_, _, _| ());
        assert!(s.remove_interest(face(1), 7));
        assert!(
            s.forgets_for_withdrawn("demo/a", backed).is_empty(),
            "the aggregate is still backed by demo/b"
        );
        assert_eq!(
            s.forgets_for_withdrawn("demo/b", |_, _| false),
            [(face(1), "demo/**".to_owned(), 1_u64)],
            "and is retracted with its last backer"
        );

        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/*".to_owned(), false);
        let _ = s.pushes_for_new("demo/x", Some(face(9)), |_, _, _| ());
        s.store_interest(face(1), 8, "demo/x".to_owned(), true);
        assert_eq!(
            s.intern_current_reply(face(1), "demo/x", ()),
            1,
            "the aggregate interest is answered under the id already declared"
        );
        assert!(s.remove_interest(face(1), 7));
        assert!(s.remove_interest(face(1), 8));
        assert!(
            s.forgets_for_withdrawn("demo/x", |_, aggregate| aggregate)
                .is_empty(),
            "the reply was recorded as an aggregate when the aggregate interest was answered"
        );
        s.assert_indexed();
    }

    // ── QUERYABLE plane (V = QueryableInfo): the R311y150 VALUE-AWARE behavior the
    // subscriber store cannot have. ─────────────────────────────────────────────

    fn info(complete: bool) -> QueryableInfo {
        QueryableInfo {
            complete,
            distance: 0,
        }
    }

    #[test]
    fn querier_before_queryable_pushes_the_first_later_qabl() {
        // The query-plane presence hole (analog of pub-before-sub): a querier
        // solicits with no matching queryable, then one is learned later -> one push.
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let pushes = s.pushes_for_new("demo/svc", Some(face(9)), |_, _, _| info(false));
        assert_eq!(pushes.len(), 1, "one push to the interest holder");
        let (f, reply_ke, id, v) = &pushes[0];
        assert_eq!(*f, face(1));
        assert_eq!(
            reply_ke, "demo/**",
            "aggregate reply keyed on the interest ke"
        );
        assert!(*id >= 1);
        assert_eq!(*v, info(false), "carries the queryable's (folded) info");
    }

    #[test]
    fn complete_flip_false_to_true_re_pushes_the_same_id() {
        // A Z_QUERY_TARGET_ALL_COMPLETE querier's filter deactivates only on a
        // complete reply. Seed an incomplete current reply; a later fold flip to
        // complete=true must RE-push the SAME id with the new value.
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let seeded_id = s.intern_current_reply(face(1), "demo/**", info(false));
        assert!(seeded_id >= 1);
        // Fold now complete=true (a complete queryable learned/merged in).
        let pushes = s.pushes_for_new("demo/svc", Some(face(9)), |_, _, _| info(true));
        assert_eq!(pushes.len(), 1, "the completeness flip re-pushes");
        assert_eq!(pushes[0].2, seeded_id, "re-push reuses the SAME decl id");
        assert_eq!(
            pushes[0].3,
            info(true),
            "carries the new complete=true value"
        );
    }

    #[test]
    fn same_value_qabl_dedups_no_re_push() {
        // Once complete=true is declared, a later fold that is STILL complete=true
        // (a second complete source, no change) does NOT re-push.
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let _ = s.intern_current_reply(face(1), "demo/**", info(true));
        assert!(
            s.pushes_for_new("demo/svc", Some(face(9)), |_, _, _| info(true))
                .is_empty(),
            "no value change -> no re-push (presence dedup on the value)",
        );
    }

    #[test]
    fn value_change_true_to_false_re_pushes_same_id() {
        // The store re-pushes on ANY value change, including a DOWNGRADE — correct,
        // because a genuine fold downgrade must re-arm an ALL_COMPLETE filter. The
        // fold is monotonic-up when a NEW source is ADDED (merge = OR-complete), so
        // an add-ingest never fires this arm; but a same-source completeness
        // DOWNGRADE re-declare (true->false) IS a value-diff ingest that fires it
        // (correctly), and the y151 undeclare (a complete source WITHDRAWS) is the
        // other downgrade path — both reuse this change-symmetric store.
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let id0 = s.intern_current_reply(face(1), "demo/**", info(true));
        let pushes = s.pushes_for_new("demo/svc", Some(face(9)), |_, _, _| info(false));
        assert_eq!(pushes.len(), 1, "a value change re-pushes");
        assert_eq!(pushes[0].2, id0, "same id");
        assert_eq!(pushes[0].3, info(false), "carries the changed value");
    }

    #[test]
    fn qabl_interest_final_and_purge_mirror_the_sub_plane() {
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let pushed = s.pushes_for_new("demo/svc", Some(face(9)), |_, _, _| info(false));
        assert_eq!(s.pushed_count(face(1)), 1);
        assert!(s.remove_interest(face(1), 7));
        assert_eq!(
            s.pushed_count(face(1)),
            1,
            "last interest gone -> what was declared stays"
        );
        // A fresh querier on the same face is answered under the id it holds.
        s.store_interest(face(1), 9, "demo/**".to_owned(), true);
        assert_eq!(
            s.intern_current_reply(face(1), "demo/**", info(false)),
            pushed[0].2
        );
        assert!(s.purge_face(face(1)));
        assert_eq!(s.face_count(), 0, "the face-down purge drops everything");
        s.assert_indexed();
    }

    // ── undeclare-push (R311y151): the withdrawal side. ──────────────────────────

    #[test]
    fn withdrawal_of_the_last_backer_undeclares_and_clears_pushed() {
        // A sub was pushed to a waiting publisher; when the LAST backing sub
        // withdraws (still_backed=false), the store returns the undeclare + clears
        // the stale `pushed` entry (so the pico write-filter re-arms).
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let pushed = s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ());
        assert_eq!(pushed.len(), 1);
        let pushed_id = pushed[0].2;
        let forgets = s.forgets_for_withdrawn("demo/data", |_, _| false);
        assert_eq!(forgets.len(), 1, "the unbacked reply ke is undeclared");
        assert_eq!(forgets[0].0, face(1));
        assert_eq!(
            forgets[0].1, "demo/**",
            "undeclare keyed on the aggregate reply ke"
        );
        assert_eq!(
            forgets[0].2, pushed_id,
            "undeclare carries the pushed decl id"
        );
        assert_eq!(
            s.pushed_count(face(1)),
            0,
            "the stale pushed entry is cleared"
        );
    }

    #[test]
    fn withdrawal_while_still_backed_does_not_undeclare() {
        // demo/a withdraws but demo/b still backs the aggregate demo/** -> NO
        // undeclare (still_backed=true), the pushed entry is kept.
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let _ = s.pushes_for_new("demo/a", Some(face(9)), |_, _, _| ());
        assert!(
            s.forgets_for_withdrawn("demo/a", |_, _| true).is_empty(),
            "a reply ke still backed by another sub is not undeclared",
        );
        assert_eq!(s.pushed_count(face(1)), 1, "the pushed entry is retained");
    }

    #[test]
    fn cleared_pushed_lets_a_later_re_declaration_re_push() {
        // The residual the undeclare-push closes: after a withdrawal clears `pushed`,
        // a LATER re-declaration of the same ke re-pushes (a stale entry would have
        // dedup-suppressed it).
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let _ = s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ());
        assert_eq!(s.forgets_for_withdrawn("demo/data", |_, _| false).len(), 1);
        // The sub reappears -> re-push (not suppressed by a stale pushed entry).
        let re = s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ());
        assert_eq!(
            re.len(),
            1,
            "the reappearing sub re-pushes after the undeclare"
        );
    }

    #[test]
    fn a_non_intersecting_withdrawal_is_a_no_op() {
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let _ = s.pushes_for_new("demo/data", Some(face(9)), |_, _, _| ());
        assert!(
            s.forgets_for_withdrawn("other/key", |_, _| false)
                .is_empty(),
            "a withdrawal outside the pushed reply ke does not undeclare",
        );
        assert_eq!(s.pushed_count(face(1)), 1);
    }

    #[test]
    fn qabl_withdrawal_undeclares_value_agnostically() {
        // The qabl twin: an undeclare drops the pushed (id, info) entry regardless of
        // the stored completeness value.
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let pushed = s.pushes_for_new("demo/svc", Some(face(9)), |_, _, _| info(true));
        assert_eq!(pushed.len(), 1);
        let forgets = s.forgets_for_withdrawn("demo/svc", |_, _| false);
        assert_eq!(forgets.len(), 1);
        assert_eq!(
            forgets[0].2, pushed[0].2,
            "undeclare carries the pushed qabl id"
        );
        assert_eq!(s.pushed_count(face(1)), 0);
    }

    // ── re-push on partial-withdrawal DOWNGRADE (R311y153, case c): a queryable
    // withdraws but the reply ke STAYS backed at a lower folded completeness. ──────

    #[test]
    fn re_pushes_downgrades_a_still_backed_reply_ke_same_id() {
        // Seed complete=true (a complete backer folded in); on a withdrawal the fold
        // re-computes to complete=false (only incomplete survivors) -> re-push the SAME
        // id with the downgraded value so an ALL_COMPLETE filter re-arms.
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let id0 = s.intern_current_reply(face(1), "demo/**", info(true));
        let re = s.re_pushes_for_withdrawn("demo/svc", |_rk, _dest, _aggregate| info(false));
        assert_eq!(re.len(), 1, "the downgrade re-pushes");
        let (f, reply_ke, id, v) = &re[0];
        assert_eq!(*f, face(1));
        assert_eq!(reply_ke, "demo/**", "keyed on the aggregate reply ke");
        assert_eq!(*id, id0, "re-push reuses the SAME interned id");
        assert_eq!(*v, info(false), "carries the DOWNGRADED folded value");
    }

    #[test]
    fn re_pushes_with_no_value_change_is_inert() {
        // A withdrawal that does NOT move the fold (a redundant/incomplete source left)
        // re-folds to the SAME value -> no re-push (the intern value-diff dedup).
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let _ = s.intern_current_reply(face(1), "demo/**", info(true));
        assert!(
            s.re_pushes_for_withdrawn("demo/svc", |_rk, _dest, _aggregate| info(true))
                .is_empty(),
            "an unchanged fold does not re-push",
        );
    }

    #[test]
    fn re_pushes_is_inert_on_the_subscriber_plane() {
        // V = () never differs, so the subscriber store never downgrades (only the
        // qabl plane's undeclare_push drives this; the specialization is provably inert).
        let mut s = FutureSubStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let _ = s.intern_current_reply(face(1), "demo/**", ());
        assert!(
            s.re_pushes_for_withdrawn("demo/svc", |_rk, _dest, _aggregate| ())
                .is_empty(),
            "a () value never differs -> the subscriber plane never re-pushes",
        );
    }

    #[test]
    fn re_pushes_skips_a_non_intersecting_withdrawal() {
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        let _ = s.intern_current_reply(face(1), "demo/**", info(true));
        assert!(
            s.re_pushes_for_withdrawn("other/key", |_rk, _dest, _aggregate| info(false))
                .is_empty(),
            "a withdrawal outside the pushed reply ke does not re-fold it",
        );
    }

    #[test]
    fn re_pushes_only_touches_already_declared_reply_kes() {
        // Iterates `pushed` (declared), NOT `interests`: an interest with NO pushed
        // reply ke (nothing was ever declared to the face) yields no re-push, since
        // there is no id for pico to downgrade in place.
        let mut s = FutureQablStore::new(keys());
        s.store_interest(face(1), 7, "demo/**".to_owned(), true);
        assert!(
            s.re_pushes_for_withdrawn("demo/svc", |_rk, _dest, _aggregate| info(false))
                .is_empty(),
            "no pushed reply ke -> nothing to downgrade",
        );
    }

    // ── The keyexpr indexes: every walk answers what trying every face answered. ──────────

    /// A small deterministic generator (xorshift64*), so that a failing sequence replays.
    struct Draw(u64);

    impl Draw {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }

        fn keyexpr(&mut self) -> String {
            const CHUNKS: [&str; 7] = ["a", "b", "c", "*", "**", "x$*", "@v"];
            let depth = 1 + self.below(3);
            (0..depth)
                .map(|_| CHUNKS[self.below(CHUNKS.len() as u64) as usize])
                .collect::<Vec<_>>()
                .join("/")
        }
    }

    fn meets(keyexpr: &str, target: &str) -> bool {
        keyexpr_intersects(keyexpr, target)
    }

    /// The pushes a declaration of `new_ke` makes, found by trying every face, in face order.
    fn pushes_by_scan(s: &FutureQablStore, new_ke: &str, origin: FaceId) -> Vec<(FaceId, String)> {
        let mut faces: Vec<FaceId> = s.by_face.keys().copied().collect();
        faces.sort_unstable();
        let mut out = Vec::new();
        for face in faces {
            let state = s.by_face.get(&face).expect("listed");
            if face == origin || !state.origin.is_pushed_to() {
                continue;
            }
            for (reply_ke, aggregate) in state.reply_kes_for(new_ke) {
                if state.interned_as(&reply_ke, info(aggregate)).is_none() {
                    out.push((face, reply_ke));
                }
            }
        }
        out
    }

    /// The forgets a withdrawal of `withdrawn_ke` makes, found by trying every face's every
    /// reply, in face and reply order.
    fn forgets_by_scan(s: &FutureQablStore, withdrawn_ke: &str) -> Vec<(FaceId, String)> {
        let mut out = Vec::new();
        for (face, state) in s.by_face.iter() {
            if !state.origin.is_pushed_to() {
                continue;
            }
            for reply_ke in state.pushed.keys() {
                if meets(withdrawn_ke, reply_ke) && !backed(reply_ke) {
                    out.push((*face, reply_ke.clone()));
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// Which replies a withdrawal leaves backed, for the random walk: a fixed rule of the text.
    fn backed(reply_ke: &str) -> bool {
        reply_ke.len().is_multiple_of(3)
    }

    /// Drive one store through random interests, declarations, withdrawals, finals and purges
    /// on three roles, and require after every step that both indexes hold what the face
    /// entries hold and that each walk answers what trying every face answers.
    #[test]
    fn every_walk_answers_what_trying_every_face_answers() {
        for seed in 1..=6u64 {
            let mut draw = Draw(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut s = FutureQablStore::new(keys());
            for step in 0..800 {
                let f = face(draw.below(12));
                match draw.below(9) {
                    0 | 1 => s.store_interest(f, draw.below(4), draw.keyexpr(), draw.below(2) == 0),
                    2 => s.store_reporting_only_interest(f, draw.below(4), draw.keyexpr(), false),
                    3 => s.store_peer_hat_interest(f, draw.below(4), draw.keyexpr(), true),
                    4 | 5 => {
                        let new_ke = draw.keyexpr();
                        let want = pushes_by_scan(&s, &new_ke, f);
                        let got: Vec<(FaceId, String)> = s
                            .pushes_for_new(&new_ke, Some(f), |_, _, aggregate| info(aggregate))
                            .into_iter()
                            .map(|(face, reply_ke, _, _)| (face, reply_ke))
                            .collect();
                        assert_eq!(got, want, "seed {seed} step {step}: declare {new_ke}");
                    }
                    6 => {
                        let withdrawn = draw.keyexpr();
                        let want = forgets_by_scan(&s, &withdrawn);
                        let got: Vec<(FaceId, String)> = s
                            .forgets_for_withdrawn(&withdrawn, |reply_ke, _| backed(reply_ke))
                            .into_iter()
                            .map(|(face, reply_ke, _)| (face, reply_ke))
                            .collect();
                        assert_eq!(got, want, "seed {seed} step {step}: withdraw {withdrawn}");
                    }
                    7 => {
                        s.remove_interest(f, draw.below(4));
                    }
                    _ => {
                        if draw.below(4) == 0 {
                            s.purge_face(f);
                        }
                    }
                }
                s.assert_indexed();
            }
        }
    }
}
