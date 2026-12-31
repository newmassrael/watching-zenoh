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
//! ([`FutureQablStore`]) makes [`pushes_for_new_in`](FutureInterestStore::pushes_for_new_in)
//! re-emit on a value change; `V = ()` degenerates to presence-only (a `()` value
//! never differs, so the qabl re-push logic is provably inert for subs).
//!
//! The pushed value MUST be the RE-FOLDED merged info (the fold over every matching
//! queryable source — zenoh's `local_qabl_info`), NOT a single source's raw info:
//! pushing a second source's incomplete info while a complete source is still
//! present would DOWNGRADE the querier's view (`merge` is OR-complete) and re-arm
//! an ALL_COMPLETE filter. The forwarder recomputes the fold at each push site.
//!
//! ## The zenoh mapping
//!
//! - `FutureInterestStore::interests` = zenoh's per-`FaceState`
//!   `remote_interests` (the interests a face declared), filtered to FUTURE
//!   declare interests. Keyed by the soliciting `interest_id` so an inbound
//!   `Interest(Final)` (pico sends one on every publisher/querier drop —
//!   `net/primitives.c:_z_remove_interest`) removes exactly one.
//! - `FutureInterestStore::told` = zenoh's `face_hat.local_subs` /
//!   `local_qabls` (`reply keyexpr -> (decl id, last-declared value, aggregate)`). Seeded by
//!   the current dump and by every FUTURE push; read for the value-diff re-push
//!   decision and to keep the `(decl_id, peer)` a pico write-filter target is keyed
//!   on (`filtering.c:202`) consistent for the deferred undeclare-push.
//!
//! Both are declarations of a face on a key, held as the client stores hold theirs
//! ([`DeclaredRows`]), and what a face is beside them, its role and its next id, is one entry kept
//! while either holds something of the face: [`FutureInterestStore::purge_face`] on `deregister`
//! covers the three. The sub and qabl stores are ONE generic type, so the invariant is enforced
//! once for both planes (mirroring the y144 `emit_current_interest_replies` `<V>` lift, which
//! already unifies the sub/qabl current-dump emit on this same `V=() / V=QueryableInfo` split).
//!
//! ## An interest in every key
//!
//! An interest that names no key (`r()==false`) asks for every declaration, as upstream's
//! `RemoteInterest` of no resource matches every resource
//! (`zenoh/src/net/routing/dispatcher/interests.rs` @
//! `self.res.as_ref().map(|r| r.matches(res)).unwrap_or(true)`). It stands on no key of the tree,
//! and no key expression stands for it: `**` meets no key with a verbatim chunk. So the ids a face
//! asks for everything under are kept by the face, beside the interests on keys. It is never
//! aggregate, having no key to answer on, and the admin legs, which report interests by their key,
//! leave it out as upstream's do.
//!
//! ## The undeclare-push
//!
//! The undeclare-push (a declaration WITHDRAWN clears what was told + re-arms the filter,
//! zenoh `propagate_forget_simple_subscription/_queryable`) is a SEPARATE unit
//! (R311y151). It reaches every face `told` names, whether or not an interest of the face is
//! still live: ending an interest keeps what was declared to the face (see
//! [`remove_interest`](FutureInterestStore::remove_interest)), but for a face of a peer hat, which
//! is told no more of what no interest of it asks for
//! ([`end_interest`](FutureInterestStore::end_interest)).
//!
//! ## Persistent, and written only where it changes
//!
//! The store is part of the router's tables, which the `snapshot` value of the
//! `routing-table-sharing` policy copies as a version and writes as the next one
//! (`docs/router-table-snapshots.md`, phase 6). A copy shares its rows and a write copies the
//! leaves of the rows it changes. The walkers that answer a declaration or a withdrawal therefore
//! read first and then write only the faces they push to or forget on: writing through every face,
//! as a mutable walk does, would copy every face of a shared version.
//!
//! ## Found by keyexpr
//!
//! A walker does not try every face. An interest stands on its target and what a face was told on
//! its keyexpr, and a declaration or a withdrawal reads from the tree of the keys those its keyexpr
//! intersects, each with the faces on it. Trying every face made each declaration cost as many
//! tries as faces were up (`docs/router-table-snapshots.md`, section 6.4). What a walker yields
//! comes in the order of the faces, and of the reply keyexprs within one.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::queryable_info::QueryableInfo;

use crate::declared_rows::{DeclaredRows, Held};
use crate::face::FaceId;
use crate::key_tree::KeyTree;
use crate::persistent_map::AssignedKeyMap;

/// The subscriber-plane store: presence-only (no value), so a pushed
/// `DeclareSubscriber` is never re-pushed.
pub type FutureSubStore = FutureInterestStore<()>;

/// The queryable-plane store: value-aware over [`QueryableInfo`], so a completeness
/// flip `false -> true` re-pushes the same id carrying the new (folded) value.
pub type FutureQablStore = FutureInterestStore<QueryableInfo>;

/// What a FUTURE interest carries beside its target and the plane it is stored for. The same for
/// every plane: the value lives on [`Told`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    /// Whether it is AGGREGATE: a match reply is keyed on the interest keyexpr, not the concrete
    /// declaration (pico matches an aggregate interest's replies by keyexpr EQUALITY).
    pub aggregate: bool,
    /// Whether it asks for the declarations of the key expressions too. No store answers it by
    /// that: it is kept for the interest to be sent on to a gateway as the face asked it.
    pub keyexprs: bool,
}

/// A face that asks for one target under two ids asks for the aggregate if either does, and for
/// the key expressions.
impl Held for Asked {
    fn merge(self, other: Self) -> Self {
        Self {
            aggregate: self.aggregate || other.aggregate,
            keyexprs: self.keyexprs || other.keyexprs,
        }
    }
}

/// What a face was told for one reply keyexpr: one entry of upstream's `local_subs` /
/// `local_qabls` / `local_tokens`.
#[derive(Debug, Clone, Copy)]
struct Told<V> {
    /// The decl id the face was told the reply under.
    id: u64,
    /// The value last declared with it. A change of it re-pushes the SAME id.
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

/// What a face is to the store beside its interests and what it was told.
#[derive(Debug, Clone, Copy)]
struct AskingFace {
    /// Whether the push paths may reach this face — see [`InterestOrigin`]. The role its interests
    /// are held under; a face told all with nothing asked holds none, and is pushed to under the
    /// role it is told by ([`FutureInterestStore::pushes_for_new_in`]).
    origin: InterestOrigin,
    /// Per-face monotonic decl-id source. Ids start at 1 (0 is a NON-future
    /// current-dump reply id and pico's declarations-propagation sentinel, so any
    /// interned id is `>= 1`) and are not recycled while the entry lives. The entry is dropped
    /// only once the face holds no interest and nothing declared, so an id the face may still
    /// hold a row under is never handed out again.
    next_id: u64,
}

impl AskingFace {
    /// `Client` is the ROLE an entry starts in because it is the one the push paths may reach: a
    /// face whose role was never stated must not silently become admin-only and lose its pushes.
    const NEW: Self = Self {
        origin: InterestOrigin::Client,
        next_id: 0,
    };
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
    /// The faces with an interest or something told, and no other.
    faces: AssignedKeyMap<FaceId, AskingFace>,
    /// The FUTURE interests, by the soliciting `interest_id`, on their RESOLVED literal targets.
    interests: DeclaredRows<Asked>,
    /// The ids each face asks for every key under, and no face with none.
    everything: AssignedKeyMap<FaceId, Vec<u64>>,
    /// What was declared to the faces, one a face and reply keyexpr (zenoh `face_hat.local_subs` /
    /// `local_qabls`). Seeded by the current dump (get-or-alloc, so a redundant re-declare
    /// REUSES the id) and by each FUTURE push, and emptied only by a retraction or by the face
    /// going down: the face holds each entry as a row until it is retracted, whether or not an
    /// interest still asks.
    told: DeclaredRows<Told<V>>,
}

impl<V> FutureInterestStore<V> {
    /// An empty store on the router's tree `keys`, which every other call is given again.
    pub fn new(keys: &mut KeyTree) -> Self {
        Self {
            faces: AssignedKeyMap::default(),
            interests: DeclaredRows::new(keys),
            everything: AssignedKeyMap::default(),
            told: DeclaredRows::new(keys),
        }
    }

    /// How many interests the store holds, of every face and every role: the rows a node's limit
    /// on the future interests it holds counts.
    pub fn interests(&self) -> usize {
        self.interests.declarations() + self.everything.values().map(Vec::len).sum::<usize>()
    }

    /// Whether `face` holds an interest under `interest_id`: storing one under it again replaces
    /// it and adds no row.
    pub fn holds_interest(&self, keys: &KeyTree, face: FaceId, interest_id: u64) -> bool {
        self.interests.on(keys).holds(face, interest_id)
            || self
                .everything
                .get(&face)
                .is_some_and(|ids| ids.contains(&interest_id))
    }

