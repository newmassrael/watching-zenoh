// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `RemoteQueryableRegistry` — application-layer registry tracking
//! the peer's outbound `DeclQueryable` / `UndeclQueryable` records.
//! Q-side mirror of [`crate::declare::subscriber::RemoteSubscriberRegistry`];
//! see [`crate::declare`] module docs for the rationale.
//!
//! R311dp / di-16 — migrated to wz-session-core (was
//! `wz-runtime-tokio::declare::queryable`). `has_matching` is an
//! inherent method on the registry calling
//! [`crate::keyexpr_match::keyexpr_intersects`] directly —
//! no extension-trait split (R311dn-pre lift made this possible).

// The peer's declarations, the observers and the matching watches are the one body of
// `super::remote`, which every kind shares; this table and this peer pass the queryable's kind.
use crate::bounded::{Profile, Storage};

#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::transport_profile::owned::DeclareOwnedVariant;

#[cfg(feature = "alloc")]
use crate::decl_sink::{BoxedDeclSink, BoxedUndeclSink};
use crate::decl_sink::{DeclSink, DeclView, UndeclSink};
#[cfg(all(feature = "session-matching", feature = "alloc"))]
use crate::declare::matching::BoxedMatchingSink;
use crate::declare::{DefaultMatchingReport, MatchingReport};
#[cfg(feature = "storage-profile")]
use crate::locality::Locality;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::network_message::NetworkMessage;
use crate::registry_error::RegisterError;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::wireexpr_resolve::MappingSpaces;

#[cfg(all(
    feature = "storage-profile",
    any(feature = "codec-declare", feature = "session-matching")
))]
use super::remote::Criterion;
#[cfg(any(feature = "storage-profile", feature = "alloc"))]
use super::remote::DeclKind;
use super::remote::{RemoteDeclPeer, RemoteDeclTable, RemoteQueryables};

/// The kind every body of this table and this peer is passed.
#[cfg(any(feature = "storage-profile", feature = "alloc"))]
const KIND: DeclKind = DeclKind::Queryable;

// One peer-declared queryable, as the membership table holds it, is a
// `PeerDeclaration` (`crate::id_map`): the resolved keyexpr AND the
// completeness the peer advertised on the declaration's `QueryableInfo` ext.
//
// `complete` is not decoration. A querier targeting
// `QueryTarget::AllComplete` (`crate::query_mode::QueryTarget`) is asking
// for responders that can answer its WHOLE keyexpr by themselves, so an
// incomplete peer queryable is not a match for it however well the
// keyexprs overlap — pico drops such a declaration from the write
// filter's target list outright
// (`vendor/zenoh-pico/src/net/filtering.c:206-207`). The flag is zenoh's
// `ext_info.complete` bit on `DeclareQueryable`
// (`zenoh-protocol/src/network/declare.rs:440-460`); a declaration carrying
// no such ext reads as `false`, which is upstream's own default
// (`QueryableInfoType::DEFAULT`).

/// R311y797 — everything a querier's matching verdict depends on, as one
/// value: the keyexpr it queries, the locality it is willing to be
/// answered from, and whether its target demands COMPLETE responders. The
/// watch key of the queryable-side `MatchingWatchList` (a code span, not a
/// link: that type lives behind `session-matching` and this one does not),
/// and the argument of `RemoteQueryableRegistry::has_matching_for`.
///
/// It is a struct rather than three arguments because the watch has to
/// STORE it: a matching listener must keep re-evaluating under the
/// criterion of the querier that created it, long after that call
/// returned, and a re-evaluation driven from an inbound declaration has
/// nothing else to read the querier's target and locality from. pico
/// stores exactly this set for exactly this reason — `ctx->key`,
/// `ctx->allow_local` / `ctx->allow_remote`, `ctx->is_complete`
/// (`vendor/zenoh-pico/include/zenoh-pico/net/filtering.h:56-66`) — and
/// reads `allow_local` on every local-entity notification
/// (`src/net/filtering.c:386`) as well as at registration.
///
/// The [`Locality`] is carried as wz's own
/// type rather than pico's two bools; it answers the same two questions
/// through `allows_local` / `allows_remote` and cannot represent the
/// neither-half state those bools can.
#[cfg(feature = "storage-profile")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuerierCriterion {
    /// The querier's keyexpr (a pattern; both sides may be wildcards), held in the
    /// criterion (`crate::declare::CriterionKey`). Read it through `as_str`.
    pub keyexpr: super::CriterionKey,
    /// The querier's `allowed_destination`: which halves of the verdict
    /// it admits at all. pico's `ctx->allow_local` / `ctx->allow_remote`
    /// (`vendor/zenoh-pico/src/net/filtering.c:261-262`), zenoh's
    /// `destination` on the matching-listener state
    /// (`zenoh/src/api/matching.rs:83`).
    pub locality: Locality,
    /// `true` iff the querier's target is
    /// [`QueryTarget::AllComplete`](crate::query_mode::QueryTarget) —
    /// zenoh's `MatchingStatusType::Queryables(complete)` discriminant
    /// (`zenoh/src/api/querier.rs:225`), pico's `ctx->is_complete`
    /// (`vendor/zenoh-pico/src/api/api.c:1843-1844`).
    pub complete_required: bool,
    /// Whether a queryable a PEER declared answers the querier only when its keyexpr INCLUDES
    /// the querier's, complete or not. That is how zenoh's router tables count the queryables of
    /// the peers a session is connected to (`zenoh/src/net/routing/hat/broker/queries.rs` @
    /// `ke.includes(key_expr)`), where its own session counts its own by intersection for an
    /// ordinary target; pico's rule is intersection for both. A consumer that answers to
    /// zenoh's rule sets it; the default is the pico rule.
    pub remote_includes: bool,
    /// Whether the session's own queryables count at all: the session's `local-queryable`
    /// policy, under which its own get reaches them. Off, as in zenoh-pico's default build, the
    /// verdict is its peers' alone, whatever the querier's destination admits.
    pub counts_own: bool,
}

#[cfg(feature = "storage-profile")]
impl QuerierCriterion {
    /// Build from the querier's own three knobs.
    ///
    /// # Errors
    ///
    /// [`RegisterError::KeyexprTooLong`] for a keyexpr longer than
    /// [`MAX_KEYEXPR_BYTES`](crate::caps::MAX_KEYEXPR_BYTES), which the criterion holds in
    /// place.
    pub fn new(
        keyexpr: &str,
        locality: Locality,
        complete_required: bool,
    ) -> Result<Self, RegisterError> {
        Ok(Self {
            keyexpr: super::criterion_key(keyexpr)?,
            locality,
            complete_required,
            remote_includes: false,
            counts_own: true,
        })
    }

    /// This criterion with [`Self::counts_own`] set as `counts` says.
    pub fn counting_own(mut self, counts: bool) -> Self {
        self.counts_own = counts;
        self
    }

    /// The local half of the verdict: whether the session counts its own queryables, the querier
    /// admits a local destination and one of the session's own queryables in `tables` answers it
    /// under its target, counted by the rule the criterion names.
    #[inline]
    pub fn matches_local<T: crate::query::LocalQueryables>(&self, tables: &T) -> bool {
        if !self.counts_own || !self.locality.allows_local() {
            return false;
        }
        tables.has_local_queryable(self.keyexpr.as_str(), self.complete_required)
    }

    /// This criterion with the rule of [`Self::remote_includes`] set as `includes` says.
    pub fn with_remote_inclusion(mut self, includes: bool) -> Self {
        self.remote_includes = includes;
        self
    }

    /// The plain criterion a locality-blind caller means: any origin, any
    /// intersecting queryable answers. The shape
    /// [`RemoteQueryableRegistry::has_matching`] keeps for its existing
    /// callers.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn intersecting(keyexpr: &str) -> Result<Self, RegisterError> {
        Self::new(keyexpr, Locality::Any, false)
    }
}

/// The session's own half of a querier's verdict, as the one table asks it of a criterion: a
/// publisher's criterion is not this table's.
#[cfg(all(
    feature = "storage-profile",
    any(feature = "codec-declare", feature = "session-matching")
))]
fn querier_half<'l>(
    local: &'l dyn Fn(&QuerierCriterion) -> bool,
) -> impl Fn(&Criterion) -> bool + 'l {
    move |criterion: &Criterion| match criterion {
        Criterion::Querier(querier) => local(querier),
        Criterion::Publisher(_) => false,
    }
}

/// Application-layer registry tracking the peer's outbound
/// `DeclQueryable` / `UndeclQueryable` records. Q-side mirror of
/// [`crate::declare::subscriber::RemoteSubscriberRegistry`]; the
/// dispatch + callback contracts are identical, only the codec record
/// types differ.
///
/// Why a separate registry rather than a single
/// "RemoteDeclarationRegistry" that handles both: keeping the two
/// surfaces separate lets consumers wire metrics / debug callbacks
/// independently for "peer subscribers" vs "peer queryables"
/// (z_get-side topology in particular is interested only in the
/// queryable subset). Cost is a small amount of duplicated dispatch
/// code; benefit is type-safe consumer wiring and an honest scope
/// boundary that matches zenoh-pico's
/// `Z_FEATURE_SUBSCRIPTION` vs `Z_FEATURE_QUERYABLE` compile-time
/// feature split.
///
/// S9a — as the subscriber twin: the registry is the application's
/// [`RemoteQueryableTable`] and one peer's declarations ([`RemoteDeclPeer`], whose queryables
/// it reads through [`RemoteQueryables`]) together, the
/// shape every AP session has always had, and a process serving several sessions
/// holds the table once and a peer side per session.
pub struct RemoteQueryableRegistry<D: DeclSink, U: UndeclSink, P: Storage = Profile> {
    table: RemoteQueryableTable<D, U, P>,
    peer: RemoteDeclPeer<P>,
    /// Where the peer's rows keep their keys ([`Storage::Keys`]): the registry's one handle, lent
    /// to the peer's table on every call.
    keys: P::Keys,
}

/// The application's half of [`RemoteQueryableRegistry`]: the observer lists and
/// the matching watches. Nothing a peer writes is here.
pub struct RemoteQueryableTable<
    D: DeclSink,
    U: UndeclSink,
    P: Storage = Profile,
    M: MatchingReport = DefaultMatchingReport,