    /// Take `interest_id` out of what `face` asks for every key under: whether it was there.
    fn remove_everything(&mut self, face: FaceId, interest_id: u64) -> bool {
        let Some(ids) = self
            .everything
            .get_mut_if(&face, |ids| ids.contains(&interest_id))
        else {
            return false;
        };
        ids.retain(|id| *id != interest_id);
        if ids.is_empty() {
            self.everything.remove(&face);
        }
        true
    }
}

impl<V: Copy + PartialEq> FutureInterestStore<V> {
    /// The role of `face` if the PUSH paths may reach it — the filter
    /// [`pushes_for_new_in`](Self::pushes_for_new_in),
    /// [`forgets_for_withdrawn`](Self::forgets_for_withdrawn) and
    /// [`re_pushes_for_withdrawn`](Self::re_pushes_for_withdrawn) share. Each finds by key
    /// the faces it may concern, reads through this what to change, and then writes the faces it
    /// chose (see the module documentation).
    ///
    /// ⛔ THOSE THREE MUST GO THROUGH THIS: a fourth push walker added later reaches for it, so the
    /// role filter lives in ONE place instead of being an `if` each caller has
    /// to remember. Forgetting it would put a mesh face on a push path and emit
    /// duplicate declarations onto a plane `flood_to_tree_children` already
    /// serves, which is a DATA-plane fault, strictly worse than the reporting
    /// gap this whole arrangement exists to close.
    fn pushed_to(&self, face: FaceId) -> Option<InterestOrigin> {
        let origin = self.origin_of(face);
        origin.is_pushed_to().then_some(origin)
    }

    fn origin_of(&self, face: FaceId) -> InterestOrigin {
        self.faces
            .get(&face)
            .expect("a face with an interest or something told holds an entry")
            .origin
    }

    /// The replies the faces the push paths may reach are owed for a newly-learned `new_ke`: each
    /// face, the reply keyexpr, whether it aggregates, and the role the face is reached under, in
    /// order. One of `told_all` is owed the key itself, whatever it asked for. A key that one
    /// interest of a face aggregates and another asks for as a resource is the aggregate, so that
    /// it is folded once.
    fn replies_for<'a>(
        &'a self,
        keys: &'a KeyTree,
        new_ke: &'a str,
        told_all: impl Iterator<Item = (FaceId, InterestOrigin)>,
    ) -> Vec<(FaceId, &'a str, bool, InterestOrigin)> {
        let mut replies: Vec<_> = told_all
            .map(|(face, role)| (face, new_ke, false, role))
            .collect();
        // Every declaration asks, and most nodes hold no future interest.
        if !self.interests.is_empty() {
            for (target, holders) in self.interests.on(keys).keys_intersecting(new_ke) {
                replies.extend(holders.declarations().filter_map(|(face, asked)| {
                    let role = self.pushed_to(face)?;
                    let reply_ke = if asked.aggregate { target } else { new_ke };
                    Some((face, reply_ke, asked.aggregate, role))
                }));
            }
        }
        replies.extend(
            self.everything
                .keys()
                .filter_map(|&face| Some((face, new_ke, false, self.pushed_to(face)?))),
        );
        replies.sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        replies.dedup_by(|again, kept| {
            let same = (again.0, again.1) == (kept.0, kept.1);
            if same {
                kept.2 |= again.2;
            }
            same
        });
        replies
    }