>(pub(crate) RemoteDeclTable<D, U, P, M>);

#[cfg(all(
    feature = "storage-profile",
    feature = "alloc",
    target_has_atomic = "64"
))]
impl RemoteQueryables<crate::bounded::Heap> {
    /// The counter that moves after every change to what this peer has declared as queryables,
    /// to be read without this table's lock; see [`crate::declare::DeclEpoch`].
    pub fn epoch(&self) -> crate::declare::DeclEpoch {
        const _: () = assert!(
            matches!(KIND.tabled(), Some(super::remote::Tabled::Queryable)),
            "a table dispatches the queryables"
        );
        self.0.epoch(super::remote::Tabled::Queryable)
    }
}

/// What its set lends of the queryables the peer declared, to read: each operation lent the
/// set's key handle.
impl<'v, P: Storage> crate::table_view::TableView<'v, RemoteQueryables<P>> {
    /// Count of currently-declared peer queryables (those whose inbound `DeclQueryable` has
    /// been dispatched and whose `UndeclQueryable` has not).
    #[cfg(feature = "storage-profile")]
    pub fn declared_count(self) -> usize {
        let (table, keys) = self.parts();
        table.declared_count(keys)
    }

    /// The currently-declared peer queryables as `(id, resolved_keyexpr)` pairs, in no stated
    /// order.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared(self) -> impl Iterator<Item = (u64, &'v str)> + 'v {
        let (table, keys) = self.parts();
        table.iter_declared(keys)
    }

    /// [`Self::iter_declared`] carrying the peer's advertised `QueryableInfo::complete`.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared_info(self) -> impl Iterator<Item = (u64, &'v str, bool)> + 'v {
        let (table, keys) = self.parts();
        table.iter_declared_info(keys)
    }

    /// How many `DeclQueryable` this peer's table refused: for a NEW id because it was full
    /// ([`crate::caps::MAX_REMOTE_DECLS`]) or held the quota its creator stated
    /// (`limit_to`), or for a keyexpr longer than a row's text.
    #[cfg(feature = "storage-profile")]
    pub fn refusals(self) -> u32 {
        let (table, keys) = self.parts();
        table.refusals(keys)
    }

    /// Backbone for `Querier::get_matching_status`, the ordinary-target consult: whether at
    /// least one currently-declared peer queryable's keyexpr intersects `query_keyexpr` under
    /// [`crate::keyexpr_match::keyexpr_intersects`]. A querier whose target demands COMPLETE
    /// responders asks through `Self::has_matching_for`.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching(self, query_keyexpr: &str) -> bool {
        let (table, keys) = self.parts();
        table.has_matching(keys, query_keyexpr)
    }

    /// Whether a queryable the peer declared answers a querier on `query_keyexpr` that admits
    /// peers, under the pico rule, asked from the borrowed key with no criterion built.
    #[cfg(feature = "storage-profile")]
    pub fn answers_query(self, query_keyexpr: &str, complete_required: bool) -> bool {
        let (table, keys) = self.parts();
        table.answers_query(keys, query_keyexpr, complete_required)
    }

    /// Whether the peer declared a queryable the rows do not hold since its link came up.
    /// [`Self::answers_query`] then answers `true` whatever it is asked, so a query is sent
    /// rather than lost; a query kept from the other peers on that word would lose the answers
    /// they hold, so who chooses one peer by it asks this too.
    #[cfg(feature = "storage-profile")]
    pub fn misses(self) -> bool {
        let (table, _) = self.parts();
        table.0.misses(KIND)
    }

    /// Whether one queryable alone of those the peer declared is on a key that meets
    /// `query_keyexpr`, and the rows hold every one it declared.
    #[cfg(feature = "storage-profile")]
    pub fn answers_alone(self, query_keyexpr: &str) -> bool {
        let (table, keys) = self.parts();
        table.0.meets_one(keys, KIND, query_keyexpr)
    }

    /// Whether a queryable the peer declared answers a querier on `query_keyexpr` that admits
    /// peers, a complete one where `complete_required`, its key read as `rule` says:
    /// [`KeyRule::Meets`] as [`Self::answers_query`] reads it, and [`KeyRule::Equals`] on
    /// `query_keyexpr` itself, what opens a querier's write filter that asked for an aggregated
    /// answer, read as zenoh-pico reads one.
    ///
    /// [`KeyRule::Meets`]: crate::declare::remote::KeyRule::Meets
    /// [`KeyRule::Equals`]: crate::declare::remote::KeyRule::Equals
    #[cfg(feature = "storage-profile")]
    pub fn answers_query_by(
        self,
        query_keyexpr: &str,
        complete_required: bool,
        rule: crate::declare::remote::KeyRule,
    ) -> bool {
        let (table, keys) = self.parts();
        table.answers_query_by(keys, query_keyexpr, complete_required, rule)
    }

    /// The criterion-aware consult behind `Querier::get_matching_status`: does any
    /// currently-declared peer queryable ANSWER a querier described by `criterion`?
    #[cfg(feature = "alloc")]
    pub fn has_matching_for(self, criterion: &QuerierCriterion) -> bool {
        let (table, keys) = self.parts();
        table.has_matching_for(keys, criterion)
    }

    /// `Self::has_matching_for` over the querier's own knobs, the keyexpr borrowed: a poll
    /// asks it with no criterion made, so no keyexpr is copied and none is refused.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching_at(
        self,
        keyexpr: &str,
        locality: Locality,
        complete_required: bool,
        remote_includes: bool,
    ) -> bool {
        let (table, keys) = self.parts();
        table.has_matching_at(keys, keyexpr, locality, complete_required, remote_includes)
    }
}

/// More of what its set lends of the queryables the peer declared, to write.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteQueryables<P>> {
    /// Drop everything the peer declared, in place; the refusal count is kept.
    /// Returns how many declarations were dropped.
    #[cfg(feature = "storage-profile")]
    pub fn forget(&mut self) -> usize {
        let (table, keys) = self.parts();
        table.forget(keys)
    }
}

/// What its set lends of the queryables the peer declared to change that reaches no row.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteQueryables<P>> {
    /// Hold the peer's table to the `MAX_REMOTE_DECLS` the creator of the session's tables
    /// resolved: a `DeclQueryable` for a NEW id that would leave more declarations than
    /// `quota` admits is refused and counted as a full table refuses it (`refusals`),
    /// and the declarations already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.parts().0.limit_to(quota)
    }

    /// Hold the peer's table to the `MAX_KEYEXPR_BYTES` the creator of the session's tables
    /// resolved: a `DeclQueryable` whose keyexpr is longer than `quota` admits is refused and
    /// counted (`refusals`), and the declarations already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.parts().0.limit_keys_to(quota)
    }
}

impl<P: Storage> RemoteQueryables<P> {
    /// Count of currently-declared peer queryables (those whose inbound `DeclQueryable` has
    /// been dispatched and whose `UndeclQueryable` has not).
    #[cfg(feature = "storage-profile")]
    pub(crate) fn declared_count(&self, keys: &P::Keys) -> usize {
        self.0.declared_count(keys, KIND)
    }

    /// The currently-declared peer queryables as `(id, resolved_keyexpr)` pairs, in no stated
    /// order.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn iter_declared<'a>(
        &'a self,
        keys: &'a P::Keys,
    ) -> impl Iterator<Item = (u64, &'a str)> + 'a {
        self.0.iter_declared(keys, KIND)
    }

    /// [`Self::iter_declared`] carrying the peer's advertised `QueryableInfo::complete`.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn iter_declared_info<'a>(
        &'a self,
        keys: &'a P::Keys,
    ) -> impl Iterator<Item = (u64, &'a str, bool)> + 'a {
        self.0.iter_declared_info(keys, KIND)
    }

    /// Hold the peer's table to the `MAX_REMOTE_DECLS` the creator of the session's tables
    /// resolved: a `DeclQueryable` for a NEW id that would leave more declarations than
    /// `quota` admits is refused and counted as a full table refuses it (`refusals`),
    /// and the declarations already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.0.limit_to(KIND, quota);
    }

    /// Hold the peer's table to the `MAX_KEYEXPR_BYTES` the creator of the session's tables
    /// resolved: a `DeclQueryable` whose keyexpr is longer than `quota` admits is refused and
    /// counted (`refusals`), and the declarations already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.0.limit_keys_to(KIND, quota);
    }

    /// The quota the peer's declared keyexprs are held to (`MAX_KEYEXPR_BYTES`).
    #[cfg(feature = "storage-profile")]
    pub fn key_quota(&self) -> crate::limits::MaxKeyexprBytesHeld {
        self.0.key_quota(KIND)
    }

    /// The quota the peer's table is held to (`MAX_REMOTE_DECLS`).
    #[cfg(feature = "storage-profile")]
    pub fn quota(&self) -> crate::limits::MaxRemoteDeclsHeld {
        self.0.quota(KIND)
    }

    /// How many `DeclQueryable` this peer's table refused: for a NEW id because it was full
    /// ([`crate::caps::MAX_REMOTE_DECLS`]) or held the quota its creator stated
    /// ([`Self::limit_to`]), or for a keyexpr longer than a row's text.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn refusals(&self, keys: &P::Keys) -> u32 {
        self.0.refusals(keys, KIND)
    }

    /// How many `UndeclQueryable` named an id this peer's table does not hold. Each changed
    /// nothing and was told to no observer. Kept when the table is forgotten.
    #[cfg(all(feature = "storage-profile", feature = "unknown-retraction-count"))]
    pub fn unknown_undeclares(&self) -> u32 {
        self.0.unknown_undeclares(KIND)
    }

    /// Backbone for `Querier::get_matching_status`, the ordinary-target consult: whether at
    /// least one currently-declared peer queryable's keyexpr intersects `query_keyexpr` under
    /// [`crate::keyexpr_match::keyexpr_intersects`]. A querier whose target demands COMPLETE
    /// responders asks through `Self::has_matching_for`.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn has_matching(&self, keys: &P::Keys, query_keyexpr: &str) -> bool {
        self.0.reaches(
            keys,
            KIND,
            query_keyexpr,
            Locality::Any,
            false,
            crate::declare::remote::KeyRule::Meets,
        )
    }

    /// Whether a queryable the peer declared answers a querier on `query_keyexpr` that admits
    /// peers, under the pico rule, asked from the borrowed key with no criterion built.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn answers_query(
        &self,
        keys: &P::Keys,
        query_keyexpr: &str,
        complete_required: bool,
    ) -> bool {
        self.0.reaches(
            keys,
            KIND,
            query_keyexpr,
            Locality::Remote,
            complete_required,
            crate::declare::remote::KeyRule::Meets,
        )
    }

    /// [`Self::answers_query`], the key read as `rule` says.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn answers_query_by(
        &self,
        keys: &P::Keys,
        query_keyexpr: &str,
        complete_required: bool,
        rule: crate::declare::remote::KeyRule,
    ) -> bool {
        self.0.reaches(
            keys,
            KIND,
            query_keyexpr,
            Locality::Remote,
            complete_required,
            rule,
        )
    }

    /// The criterion-aware consult behind `Querier::get_matching_status`: does any
    /// currently-declared peer queryable ANSWER a querier described by `criterion`?
    #[cfg(feature = "alloc")]
    pub(crate) fn has_matching_for(&self, keys: &P::Keys, criterion: &QuerierCriterion) -> bool {
        self.0.reaches(
            keys,
            KIND,
            &criterion.keyexpr,
            criterion.locality,
            criterion.complete_required,
            crate::declare::remote::KeyRule::including(criterion.remote_includes),
        )
    }

    /// `Self::has_matching_for` over the querier's own knobs, the keyexpr borrowed: a poll
    /// asks it with no criterion made, so no keyexpr is copied and none is refused.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn has_matching_at(
        &self,
        keys: &P::Keys,
        keyexpr: &str,
        locality: Locality,
        complete_required: bool,
        remote_includes: bool,
    ) -> bool {
        self.0.reaches(
            keys,
            KIND,
            keyexpr,
            locality,
            complete_required,
            crate::declare::remote::KeyRule::including(remote_includes),
        )
    }

    /// Drop everything the peer declared, in place; the refusal count is kept.
    /// Returns how many declarations were dropped.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn forget(&mut self, keys: &P::Keys) -> usize {
        self.0.forget(keys, KIND)
    }
}

/// More of what its set lends of the queryables the peer declared, to write.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteQueryables<P>> {
    /// Give the rows lent through the set's handle back through it: what the owner of the keys does
    /// before the keys change or the table goes, as the table cannot reach its rows without them.
    #[cfg(feature = "storage-profile")]
    pub fn release(&mut self) {
        let (table, keys) = self.parts();
        table.release(keys)
    }
}

impl<P: Storage> RemoteQueryables<P> {
    /// Give the rows lent through `keys` back through them: what the owner of the keys does
    /// before the keys change or the table goes, as the table cannot reach its rows without them.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn release(&mut self, keys: &P::Keys) {
        self.0.release(keys, KIND);
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> Default for RemoteQueryableRegistry<D, U, P> {
    fn default() -> Self {
        Self {
            table: RemoteQueryableTable::default(),
            peer: RemoteDeclPeer::default(),
            keys: Default::default(),
        }
    }
}

/// The peer's rows lent through the registry's keys go back through them.
#[cfg(feature = "storage-profile")]
impl<D: DeclSink, U: UndeclSink, P: Storage> Drop for RemoteQueryableRegistry<D, U, P> {
    fn drop(&mut self) {
        self.peer.release_all(&self.keys);
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> Default
    for RemoteQueryableTable<D, U, P, M>
{
    fn default() -> Self {
        Self(RemoteDeclTable::default())
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> core::ops::Deref for RemoteQueryableRegistry<D, U, P> {
    type Target = RemoteQueryableTable<D, U, P>;

    fn deref(&self) -> &RemoteQueryableTable<D, U, P> {
        &self.table
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> core::ops::DerefMut
    for RemoteQueryableRegistry<D, U, P>
{
    fn deref_mut(&mut self) -> &mut RemoteQueryableTable<D, U, P> {
        &mut self.table
    }
}

impl<D: DeclSink, U: UndeclSink> RemoteQueryableRegistry<D, U, Profile> {
    /// New empty registry over explicit sink backings `D` / `U`, of this build's
    /// storage profile. Both observer lists start empty; an empty registry processes
    /// inbound `Declare(Decl*Queryable)` records as no-ops.
    ///
    /// R311gb-3d — the generic constructor (no-`alloc` / MCU entry point,
    /// paired with the `*_sink` installers). AP callers use the inferring
    /// `new` shorthand, which fixes
    /// `D = BoxedDeclSink` / `U = BoxedUndeclSink`. Defined for the profile alone, so
    /// it names its storage policy by itself.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> RemoteQueryableRegistry<D, U, P> {
    /// The peer's side of this registry, for a caller that wants its table or its
    /// counters by name.
    pub fn peer(&self) -> crate::table_view::TableView<'_, RemoteQueryables<P>> {
        crate::table_view::TableView::new(self.peer.kind(), &self.keys)
    }

    /// [`RemoteQueryables::limit_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.peer.limit_to(KIND, quota);
    }

    /// [`RemoteQueryables::limit_keys_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.peer.limit_keys_to(KIND, quota);
    }

    /// R288 — count of currently-declared peer queryables; see
    /// `RemoteQueryables::declared_count`.
    #[cfg(feature = "storage-profile")]
    pub fn declared_count(&self) -> usize {
        self.peer().declared_count()
    }

    /// R288 — iterate over currently-declared peer queryables; see
    /// `RemoteQueryables::iter_declared`.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared(&self) -> impl Iterator<Item = (u64, &str)> + '_ {
        self.peer().iter_declared()
    }

    /// R311y797 — see `RemoteQueryables::iter_declared_info`.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared_info(&self) -> impl Iterator<Item = (u64, &str, bool)> + '_ {
        self.peer().iter_declared_info()
    }

    /// Backbone for `Querier::get_matching_status`; see
    /// `RemoteQueryables::has_matching`.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching(&self, query_keyexpr: &str) -> bool {
        self.peer().has_matching(query_keyexpr)
    }

    /// R311y797 — the criterion-aware consult; see
    /// `RemoteQueryables::has_matching_for`.
    #[cfg(feature = "alloc")]
    pub fn has_matching_for(&self, criterion: &QuerierCriterion) -> bool {
        self.peer().has_matching_for(criterion)
    }

    /// R311kh — register a matching-listener watch over `keyexpr`; see
    /// [`RemoteQueryableTable::declare_matching_listener`].
    ///
    /// # Errors
    ///
    /// [`RegisterError::KeyexprTooLong`], with no watch registered, as
    /// [`QuerierCriterion::new`] refuses `keyexpr`.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener(
        &mut self,
        keyexpr: &str,
        sink: BoxedMatchingSink,
    ) -> Result<u64, RegisterError> {
        self.table.declare_matching_listener(
            crate::table_view::TableView::new(self.peer.kind(), &self.keys),
            keyexpr,
            sink,
        )
    }

    /// R311y797 — [`Self::declare_matching_listener`] carrying the querier's full
    /// criterion and the session-local half of the current verdict.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener_seeded(
        &mut self,
        criterion: QuerierCriterion,
        local_matching: bool,
        sink: BoxedMatchingSink,
    ) -> u64 {
        self.table.declare_matching_listener_seeded(
            crate::table_view::TableView::new(self.peer.kind(), &self.keys),
            criterion,
            local_matching,
            sink,
        )
    }

    /// R311y797 — re-evaluate every matching watch after a change this registry
    /// cannot see; see [`RemoteQueryableTable::reevaluate_matching`].
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn reevaluate_matching(
        &mut self,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) -> usize {
        self.table.reevaluate_matching(
            crate::table_view::TableView::new(self.peer.kind(), &self.keys),
            local_matching,
        )
    }

    /// R311y799 — the peer's link died: drop every declaration it had made; see
    /// [`RemoteQueryableTable::flush_declarations_on_link_loss`].
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss(
        &mut self,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) -> usize {
        self.table.flush_declarations_on_link_loss(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            local_matching,
        )
    }

    /// Route an inbound `Declare` envelope's inner body through the
    /// remote-queryable callbacks; see [`RemoteQueryableTable::dispatch_declare`].
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.table.dispatch_declare(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            body,
            peer_keyexpr_table,
        );
    }

    /// R311y797 — [`Self::dispatch_declare`] with the SESSION-LOCAL half of the
    /// matching verdict supplied by the caller.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_with_local<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        self.table.dispatch_declare_with_local(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            body,
            peer_keyexpr_table,
            local_matching,
        );
    }

    /// Drain a `Vec<NetworkMessage>` through [`Self::dispatch_declare`].
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages<'a, PS: Storage, OS: Storage>(
        &mut self,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.table.dispatch_messages(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            messages,
            peer_keyexpr_table,
        );
    }

    /// R311y797 — [`Self::dispatch_messages`] threading the session-local half.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_with_local<'a, PS: Storage, OS: Storage>(
        &mut self,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        self.table.dispatch_messages_with_local(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            messages,
            peer_keyexpr_table,
            local_matching,
        );
    }

    /// One record lent where its frame lies, by its kind: a Declare through
    /// [`RemoteQueryableTable::dispatch_record_of_kind`] for this registry's peer, with no
    /// session-local half of the matching verdict.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_record<'a, PS: Storage, OS: Storage>(
        &mut self,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        let Some(declare) = record.lent_declare() else {
            return;
        };
        self.table.dispatch_record_of_kind(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            declare,
            peer_keyexpr_table,
            super::remote::LocalMatch::new(&|_| false),
            crate::declare::remote::Watches::every(),
        );
    }
}