    /// What the faces the push paths may reach were told that `withdrawn_ke` may have backed: each
    /// face, the reply keyexpr, what it was told, and whether the reply stands for everything its
    /// keyexpr meets, in order.
    fn told_about<'a>(
        &'a self,
        keys: &'a KeyTree,
        withdrawn_ke: &str,
    ) -> Vec<(FaceId, &'a str, Told<V>, bool)> {
        if self.told.is_empty() {
            return Vec::new();
        }
        let mut about: Vec<_> = self
            .told
            .on(keys)
            .keys_intersecting(withdrawn_ke)
            .into_iter()
            .flat_map(|(reply_ke, holders)| {
                holders
                    .declarations()
                    .map(move |(face, told)| (face, reply_ke, *told))
            })
            .filter(|(face, ..)| self.pushed_to(*face).is_some())
            .map(|(face, reply_ke, told)| {
                // Declared for an aggregate interest, which stays so after the interest ends, or
                // asked for by one now.
                let aggregate = told.aggregate || self.asks_aggregate(keys, face, reply_ke);
                (face, reply_ke, told, aggregate)
            })
            .collect();
        about.sort_unstable_by_key(|&(face, reply_ke, ..)| (face, reply_ke));
        about
    }

    /// Whether `reply_ke` is the target of an aggregate interest `face` holds now.
    fn asks_aggregate(&self, keys: &KeyTree, face: FaceId, reply_ke: &str) -> bool {
        self.interests
            .on(keys)
            .face_value(face, reply_ke)
            .is_some_and(|asked| asked.aggregate)
    }

    /// Whether `face` was told `reply_ke` with `value` already: interning it pushes nothing.
    pub(crate) fn told_as(&self, keys: &KeyTree, face: FaceId, reply_ke: &str, value: V) -> bool {
        self.told
            .on(keys)
            .only(face, reply_ke)
            .map(|told| told.value)
            == Some(value)
    }

    /// Get-or-allocate the decl id `face` is told `reply_ke` under, carrying `value`, returning
    /// `(id, should_push)`. `should_push` is `true` when the reply ke is NEW (first
    /// declaration) or its value CHANGED (a value-aware re-push, same id, updated
    /// value); `false` when the same value was already declared (dedup). For
    /// `V = ()` a value never changes, so `should_push == is_new` — presence-only,
    /// the subscriber behavior. A dedup writes nothing, unless an aggregate interest of the
    /// face now asks for a reply that was not declared as one, which it records.
    fn intern(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        reply_ke: &str,
        value: V,
    ) -> (u64, bool) {
        let asked = self.asks_aggregate(keys, face, reply_ke);
        let before = self.told.on(keys).only(face, reply_ke).copied();
        let aggregate = asked || before.is_some_and(|told| told.aggregate);
        let id = match before {
            Some(told) if told.value == value && told.aggregate == aggregate => {
                return (told.id, false);
            }
            Some(told) => told.id,
            None => {
                let entry = self.face_entry(face);
                entry.next_id += 1;
                entry.next_id
            }
        };
        self.told.set_only(
            keys,
            face,
            reply_ke,
            Told {
                id,
                value,
                aggregate,
            },
        );
        (id, before.map(|told| told.value) != Some(value))
    }

    /// `face`'s entry, for writing, made first if the face holds none.
    fn face_entry(&mut self, face: FaceId) -> &mut AskingFace {
        self.faces.get_mut_or_insert_with(face, || AskingFace::NEW)
    }

    /// Drop the entry of a face left with no interest and nothing told. A face of a peer hat keeps
    /// its own until it goes: it may still hold what this store forgot in silence
    /// ([`end_interest`](Self::end_interest)), so none of its ids is given again.
    fn drop_if_idle(&mut self, face: FaceId) {
        if self.faces.get(&face).map(|entry| entry.origin) == Some(InterestOrigin::PeerHat) {
            return;
        }
        if !self.interests.declares(face)
            && !self.told.declares(face)
            && !self.everything.contains_key(&face)
        {
            self.faces.remove(&face);
        }
    }

    /// Record `face`'s interest `interest_id` in `target`, or in every key for none, under
    /// `origin` when one is given; a re-declare of the same id replaces the interest.
    fn store_with(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        interest_id: u64,
        target: Option<&str>,
        asked: Asked,
        origin: Option<InterestOrigin>,
    ) {
        let entry = self.face_entry(face);
        if let Some(origin) = origin {
            entry.origin = origin;
        }
        match target {
            Some(target) => {
                self.remove_everything(face, interest_id);
                self.interests
                    .insert(keys, face, interest_id, target, asked);
            }
            None => {
                self.interests.remove_id(keys, face, interest_id);
                let ids = self.everything.get_mut_or_default(face);
                if !ids.contains(&interest_id) {
                    ids.push(interest_id);
                }
            }
        }
    }

    /// Record a CLIENT face's FUTURE interest for `target` (a resolved literal), or for every
    /// key where it names none. Keyed by `interest_id`; a re-declare of the same id is last-wins.
    pub fn store_interest(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        interest_id: u64,
        target: impl Into<Option<String>>,
        asked: Asked,
    ) {
        self.store_with(
            keys,
            face,
            interest_id,
            target.into().as_deref(),
            asked,
            None,
        );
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
        keys: &mut KeyTree,
        face: FaceId,
        interest_id: u64,
        target: String,
        asked: Asked,
    ) {
        self.store_with(
            keys,
            face,
            interest_id,
            Some(&target),
            asked,
            Some(InterestOrigin::Mesh),
        );
    }

    /// Record the FUTURE interest of a face of a south PEER-hat region of a router node. Same
    /// bookkeeping as [`store_interest`](Self::store_interest); the role it stamps is
    /// [`InterestOrigin::PeerHat`], which lets the push paths reach the face with the one
    /// restriction that role carries.
    pub fn store_peer_hat_interest(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        interest_id: u64,
        target: impl Into<Option<String>>,
        asked: Asked,
    ) {
        self.store_with(
            keys,
            face,
            interest_id,
            target.into().as_deref(),
            asked,
            Some(InterestOrigin::PeerHat),
        );
    }

    /// Keep, of a face held under `origin` from now on, that it was told `reply_ke` with `value`
    /// under `id` by another than this store: it is not told it again and is withdrawn it by that
    /// id, and no id given it from here on is `id`. With no `reply_ke` the id alone is kept from
    /// being given.
    #[cfg(feature = "router")]
    pub(crate) fn told_before(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        origin: InterestOrigin,
        id: u64,
        reply_ke: Option<(&str, V)>,
    ) {
        let entry = self.face_entry(face);
        entry.origin = origin;
        entry.next_id = entry.next_id.max(id);
        if let Some((reply_ke, value)) = reply_ke {
            // Whether it stands for all its key meets is said by the interest it answers, as the
            // face's own is asked (`intern`, `told_about`).
            let aggregate = false;
            let told = Told {
                id,
                value,
                aggregate,
            };
            self.told.set_only(keys, face, reply_ke, told);
        }
    }

    /// Get-or-allocate the decl id the CURRENT-dump reply of a FUTURE interest
    /// carries for `reply_ke` (with the folded `value`), seeding `told` so a later
    /// FUTURE push of the same ke dedups (subs) or re-pushes on a value change
    /// (qabls). Always returns an id (the current dump reports the declaration
    /// whether or not the id is new). Call only after
    /// [`store_interest`](Self::store_interest) for the same face; an existing
    /// entry's id is reused (redundant re-declare stays idempotent on pico), and its
    /// stored value is REFRESHED to `value` so the seed matches what the dump emitted.
    pub fn intern_current_reply(
        &mut self,
        keys: &mut KeyTree,
        face: FaceId,
        reply_ke: &str,
        value: V,
    ) -> u64 {
        self.intern(keys, face, reply_ke, value).0
    }

    /// A newly-learned declaration `new_ke` sourced at `origin` (`None` for a
    /// self-originated local declaration, which has no inbound face) — return the
    /// `(face, reply keyexpr, decl id, value)` FUTURE pushes to emit: one per stored
    /// interest whose target INTERSECTS `new_ke`, on a face other than `origin`,
    /// whose reply keyexpr (the interest ke for an aggregate interest, else
    /// `new_ke`) is NEW to that face OR whose value CHANGED.
    ///
    /// `value_of(keys, reply_ke, ..)`, given the tree the call holds for writing, yields the value to declare for a given reply keyexpr —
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
    ///
    /// The faces are those `reaches` admits, given the face and the role it is held under. The
    /// caller states what the store cannot know: which
    /// region a face is in, so that a declaration made in a region served by the peer hat is
    /// not pushed to another face of it, and which faces a derived declaration of one region
    /// is meant for.
    ///
    /// `told_all` are the faces told every declaration with nothing asked, each once and with the
    /// role it is told by, which the router's table of its faces says and this store does not.
    pub fn pushes_for_new_in<
        R: Fn(FaceId, InterestOrigin) -> bool,
        F: Fn(&KeyTree, &str, FaceId, bool) -> V,
    >(
        &mut self,
        keys: &mut KeyTree,
        new_ke: &str,
        origin: Option<FaceId>,
        told_all: impl Iterator<Item = (FaceId, InterestOrigin)>,
        reaches: R,
        value_of: F,
    ) -> Vec<(FaceId, String, u64, V)> {
        // Read: the reply kes each asking face wants and the value each would carry, kept only
        // where interning would push (a new reply ke or a changed value).
        let mut to_push: Vec<(FaceId, String, V)> = Vec::new();
        for (face, reply_ke, aggregate, role) in self.replies_for(keys, new_ke, told_all) {
            if origin == Some(face) {
                continue; // never echo a declaration back to the face that sourced it
            }
            if !reaches(face, role) {
                continue;
            }
            let value = value_of(keys, reply_ke, face, aggregate);
            if !self.told_as(keys, face, reply_ke, value) {
                to_push.push((face, reply_ke.to_owned(), value));
            }
        }
        // Write: only the faces pushed to.
        let mut out = Vec::with_capacity(to_push.len());
        for (face, reply_ke, value) in to_push {
            let (id, should_push) = self.intern(keys, face, &reply_ke, value);
            debug_assert!(should_push, "the read kept only what interning pushes");
            out.push((face, reply_ke, id, value));
        }
        out
    }

    /// Remove a FUTURE interest by `interest_id` on `face` — an inbound
    /// `Interest(Final)`. Returns `true` if one was removed.
    ///
    /// Ending an interest removes the interest and nothing else: what was declared to the face
    /// (`told`) and the face's id counter stay, even when it was the face's last interest.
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
    pub fn remove_interest(&mut self, keys: &mut KeyTree, face: FaceId, interest_id: u64) -> bool {
        let removed = self.interests.remove_id(keys, face, interest_id).is_some()
            || self.remove_everything(face, interest_id);
        if removed {
            self.drop_if_idle(face);
        }
        removed
    }

    /// End `face`'s FUTURE interest `interest_id` in subscribers or queryables: an inbound
    /// `Interest(Final)`. Returns `true` if the face held one.
    ///
    /// A client's is [`remove_interest`](Self::remove_interest). A face of a peer hat is besides
    /// told nothing more of what no interest it still holds asks for: that is forgotten here and
    /// not retracted, and its withdrawal reaches the face no more, as upstream's peer hat forgets it
    /// (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `.remove_simple_resource_interest(msg.id);`).
    ///
    /// What an interest it still holds asks for stays, whenever that interest was asked. Upstream
    /// counts for a declaration the interests that asked for it as it was told, and not one in later
    /// declarations alone that came after (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
    /// `fn maybe_propagate_subscriber(` returns at a declaration told already): it forgets the
    /// declaration with the first interest, and the face, which still asks, is never told that it
    /// went. Here the face is told. Upstream's record of the tokens it declared
    /// outlives the interest under either hat, so the end of an interest in tokens is
    /// `remove_interest` for both.
    pub fn end_interest(&mut self, keys: &mut KeyTree, face: FaceId, interest_id: u64) -> bool {
        let ended = self.interests.remove_id(keys, face, interest_id);
        if ended.is_none() && !self.remove_everything(face, interest_id) {
            return false;
        }
        if self.origin_of(face) == InterestOrigin::PeerHat {
            let told = self.told.on(keys);
            let asked: Vec<&str> = match &ended {
                Some(ended) => told
                    .keys_intersecting(ended)
                    .into_iter()
                    .map(|(reply_ke, _)| reply_ke)
                    .filter(|reply_ke| told.only(face, reply_ke).is_some())
                    .collect(),
                None => told.keys_of(face).map(|reply_ke| &**reply_ke).collect(),
            };
            let unasked: Vec<String> = asked
                .into_iter()
                .filter(|reply_ke| !self.asks_for(keys, face, reply_ke))
                .map(ToOwned::to_owned)
                .collect();
            for reply_ke in unasked {
                self.told.remove_only(keys, face, &reply_ke);
            }
        }
        self.drop_if_idle(face);
        true
    }

    /// Whether an interest `face` holds asks for the reply `reply_ke`: an aggregate one for its
    /// target alone, any other for every key it meets.
    fn asks_for(&self, keys: &KeyTree, face: FaceId, reply_ke: &str) -> bool {
        if self.everything.contains_key(&face) {
            return true;
        }
        self.interests
            .on(keys)
            .keys_intersecting(reply_ke)
            .into_iter()
            .any(|(target, holders)| {
                holders
                    .declarations()
                    .any(|(at, asked)| at == face && (!asked.aggregate || target == reply_ke))
            })
    }

    /// A declaration for `withdrawn_ke` was WITHDRAWN (R311y151 undeclare-push) —
    /// return the `(face, reply keyexpr, decl id)` UNDECLARE pushes to emit and
    /// REMOVE their now-stale `told` entries: one per pushed reply ke that
    /// `withdrawn_ke` could have backed (they INTERSECT) AND is NO LONGER backed
    /// (`!still_backed(reply_ke)`). The caller must run this AFTER the withdrawn
    /// declaration is removed from its routing table, so `still_backed` reflects the
    /// post-withdrawal state (a reply ke backed by ANOTHER declaration must return
    /// `true` and NOT be undeclared — the aggregate multi-backer case). The caller
    /// builds an unsolicited `Undeclare{Subscriber,Queryable}(id)` (interest_id
    /// `None`) and sends it to `face`; clearing `told` re-arms the pico write-filter
    /// AND lets a later re-declaration of the ke re-push. A face is told the retraction
    /// whether or not an interest of it is still live, since it holds the row until told
    /// ([`remove_interest`](Self::remove_interest)); a face left with no interest and
    /// nothing declared is dropped here. Value-agnostic — an
    /// undeclare drops the entry regardless of `V` (the qabl value-downgrade on a
    /// PARTIAL withdrawal, where the reply ke stays backed, is a separate unit —
    /// [`re_pushes_for_withdrawn`](Self::re_pushes_for_withdrawn), R311y153 — NOT
    /// touched here, since this method is value-agnostic).
    ///
    /// `still_backed(reply_ke, face, aggregate)` is told the face, since what a face declares
    /// itself backs nothing it was told, and whether the reply ke was declared for, or
    /// is now the target of, an aggregate interest of the face: only such a reply stands for
    /// everything its target meets, so it alone stays backed by a declaration that merely
    /// intersects it. A reply for a resource is backed while something is declared on that
    /// very key.
    pub fn forgets_for_withdrawn<B: Fn(&KeyTree, &str, FaceId, bool) -> bool>(
        &mut self,
        keys: &mut KeyTree,
        withdrawn_ke: &str,
        still_backed: B,
    ) -> Vec<(FaceId, String, u64)> {
        self.forgets_for_withdrawn_in(keys, withdrawn_ke, |_| true, still_backed)
    }

    /// [`forgets_for_withdrawn`](Self::forgets_for_withdrawn) for the faces `reaches` admits:
    /// the retraction of what self advertised into one region, which the faces of that region
    /// alone were told, and which is backed by what the OTHER regions hold, so the caller's
    /// `still_backed` is that region's.
    pub fn forgets_for_withdrawn_in<
        R: Fn(FaceId) -> bool,
        B: Fn(&KeyTree, &str, FaceId, bool) -> bool,
    >(
        &mut self,
        keys: &mut KeyTree,
        withdrawn_ke: &str,
        reaches: R,
        still_backed: B,
    ) -> Vec<(FaceId, String, u64)> {
        // Read: the pushed reply kes the withdrawal could have un-backed (the withdrawn ke
        // intersects the reply ke) that are now unbacked, by face.
        let mut to_forget: Vec<(FaceId, String)> = Vec::new();
        for (face, reply_ke, _, aggregate) in self.told_about(keys, withdrawn_ke) {
            if reaches(face) && !still_backed(keys, reply_ke, face, aggregate) {
                to_forget.push((face, reply_ke.to_owned()));
            }
        }
        // Write: only the faces forgotten on.
        let mut out = Vec::with_capacity(to_forget.len());
        for (face, reply_ke) in to_forget {
            if let Some(told) = self.told.remove_only(keys, face, &reply_ke) {
                self.drop_if_idle(face);
                out.push((face, reply_ke, told.id));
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
    /// that predates it was never interned into `told`. Only the token plane has
    /// the arm upstream; the caller is the token withdrawal.
    ///
    /// Read-only, and it walks the same `Client` role the push paths do.
    pub fn unannounced_withdrawals(
        &self,
        keys: &KeyTree,
        withdrawn_ke: &str,
        announced: &[FaceId],
    ) -> Vec<FaceId> {
        self.unannounced_withdrawals_in(keys, withdrawn_ke, announced, |_, origin| {
            origin == InterestOrigin::Client
        })
    }

    /// [`unannounced_withdrawals`](Self::unannounced_withdrawals) for the faces `reaches` admits,
    /// given the face and the role it is held under: the withdrawal of what self advertised into
    /// one region, which the asking faces of that region alone are told.
    pub fn unannounced_withdrawals_in<R: Fn(FaceId, InterestOrigin) -> bool>(
        &self,
        keys: &KeyTree,
        withdrawn_ke: &str,
        announced: &[FaceId],
        reaches: R,
    ) -> Vec<FaceId> {
        let mut faces = if self.interests.is_empty() {
            Vec::new()
        } else {
            self.interests.on(keys).faces_intersecting(withdrawn_ke)
        };
        if !self.everything.is_empty() {
            faces.extend(self.everything.keys());
            faces.sort_unstable();
            faces.dedup();
        }
        faces.retain(|face| reaches(*face, self.origin_of(*face)) && !announced.contains(face));
        faces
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
    /// ITERATING face as `dest` — exactly as [`pushes_for_new_in`](Self::pushes_for_new_in) —
    /// so a per-destination fold excludes that face's own co-hosted declaration
    /// like-for-like (see `merged_qabl_info` of the tokio engine's router).
    ///
    /// Inert for `V = ()` — a `()` value never differs, so the SUBSCRIBER plane never
    /// downgrades (a `DeclareSubscriber` carries no value; only
    /// [`FutureQablStore`]'s `undeclare_push`
    /// drives this). Iterates `told` (the reply kes ALREADY declared to the face —
    /// zenoh `face_hat.local_qabls`), NOT `interests` (that is
    /// [`pushes_for_new_in`](Self::pushes_for_new_in)'s ingest domain): only an
    /// already-declared id can be downgraded in place. `intern`'s value-diff is the
    /// analogue of zenoh's `register_router_queryable` -> `propagate_simple_queryable`
    /// re-declare gate `current.unwrap().1 != info` (hat/router/queries.rs:255, reusing
    /// the same id `current.map(|c| c.0)` at :274-276), which fires on a partial
    /// node-removal via the `register_router_queryable(local_router_qabl_info)` call at
    /// queries.rs:930-940.
    pub fn re_pushes_for_withdrawn<F: Fn(&KeyTree, &str, FaceId, bool) -> V>(
        &mut self,
        keys: &mut KeyTree,
        withdrawn_ke: &str,
        value_of: F,
    ) -> Vec<(FaceId, String, u64, V)> {
        // Read: the still-present pushed reply kes intersecting `withdrawn_ke` whose
        // re-folded value differs from the one declared — the same read-then-write shape
        // as `pushes_for_new`.
        let mut to_re_push: Vec<(FaceId, String, V)> = Vec::new();
        for (face, reply_ke, told, aggregate) in self.told_about(keys, withdrawn_ke) {
            let value = value_of(keys, reply_ke, face, aggregate);
            if told.value != value {
                to_re_push.push((face, reply_ke.to_owned(), value));
            }
        }
        // Write: only the faces re-pushed to.
        let mut out = Vec::with_capacity(to_re_push.len());
        for (face, reply_ke, value) in to_re_push {
            let (id, changed) = self.intern(keys, face, &reply_ke, value);
            debug_assert!(changed, "the read kept only the values that changed");
            out.push((face, reply_ke, id, value));
        }
        out
    }

    /// Drop ALL of a face's future-interest state — the `deregister` face-down
    /// purge. Returns `true` if the face held any.
    pub fn purge_face(&mut self, keys: &mut KeyTree, face: FaceId) -> bool {
        self.interests.remove_face(keys, face, |_| ());
        self.everything.remove(&face);
        self.told.remove_face(keys, face, |_| ());
        self.faces.remove(&face).is_some()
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
    /// `told`. The two are easy to confuse because they are neighbours on the
    /// same struct, and they answer OPPOSITE questions: `interests` is what the
    /// face ASKED FOR (upstream's `remote_interests`) and `told` is what this
    /// node DECLARED BACK to it (upstream's `face_hat.local_subs`). A publisher
    /// leg folded from `told` would report this node's own declarations as the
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
    ///
    /// An interest in every key names no resource and is left out, as upstream's walk leaves it.
    pub fn iter_interests<'s>(
        &'s self,
        keys: &'s KeyTree,
    ) -> impl Iterator<Item = (FaceId, &'s str, InterestOrigin)> + 's {
        self.faces.iter().flat_map(move |(face, entry)| {
            let origin = entry.origin;
            self.interests
                .on(keys)
                .keys_of(*face)
                .map(move |target| (*face, &**target, origin))
        })
    }

    /// Every interest a face holds on a key, as it was asked: the face, the id the face gave it, its
    /// target and what it carries beside it. One in every key is held for a gateway beside the
    /// stores, whole (`hold_beside_the_stores`).
    pub fn asked<'s>(
        &'s self,
        keys: &'s KeyTree,
    ) -> impl Iterator<Item = (FaceId, u64, &'s str, Asked)> + 's {
        self.faces.iter().flat_map(move |(face, _)| {
            self.interests
                .on(keys)
                .ids_of(*face)
                .map(move |(id, target, asked)| (*face, id, &**target, *asked))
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
        self.faces.len()
    }

    /// Test-only: require the faces with an entry to be those with an interest or something told, and
    /// those of a peer hat that had one.
    #[cfg(test)]
    fn assert_faces(&self) {
        let everything = self.everything.keys().copied();
        for face in self
            .interests
            .faces()
            .chain(self.told.faces())
            .chain(everything)
        {
            assert!(self.faces.get(&face).is_some(), "{face:?} holds no entry");
        }
        for (face, entry) in self.faces.iter() {
            assert!(
                self.interests.declares(*face)
                    || self.told.declares(*face)
                    || self.everything.contains_key(face)
                    || entry.origin == InterestOrigin::PeerHat,
                "{face:?} holds nothing beside its entry"
            );
        }
    }

    /// Test-only: number of stored interests on `face`.
    #[cfg(test)]
    fn interest_count(&self, keys: &KeyTree, face: FaceId) -> usize {
        self.interests.on(keys).keys_of(face).count()
    }

    /// Test-only: number of reply keyexprs pushed to `face`.
    #[cfg(test)]
    fn pushed_count(&self, keys: &KeyTree, face: FaceId) -> usize {
        self.told.on(keys).keys_of(face).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use alloc::string::ToString;

    use wz_session_core::keyexpr_match::keyexpr_intersects;

    use crate::hash::RemoteKeyHasher;

    /// An interest answered by each declaration it matches, as a session asks it.
    const EACH: Asked = Asked {
        aggregate: false,
        keyexprs: true,
    };
    /// An interest answered once on its own key, as a publisher of a client asks it.
    const AGGREGATE: Asked = Asked {
        aggregate: true,
        keyexprs: true,
    };

    fn face(n: u64) -> FaceId {
        FaceId(n)
    }

    /// The keys of a router of these tests.
    fn keys() -> RemoteKeyHasher {
        RemoteKeyHasher::new(0xf07e_0001, 0xf07e_0002)
    }

    impl<V: Copy + PartialEq> FutureInterestStore<V> {
        /// The pushes of a declaration that may reach every face.
        fn pushes_for_new<F: Fn(&KeyTree, &str, FaceId, bool) -> V>(
            &mut self,
            keys: &mut KeyTree,
            new_ke: &str,
            origin: Option<FaceId>,
            value_of: F,
        ) -> Vec<(FaceId, String, u64, V)> {
            let told_all = core::iter::empty();
            self.pushes_for_new_in(keys, new_ke, origin, told_all, |_, _| true, value_of)
        }
    }

    /// What a store holds of a key is on the router's tree, and gone from it with the face: turned
    /// red by a purge that leaves a key standing.
    #[test]
    fn the_store_keeps_its_keys_on_the_routers_tree() {
        let mut keys = KeyTree::new(keys());
        let mut store = FutureSubStore::new(&mut keys);
        store.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), EACH);
        let pushes = store.pushes_for_new(&mut keys, "demo/a", None, |_, _, _, _| ());
        assert_eq!(pushes.len(), 1, "the interest is pushed to");
        assert!(keys.find("demo/**").is_some(), "what was asked");
        assert!(keys.find("demo/a").is_some(), "what was told");
        assert!(store.purge_face(&mut keys, face(1)));
        assert!(keys.is_empty());
    }

    /// A face told all with nothing asked is pushed each key once, holds nothing here before the
    /// first and nothing once the last is withdrawn, and one that asked is pushed what it asked for
    /// beside it. Turned red by a store that reads its interests alone, or that takes each face it
    /// holds for one told all (`replies_for`).
    #[test]
    fn a_face_that_asks_for_everything_is_pushed_every_key() {
        let mut keys = KeyTree::new(keys());
        let mut store = FutureSubStore::new(&mut keys);
        store.store_interest(&mut keys, face(3), 7, "demo/*".to_owned(), EACH);
        let pushed = |store: &mut FutureSubStore, keys: &mut KeyTree, key: &str| {
            let told_all = [
                (face(2), InterestOrigin::PeerHat),
                (face(1), InterestOrigin::Client),
            ];
            let from = Some(face(2));
            let any = |_, _| true;
            let all = told_all.into_iter();
            let pushes = store.pushes_for_new_in(keys, key, from, all, any, |_, _, _, _| ());
            let to: Vec<_> = pushes.into_iter().map(|(to, ..)| to).collect();
            to
        };
        assert_eq!(store.face_count(), 1, "the face that asked alone");
        for (key, to) in [
            ("demo/a", &[face(1), face(3)][..]),
            ("other/b", &[face(1)][..]),
        ] {
            assert_eq!(
                pushed(&mut store, &mut keys, key),
                to,
                "all but the declarer"
            );
            assert!(pushed(&mut store, &mut keys, key).is_empty(), "told once");
        }
        for key in ["demo/a", "other/b"] {
            store.forgets_for_withdrawn(&mut keys, key, |_, _, _, _| false);
        }
        assert_eq!(
            store.face_count(),
            1,
            "nothing is kept of a face told nothing"
        );
        store.assert_faces();
    }

    /// The rows the store holds are its interests, one per face and id whatever the role it is
    /// held under; storing an id the face holds again replaces it and adds none.
    #[test]
    fn the_store_counts_one_row_per_interest_a_face_holds() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        assert_eq!(s.interests(), 0);
        assert!(!s.holds_interest(&keys, face(1), 7));
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        s.store_peer_hat_interest(&mut keys, face(2), 7, "demo/a".to_owned(), EACH);
        s.store_reporting_only_interest(&mut keys, face(3), 1, "demo/b".to_owned(), EACH);
        assert_eq!(s.interests(), 3);
        assert!(s.holds_interest(&keys, face(1), 7));
        assert!(
            !s.holds_interest(&keys, face(1), 8),
            "another id of the face"
        );
        s.store_interest(&mut keys, face(1), 7, "other/**".to_owned(), EACH);
        assert_eq!(s.interests(), 3, "a replaced interest is no new row");
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert!(!s.holds_interest(&keys, face(1), 7));
        assert!(s.purge_face(&mut keys, face(2)));
        assert_eq!(s.interests(), 1);
    }

    /// An interest in every key is owed every declaration, one whose key `**` meets not included,
    /// as a resource and never as an aggregate; it is one row under its id, replaced by an interest
    /// on a key under the same id and the other way round. What it was told is withdrawn after it
    /// ends for a client and forgotten with it for a face of a peer hat, unless an interest it still
    /// holds asks. Turned red by an interest that names no key left out of the store, or kept as
    /// one in `**`.
    #[test]
    fn an_interest_in_every_key_is_owed_every_declaration_until_it_ends() {
        for peer_hat in [false, true] {
            let mut keys = KeyTree::new(keys());
            let mut s = FutureSubStore::new(&mut keys);
            let ask = |s: &mut FutureSubStore, keys: &mut KeyTree, id, target: Option<&str>| {
                let target = target.map(ToOwned::to_owned);
                if peer_hat {
                    s.store_peer_hat_interest(keys, face(1), id, target, EACH);
                } else {
                    s.store_interest(keys, face(1), id, target, EACH);
                }
            };
            let push = |s: &mut FutureSubStore, keys: &mut KeyTree, key: &str| -> Vec<String> {
                s.pushes_for_new(keys, key, Some(face(9)), |_, _, _, aggregate| {
                    assert!(!aggregate, "no key to aggregate on")
                })
                .into_iter()
                .map(|(_, reply_ke, _, ())| reply_ke)
                .collect()
            };
            ask(&mut s, &mut keys, 7, None);
            ask(&mut s, &mut keys, 7, None);
            assert_eq!(s.interests(), 1, "asked again under its id");
            assert!(s.holds_interest(&keys, face(1), 7));
            assert_eq!(push(&mut s, &mut keys, "demo/a"), ["demo/a"]);
            assert_eq!(push(&mut s, &mut keys, "@v/b"), ["@v/b"]);
            assert_eq!(
                s.unannounced_withdrawals_in(&keys, "@v/c", &[], |_, _| true),
                [face(1)]
            );
            assert_eq!(s.iter_interests(&keys).count(), 0, "it names no resource");
            s.assert_faces();

            ask(&mut s, &mut keys, 8, Some("demo/*"));
            assert!(s.end_interest(&mut keys, face(1), 7));
            assert!(!s.end_interest(&mut keys, face(1), 7), "ended once");
            assert_eq!(push(&mut s, &mut keys, "other/c"), [] as [String; 0]);
            let mut withdrawn: Vec<String> = ["@v/b", "demo/a"]
                .iter()
                .flat_map(|key| s.forgets_for_withdrawn(&mut keys, key, |_, _, _, _| false))
                .map(|(_, reply_ke, _)| reply_ke)
                .collect();
            withdrawn.sort_unstable();
            let still: &[&str] = if peer_hat {
                &["demo/a"]
            } else {
                &["@v/b", "demo/a"]
            };
            assert_eq!(withdrawn, still, "peer hat {peer_hat}");
            s.assert_faces();

            ask(&mut s, &mut keys, 8, None);
            assert_eq!(s.interests(), 1, "the interest on a key is replaced");
            assert_eq!(push(&mut s, &mut keys, "other/c"), ["other/c"]);
            ask(&mut s, &mut keys, 8, Some("demo/*"));
            assert_eq!(s.interests(), 1, "and replaces the one in every key");
            assert_eq!(push(&mut s, &mut keys, "other/d"), [] as [String; 0]);
            ask(&mut s, &mut keys, 9, None);
            assert!(s.purge_face(&mut keys, face(1)));
            assert_eq!(s.interests(), 0);
            assert_eq!(push(&mut s, &mut keys, "other/e"), [] as [String; 0]);
            s.assert_faces();
        }
    }

    /// A store with no interest pushes nothing for a declaration, before any interest and after
    /// the last one ended, and forgets nothing for a withdrawal but what it declared.
    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn a_store_with_no_interest_pushes_nothing_and_forgets_only_what_it_declared() {
        let mut keys = KeyTree::new(keys());
        let mut store = FutureQablStore::new(&mut keys);
        let info = |_: &KeyTree, _: &str, _: FaceId, _: bool| QueryableInfo::DEFAULT;
        assert!(store
            .pushes_for_new(&mut keys, "demo/a", None, info)
            .is_empty());
        assert!(store
            .forgets_for_withdrawn(&mut keys, "demo/a", |_, _, _, _| false)
            .is_empty());
        store.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), EACH);
        let pushed = store.pushes_for_new(&mut keys, "demo/a", None, info);
        assert_eq!(pushed.len(), 1, "the interest is pushed to: {pushed:?}");
        assert!(store.remove_interest(&mut keys, face(1), 7));
        assert!(store
            .pushes_for_new(&mut keys, "demo/b", None, info)
            .is_empty());
        let forgets = store.forgets_for_withdrawn(&mut keys, "demo/a", |_, _, _, _| false);
        assert_eq!(
            forgets,
            [(face(1), "demo/a".to_owned(), pushed[0].2)],
            "what was declared is retracted after the interest ended"
        );
        assert!(store
            .forgets_for_withdrawn(&mut keys, "demo/a", |_, _, _, _| false)
            .is_empty());
        assert_eq!(store.face_count(), 0, "a face holding nothing is gone");
        store.assert_faces();
    }

    // ── SUBSCRIBER plane (V = ()): the R311y146 presence-only behavior, unchanged
    // by the R311y150 generic lift (a `()` value never differs, so the re-push logic
    // is inert — these prove the specialization is behavior-preserving). ──────────

    #[test]
    fn pub_before_sub_pushes_the_first_later_sub_with_a_non_zero_id() {
        // The raison d'être: an interest arrives with NO matching sub (empty
        // current dump seeds nothing), then a sub is learned later -> exactly one
        // push, id >= 1.
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let pushes = s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ());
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
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), EACH);
        let pushes = s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ());
        assert_eq!(pushes.len(), 1);
        assert_eq!(
            pushes[0].1, "demo/data",
            "non-aggregate replies with the concrete ke"
        );
    }

    #[test]
    fn a_second_sub_for_an_aggregate_interest_dedups() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let first = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        assert_eq!(first.len(), 1);
        let second = s.pushes_for_new(&mut keys, "demo/b", Some(face(9)), |_, _, _, _| ());
        assert!(
            second.is_empty(),
            "a second sub under the same aggregate ke needs no new declare (filter already off)",
        );
    }

    #[test]
    fn a_non_matching_sub_pushes_nothing() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        assert!(
            s.pushes_for_new(&mut keys, "other/key", Some(face(9)), |_, _, _, _| ())
                .is_empty(),
            "a sub outside the interest target is not pushed",
        );
    }

    #[test]
    fn a_sub_sourced_by_the_interest_holder_is_not_echoed() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        assert!(
            s.pushes_for_new(&mut keys, "demo/data", Some(face(1)), |_, _, _, _| ())
                .is_empty(),
            "never push a declaration back to the face that sourced it",
        );
    }

    #[test]
    fn current_dump_seed_dedups_the_later_matching_push() {
        // A sub that existed at interest time is reported by the current dump
        // (intern_current_reply seeds `told`); a later re-learn of the SAME
        // aggregate ke must not double-declare.
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let seeded_id = s.intern_current_reply(&mut keys, face(1), "demo/**", ());
        assert!(seeded_id >= 1);
        assert!(
            s.pushes_for_new(&mut keys, "demo/late", Some(face(9)), |_, _, _, _| ())
                .is_empty(),
            "the aggregate reply ke was already seeded by the current dump",
        );
    }

    #[test]
    fn two_interests_same_target_share_one_push() {
        // Two publishers on the same key -> two interests, one aggregate target ->
        // a single declaration covers both (pico fires every matching filter).
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/x".to_owned(), AGGREGATE);
        s.store_interest(&mut keys, face(1), 8, "demo/x".to_owned(), AGGREGATE);
        let pushes = s.pushes_for_new(&mut keys, "demo/x", Some(face(9)), |_, _, _, _| ());
        assert_eq!(
            pushes.len(),
            1,
            "one reply ke -> one push, not one-per-interest"
        );
    }

    #[test]
    fn two_faces_each_get_their_own_push() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        s.store_interest(&mut keys, face(2), 3, "demo/**".to_owned(), AGGREGATE);
        let mut pushes = s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ());
        pushes.sort_by_key(|(f, _, _, _)| f.0);
        assert_eq!(pushes.len(), 2);
        assert_eq!(pushes[0].0, face(1));
        assert_eq!(pushes[1].0, face(2));
    }

    #[test]
    fn interest_final_removes_one_interest_and_stops_its_future_pushes() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        assert!(
            s.remove_interest(&mut keys, face(1), 7),
            "the stored interest is removed"
        );
        assert!(
            s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ())
                .is_empty(),
            "a removed interest attracts no further pushes",
        );
        assert!(
            !s.remove_interest(&mut keys, face(1), 7),
            "removing again is a no-op"
        );
    }

    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn interest_final_of_the_last_interest_keeps_what_was_declared() {
        // Removing the LAST interest (the publisher dropped) keeps the declaration the face
        // was told: the face still holds it, and a later publisher on the face is answered
        // under the same id by its current dump, as upstream's record of declarations
        // outlives the interest.
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let pushed = s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ());
        assert_eq!(s.pushed_count(&keys, face(1)), 1);
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert_eq!(s.interest_count(&keys, face(1)), 0);
        assert_eq!(
            s.pushed_count(&keys, face(1)),
            1,
            "what was declared outlives the last interest"
        );
        s.store_interest(&mut keys, face(1), 9, "demo/**".to_owned(), AGGREGATE);
        assert_eq!(
            s.intern_current_reply(&mut keys, face(1), "demo/**", ()),
            pushed[0].2,
            "the new publisher's current dump names the id the face holds"
        );
        assert!(
            s.pushes_for_new(&mut keys, "demo/late", Some(face(9)), |_, _, _, _| ())
                .is_empty(),
            "a later sub under the declared aggregate needs no new declaration"
        );
        s.assert_faces();
    }

    #[test]
    fn interest_final_of_one_of_several_keeps_pushed_for_the_rest() {
        // Removing ONE of several interests keeps `told` — a shared reply ke may
        // still back a live publisher — and so does removing the last.
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        s.store_interest(&mut keys, face(1), 8, "other/**".to_owned(), AGGREGATE);
        let _ = s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ());
        assert_eq!(s.pushed_count(&keys, face(1)), 1);
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert_eq!(s.interest_count(&keys, face(1)), 1, "interest 8 remains");
        assert_eq!(
            s.pushed_count(&keys, face(1)),
            1,
            "pushed kept while an interest remains"
        );
        assert!(s.remove_interest(&mut keys, face(1), 8));
        assert_eq!(
            s.pushed_count(&keys, face(1)),
            1,
            "pushed kept after the last interest"
        );
        assert_eq!(s.face_count(), 1, "the face is kept while it holds a row");
    }

    #[test]
    fn purge_face_drops_everything_for_a_face() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        s.store_interest(&mut keys, face(2), 3, "other/**".to_owned(), AGGREGATE);
        assert!(s.purge_face(&mut keys, face(1)));
        assert_eq!(s.face_count(), 1, "only face 2 remains");
        assert!(
            s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ())
                .is_empty(),
            "the purged face attracts no push",
        );
        assert!(
            !s.purge_face(&mut keys, face(1)),
            "purging an absent face is a no-op"
        );
    }

    #[test]
    fn ids_start_at_one_and_advance_within_a_face_lifetime() {
        // Ids start at 1 (0 is reserved for a non-future current reply + pico's
        // declarations-propagation sentinel) and advance per distinct reply ke while
        // the face entry lives. (The entry goes only once every id it handed out was
        // retracted, so a fresh entry's ids collide with no row the face holds.)
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), EACH);
        let a = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        let b = s.pushes_for_new(&mut keys, "demo/b", Some(face(9)), |_, _, _, _| ());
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
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/key".to_owned(), EACH);
        let pushed = s.pushes_for_new(&mut keys, "demo/key", Some(face(9)), |_, _, _, _| ());
        assert_eq!(pushed, [(face(1), "demo/key".to_owned(), 1_u64, ())]);
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert_eq!(s.interest_count(&keys, face(1)), 0);
        let forgets = s.forgets_for_withdrawn(&mut keys, "demo/key", |_, _, _, _| false);
        assert_eq!(
            forgets,
            [(face(1), "demo/key".to_owned(), 1_u64)],
            "the face is told the retraction of the row it holds"
        );
        s.assert_faces();
    }

    /// An id the face may still hold a row under is not handed out again: a declaration made
    /// after the face's last interest ended and another began takes the next id.
    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn a_face_whose_interest_ended_is_not_given_an_id_it_still_holds() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), EACH);
        let first = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        assert_eq!(first[0].2, 1);
        assert!(s.remove_interest(&mut keys, face(1), 7));
        s.store_interest(&mut keys, face(1), 8, "demo/**".to_owned(), EACH);
        let second = s.pushes_for_new(&mut keys, "demo/b", Some(face(9)), |_, _, _, _| ());
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].2, 2, "id 1 is still the face's row for demo/a");
        assert_eq!(
            s.forgets_for_withdrawn(&mut keys, "demo/a", |_, _, _, _| false),
            [(face(1), "demo/a".to_owned(), 1_u64)],
            "the earlier row keeps its own id"
        );
        s.assert_faces();
    }

    /// The end of an interest of a peer hat's face forgets what it alone asked for: that is
    /// retracted no more, is told again to an interest that comes, and its id is given to nothing
    /// else, while what another interest of the face asks for stays. A client's ends without any of
    /// it (the CONTROL). Turned red by an `end_interest` that forgets for no face, for every one, or
    /// whatever else the face asks for, or by an entry dropped with its ids (`drop_if_idle`).
    #[test]
    fn an_ended_interest_of_a_peer_hats_face_forgets_what_it_alone_asked_for() {
        for peer in [true, false] {
            let mut keys = KeyTree::new(keys());
            let mut s = FutureSubStore::new(&mut keys);
            let ask = |s: &mut FutureSubStore, keys: &mut KeyTree, id, target: &str| {
                if peer {
                    s.store_peer_hat_interest(keys, face(1), id, target.to_owned(), EACH);
                } else {
                    s.store_interest(keys, face(1), id, target.to_owned(), EACH);
                }
            };
            let push = |s: &mut FutureSubStore, keys: &mut KeyTree, key: &str| -> Vec<u64> {
                s.pushes_for_new(keys, key, Some(face(9)), |_, _, _, _| ())
                    .into_iter()
                    .map(|(_, _, id, ())| id)
                    .collect()
            };
            let forget = |s: &mut FutureSubStore, keys: &mut KeyTree, key: &str| -> Vec<u64> {
                s.forgets_for_withdrawn(keys, key, |_, _, _, _| false)
                    .into_iter()
                    .map(|(_, _, id)| id)
                    .collect()
            };
            ask(&mut s, &mut keys, 7, "demo/**");
            ask(&mut s, &mut keys, 8, "demo/b");
            assert_eq!(push(&mut s, &mut keys, "demo/a"), [1]);
            assert_eq!(push(&mut s, &mut keys, "demo/b"), [2]);
            assert!(!s.end_interest(&mut keys, face(1), 5), "never asked");
            assert!(s.end_interest(&mut keys, face(1), 7));
            let retracted = forget(&mut s, &mut keys, "demo/a");
            assert_eq!(retracted, if peer { vec![] } else { vec![1] });
            assert_eq!(forget(&mut s, &mut keys, "demo/b"), [2], "still asked for");
            assert!(s.end_interest(&mut keys, face(1), 8));
            s.assert_faces();
            ask(&mut s, &mut keys, 9, "demo/a");
            let next = push(&mut s, &mut keys, "demo/a");
            assert_eq!(next, if peer { [3] } else { [1] }, "peer: {peer}");
        }
    }

    /// An interest that comes after a declaration was told, and asks for later ones alone, keeps it
    /// once the interest it was told for ends: the face is told its withdrawal, and is not told the
    /// declaration a second time. Turned red by an `end_interest` that reads only the interests a
    /// declaration was told for.
    #[test]
    fn an_interest_asked_after_a_declaration_was_told_keeps_it() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_peer_hat_interest(&mut keys, face(1), 7, "demo/**".to_owned(), EACH);
        let told = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        assert_eq!(told.len(), 1);
        s.store_peer_hat_interest(&mut keys, face(1), 8, "demo/a".to_owned(), EACH);
        assert!(s.end_interest(&mut keys, face(1), 7));
        let again = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        assert_eq!(again, [], "it holds the declaration");
        assert_eq!(
            s.forgets_for_withdrawn(&mut keys, "demo/a", |_, _, _, _| false),
            [(face(1), "demo/a".to_owned(), 1_u64)]
        );
        s.assert_faces();
    }

    /// An aggregate interest asks for its own target alone, so what a peer hat's face was told of a
    /// key the target meets goes with the interest that asked for the key, and the target's own
    /// answer stays until the aggregate one ends. Turned red by an `asks_for` that reads an aggregate
    /// interest as any other.
    #[test]
    fn an_aggregate_interest_left_keeps_its_own_target_alone() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_peer_hat_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        s.store_peer_hat_interest(&mut keys, face(1), 8, "demo/a".to_owned(), EACH);
        let told = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        assert_eq!(told.len(), 2, "each interest its own: {told:?}");
        assert!(s.end_interest(&mut keys, face(1), 8));
        let left = s.forgets_for_withdrawn(&mut keys, "demo/a", |_, _, _, _| false);
        let left: Vec<_> = left.into_iter().map(|(_, key, _)| key).collect();
        assert_eq!(left, ["demo/**"]);
        s.assert_faces();
    }

    /// The face entry goes once it holds no interest and nothing declared, whichever of the two
    /// empties last; ending an interest the face never held drops nothing; and the face-down
    /// purge still drops the entry whole.
    // wz-proves: none -- a unit test of the router's own store; no foreign implementation runs.
    #[test]
    fn a_face_holding_nothing_is_dropped_and_the_purge_drops_everything() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        // Nothing declared: the end of its only interest drops it.
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), EACH);
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert_eq!(s.face_count(), 0, "a face that was told nothing goes");
        // Declared, then the interest ended: kept until the retraction of its last row.
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), EACH);
        let _ = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert_eq!(s.face_count(), 1, "a face holding a row is kept");
        assert_eq!(
            s.forgets_for_withdrawn(&mut keys, "demo/a", |_, _, _, _| false)
                .len(),
            1
        );
        assert_eq!(s.face_count(), 0, "the retraction of its last row drops it");
        s.assert_faces();
        // An end of an interest the face does not hold leaves the rows it holds.
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), EACH);
        let _ = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert!(
            !s.remove_interest(&mut keys, face(1), 99),
            "an id never held ends nothing"
        );
        assert_eq!(s.pushed_count(&keys, face(1)), 1, "and drops no row");
        // The face goes down.
        assert!(s.purge_face(&mut keys, face(1)));
        assert_eq!(s.face_count(), 0);
        assert!(
            s.forgets_for_withdrawn(&mut keys, "demo/a", |_, _, _, _| false)
                .is_empty(),
            "a purged face is told nothing"
        );
        s.assert_faces();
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
        let backed = |_: &KeyTree, reply_ke: &str, _: FaceId, aggregate: bool| {
            aggregate || reply_ke == "demo/b"
        };
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let _ = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert!(
            s.forgets_for_withdrawn(&mut keys, "demo/a", backed)
                .is_empty(),
            "the aggregate is still backed by demo/b"
        );
        assert_eq!(
            s.forgets_for_withdrawn(&mut keys, "demo/b", |_, _, _, _| false),
            [(face(1), "demo/**".to_owned(), 1_u64)],
            "and is retracted with its last backer"
        );

        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/*".to_owned(), EACH);
        let _ = s.pushes_for_new(&mut keys, "demo/x", Some(face(9)), |_, _, _, _| ());
        s.store_interest(&mut keys, face(1), 8, "demo/x".to_owned(), AGGREGATE);
        assert_eq!(
            s.intern_current_reply(&mut keys, face(1), "demo/x", ()),
            1,
            "the aggregate interest is answered under the id already declared"
        );
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert!(s.remove_interest(&mut keys, face(1), 8));
        assert!(
            s.forgets_for_withdrawn(&mut keys, "demo/x", |_, _, _, aggregate| aggregate)
                .is_empty(),
            "the reply was recorded as an aggregate when the aggregate interest was answered"
        );
        s.assert_faces();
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
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let pushes = s.pushes_for_new(&mut keys, "demo/svc", Some(face(9)), |_, _, _, _| {
            info(false)
        });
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
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let seeded_id = s.intern_current_reply(&mut keys, face(1), "demo/**", info(false));
        assert!(seeded_id >= 1);
        // Fold now complete=true (a complete queryable learned/merged in).
        let pushes = s.pushes_for_new(&mut keys, "demo/svc", Some(face(9)), |_, _, _, _| {
            info(true)
        });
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
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let _ = s.intern_current_reply(&mut keys, face(1), "demo/**", info(true));
        assert!(
            s.pushes_for_new(&mut keys, "demo/svc", Some(face(9)), |_, _, _, _| info(
                true
            ))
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
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let id0 = s.intern_current_reply(&mut keys, face(1), "demo/**", info(true));
        let pushes = s.pushes_for_new(&mut keys, "demo/svc", Some(face(9)), |_, _, _, _| {
            info(false)
        });
        assert_eq!(pushes.len(), 1, "a value change re-pushes");
        assert_eq!(pushes[0].2, id0, "same id");
        assert_eq!(pushes[0].3, info(false), "carries the changed value");
    }

    #[test]
    fn qabl_interest_final_and_purge_mirror_the_sub_plane() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let pushed = s.pushes_for_new(&mut keys, "demo/svc", Some(face(9)), |_, _, _, _| {
            info(false)
        });
        assert_eq!(s.pushed_count(&keys, face(1)), 1);
        assert!(s.remove_interest(&mut keys, face(1), 7));
        assert_eq!(
            s.pushed_count(&keys, face(1)),
            1,
            "last interest gone -> what was declared stays"
        );
        // A fresh querier on the same face is answered under the id it holds.
        s.store_interest(&mut keys, face(1), 9, "demo/**".to_owned(), AGGREGATE);
        assert_eq!(
            s.intern_current_reply(&mut keys, face(1), "demo/**", info(false)),
            pushed[0].2
        );
        assert!(s.purge_face(&mut keys, face(1)));
        assert_eq!(s.face_count(), 0, "the face-down purge drops everything");
        s.assert_faces();
    }

    // ── undeclare-push (R311y151): the withdrawal side. ──────────────────────────

    #[test]
    fn withdrawal_of_the_last_backer_undeclares_and_clears_pushed() {
        // A sub was pushed to a waiting publisher; when the LAST backing sub
        // withdraws (still_backed=false), the store returns the undeclare + clears
        // the stale `told` entry (so the pico write-filter re-arms).
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let pushed = s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ());
        assert_eq!(pushed.len(), 1);
        let pushed_id = pushed[0].2;
        let forgets = s.forgets_for_withdrawn(&mut keys, "demo/data", |_, _, _, _| false);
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
            s.pushed_count(&keys, face(1)),
            0,
            "the stale pushed entry is cleared"
        );
    }

    #[test]
    fn withdrawal_while_still_backed_does_not_undeclare() {
        // demo/a withdraws but demo/b still backs the aggregate demo/** -> NO
        // undeclare (still_backed=true), the pushed entry is kept.
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let _ = s.pushes_for_new(&mut keys, "demo/a", Some(face(9)), |_, _, _, _| ());
        assert!(
            s.forgets_for_withdrawn(&mut keys, "demo/a", |_, _, _, _| true)
                .is_empty(),
            "a reply ke still backed by another sub is not undeclared",
        );
        assert_eq!(
            s.pushed_count(&keys, face(1)),
            1,
            "the pushed entry is retained"
        );
    }

    #[test]
    fn cleared_pushed_lets_a_later_re_declaration_re_push() {
        // The residual the undeclare-push closes: after a withdrawal clears `told`,
        // a LATER re-declaration of the same ke re-pushes (a stale entry would have
        // dedup-suppressed it).
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let _ = s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ());
        assert_eq!(
            s.forgets_for_withdrawn(&mut keys, "demo/data", |_, _, _, _| false)
                .len(),
            1
        );
        // The sub reappears -> re-push (not suppressed by a stale pushed entry).
        let re = s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ());
        assert_eq!(
            re.len(),
            1,
            "the reappearing sub re-pushes after the undeclare"
        );
    }

    #[test]
    fn a_non_intersecting_withdrawal_is_a_no_op() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let _ = s.pushes_for_new(&mut keys, "demo/data", Some(face(9)), |_, _, _, _| ());
        assert!(
            s.forgets_for_withdrawn(&mut keys, "other/key", |_, _, _, _| false)
                .is_empty(),
            "a withdrawal outside the pushed reply ke does not undeclare",
        );
        assert_eq!(s.pushed_count(&keys, face(1)), 1);
    }

    #[test]
    fn qabl_withdrawal_undeclares_value_agnostically() {
        // The qabl twin: an undeclare drops the pushed (id, info) entry regardless of
        // the stored completeness value.
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let pushed = s.pushes_for_new(&mut keys, "demo/svc", Some(face(9)), |_, _, _, _| {
            info(true)
        });
        assert_eq!(pushed.len(), 1);
        let forgets = s.forgets_for_withdrawn(&mut keys, "demo/svc", |_, _, _, _| false);
        assert_eq!(forgets.len(), 1);
        assert_eq!(
            forgets[0].2, pushed[0].2,
            "undeclare carries the pushed qabl id"
        );
        assert_eq!(s.pushed_count(&keys, face(1)), 0);
    }

    // ── re-push on partial-withdrawal DOWNGRADE (R311y153, case c): a queryable
    // withdraws but the reply ke STAYS backed at a lower folded completeness. ──────

    #[test]
    fn re_pushes_downgrades_a_still_backed_reply_ke_same_id() {
        // Seed complete=true (a complete backer folded in); on a withdrawal the fold
        // re-computes to complete=false (only incomplete survivors) -> re-push the SAME
        // id with the downgraded value so an ALL_COMPLETE filter re-arms.
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let id0 = s.intern_current_reply(&mut keys, face(1), "demo/**", info(true));
        let re = s.re_pushes_for_withdrawn(&mut keys, "demo/svc", |_, _rk, _dest, _aggregate| {
            info(false)
        });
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
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let _ = s.intern_current_reply(&mut keys, face(1), "demo/**", info(true));
        assert!(
            s.re_pushes_for_withdrawn(&mut keys, "demo/svc", |_, _rk, _dest, _aggregate| info(
                true
            ))
            .is_empty(),
            "an unchanged fold does not re-push",
        );
    }

    #[test]
    fn re_pushes_is_inert_on_the_subscriber_plane() {
        // V = () never differs, so the subscriber store never downgrades (only the
        // qabl plane's undeclare_push drives this; the specialization is provably inert).
        let mut keys = KeyTree::new(keys());
        let mut s = FutureSubStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let _ = s.intern_current_reply(&mut keys, face(1), "demo/**", ());
        assert!(
            s.re_pushes_for_withdrawn(&mut keys, "demo/svc", |_, _rk, _dest, _aggregate| ())
                .is_empty(),
            "a () value never differs -> the subscriber plane never re-pushes",
        );
    }

    #[test]
    fn re_pushes_skips_a_non_intersecting_withdrawal() {
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        let _ = s.intern_current_reply(&mut keys, face(1), "demo/**", info(true));
        assert!(
            s.re_pushes_for_withdrawn(&mut keys, "other/key", |_, _rk, _dest, _aggregate| info(
                false
            ))
            .is_empty(),
            "a withdrawal outside the pushed reply ke does not re-fold it",
        );
    }

    #[test]
    fn re_pushes_only_touches_already_declared_reply_kes() {
        // Iterates `told` (declared), NOT `interests`: an interest with NO pushed
        // reply ke (nothing was ever declared to the face) yields no re-push, since
        // there is no id for pico to downgrade in place.
        let mut keys = KeyTree::new(keys());
        let mut s = FutureQablStore::new(&mut keys);
        s.store_interest(&mut keys, face(1), 7, "demo/**".to_owned(), AGGREGATE);
        assert!(
            s.re_pushes_for_withdrawn(&mut keys, "demo/svc", |_, _rk, _dest, _aggregate| info(
                false
            ))
            .is_empty(),
            "no pushed reply ke -> nothing to downgrade",
        );
    }

    // ── Found by keyexpr: every walk answers what trying every face answered. ──────────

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
    fn pushes_by_scan(
        s: &FutureQablStore,
        keys: &KeyTree,
        new_ke: &str,
        origin: FaceId,
    ) -> Vec<(FaceId, String)> {
        let mut faces: Vec<FaceId> = s.faces.keys().copied().collect();
        faces.sort_unstable();
        let mut out = Vec::new();
        for face in faces {
            if face == origin || !s.origin_of(face).is_pushed_to() {
                continue;
            }
            let mut replies = BTreeMap::new();
            for (target, asked) in s.interests.on(keys).of_face(face) {
                if meets(new_ke, target) {
                    let reply_ke = if asked.aggregate { &**target } else { new_ke };
                    *replies.entry(reply_ke.to_owned()).or_insert(false) |= asked.aggregate;
                }
            }
            for (reply_ke, aggregate) in replies {
                let told = s
                    .told
                    .on(keys)
                    .of_face(face)
                    .any(|(ke, told)| **ke == *reply_ke && told.value == info(aggregate));
                if !told {
                    out.push((face, reply_ke));
                }
            }
        }
        out
    }

    /// The forgets a withdrawal of `withdrawn_ke` makes, found by trying every face's every
    /// reply, in face and reply order.
    fn forgets_by_scan(
        s: &FutureQablStore,
        keys: &KeyTree,
        withdrawn_ke: &str,
    ) -> Vec<(FaceId, String)> {
        let mut out = Vec::new();
        for (face, entry) in s.faces.iter() {
            if !entry.origin.is_pushed_to() {
                continue;
            }
            for reply_ke in s.told.on(keys).keys_of(*face) {
                if meets(withdrawn_ke, reply_ke) && !backed(reply_ke) {
                    out.push((*face, reply_ke.to_string()));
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
    /// on three roles, and require after every step that the faces with an entry are those that
    /// hold something and that each walk answers what trying every face answers.
    #[test]
    fn every_walk_answers_what_trying_every_face_answers() {
        for seed in 1..=6u64 {
            let mut draw = Draw(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut keys = KeyTree::new(keys());
            let mut s = FutureQablStore::new(&mut keys);
            for step in 0..800 {
                let f = face(draw.below(12));
                match draw.below(9) {
                    0 | 1 => s.store_interest(
                        &mut keys,
                        f,
                        draw.below(4),
                        draw.keyexpr(),
                        if draw.below(2) == 0 { AGGREGATE } else { EACH },
                    ),
                    2 => s.store_reporting_only_interest(
                        &mut keys,
                        f,
                        draw.below(4),
                        draw.keyexpr(),
                        EACH,
                    ),
                    3 => s.store_peer_hat_interest(
                        &mut keys,
                        f,
                        draw.below(4),
                        draw.keyexpr(),
                        AGGREGATE,
                    ),
                    4 | 5 => {
                        let new_ke = draw.keyexpr();
                        let want = pushes_by_scan(&s, &keys, &new_ke, f);
                        let got: Vec<(FaceId, String)> = s
                            .pushes_for_new(&mut keys, &new_ke, Some(f), |_, _, _, aggregate| {
                                info(aggregate)
                            })
                            .into_iter()
                            .map(|(face, reply_ke, _, _)| (face, reply_ke))
                            .collect();
                        assert_eq!(got, want, "seed {seed} step {step}: declare {new_ke}");
                    }
                    6 => {
                        let withdrawn = draw.keyexpr();
                        let want = forgets_by_scan(&s, &keys, &withdrawn);
                        let got: Vec<(FaceId, String)> = s
                            .forgets_for_withdrawn(&mut keys, &withdrawn, |_, reply_ke, _, _| {
                                backed(reply_ke)
                            })
                            .into_iter()
                            .map(|(face, reply_ke, _)| (face, reply_ke))
                            .collect();
                        assert_eq!(got, want, "seed {seed} step {step}: withdraw {withdrawn}");
                    }
                    7 => {
                        if draw.below(2) == 0 {
                            s.remove_interest(&mut keys, f, draw.below(4));
                        } else {
                            s.end_interest(&mut keys, f, draw.below(4));
                        }
                    }
                    _ => {
                        if draw.below(4) == 0 {
                            s.purge_face(&mut keys, f);
                        }
                    }
                }
                s.assert_faces();
            }
        }
    }
}