impl<D: DeclSink, U: UndeclSink> RemoteQueryableTable<D, U, Profile> {
    /// New empty table over explicit sink backings `D` / `U`, of this build's storage
    /// profile. Both observer lists start empty.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

/// The lines a description holds for one [`RemoteQueryableTable`] of the lent policy: its
/// watchers'.
pub const REMOTE_QUERYABLE_TABLE_LINES: usize = super::remote::REMOTE_DECL_TABLE_LINES;

// SAFETY: of a policy whose sequences are empty at all zero bytes, at all zero bytes: the one
// application side is (`RemoteDeclTable`'s), and the kind is no byte of it.
unsafe impl<D: DeclSink, U: UndeclSink, P: crate::bounded::ZeroSeqs, M: MatchingReport>
    crate::bounded::ZeroEmpty for RemoteQueryableTable<D, U, P, M>
{
}

impl<D: DeclSink, U: UndeclSink, P: crate::bounded::Described, M: MatchingReport>
    RemoteQueryableTable<D, U, P, M>
{
    /// The description of a table at `at`: its watcher pair's lines
    /// ([`DeclObserverPair::places`](crate::decl_sink::DeclObserverPair::places)).
    pub const fn places(at: usize) -> crate::bounded::RegionLines<REMOTE_QUERYABLE_TABLE_LINES> {
        RemoteDeclTable::<D, U, P, M>::places(at.wrapping_add(core::mem::offset_of!(Self, 0)))
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> RemoteQueryableTable<D, U, P, M> {
    /// Hold each observer list to the `MAX_DECL_OBSERVERS` its creator resolved
    /// ([`crate::decl_sink::DeclObserverPair::limit_to`]).
    pub fn limit_observers_to(&mut self, quota: crate::limits::MaxDeclObserversHeld) {
        self.0.limit_observers_to(quota);
    }

    /// The holder's own observer of the queryables declared ([`DeclSink::Own`]), which takes no row
    /// of the installed ones.
    pub fn own_observer_mut(&mut self) -> &mut D::Own {
        self.0.own_observer_mut()
    }

    /// Install an explicit [`DeclSink`] observer (the seam-native entry point; works on every
    /// profile). The `alloc`-only
    /// `on_queryable_declared` wrapper funnels
    /// through here. Duplicate sinks are allowed; dispatch fires them in registration order.
    /// Returns the registry-local observer id for
    /// [`remove_queryable_declared_sink`](Self::remove_queryable_declared_sink).
    pub fn on_queryable_declared_sink(&mut self, sink: D) -> Result<u64, RegisterError> {
        self.0.on_declared_sink(sink)
    }

    /// Install an explicit [`UndeclSink`] observer. Returns the registry-local observer id for
    /// [`remove_queryable_undeclared_sink`](Self::remove_queryable_undeclared_sink).
    pub fn on_queryable_undeclared_sink(&mut self, sink: U) -> Result<u64, RegisterError> {
        self.0.on_undeclared_sink(sink)
    }

    /// Remove the declaration observer keyed by `id` (the return of
    /// [`on_queryable_declared_sink`](Self::on_queryable_declared_sink)). Returns whether one
    /// was removed; double removal is a `false` no-op.
    pub fn remove_queryable_declared_sink(&mut self, id: u64) -> bool {
        self.0.remove_declared_sink(id)
    }

    /// Remove the undeclaration observer keyed by `id`. Same contract as
    /// [`remove_queryable_declared_sink`](Self::remove_queryable_declared_sink).
    pub fn remove_queryable_undeclared_sink(&mut self, id: u64) -> bool {
        self.0.remove_undeclared_sink(id)
    }

    /// Number of installed `on_queryable_declared` callbacks.
    pub fn on_decl_len(&self) -> usize {
        self.0.on_decl_len()
    }

    /// Number of installed `on_queryable_undeclared` callbacks.
    pub fn on_undecl_len(&self) -> usize {
        self.0.on_undecl_len()
    }

    /// Register a matching-listener watch over `keyexpr` (pico `Z_FEATURE_MATCHING`): fires on
    /// every verdict flip of `RemoteQueryables::has_matching``(keyexpr)` an inbound
    /// `DeclQueryable` / `UndeclQueryable` causes. Returns the watch id for
    /// [`Self::undeclare_matching_listener`].
    ///
    /// # Errors
    ///
    /// [`RegisterError::KeyexprTooLong`], with no watch registered, as
    /// [`QuerierCriterion::new`] refuses `keyexpr`.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableView<'_, RemoteQueryables<Q>>,
        keyexpr: &str,
        sink: M,
    ) -> Result<u64, RegisterError> {
        Ok(self.declare_matching_listener_seeded(
            peer,
            QuerierCriterion::intersecting(keyexpr)?,
            false,
            sink,
        ))
    }

    /// [`Self::declare_matching_listener`] with the querier's whole criterion and the
    /// session-local half of the current verdict supplied by the caller. The seed decides
    /// whether registration fires (pico fires `true` at registration when already matching,
    /// `vendor/zenoh-pico/src/net/filtering.c` @ `z_result_t _z_write_filter_ctx_add_callback(`),
    /// so it is the verdict the poll reports.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener_seeded<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableView<'_, RemoteQueryables<Q>>,
        criterion: QuerierCriterion,
        local_matching: bool,
        sink: M,
    ) -> u64 {
        let (peer, keys) = peer.parts();
        self.0.declare_matching_listener_seeded(
            KIND,
            &peer.0,
            keys,
            Criterion::Querier(criterion),
            local_matching,
            sink,
        )
    }

    /// Re-evaluate every matching watch after a change this registry cannot see: a queryable
    /// declared or undeclared on THIS session. `local_matching` supplies the local half. Returns
    /// the number of watches whose verdict flipped. An inbound declaration needs no such call:
    /// `Self::dispatch_declare_with_local` re-evaluates.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn reevaluate_matching<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableView<'_, RemoteQueryables<Q>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) -> usize {
        let (peer, keys) = peer.parts();
        self.0.reevaluate_matching(
            KIND,
            &peer.0,
            keys,
            super::remote::LocalMatch::new(&querier_half(local_matching)),
        )
    }

    /// The peer's link died: drop every declaration it had made and re-evaluate the matching
    /// watches. Returns the number of declarations dropped. The decl-listener surface
    /// (`on_queryable_undeclared`) is not fired: pico's connection-dropped arm touches the
    /// write-filter targets and nothing else
    /// (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `case _Z_INTEREST_MSG_TYPE_CONNECTION_DROPPED: {`).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) -> usize {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        self.0.flush_declarations_on_link_loss(
            KIND,
            &mut peer.0,
            keys,
            super::remote::LocalMatch::new(&querier_half(local_matching)),
        )
    }

    /// Remove a matching-listener watch. Returns whether one was removed (pico
    /// `_z_matching_listener_undeclare`).
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn undeclare_matching_listener(&mut self, id: u64) -> bool {
        self.0.undeclare_matching_listener(id)
    }

    /// Number of registered matching-listener watches.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn matching_listener_len(&self) -> usize {
        self.0.matching_listener_len()
    }

    /// No-heap declaration fire: hand each installed `on_decl` observer the borrowed
    /// [`DeclView`]. Returns the count of observers fired.
    pub fn dispatch_declared_borrowed(&mut self, view: &dyn DeclView) -> usize {
        self.0.dispatch_declared_borrowed(view)
    }

    /// No-heap undeclaration fire: hand each installed `on_undecl` observer the bare `id`.
    /// Returns the count of observers fired.
    pub fn dispatch_undeclared(&mut self, id: u64) -> usize {
        self.0.dispatch_undeclared(id)
    }

    /// Route an inbound `Declare` envelope's inner body through the remote-queryable callbacks.
    /// Arms other than `DeclQueryable` / `UndeclQueryable` are other tables'. A keyexpr whose
    /// mapping id is not declared yet drops the dispatch rather than firing on a partial keyexpr.
    /// `peer` is the declaring peer's side, passed in so one table serves many sessions.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_declare_with_local(peer, body, peer_keyexpr_table, &|_| false)
    }

    /// [`Self::dispatch_declare`] with the SESSION-LOCAL half of the matching verdict supplied by
    /// the caller: a watch held `true` by a local queryable must not be flipped to `false` by an
    /// unrelated remote undeclaration. A `DeclQueryable` the peer's table has no room for, or
    /// whose keyexpr is longer than a row's text, is refused: counted
    /// (`RemoteQueryables::refusals`), not recorded and not announced.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        self.0.dispatch_declare_with_local(
            KIND,
            &mut peer.0,
            keys,
            body,
            peer_keyexpr_table,
            super::remote::LocalMatch::new(&querier_half(local_matching)),
        );
    }

    /// Drain a `Vec<NetworkMessage>` (typically the `FramePayload.messages` field the
    /// production driver loop surfaces) through [`Self::dispatch_declare`].
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_messages_with_local(peer, messages, peer_keyexpr_table, &|_| false)
    }

    /// [`Self::dispatch_messages`] carrying the session-local half of the matching verdict; see
    /// [`Self::dispatch_declare_with_local`].
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        self.0.dispatch_messages_with_local(
            KIND,
            &mut peer.0,
            keys,
            messages,
            peer_keyexpr_table,
            super::remote::LocalMatch::new(&querier_half(local_matching)),
        );
    }

    /// [`Self::dispatch_messages_with_local`] with the session's own half of every kind's verdict,
    /// as [`Self::dispatch_record_of_kind`] takes it.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_of_kind<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local: super::remote::LocalMatch<'_>,
    ) {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        self.0.dispatch_messages_with_local(
            KIND,
            &mut peer.0,
            keys,
            messages,
            peer_keyexpr_table,
            local,
        );
    }

    /// [`Self::flush_declarations_on_link_loss`] with the session's own half of every kind's
    /// verdict, as [`Self::dispatch_record_of_kind`] takes it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss_of_kind<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        local: super::remote::LocalMatch<'_>,
    ) -> usize {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        self.0
            .flush_declarations_on_link_loss(KIND, &mut peer.0, keys, local)
    }

    /// Read what the peer declared of the kind as missing a declaration the link lost
    /// (`RemoteDeclTable::missed_unread`), with the session's own half of every kind's verdict,
    /// as [`Self::dispatch_record_of_kind`] takes it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn miss_of_kind<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        local: super::remote::LocalMatch<'_>,
    ) {
        let (peer, lent) = peer.into_lent();
        self.0.missed_unread(KIND, &mut peer.0, lent.keys(), local);
    }

    /// Let go of what the peer declared of the kind and did not say again as it answered an ask for
    /// all it declares (`RemoteDeclTable::let_go_unheard`), with the session's own half of every
    /// kind's verdict, as [`Self::dispatch_record_of_kind`] takes it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn let_go_unheard_of_kind<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        local: super::remote::LocalMatch<'_>,
    ) {
        let (peer, lent) = peer.into_lent();
        self.0.let_go_unheard(KIND, &mut peer.0, lent.keys(), local);
    }

    /// Tell what a group's member declared of the kind gone, or there again, its rows kept
    /// (`RemoteDeclTable::turn_member`), with the session's own half of every kind's verdict, as
    /// [`Self::dispatch_record_of_kind`] takes it. Whether anything was told.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    pub fn turn_member_of_kind<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        local: super::remote::LocalMatch<'_>,
        turned: (u64, bool),
    ) -> bool {
        let (peer, lent) = peer.into_lent();
        self.0
            .turn_member(KIND, &mut peer.0, lent.keys(), local, turned)
    }

    /// Let go of what the peer declared of the kind in answer to an Interest alone and none left
    /// `asks` for (`RemoteDeclTable::let_go_answers`), with the session's own half of every kind's
    /// verdict, as [`Self::dispatch_record_of_kind`] takes it. Whether anything went.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn let_go_answers_of_kind<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        local: super::remote::LocalMatch<'_>,
        asks: crate::thin_call::Consult<'_, str>,
    ) -> bool {
        let (peer, lent) = peer.into_lent();
        self.0
            .let_go_answers(KIND, &mut peer.0, lent.keys(), local, asks)
    }

    /// One Declare lent where its frame lies, through this kind's table with the session's own half
    /// of every kind's verdict: what a dispatch that tells the record's kind hands a Declare to.
    /// Whether it moved what the session reads the peer's declarations for, its rows read against
    /// `watches`, and whether they refused it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_record_of_kind<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteQueryables<Q>>,
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local: super::remote::LocalMatch<'_>,
        watches: crate::declare::remote::Watches<'_>,
    ) -> super::remote::DeclareCame {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        self.0.dispatch_record_of_kind(
            KIND,
            &mut peer.0,
            keys,
            declare,
            peer_keyexpr_table,
            crate::declare::remote::Reads { local, watches },
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        )
    }
}

/// R311gb-3d — AP / `alloc`-profile convenience constructors (the
/// `BoxedDeclSink` / `BoxedUndeclSink` instantiation only). Mirror of the
/// subscriber-side block; the no-`alloc` profile installs consumer-
/// supplied sinks through the generic `*_sink` installers.
#[cfg(feature = "alloc")]
impl RemoteQueryableRegistry<BoxedDeclSink, BoxedUndeclSink> {
    /// New empty AP registry backed by heap-boxed closures. Inferring
    /// shorthand for
    /// [`with_sink_backing`](RemoteQueryableRegistry::with_sink_backing).
    pub fn new() -> Self {
        Self::with_sink_backing()
    }
}

/// The closure installers on the application's table, so a caller that holds the table alone (a
/// session whose table is shared with other faces) installs as one that holds the registry does.
#[cfg(feature = "alloc")]
impl RemoteQueryableTable<BoxedDeclSink, BoxedUndeclSink> {
    /// Install a closure fired on every inbound `Declare(DeclQueryable)`
    /// whose keyexpr resolves. The closure receives `&dyn DeclView` (the
    /// peer-declared `id` + resolved keyexpr) — the R311gb-3d seam
    /// contract replaces the prior `(&DeclQueryableOwned, &str)`
    /// (`feedback_signature_stability` wire-data exemption). Heap-boxed
    /// via [`BoxedDeclSink`]. R311lb — returns the registry-local
    /// observer id (see [`RemoteQueryableTable::remove_queryable_declared_sink`]).
    ///
    /// Admission is a partial operation, so this returns what
    /// [`RemoteQueryableTable::on_queryable_declared_sink`] returns on every
    /// backing: a fixed list fills, and a growable one is held to the quota
    /// its creator stated ([`RemoteQueryableTable::limit_observers_to`]).
    pub fn on_queryable_declared(
        &mut self,
        callback: impl FnMut(&dyn crate::decl_sink::DeclView) + Send + 'static,
    ) -> Result<u64, RegisterError> {
        self.on_queryable_declared_sink(BoxedDeclSink::new(callback))
    }

    /// Install a closure fired on every inbound `Declare(UndeclQueryable)`.
    /// The closure receives the bare `id` (`u64`). Heap-boxed via
    /// [`BoxedUndeclSink`]. R311lb — returns the registry-local observer
    /// id (see [`RemoteQueryableTable::remove_queryable_undeclared_sink`]).
    ///
    /// It refuses as [`Self::on_queryable_declared`] does.
    pub fn on_queryable_undeclared(
        &mut self,
        callback: impl FnMut(u64) + Send + 'static,
    ) -> Result<u64, RegisterError> {
        self.on_queryable_undeclared_sink(BoxedUndeclSink::new(callback))
    }
}

// R311gb (Track 2) — test gate now explicit (was inherited from the
// module's `codec-declare` gate); exercises `dispatch_declare` +
// `has_matching`, now `all(codec-declare, alloc)`-gated.
#[cfg(all(test, feature = "alloc", feature = "codec-declare"))]
mod tests {
    //! R311ds — wider behavioural tests migrated here from the
    //! wz-runtime-tokio `declare/queryable.rs` shell (R311dr-wider-tests
    //! carry closure). `Mutex` is `std` under `#[cfg(test)]` per the
    //! wz-codecs sibling-crate convention; production stays no_std.

    use super::*;
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use crate::transport_profile::owned::DeclareOwnedVariant;
    use hashbrown::HashMap;
    use wz_session_core_test_support::*;

    use crate::network_message::NetworkMessage;

    /// R311y740 (N37) — the own-space WITNESS for the peer-DECLARE(Queryable)
    /// plane. Sibling of the declare-subscriber pair; see that one for why a
    /// per-plane measurement is not redundant with the shared-resolver tests.
    ///
    /// THE DISCRIMINATOR is the collision: id 7 is in BOTH spaces under
    /// different literals, so a wrong-space read is a confident wrong keyexpr,
    /// not silence.
    #[test]
    fn an_own_space_alias_resolves_in_our_space_on_the_declare_queryable_plane() {
        let mut reg = RemoteQueryableRegistry::new();
        let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_queryable_declared(move |decl| {
            captured_for_cb
                .lock()
                .unwrap()
                .push(decl.keyexpr().to_string());
        })
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/q".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/q".to_string());

        let body =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable_nonlocal(1, 7, None));
        reg.dispatch_declare(&body, MappingSpaces::with_own(&peer, &own));

        assert_eq!(
            *captured.lock().unwrap(),
            vec!["ours/q".to_string()],
            "an M=0 alias names OUR space; reading the peer's would have \
             resolved `theirs/q`",
        );
    }

    /// ANTI-VACUITY twin: with only the peer's space the same record refuses.
    #[test]
    fn without_an_own_space_the_declare_queryable_plane_refuses_the_same_alias() {
        let mut reg = RemoteQueryableRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_for_cb = fired.clone();
        reg.on_queryable_declared(move |_decl| {
            fired_for_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/q".to_string());

        let body =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable_nonlocal(1, 7, None));
        reg.dispatch_declare(&body, &peer);

        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "with no own space an M=0 alias must refuse -- never fall back to \
             the peer's table",
        );
    }

    #[test]
    fn queryable_empty_registry_dispatch_is_noop() {
        let mut reg = RemoteQueryableRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(7, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(reg.on_decl_len(), 0);
        assert_eq!(reg.on_undecl_len(), 0);
    }

    #[test]
    fn queryable_declare_callback_fires_on_literal_keyexpr() {
        let mut reg = RemoteQueryableRegistry::new();
        let captured: Arc<Mutex<Vec<(u64, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_queryable_declared(move |decl| {
            captured_for_cb
                .lock()
                .unwrap()
                .push((decl.id(), decl.keyexpr().to_string()));
        })
        .expect("no quota is stated on this table");
        let body =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(8, 0, Some("home/door")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(
            *captured.lock().unwrap(),
            vec![(8, "home/door".to_string())]
        );
    }

    /// One queryable alone answers for a peer that declared one on a key the asked one meets, whatever it
    /// declared on others: two on one key are two, each declared by its own id, and one of them undeclared
    /// leaves one. Turned red by a rule that reads whether any does (`RemoteDeclPeer::meets_one`).
    #[cfg(all(
        feature = "storage-profile",
        feature = "keyexpr-wildcard-single",
        feature = "keyexpr-wildcard-double"
    ))]
    #[test]
    fn a_peer_answers_alone_where_one_queryable_of_it_meets_the_key() {
        let mut reg = RemoteQueryableRegistry::new();
        let mut declare = |body: DeclareOwnedVariant| {
            reg.dispatch_declare(&body, &HashMap::new());
            reg.peer().answers_alone("home/*/@adv/**")
        };
        let on = |id, key| {
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(id, 0, Some(key)))
        };
        assert!(!declare(on(1, "home/door")), "none meets it");
        assert!(declare(on(2, "home/door/@adv/pub/aa/uhlc/_")));
        assert!(!declare(on(3, "home/door/@adv/pub/aa/uhlc/_")));
        let gone = DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(2));
        assert!(declare(gone));
    }

    #[test]
    fn queryable_callback_skipped_on_unresolvable_mapping_id() {
        let mut reg = RemoteQueryableRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_for_cb = fired.clone();
        reg.on_queryable_declared(move |_d| {
            fired_for_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");
        let body = DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(1, 77, None));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(fired.load(Ordering::SeqCst), 0);
    }

    /// The queryable twin of the subscriber's: an undeclaration of an id the table does not
    /// hold is counted and told to no one; once the id is held it is told (the CONTROL). Turned
    /// red by an `apply_undeclared` that dispatches whatever `unbind` returned.
    #[cfg(feature = "unknown-retraction-count")]
    #[test]
    fn a_queryable_undeclaration_of_an_id_not_held_is_counted_and_told_to_no_one() {
        let mut reg = RemoteQueryableRegistry::new();
        let captured: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_queryable_undeclared(move |id| {
            captured_for_cb.lock().unwrap().push(id);
        })
        .expect("no quota is stated on this table");
        let undeclare = DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(99));
        reg.dispatch_declare(&undeclare, &HashMap::new());
        assert!(
            captured.lock().unwrap().is_empty(),
            "an id never declared is told to no one"
        );
        assert_eq!(reg.peer().unknown_undeclares(), 1);
        assert_eq!(
            reg.peer().refusals(),
            0,
            "a miss is not a refused declaration"
        );

        let declare =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(99, 0, Some("home/temp")));
        reg.dispatch_declare(&declare, &HashMap::new());
        reg.dispatch_declare(&undeclare, &HashMap::new());
        assert_eq!(*captured.lock().unwrap(), vec![99], "a held id is told");
        assert_eq!(reg.peer().unknown_undeclares(), 1, "and not counted");
    }

    #[test]
    fn queryable_declared_count_starts_at_zero_and_tracks_decl_undecl_lifecycle() {
        let mut reg = RemoteQueryableRegistry::new();
        assert_eq!(reg.declared_count(), 0);

        // DeclQueryable id=10 keyexpr=home/temp → count 1
        let decl1 =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(10, 0, Some("home/temp")));
        reg.dispatch_declare(&decl1, &HashMap::new());
        assert_eq!(reg.declared_count(), 1);

        // DeclQueryable id=11 keyexpr=home/door → count 2
        let decl2 =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(11, 0, Some("home/door")));
        reg.dispatch_declare(&decl2, &HashMap::new());
        assert_eq!(reg.declared_count(), 2);

        // UndeclQueryable id=10 → count 1 (only id=11 remains)
        let undecl1 = DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(10));
        reg.dispatch_declare(&undecl1, &HashMap::new());
        assert_eq!(reg.declared_count(), 1);
        let remaining: Vec<(u64, &str)> = reg.iter_declared().collect();
        assert_eq!(remaining, vec![(11, "home/door")]);

        // UndeclQueryable id=11 → count 0
        let undecl2 = DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(11));
        reg.dispatch_declare(&undecl2, &HashMap::new());
        assert_eq!(reg.declared_count(), 0);
    }

    /// The queryable twin of the subscriber peer's counter test: the counter a reader without
    /// the lock keeps its answers by moves after every change and stands still on a read.
    #[cfg(all(
        feature = "storage-profile",
        feature = "alloc",
        not(feature = "bounded-heapless"),
        target_has_atomic = "64"
    ))]
    #[test]
    fn the_peers_declaration_counter_moves_after_every_change_and_only_then() {
        let keys = crate::bounded::InlineKeys;
        use core::sync::atomic::Ordering::Acquire;
        let mut reg = RemoteQueryableRegistry::new();
        let counter = reg.peer().epoch();
        let start = counter.load(Acquire);

        let _ = reg.has_matching("home/temp");
        let _ = reg.declared_count();
        assert_eq!(counter.load(Acquire), start, "reading moves nothing");

        let declare = |id, key: &str| {
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(id, 0, Some(key)))
        };
        reg.dispatch_declare(&declare(1, "home/temp"), &HashMap::new());
        let after_declare = counter.load(Acquire);
        assert!(after_declare > start, "a declaration moves it");

        reg.dispatch_declare(&declare(1, "home/door"), &HashMap::new());
        let after_replace = counter.load(Acquire);
        assert!(
            after_replace > after_declare,
            "a replacement under the same id moves it"
        );

        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(1)),
            &HashMap::new(),
        );
        assert!(
            counter.load(Acquire) > after_replace,
            "an undeclaration moves it"
        );

        let mut peer = RemoteDeclPeer::<Profile>::default();
        let queryables: &mut RemoteQueryables = peer.kind_mut();
        let other = queryables.epoch();
        assert_eq!(other.load(Acquire), 0, "a new peer starts at zero");
        assert_eq!(queryables.forget(&keys,), 0);
        assert!(other.load(Acquire) > 0, "forgetting the table moves it");
    }

    #[test]
    fn queryable_has_matching_false_on_empty_registry() {
        let reg = RemoteQueryableRegistry::new();
        assert!(!reg.has_matching("home/temp"));
        assert!(!reg.has_matching("anything"));
    }

    #[test]
    fn queryable_has_matching_true_on_literal_keyexpr_equality() {
        let mut reg = RemoteQueryableRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(7, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert!(reg.has_matching("home/temp"));
        assert!(!reg.has_matching("home/door"));
    }

    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn queryable_has_matching_true_when_peer_pattern_covers_query_literal() {
        let mut reg = RemoteQueryableRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(8, 0, Some("home/**")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert!(reg.has_matching("home/temp"));
        assert!(reg.has_matching("home/door/inner"));
        assert!(!reg.has_matching("other/x"));
    }

    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn queryable_has_matching_true_when_query_pattern_covers_peer_literal() {
        let mut reg = RemoteQueryableRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(9, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert!(reg.has_matching("home/**"));
        assert!(reg.has_matching("**"));
        assert!(!reg.has_matching("other/**"));
    }

    #[test]
    fn queryable_has_matching_false_after_undeclare() {
        let mut reg = RemoteQueryableRegistry::new();
        let decl =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(12, 0, Some("home/temp")));
        reg.dispatch_declare(&decl, &HashMap::new());
        assert!(reg.has_matching("home/temp"));
        let undecl = DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(12));
        reg.dispatch_declare(&undecl, &HashMap::new());
        assert!(!reg.has_matching("home/temp"));
    }

    #[test]
    fn queryable_has_matching_with_mixed_peers_finds_any_match() {
        let mut reg = RemoteQueryableRegistry::new();
        let d1 =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(20, 0, Some("other/foo")));
        let d2 =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(21, 0, Some("home/temp")));
        let d3 = DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(22, 0, Some("a/b/c")));
        reg.dispatch_declare(&d1, &HashMap::new());
        reg.dispatch_declare(&d2, &HashMap::new());
        reg.dispatch_declare(&d3, &HashMap::new());
        assert_eq!(reg.declared_count(), 3);
        // Match on the middle entry; other entries do not interfere.
        assert!(reg.has_matching("home/temp"));
        // Match on the last entry.
        assert!(reg.has_matching("a/b/c"));
        // No match on either side.
        assert!(!reg.has_matching("nothing/here"));
    }

    // ── R293 — honest two-pattern overlap (was a false-negative under
    // the pre-R293 bidirectional asymmetric pattern-match approx) ──

    #[cfg(feature = "keyexpr-wildcard-single")]
    #[test]
    fn queryable_has_matching_true_when_two_patterns_share_literal_via_mid_star() {
        // The textbook two-pattern overlap case: `home/*/temp` (peer)
        // and `*/sensor/temp` (querier) share `home/sensor/temp` (and
        // any `home/<x>/temp` where `<x> == sensor` literally). Pre-
        // R293 the matcher only walked pattern-vs-literal on each
        // direction; neither arm fired for two patterns-without-
        // containment, so this case returned false. R293 honest
        // intersection returns true.
        let mut reg = RemoteQueryableRegistry::new();
        let d = DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(
            30,
            0,
            Some("home/*/temp"),
        ));
        reg.dispatch_declare(&d, &HashMap::new());
        assert!(reg.has_matching("*/sensor/temp"));
        assert!(reg.has_matching("*/*/temp"));
    }

    #[test]
    fn queryable_has_matching_false_when_two_patterns_have_disjoint_anchors() {
        // `home/**/temp ∩ kitchen/**/temp` — literal anchor at chunk
        // 0 disagrees on both sides and no `**` shape can bridge the
        // anchor disagreement. Negative-side coverage for the same
        // two-pattern domain as the test above.
        let mut reg = RemoteQueryableRegistry::new();
        let d = DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(
            31,
            0,
            Some("home/**/temp"),
        ));
        reg.dispatch_declare(&d, &HashMap::new());
        assert!(!reg.has_matching("kitchen/**/temp"));
    }

    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn queryable_has_matching_true_when_double_star_intersects_either_direction() {
        // `home/** ∩ **/temp` shares `home/temp` and any
        // `home/<x>/.../temp`. Both sides are unrestricted-tail / -head
        // patterns; the matcher must walk both **-backtracks.
        let mut reg = RemoteQueryableRegistry::new();
        let d =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(32, 0, Some("home/**")));
        reg.dispatch_declare(&d, &HashMap::new());
        assert!(reg.has_matching("**/temp"));
        assert!(reg.has_matching("**"));
    }

    #[test]
    fn queryable_dispatch_messages_routes_only_queryable_arms() {
        let mut reg = RemoteQueryableRegistry::new();
        let decl_count = Arc::new(AtomicUsize::new(0));
        let undecl_count = Arc::new(AtomicUsize::new(0));
        let d = decl_count.clone();
        let u = undecl_count.clone();
        reg.on_queryable_declared(move |_d| {
            d.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");
        reg.on_queryable_undeclared(move |_u| {
            u.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        // Mix of Subscriber + Queryable envelopes — only Queryable
        // arms route into this registry.
        let messages =
            vec![
                NetworkMessage::Declare(Box::new(declare_envelope_decl_subscriber(
                    decl_subscriber(1, 0, Some("not-this")),
                ))),
                NetworkMessage::Declare(Box::new(declare_envelope_decl_queryable(decl_queryable(
                    2,
                    0,
                    Some("yes-this"),
                )))),
                NetworkMessage::Declare(Box::new(declare_envelope_undecl_queryable(
                    undecl_queryable(2),
                ))),
            ];
        reg.dispatch_messages(&messages, &HashMap::new());
        assert_eq!(
            decl_count.load(Ordering::SeqCst),
            1,
            "only the queryable decl routes here"
        );
        assert_eq!(undecl_count.load(Ordering::SeqCst), 1);
    }

    // ── R311y797 — the peer's advertised completeness, and the criterion
    //    consult that reads it ──────────────────────────────────────────

    /// Build a `Declare(DeclQueryable)` body carrying an explicit
    /// `QueryableInfo` ext, which is how a peer advertises a COMPLETE
    /// queryable on the wire (`zenoh-protocol/src/network/declare.rs:440`,
    /// ext id `0x01` bit 0). The `complete = false` form deliberately goes
    /// through the SAME builder rather than omitting the ext, so the two
    /// arms of every test below differ in one bit and nothing else.
    fn decl_queryable_complete(id: u64, keyexpr: &str, complete: bool) -> DeclareOwnedVariant {
        let mut dq = decl_queryable(id, 0, Some(keyexpr));
        crate::held_list::edit_chain(&mut dq.extensions, |chain| {
            crate::queryable_info::set_queryable_info(
                chain,
                crate::queryable_info::QueryableInfo {
                    complete,
                    distance: 0,
                },
            )
        })
        .expect("within the bound");
        DeclareOwnedVariant::CodecZenohDeclQueryable(dq)
    }

    /// The queryable twin of the subscriber registry's idempotent declaration: a keyexpr the
    /// peer declares again with the completeness the application knows is told once, a change
    /// of completeness is announced, and the keyexpr is told gone when its last declaration
    /// goes, under the id it was told by.
    #[cfg(feature = "declaration-repeats-once")]
    #[test]
    fn a_queryable_declared_twice_is_told_once_and_a_completeness_change_is_news() {
        let mut reg = RemoteQueryableRegistry::new();
        let declared: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let undeclared: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let declared_for_cb = declared.clone();
        reg.on_queryable_declared(move |decl| declared_for_cb.lock().unwrap().push(decl.id()))
            .expect("no quota is stated on this table");
        let undeclared_for_cb = undeclared.clone();
        reg.on_queryable_undeclared(move |id| undeclared_for_cb.lock().unwrap().push(id))
            .expect("no quota is stated on this table");

        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/temp", false),
            &HashMap::new(),
        );
        reg.dispatch_declare(
            &decl_queryable_complete(2, "home/temp", false),
            &HashMap::new(),
        );
        assert_eq!(*declared.lock().unwrap(), vec![1], "a repeat is not news");
        reg.dispatch_declare(
            &decl_queryable_complete(3, "home/temp", true),
            &HashMap::new(),
        );
        assert_eq!(
            *declared.lock().unwrap(),
            vec![1, 3],
            "a change of completeness is"
        );

        let undeclare =
            |id: u64| DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(id));
        reg.dispatch_declare(&undeclare(1), &HashMap::new());
        assert!(
            undeclared.lock().unwrap().is_empty(),
            "id 2 still declares it"
        );
        reg.dispatch_declare(&undeclare(2), &HashMap::new());
        assert_eq!(*undeclared.lock().unwrap(), vec![1]);
    }

    /// The membership table stores the peer's `QueryableInfo::complete`,
    /// not just its keyexpr. Both arms declare the SAME keyexpr and differ
    /// only in the ext, so a registry that dropped the flag would report
    /// the two identically.
    ///
    /// The absent-ext arm pins upstream's default rather than wz's guess:
    /// zenoh OMITS the ext when it is `{ complete: false, distance: 0 }`
    /// (`QueryableInfoType::DEFAULT`), so "no ext" MUST read as incomplete
    /// and not as unknown.
    #[test]
    fn a_peer_queryables_advertised_completeness_is_stored() {
        let mut reg = RemoteQueryableRegistry::new();
        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/temp", true),
            &HashMap::new(),
        );
        reg.dispatch_declare(
            &decl_queryable_complete(2, "home/temp", false),
            &HashMap::new(),
        );
        // No ext at all — the wire form of the DEFAULT.
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(3, 0, Some("home/temp"))),
            &HashMap::new(),
        );

        let mut got: Vec<(u64, bool)> = reg
            .iter_declared_info()
            .map(|(id, _ke, complete)| (id, complete))
            .collect();
        got.sort_unstable();
        assert_eq!(
            got,
            vec![(1, true), (2, false), (3, false)],
            "the complete bit rides the declaration; an absent ext is \
             upstream's DEFAULT (incomplete), never unknown",
        );
    }

    /// An `AllComplete` querier is not answered by an INCOMPLETE peer
    /// queryable, however well the keyexprs line up. The discriminator is
    /// that the ordinary criterion over the very same registry says `true`
    /// — so this cannot pass by the keyexprs failing to match.
    ///
    /// pico drops such a declaration from the write filter's target list
    /// (`msg->is_complete &&`, `vendor/zenoh-pico/src/net/filtering.c:207`);
    /// zenoh's local twin is `q.complete &&`
    /// (`zenoh/src/api/session.rs:1894`).
    /// A query asked from its borrowed key (`answers_query`) is answered as the criterion of a
    /// querier that admits peers is, for a complete and an incomplete queryable and a key neither
    /// answers, with completeness required and not.
    #[test]
    fn a_query_is_answered_as_its_remote_criterion_is_with_none_built() {
        let mut reg = RemoteQueryableRegistry::new();
        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/temp", true),
            &HashMap::new(),
        );
        reg.dispatch_declare(
            &decl_queryable_complete(2, "home/door", false),
            &HashMap::new(),
        );
        for key in ["home/temp", "home/door", "home/other"] {
            for complete_required in [false, true] {
                assert_eq!(
                    reg.peer().answers_query(key, complete_required),
                    reg.has_matching_for(
                        &QuerierCriterion::new(key, Locality::Remote, complete_required)
                            .expect("a short key")
                    ),
                    "{key} complete {complete_required}",
                );
            }
        }
        assert!(reg.peer().answers_query("home/door", false));
        assert!(!reg.peer().answers_query("home/other", false));
    }

    /// A queryable lies on a key only where its key is that key, and a complete one is asked for
    /// only where it is complete (`answers_query_by` under `KeyRule::Equals`): a wider complete
    /// queryable answers a query on the key and lies on another. The CONTROL is `answers_query`
    /// over the same registry, which the wider key answers. Turned red by an `Equals` arm of
    /// `reach_of` that reads the keys as `answers_query` does, or that waives completeness.
    #[cfg(all(feature = "keyexpr-wildcard-double", feature = "keyexpr-includes"))]
    #[test]
    fn a_queryable_lies_on_a_key_only_where_its_key_is_that_key() {
        use crate::declare::remote::KeyRule;
        let mut reg = RemoteQueryableRegistry::new();
        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/**", true),
            &HashMap::new(),
        );
        reg.dispatch_declare(
            &decl_queryable_complete(2, "home/door", false),
            &HashMap::new(),
        );
        assert!(
            reg.peer().answers_query("home/temp", false),
            "CONTROL: the wider key answers it"
        );
        assert!(
            !reg.peer()
                .answers_query_by("home/temp", false, KeyRule::Equals),
            "and lies on another"
        );
        assert!(
            reg.peer()
                .answers_query_by("home/**", true, KeyRule::Equals),
            "a complete one on its own key"
        );
        assert!(reg
            .peer()
            .answers_query_by("home/door", false, KeyRule::Equals));
        assert!(
            !reg.peer()
                .answers_query_by("home/door", true, KeyRule::Equals),
            "an incomplete one is not asked for where a complete one is"
        );
    }

    /// A querier's criterion holds its keyexpr in place: a key of the bound is held, one byte more
    /// is refused, and the poll asked over a borrowed key answers as the criterion of the same
    /// knobs, for every locality, target and inclusion rule.
    #[test]
    fn a_querier_criterion_holds_its_key_to_the_bound_and_a_poll_needs_none() {
        let fits = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES);
        let past = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES + 1);
        let held = QuerierCriterion::new(&fits, Locality::Any, false).expect("a key of the bound");
        assert_eq!(held.keyexpr.as_str(), fits.as_str());
        assert_eq!(
            QuerierCriterion::new(&past, Locality::Any, false),
            Err(RegisterError::KeyexprTooLong)
        );

        let mut reg = RemoteQueryableRegistry::new();
        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/temp", true),
            &HashMap::new(),
        );
        reg.dispatch_declare(
            &decl_queryable_complete(2, "home/door", false),
            &HashMap::new(),
        );
        for key in ["home/temp", "home/door", "home/other"] {
            for locality in [Locality::Any, Locality::Remote, Locality::SessionLocal] {
                for complete_required in [false, true] {
                    for includes in [false, true] {
                        assert_eq!(
                            reg.peer()
                                .has_matching_at(key, locality, complete_required, includes),
                            reg.has_matching_for(
                                &QuerierCriterion::new(key, locality, complete_required)
                                    .expect("a short key")
                                    .with_remote_inclusion(includes)
                            ),
                            "{key} {locality:?} complete {complete_required} includes {includes}",
                        );
                    }
                }
            }
        }
        assert!(reg
            .peer()
            .has_matching_at("home/door", Locality::Remote, false, false));
        assert!(!reg
            .peer()
            .has_matching_at("home/door", Locality::SessionLocal, false, false));
    }

    /// A matching listener on a key longer than a criterion holds is refused, and no watch is
    /// left registered. CONTROL: the same listener on a short key registers.
    #[cfg(feature = "session-matching")]
    #[test]
    fn a_querier_matching_listener_past_the_key_bound_is_refused_with_no_watch() {
        use crate::declare::matching::BoxedMatchingSink;

        let mut reg = RemoteQueryableRegistry::new();
        let past = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES + 1);
        assert_eq!(
            reg.declare_matching_listener(&past, BoxedMatchingSink::new(|_| {})),
            Err(RegisterError::KeyexprTooLong)
        );
        assert_eq!(reg.matching_listener_len(), 0, "no watch is left");
        reg.declare_matching_listener("home/temp", BoxedMatchingSink::new(|_| {}))
            .expect("CONTROL: a short key registers");
        assert_eq!(reg.matching_listener_len(), 1);
    }

    #[test]
    fn an_all_complete_criterion_refuses_an_incomplete_peer_queryable() {
        let mut reg = RemoteQueryableRegistry::new();
        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/temp", false),
            &HashMap::new(),
        );
        assert!(
            reg.has_matching("home/temp"),
            "the ordinary criterion matches — the keyexprs are identical",
        );
        assert!(
            !reg.has_matching_for(
                &QuerierCriterion::new(
                    "home/temp",
                    Locality::Any,
                    /*complete_required=*/ true,
                )
                .expect("a short key")
            ),
            "an AllComplete querier needs a COMPLETE responder",
        );
    }

    /// Under `AllComplete` the keyexpr test is INCLUSION, not
    /// intersection: the responder must cover the querier's whole
    /// keyexpr on its own.
    ///
    /// The two arms are chosen so intersection cannot stand in for
    /// inclusion. `home/*/temp` and `home/**` INTERSECT (they share
    /// `home/a/temp`) but neither includes the other, so the first arm
    /// separates the predicates; `home/**` DOES include
    /// `home/kitchen/temp`, so the second proves the arm is not simply
    /// refusing everything. Both peers are COMPLETE, so the completeness
    /// conjunct is held fixed.
    ///
    /// Gated on `keyexpr-includes`, which owns the directional matcher the
    /// positive arm needs, and on the wildcards its keys are written with.
    #[cfg(all(
        feature = "keyexpr-includes",
        feature = "keyexpr-wildcard-single",
        feature = "keyexpr-wildcard-double"
    ))]
    #[test]
    fn an_all_complete_criterion_demands_inclusion_not_intersection() {
        let mut reg = RemoteQueryableRegistry::new();
        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/*/temp", true),
            &HashMap::new(),
        );
        assert!(
            reg.has_matching("home/**"),
            "`home/*/temp` and `home/**` intersect at `home/a/temp`",
        );
        assert!(
            !reg.has_matching_for(
                &QuerierCriterion::new("home/**", Locality::Any, true).expect("a short key")
            ),
            "`home/*/temp` does NOT include `home/**` — a querier asking \
             for the whole subtree cannot be served alone by a responder \
             holding one depth of it",
        );

        let mut wide = RemoteQueryableRegistry::new();
        wide.dispatch_declare(
            &decl_queryable_complete(2, "home/**", true),
            &HashMap::new(),
        );
        assert!(
            wide.has_matching_for(
                &QuerierCriterion::new("home/kitchen/temp", Locality::Any, true)
                    .expect("a short key")
            ),
            "`home/**` includes `home/kitchen/temp`, so it answers alone",
        );
    }

    /// A `Locality::SessionLocal` querier is not answered by ANY peer
    /// declaration — the remote half is refused before the membership is
    /// even consulted. pico gates every remote target the same way
    /// (`_z_write_filter_peer_allowed`,
    /// `vendor/zenoh-pico/src/net/filtering.c:66`).
    ///
    /// The `Locality::Any` arm over the same registry is the
    /// discriminator: without it a registry that simply never matched
    /// would pass.
    #[test]
    fn a_session_local_querier_is_answered_by_no_peer_declaration() {
        let mut reg = RemoteQueryableRegistry::new();
        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/temp", true),
            &HashMap::new(),
        );
        assert!(
            reg.has_matching_for(
                &QuerierCriterion::new("home/temp", Locality::Any, false).expect("a short key")
            ),
            "a locality-Any querier is answered by the peer",
        );
        assert!(
            !reg.has_matching_for(
                &QuerierCriterion::new("home/temp", Locality::SessionLocal, false)
                    .expect("a short key")
            ),
            "a SessionLocal querier never reaches a peer, so no peer \
             declaration can make it match",
        );
    }

    /// A watch keeps re-evaluating under the criterion it was registered
    /// with — the whole reason the watch key is a criterion rather than a
    /// keyexpr. Registered by an `AllComplete` querier, it must stay
    /// silent while only an INCOMPLETE peer queryable exists and fire
    /// exactly once when a complete one arrives.
    ///
    /// A watch that stored the keyexpr alone fires on the first
    /// declaration, which is the failure this shape is here to catch.
    ///
    /// Gated on `session-matching` (the atom that owns the watch list) as
    /// well as the module's `codec-declare`: Layer C1g's union has the
    /// latter and not the former, so an ungated test here would not fail
    /// there — it would fail to COMPILE.
    #[cfg(feature = "session-matching")]
    #[test]
    fn a_watch_re_evaluates_under_the_criterion_it_was_registered_with() {
        let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
        let log_for_sink = log.clone();
        let mut reg = RemoteQueryableRegistry::new();
        let id = reg.declare_matching_listener_seeded(
            QuerierCriterion::new("home/temp", Locality::Any, /*complete_required=*/ true)
                .expect("a short key"),
            /*local_matching=*/ false,
            crate::declare::matching::BoxedMatchingSink::new(move |m| {
                log_for_sink.lock().unwrap().push(m)
            }),
        );

        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/temp", false),
            &HashMap::new(),
        );
        assert!(
            log.lock().unwrap().is_empty(),
            "an incomplete peer queryable does not satisfy an AllComplete \
             watch, so there is no verdict flip to fire",
        );

        reg.dispatch_declare(
            &decl_queryable_complete(2, "home/temp", true),
            &HashMap::new(),
        );
        assert_eq!(
            *log.lock().unwrap(),
            vec![true],
            "the complete peer queryable flips the verdict exactly once",
        );

        assert!(reg.undeclare_matching_listener(id));
    }

    /// R311y799 — a dead link takes its peer's declarations with it, and the
    /// matching watch must follow. Until this round the membership outlived
    /// the link: the observer survives a reconnect, so the entries stayed,
    /// held the verdict `true`, and were never overwritten because the peer
    /// re-declares with FRESH ids after the re-handshake.
    ///
    /// The `matching=false` fire is the discriminator, not the emptied
    /// table: a flush that cleared the map without re-evaluating would leave
    /// every listener believing it still matched, which is the exact failure
    /// the surviving table produced.
    #[cfg(feature = "session-matching")]
    #[test]
    fn a_link_loss_drops_the_peers_declarations_and_flips_the_watch() {
        let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
        let log_for_sink = log.clone();
        let mut reg = RemoteQueryableRegistry::new();
        reg.declare_matching_listener_seeded(
            QuerierCriterion::intersecting("home/temp").expect("a short key"),
            /*local_matching=*/ false,
            crate::declare::matching::BoxedMatchingSink::new(move |m| {
                log_for_sink.lock().unwrap().push(m)
            }),
        );

        reg.dispatch_declare(
            &decl_queryable_complete(1, "home/temp", false),
            &HashMap::new(),
        );
        assert_eq!(*log.lock().unwrap(), vec![true], "the peer raised it");
        assert_eq!(reg.declared_count(), 1);

        assert_eq!(
            reg.flush_declarations_on_link_loss(&|_| false),
            1,
            "the one declaration the dead link had made is dropped"
        );
        assert_eq!(reg.declared_count(), 0);
        assert_eq!(
            *log.lock().unwrap(),
            vec![true, false],
            "and the watch follows it down — the emptied table alone would \
             leave every listener believing it still matched"
        );
    }

    /// The local half survives the link, so a watch a session-local
    /// queryable is holding must NOT be flipped by a remote link dying.
    /// Same fixture as above, one predicate apart.
    #[cfg(feature = "session-matching")]
    #[test]
    fn a_link_loss_does_not_flip_a_watch_a_local_queryable_holds() {
        let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
        let log_for_sink = log.clone();
        let mut reg = RemoteQueryableRegistry::new();
        reg.declare_matching_listener_seeded(
            QuerierCriterion::intersecting("home/temp").expect("a short key"),
            /*local_matching=*/ true,
            crate::declare::matching::BoxedMatchingSink::new(move |m| {
                log_for_sink.lock().unwrap().push(m)
            }),
        );
        assert_eq!(*log.lock().unwrap(), vec![true]);

        reg.dispatch_declare_with_local(
            &decl_queryable_complete(1, "home/temp", false),
            &HashMap::new(),
            &|_| true,
        );
        assert_eq!(reg.flush_declarations_on_link_loss(&|_| true), 1);
        assert_eq!(
            *log.lock().unwrap(),
            vec![true],
            "the local queryable still answers, so the link loss flips nothing"
        );
    }

    /// The SESSION-LOCAL half reaches the watch on the INBOUND path, not
    /// only at registration: a remote undeclare that leaves a local
    /// queryable still answering must not flip the watch to `false`.
    ///
    /// The two halves are separated by the local predicate's return value,
    /// so the fixture cannot pass by the remote half alone.
    #[cfg(feature = "session-matching")]
    #[test]
    fn an_unrelated_remote_undeclare_does_not_flip_a_watch_a_local_queryable_holds() {
        let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
        let log_for_sink = log.clone();
        let mut reg = RemoteQueryableRegistry::new();
        reg.declare_matching_listener_seeded(
            QuerierCriterion::new("home/temp", Locality::Any, false).expect("a short key"),
            /*local_matching=*/ true,
            crate::declare::matching::BoxedMatchingSink::new(move |m| {
                log_for_sink.lock().unwrap().push(m)
            }),
        );
        assert_eq!(
            *log.lock().unwrap(),
            vec![true],
            "registration fires `true` when already matching (pico \
             fire-before-insert)",
        );

        // A peer declares and then retracts, while the local half stays true.
        reg.dispatch_declare_with_local(
            &decl_queryable_complete(1, "home/temp", false),
            &HashMap::new(),
            &|_| true,
        );
        reg.dispatch_declare_with_local(
            &DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(1)),
            &HashMap::new(),
            &|_| true,
        );
        assert_eq!(
            *log.lock().unwrap(),
            vec![true],
            "the local queryable still answers, so the remote undeclare \
             flips nothing",
        );

        // The id is withdrawn already, so a second undeclaration of it changes nothing and
        // reads neither half again, even with the local half gone meanwhile.
        reg.dispatch_declare_with_local(
            &DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(1)),
            &HashMap::new(),
            &|_| false,
        );
        assert_eq!(
            *log.lock().unwrap(),
            vec![true],
            "an undeclaration of an id not held flips nothing",
        );

        // The local half going away is the session's own change, which it reports here.
        assert_eq!(reg.reevaluate_matching(&|_| false), 1, "one watch flips");
        assert_eq!(
            *log.lock().unwrap(),
            vec![true, false],
            "with neither half answering the watch flips to false",
        );
    }
}
