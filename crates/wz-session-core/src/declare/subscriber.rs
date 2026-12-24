// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `RemoteSubscriberRegistry` — application-layer registry tracking
//! the peer's outbound `DeclSubscriber` / `UndeclSubscriber` records.
//! See [`crate::declare`] module docs for the cross-registry rationale
//! and callback contract.
//!
//! R311do / di-15 — migrated to wz-session-core (was
//! `wz-runtime-tokio::declare::subscriber`). AP-side test fixtures
//! stay in the wz-runtime-tokio shell because they exercise
//! Tokio-bound sync primitives. `has_matching` is an inherent method
//! on the registry calling [`crate::keyexpr_match::keyexpr_intersects`]
//! directly — no extension-trait split (R311dn-pre lift made this
//! possible).

// The peer's declarations, the observers and the matching watches are the one body of
// `super::remote`, which every kind shares; this table and this peer pass the subscriber's kind.
use crate::bounded::{Profile, Storage};

#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::transport_profile::owned::DeclareOwnedVariant;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use wz_codecs::declare::DeclareViewVariant as DeclareVariant;

#[cfg(feature = "alloc")]
use crate::decl_sink::{BoxedDeclSink, BoxedUndeclSink};
use crate::decl_sink::{DeclSink, DeclView, UndeclSink};
#[cfg(all(feature = "session-matching", feature = "alloc"))]
use crate::declare::matching::BoxedMatchingSink;
use crate::declare::{DefaultMatchingReport, MatchingReport};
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
use super::remote::{RemoteDeclPeer, RemoteDeclTable, RemoteSubscribers};

/// The kind every body of this table and this peer is passed.
#[cfg(any(feature = "storage-profile", feature = "alloc"))]
const KIND: DeclKind = DeclKind::Subscriber;

/// R311y797 — everything a publisher's matching verdict depends on, as
/// one value: the keyexpr it publishes on and the locality it is willing
/// to reach. The watch key of the subscriber-side
/// `MatchingWatchList` (a code span, not a link: that type lives behind
/// `session-matching` and this one does not) and the argument of
/// `RemoteSubscriberRegistry::has_matching_for`; the pub-side sibling of
/// [`QuerierCriterion`](crate::declare::queryable::QuerierCriterion),
/// which additionally carries the query target.
///
/// WHAT THIS CLOSED, found by direct read while building the querier
/// twin: R311y788 gave the POLL both halves and gated each on the
/// publisher's `allowed_destination`, but the WATCH kept only a keyexpr,
/// so every re-evaluation answered as if the locality were `Any`. A
/// `Locality::SessionLocal` publisher polled `false` on a purely remote
/// subscriber and was told `true` by its own listener a moment later, and
/// a `Locality::Remote` publisher had the mirror-image disagreement. pico
/// has no such gap because the locality lives in the same write-filter
/// ctx as the keyexpr and is re-read on every notification —
/// `registration_ctx->allow_local` at
/// `vendor/zenoh-pico/src/net/filtering.c:386`, and
/// `_z_write_filter_peer_allowed` (`:66`) on the remote side.
#[cfg(feature = "storage-profile")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublisherCriterion {
    /// The publisher's keyexpr (a pattern; both sides may be wildcards), held in the
    /// criterion (`crate::declare::CriterionKey`). Read it through `as_str`.
    pub keyexpr: super::CriterionKey,
    /// The publisher's `allowed_destination`: which halves of the verdict
    /// it admits at all.
    pub locality: crate::locality::Locality,
    /// Whether the session's own subscribers count whatever origin each accepts, as zenoh's
    /// session counts them (`zenoh/src/api/session.rs` @ `fn matching_status_local`), and
    /// not only those that hear the session itself, as zenoh-pico does. Kept only where a half
    /// is shared: the engine of the C sessions answers both ABIs over one half.
    #[cfg(feature = "shared-application-half")]
    pub local_any_origin: bool,
    /// Whether the session's own subscribers count at all: the session's `local-subscriber`
    /// policy, under which its own put reaches them. Off, as in zenoh-pico's default build, the
    /// verdict is its peers' alone, whatever the publisher's destination admits.
    pub counts_own: bool,
}

#[cfg(feature = "storage-profile")]
impl PublisherCriterion {
    /// Build from the publisher's own two knobs.
    ///
    /// # Errors
    ///
    /// [`RegisterError::KeyexprTooLong`] for a keyexpr longer than
    /// [`MAX_KEYEXPR_BYTES`](crate::caps::MAX_KEYEXPR_BYTES), which the criterion holds in
    /// place.
    pub fn new(keyexpr: &str, locality: crate::locality::Locality) -> Result<Self, RegisterError> {
        Ok(Self {
            keyexpr: super::criterion_key(keyexpr)?,
            locality,
            #[cfg(feature = "shared-application-half")]
            local_any_origin: false,
            counts_own: true,
        })
    }

    /// This criterion with [`Self::local_any_origin`] set as `any_origin` says.
    #[cfg(feature = "shared-application-half")]
    pub fn with_local_any_origin(mut self, any_origin: bool) -> Self {
        self.local_any_origin = any_origin;
        self
    }

    /// This criterion with [`Self::counts_own`] set as `counts` says.
    pub fn counting_own(mut self, counts: bool) -> Self {
        self.counts_own = counts;
        self
    }

    /// The local half of the verdict: whether the session counts its own subscribers, the
    /// publisher admits a local destination and one of the session's own subscriptions in
    /// `tables` intersects its key, counted by the rule the criterion names. Every re-evaluation
    /// reads it, so the seed, the declarations of the session and those of its peers judge alike.
    #[inline]
    pub fn matches_local<T: crate::pubsub::LocalSubscribers>(&self, tables: &T) -> bool {
        if !self.counts_own || !self.locality.allows_local() {
            return false;
        }
        #[cfg(feature = "shared-application-half")]
        if self.local_any_origin {
            return tables.has_local_matching_any_origin(self.keyexpr.as_str());
        }
        tables.has_local_matching(self.keyexpr.as_str())
    }

    /// The plain criterion a locality-blind caller means: any origin
    /// counts. The shape [`RemoteSubscriberRegistry::has_matching`] keeps
    /// for its existing callers.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn any_locality(keyexpr: &str) -> Result<Self, RegisterError> {
        Self::new(keyexpr, crate::locality::Locality::Any)
    }
}

/// The session's own half of a publisher's verdict, as the one table asks it of a criterion: a
/// querier's criterion is not this table's.
#[cfg(all(
    feature = "storage-profile",
    any(feature = "codec-declare", feature = "session-matching")
))]
fn publisher_half<'l>(
    local: &'l dyn Fn(&PublisherCriterion) -> bool,
) -> impl Fn(&Criterion) -> bool + 'l {
    move |criterion: &Criterion| match criterion {
        Criterion::Publisher(publisher) => local(publisher),
        Criterion::Querier(_) => false,
    }
}

/// Application-layer registry tracking the peer's outbound
/// `DeclSubscriber` / `UndeclSubscriber` records. `!Sync` by
/// construction; cross-task sharing goes through `Arc<Mutex<…>>`.
///
/// `register` and `unregister` are not provided here because the
/// registry is callback-only — there is no per-subscription state to
/// track on the consumer side. The application installs an
/// `on_subscriber_declared` and / or `on_subscriber_undeclared`
/// callback once at startup; every matching inbound declare fires
/// every installed callback in registration order.
///
/// S9a — the registry is the application's [`RemoteSubscriberTable`] (the observer
/// lists, the matching watches) and one peer's declarations ([`RemoteDeclPeer`], whose
/// subscribers it reads through [`RemoteSubscribers`]) together, the shape every AP session has always had. A
/// process that serves several sessions holds the table once and one peer side
/// per session, since the ids a peer declares are scoped to its own session.
pub struct RemoteSubscriberRegistry<D: DeclSink, U: UndeclSink, P: Storage = Profile> {
    table: RemoteSubscriberTable<D, U, P>,
    peer: RemoteDeclPeer<P>,
    /// Where the peer's rows keep their keys ([`Storage::Keys`]): the registry's one handle, lent
    /// to the peer's table on every call.
    keys: P::Keys,
}

/// The application's half of [`RemoteSubscriberRegistry`]: the observer lists and
/// the matching watches. Nothing a peer writes is here.
pub struct RemoteSubscriberTable<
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
impl RemoteSubscribers<crate::bounded::Heap> {
    /// The counter that moves after every change to what this peer has declared as subscribers,
    /// to be read without this table's lock; see [`crate::declare::DeclEpoch`].
    pub fn epoch(&self) -> crate::declare::DeclEpoch {
        const _: () = assert!(
            matches!(KIND.tabled(), Some(super::remote::Tabled::Subscriber)),
            "a table dispatches the subscribers"
        );
        self.0.epoch(super::remote::Tabled::Subscriber)
    }
}

/// What its set lends of the subscribers the peer declared, to read: each operation lent the
/// set's key handle.
impl<'v, P: Storage> crate::table_view::TableView<'v, RemoteSubscribers<P>> {
    /// Count of currently-declared peer subscribers (those whose inbound `DeclSubscriber` has
    /// been dispatched and whose `UndeclSubscriber` has not).
    #[cfg(feature = "storage-profile")]
    pub fn declared_count(self) -> usize {
        let (table, keys) = self.parts();
        table.declared_count(keys)
    }

    /// The currently-declared peer subscribers as `(id, resolved_keyexpr)` pairs, in no
    /// stated order.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared(self) -> impl Iterator<Item = (u64, &'v str)> + 'v {
        let (table, keys) = self.parts();
        table.iter_declared(keys)
    }

    /// [`Self::iter_declared`] with the key of the session's key arena each key is the whole text
    /// of, when its row keeps it there ([`crate::bounded::KeyBacking::held`]): what a holder that
    /// reads the key past the call holds a count of rather than copy it.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared_held(
        self,
    ) -> impl Iterator<Item = (u64, &'v str, Option<&'v crate::key_arena::KeyRef>)> + 'v {
        let (table, keys) = self.parts();
        table.iter_declared_held(keys)
    }

    /// How many `DeclSubscriber` this peer's table refused: for a NEW id because it was full
    /// ([`crate::caps::MAX_REMOTE_DECLS`]) or held the quota its creator stated
    /// (`limit_to`), or for a keyexpr longer than a row's text. Zero on the growable
    /// backing while no quota is stated, as its room refuses nothing.
    #[cfg(feature = "storage-profile")]
    pub fn refusals(self) -> u32 {
        let (table, keys) = self.parts();
        table.refusals(keys)
    }

    /// Backbone for `Publisher::get_matching_status`: whether at least one
    /// currently-declared peer subscriber's keyexpr intersects `publish_keyexpr` under
    /// [`crate::keyexpr_match::keyexpr_intersects`], i.e. some literal keyexpr both sides
    /// match (literal against literal, one side's wildcard, or two patterns' overlap).
    /// Rows that miss a declaration of the peer's (`RemoteDeclPeer::misses`) answer yes for
    /// every key, so a write is not held back for an entity they could not hold.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching(self, publish_keyexpr: &str) -> bool {
        let (table, keys) = self.parts();
        table.has_matching(keys, publish_keyexpr)
    }

    /// Whether a currently-declared peer subscriber's key is read as `rule` says against
    /// `keyexpr`: [`KeyRule::Meets`] as [`Self::has_matching`] reads it, and
    /// [`KeyRule::Equals`] on `keyexpr` itself, what opens a publisher's write filter that asked
    /// for an aggregated answer, read as zenoh-pico reads one.
    ///
    /// [`KeyRule::Meets`]: crate::declare::remote::KeyRule::Meets
    /// [`KeyRule::Equals`]: crate::declare::remote::KeyRule::Equals
    #[cfg(feature = "storage-profile")]
    pub fn has_by(self, keyexpr: &str, rule: crate::declare::remote::KeyRule) -> bool {
        let (table, keys) = self.parts();
        table.has_by(keys, keyexpr, rule)
    }

    /// The criterion-aware consult: the REMOTE half of a publisher's matching verdict, gated by
    /// that publisher's own locality. [`Self::has_matching`] is the locality-blind membership
    /// question and stays exactly that for its other callers.
    #[cfg(feature = "alloc")]
    pub fn has_matching_for(self, criterion: &PublisherCriterion) -> bool {
        let (table, keys) = self.parts();
        table.has_matching_for(keys, criterion)
    }

    /// `Self::has_matching_for` over the publisher's own two knobs, the keyexpr borrowed: a
    /// poll asks it with no criterion made, so no keyexpr is copied and none is refused.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching_at(self, keyexpr: &str, locality: crate::locality::Locality) -> bool {
        let (table, keys) = self.parts();
        table.has_matching_at(keys, keyexpr, locality)
    }
}

/// More of what its set lends of the subscribers the peer declared, to write.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteSubscribers<P>> {
    /// Drop everything the peer declared, in place; the refusal count is kept.
    /// Returns how many declarations were dropped.
    #[cfg(feature = "storage-profile")]
    pub fn forget(&mut self) -> usize {
        let (table, keys) = self.parts();
        table.forget(keys)
    }
}

/// What its set lends of the subscribers the peer declared to change that reaches no row.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteSubscribers<P>> {
    /// Hold the peer's table to the `MAX_REMOTE_DECLS` the creator of the session's tables
    /// resolved: a `DeclSubscriber` for a NEW id that would leave more declarations than
    /// `quota` admits is refused and counted as a full table refuses it (`refusals`),
    /// and the declarations already held are kept, as a lowered soft limit keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.parts().0.limit_to(quota)
    }
}

/// What its set lends of the subscribers the peer declared to change that reaches no row.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteSubscribers<P>> {
    /// Hold the peer's table to the `MAX_KEYEXPR_BYTES` the creator of the session's tables
    /// resolved: a `DeclSubscriber` whose keyexpr is longer than `quota` admits is refused and
    /// counted (`refusals`), and the declarations already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.parts().0.limit_keys_to(quota)
    }
}

impl<P: Storage> RemoteSubscribers<P> {
    /// Whether the peer has ended its initial declarations, which is what makes an absent
    /// subscriber mean no subscriber: before it, a declaration may simply not have arrived.
    #[cfg(feature = "storage-profile")]
    pub fn initial_declarations_final(&self) -> bool {
        self.0.initial_declarations_final()
    }

    /// The final of the initial interest arrived, in either form a frame's records take, as the
    /// shared dispatch answers it: the peer's first declarations are ended. The counter moves,
    /// because an answer kept against it (a write filter's) changes with this. Only the dispatch of
    /// a whole frame's messages reaches the peer through this; a dispatch of one lent record moves
    /// the peer's own record (`dispatch_record_of_kind`).
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    fn final_arrived(&mut self, ended: bool) {
        self.0.final_arrived(ended);
    }

    /// The link was lost: the peer declares again from the start, and ends it again.
    #[cfg(feature = "storage-profile")]
    fn final_forgotten(&mut self) {
        self.0.final_forgotten();
    }

    /// Count of currently-declared peer subscribers (those whose inbound `DeclSubscriber` has
    /// been dispatched and whose `UndeclSubscriber` has not).
    #[cfg(feature = "storage-profile")]
    pub(crate) fn declared_count(&self, keys: &P::Keys) -> usize {
        self.0.declared_count(keys, KIND)
    }

    /// The currently-declared peer subscribers as `(id, resolved_keyexpr)` pairs, in no
    /// stated order.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn iter_declared<'a>(
        &'a self,
        keys: &'a P::Keys,
    ) -> impl Iterator<Item = (u64, &'a str)> + 'a {
        self.0.iter_declared(keys, KIND)
    }

    /// [`Self::iter_declared`] with the key of the session's key arena each key is the whole text
    /// of, when its row keeps it there ([`crate::bounded::KeyBacking::held`]): what a holder that
    /// reads the key past the call holds a count of rather than copy it.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn iter_declared_held<'a>(
        &'a self,
        keys: &'a P::Keys,
    ) -> impl Iterator<Item = (u64, &'a str, Option<&'a crate::key_arena::KeyRef>)> + 'a {
        self.0.iter_declared_held(keys, KIND)
    }

    /// Hold the peer's table to the `MAX_REMOTE_DECLS` the creator of the session's tables
    /// resolved: a `DeclSubscriber` for a NEW id that would leave more declarations than
    /// `quota` admits is refused and counted as a full table refuses it (`refusals`),
    /// and the declarations already held are kept, as a lowered soft limit keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.0.limit_to(KIND, quota);
    }

    /// Hold the peer's table to the `MAX_KEYEXPR_BYTES` the creator of the session's tables
    /// resolved: a `DeclSubscriber` whose keyexpr is longer than `quota` admits is refused and
    /// counted (`refusals`), and the declarations already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.0.limit_keys_to(KIND, quota);
    }

    /// The quota the peer's declared keyexprs are held to (`MAX_KEYEXPR_BYTES`): what the
    /// creator of the session's tables stated ([`Self::limit_keys_to`]), the build's value until
    /// it did.
    #[cfg(feature = "storage-profile")]
    pub fn key_quota(&self) -> crate::limits::MaxKeyexprBytesHeld {
        self.0.key_quota(KIND)
    }

    /// The quota the peer's table is held to (`MAX_REMOTE_DECLS`): what the creator of the
    /// session's tables stated ([`Self::limit_to`]), the build's value until it did.
    #[cfg(feature = "storage-profile")]
    pub fn quota(&self) -> crate::limits::MaxRemoteDeclsHeld {
        self.0.quota(KIND)
    }

    /// How many `DeclSubscriber` this peer's table refused: for a NEW id because it was full
    /// ([`crate::caps::MAX_REMOTE_DECLS`]) or held the quota its creator stated
    /// ([`Self::limit_to`]), or for a keyexpr longer than a row's text. Zero on the growable
    /// backing while no quota is stated, as its room refuses nothing.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn refusals(&self, keys: &P::Keys) -> u32 {
        self.0.refusals(keys, KIND)
    }

    /// How many `UndeclSubscriber` named an id this peer's table does not hold: one the peer
    /// never declared, one it already withdrew, or one the table refused when it was declared.
    /// Each changed nothing and was told to no observer. Kept when the table is forgotten.
    #[cfg(all(feature = "storage-profile", feature = "unknown-retraction-count"))]
    pub fn unknown_undeclares(&self) -> u32 {
        self.0.unknown_undeclares(KIND)
    }

    /// Backbone for `Publisher::get_matching_status`: whether at least one
    /// currently-declared peer subscriber's keyexpr intersects `publish_keyexpr` under
    /// [`crate::keyexpr_match::keyexpr_intersects`], i.e. some literal keyexpr both sides
    /// match (literal against literal, one side's wildcard, or two patterns' overlap).
    /// Rows that miss a declaration of the peer's (`RemoteDeclPeer::misses`) answer yes for
    /// every key, so a write is not held back for an entity they could not hold.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn has_matching(&self, keys: &P::Keys, publish_keyexpr: &str) -> bool {
        self.0.reaches(
            keys,
            KIND,
            publish_keyexpr,
            crate::locality::Locality::Any,
            false,
            crate::declare::remote::KeyRule::Meets,
        )
    }

    /// Whether a currently-declared peer subscriber's key is read as `rule` says against
    /// `keyexpr`.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn has_by(
        &self,
        keys: &P::Keys,
        keyexpr: &str,
        rule: crate::declare::remote::KeyRule,
    ) -> bool {
        self.0.reaches(
            keys,
            KIND,
            keyexpr,
            crate::locality::Locality::Any,
            false,
            rule,
        )
    }

    /// The criterion-aware consult: the REMOTE half of a publisher's matching verdict, gated by
    /// that publisher's own locality. [`Self::has_matching`] is the locality-blind membership
    /// question and stays exactly that for its other callers.
    #[cfg(feature = "alloc")]
    pub(crate) fn has_matching_for(&self, keys: &P::Keys, criterion: &PublisherCriterion) -> bool {
        self.0.reaches(
            keys,
            KIND,
            &criterion.keyexpr,
            criterion.locality,
            false,
            crate::declare::remote::KeyRule::Meets,
        )
    }

    /// `Self::has_matching_for` over the publisher's own two knobs, the keyexpr borrowed: a
    /// poll asks it with no criterion made, so no keyexpr is copied and none is refused.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn has_matching_at(
        &self,
        keys: &P::Keys,
        keyexpr: &str,
        locality: crate::locality::Locality,
    ) -> bool {
        self.0.reaches(
            keys,
            KIND,
            keyexpr,
            locality,
            false,
            crate::declare::remote::KeyRule::Meets,
        )
    }

    /// Drop everything the peer declared, in place; the refusal count is kept.
    /// Returns how many declarations were dropped.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn forget(&mut self, keys: &P::Keys) -> usize {
        self.final_forgotten();
        self.0.forget(keys, KIND)
    }
}

/// More of what its set lends of the subscribers the peer declared, to write.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteSubscribers<P>> {
    /// Give the rows lent through the set's handle back through it: what the owner of the keys does
    /// before the keys change or the table goes, as the table cannot reach its rows without them.
    #[cfg(feature = "storage-profile")]
    pub fn release(&mut self) {
        let (table, keys) = self.parts();
        table.release(keys)
    }
}

impl<P: Storage> RemoteSubscribers<P> {
    /// Give the rows lent through `keys` back through them: what the owner of the keys does
    /// before the keys change or the table goes, as the table cannot reach its rows without them.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn release(&mut self, keys: &P::Keys) {
        self.0.release(keys, KIND);
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> Default for RemoteSubscriberRegistry<D, U, P> {
    fn default() -> Self {
        Self {
            table: RemoteSubscriberTable::default(),
            peer: RemoteDeclPeer::default(),
            keys: Default::default(),
        }
    }
}

/// The peer's rows lent through the registry's keys go back through them.
#[cfg(feature = "storage-profile")]
impl<D: DeclSink, U: UndeclSink, P: Storage> Drop for RemoteSubscriberRegistry<D, U, P> {
    fn drop(&mut self) {
        self.peer.release_all(&self.keys);
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> Default
    for RemoteSubscriberTable<D, U, P, M>
{
    fn default() -> Self {
        Self(RemoteDeclTable::default())
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> core::ops::Deref
    for RemoteSubscriberRegistry<D, U, P>
{
    type Target = RemoteSubscriberTable<D, U, P>;

    fn deref(&self) -> &RemoteSubscriberTable<D, U, P> {
        &self.table
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> core::ops::DerefMut
    for RemoteSubscriberRegistry<D, U, P>
{
    fn deref_mut(&mut self) -> &mut RemoteSubscriberTable<D, U, P> {
        &mut self.table
    }
}

impl<D: DeclSink, U: UndeclSink> RemoteSubscriberRegistry<D, U, Profile> {
    /// New empty registry over explicit sink backings `D` / `U`, of this build's
    /// storage profile. Both observer lists start empty; an empty registry processes
    /// inbound `Declare(Decl*)` records as no-ops.
    ///
    /// R311gb-3d — the generic constructor (the no-`alloc` / MCU entry
    /// point, paired with [`on_subscriber_declared_sink`](RemoteSubscriberTable::on_subscriber_declared_sink)
    /// / [`on_subscriber_undeclared_sink`](RemoteSubscriberTable::on_subscriber_undeclared_sink)).
    /// AP callers use the inferring `new`
    /// shorthand, which fixes `D = BoxedDeclSink` / `U = BoxedUndeclSink`. Defined for
    /// the profile alone, so it names its storage policy by itself; code generic over a
    /// policy builds a registry with `Default`.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> RemoteSubscriberRegistry<D, U, P> {
    /// The peer's side of this registry, for a caller that wants its table or its
    /// counters by name.
    pub fn peer(&self) -> crate::table_view::TableView<'_, RemoteSubscribers<P>> {
        crate::table_view::TableView::new(self.peer.kind(), &self.keys)
    }

    /// The two halves apart: the application's `RemoteSubscriberTable<D, U, P>` and the peer's `RemoteSubscribers<P>`, for a caller
    /// that hands the second to a method of the first, as a session whose application half is
    /// shared with other faces must.
    pub fn split_mut(
        &mut self,
    ) -> (
        &mut RemoteSubscriberTable<D, U, P>,
        crate::table_view::TableViewMut<'_, RemoteSubscribers<P>>,
    ) {
        (
            &mut self.table,
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
        )
    }

    /// The two halves apart, to read ([`Self::split_mut`]).
    pub fn split(
        &self,
    ) -> (
        &RemoteSubscriberTable<D, U, P>,
        crate::table_view::TableView<'_, RemoteSubscribers<P>>,
    ) {
        (
            &self.table,
            crate::table_view::TableView::new(self.peer.kind(), &self.keys),
        )
    }

    /// [`RemoteSubscribers::limit_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.peer.limit_to(KIND, quota);
    }

    /// [`RemoteSubscribers::limit_keys_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.peer.limit_keys_to(KIND, quota);
    }

    /// R290 — count of currently-declared peer subscribers; see
    /// `RemoteSubscribers::declared_count`.
    #[cfg(feature = "storage-profile")]
    pub fn declared_count(&self) -> usize {
        self.peer().declared_count()
    }

    /// R290 — iterate over currently-declared peer subscribers; see
    /// `RemoteSubscribers::iter_declared`.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared(&self) -> impl Iterator<Item = (u64, &str)> + '_ {
        self.peer().iter_declared()
    }

    /// Backbone for `Publisher::get_matching_status`; see
    /// `RemoteSubscribers::has_matching`.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching(&self, publish_keyexpr: &str) -> bool {
        self.peer().has_matching(publish_keyexpr)
    }

    /// R311y797 — the criterion-aware consult; see
    /// `RemoteSubscribers::has_matching_for`.
    #[cfg(feature = "alloc")]
    pub fn has_matching_for(&self, criterion: &PublisherCriterion) -> bool {
        self.peer().has_matching_for(criterion)
    }

    /// R311kh — register a matching-listener watch over `keyexpr`; see
    /// [`RemoteSubscriberTable::declare_matching_listener`].
    ///
    /// # Errors
    ///
    /// [`RegisterError::KeyexprTooLong`], with no watch registered, as
    /// [`PublisherCriterion::new`] refuses `keyexpr`.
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

    /// R311y788 — [`Self::declare_matching_listener`] with the
    /// session-local half of the current verdict supplied by the caller.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener_seeded(
        &mut self,
        criterion: PublisherCriterion,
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

    /// R311y788 — re-evaluate every matching watch after a change this
    /// registry cannot see; see [`RemoteSubscriberTable::reevaluate_matching`].
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn reevaluate_matching(
        &mut self,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) -> usize {
        self.table.reevaluate_matching(
            crate::table_view::TableView::new(self.peer.kind(), &self.keys),
            local_matching,
        )
    }

    /// R311y799 — the peer's link died: drop every declaration it had made; see
    /// [`RemoteSubscriberTable::flush_declarations_on_link_loss`].
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss(
        &mut self,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) -> usize {
        self.table.flush_declarations_on_link_loss(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            local_matching,
        )
    }

    /// Route an inbound `Declare` envelope's inner body through the
    /// remote-subscriber callbacks; see
    /// [`RemoteSubscriberTable::dispatch_declare`].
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

    /// R311y788 — [`Self::dispatch_declare`] with the SESSION-LOCAL half
    /// of the matching verdict supplied by the caller.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_with_local<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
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

    /// R311y788 — [`Self::dispatch_messages`] carrying the session-local
    /// half of the matching verdict.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_with_local<'a, PS: Storage, OS: Storage>(
        &mut self,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        self.table.dispatch_messages_with_local(
            crate::table_view::TableViewMut::new(self.peer.kind_mut(), &self.keys),
            messages,
            peer_keyexpr_table,
            local_matching,
        );
    }

    /// One record lent where its frame lies, by its kind: a Declare through
    /// [`RemoteSubscriberTable::dispatch_record_of_kind`] for this registry's peer, with no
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

impl<D: DeclSink, U: UndeclSink> RemoteSubscriberTable<D, U, Profile> {
    /// New empty table over explicit sink backings `D` / `U`, of this build's
    /// storage profile. Both observer lists start empty.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

/// The lines a description holds for one [`RemoteSubscriberTable`] of the lent policy: its
/// watchers'.
pub const REMOTE_SUBSCRIBER_TABLE_LINES: usize = super::remote::REMOTE_DECL_TABLE_LINES;

// SAFETY: of a policy whose sequences are empty at all zero bytes, at all zero bytes: the one
// application side is (`RemoteDeclTable`'s), and the kind is no byte of it.
unsafe impl<D: DeclSink, U: UndeclSink, P: crate::bounded::ZeroSeqs, M: MatchingReport>
    crate::bounded::ZeroEmpty for RemoteSubscriberTable<D, U, P, M>
{
}

impl<D: DeclSink, U: UndeclSink, P: crate::bounded::Described, M: MatchingReport>
    RemoteSubscriberTable<D, U, P, M>
{
    /// The description of a table at `at`: its watcher pair's lines
    /// ([`DeclObserverPair::places`](crate::decl_sink::DeclObserverPair::places)).
    pub const fn places(at: usize) -> crate::bounded::RegionLines<REMOTE_SUBSCRIBER_TABLE_LINES> {
        RemoteDeclTable::<D, U, P, M>::places(at.wrapping_add(core::mem::offset_of!(Self, 0)))
    }
}

#[cfg(feature = "alloc")]
impl<D: DeclSink, U: UndeclSink, M: MatchingReport>
    RemoteSubscriberTable<D, U, crate::bounded::OnUse, M>
{
    /// Hold a table with no observer to at most `rows` rows in each observer list, taken at each
    /// list's first observer ([`crate::decl_sink::DeclObserverPair::count_to`]).
    pub fn count_to(&mut self, rows: usize) {
        self.0.count_to(rows);
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> RemoteSubscriberTable<D, U, P, M> {
    /// Hold each observer list to the `MAX_DECL_OBSERVERS` its creator resolved
    /// ([`crate::decl_sink::DeclObserverPair::limit_to`]).
    pub fn limit_observers_to(&mut self, quota: crate::limits::MaxDeclObserversHeld) {
        self.0.limit_observers_to(quota);
    }

    /// Install an explicit [`DeclSink`] observer (the seam-native entry point; works on every
    /// profile). The `alloc`-only
    /// `on_subscriber_declared` wrapper funnels
    /// through here. Duplicate sinks are allowed; dispatch fires them in registration order.
    /// Returns the registry-local observer id for
    /// [`remove_subscriber_declared_sink`](Self::remove_subscriber_declared_sink).
    pub fn on_subscriber_declared_sink(&mut self, sink: D) -> Result<u64, RegisterError> {
        self.0.on_declared_sink(sink)
    }

    /// Install an explicit [`UndeclSink`] observer. Returns the registry-local observer id for
    /// [`remove_subscriber_undeclared_sink`](Self::remove_subscriber_undeclared_sink).
    pub fn on_subscriber_undeclared_sink(&mut self, sink: U) -> Result<u64, RegisterError> {
        self.0.on_undeclared_sink(sink)
    }

    /// Remove the declaration observer keyed by `id` (the return of
    /// [`on_subscriber_declared_sink`](Self::on_subscriber_declared_sink)). Returns whether one
    /// was removed; double removal is a `false` no-op.
    pub fn remove_subscriber_declared_sink(&mut self, id: u64) -> bool {
        self.0.remove_declared_sink(id)
    }

    /// Remove the undeclaration observer keyed by `id`. Same contract as
    /// [`remove_subscriber_declared_sink`](Self::remove_subscriber_declared_sink).
    pub fn remove_subscriber_undeclared_sink(&mut self, id: u64) -> bool {
        self.0.remove_undeclared_sink(id)
    }

    /// Number of installed `on_subscriber_declared` callbacks.
    pub fn on_decl_len(&self) -> usize {
        self.0.on_decl_len()
    }

    /// Number of installed `on_subscriber_undeclared` callbacks.
    pub fn on_undecl_len(&self) -> usize {
        self.0.on_undecl_len()
    }

    /// Register a matching-listener watch over `keyexpr` (pico `Z_FEATURE_MATCHING`): fires on
    /// every verdict flip of `RemoteSubscribers::has_matching``(keyexpr)` an inbound
    /// `DeclSubscriber` / `UndeclSubscriber` causes. Returns the watch id for
    /// [`Self::undeclare_matching_listener`].
    ///
    /// # Errors
    ///
    /// [`RegisterError::KeyexprTooLong`], with no watch registered, as
    /// [`PublisherCriterion::new`] refuses `keyexpr`.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableView<'_, RemoteSubscribers<Q>>,
        keyexpr: &str,
        sink: M,
    ) -> Result<u64, RegisterError> {
        Ok(self.declare_matching_listener_seeded(
            peer,
            PublisherCriterion::any_locality(keyexpr)?,
            false,
            sink,
        ))
    }

    /// [`Self::declare_matching_listener`] with the publisher's whole criterion and the
    /// session-local half of the current verdict supplied by the caller. The seed decides
    /// whether registration fires (pico fires `true` at registration when already matching,
    /// `vendor/zenoh-pico/src/net/filtering.c:341-357`), so it is the verdict the poll reports.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener_seeded<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableView<'_, RemoteSubscribers<Q>>,
        criterion: PublisherCriterion,
        local_matching: bool,
        sink: M,
    ) -> u64 {
        let (peer, keys) = peer.parts();
        self.0.declare_matching_listener_seeded(
            KIND,
            &peer.0,
            keys,
            Criterion::Publisher(criterion),
            local_matching,
            sink,
        )
    }

    /// Re-evaluate every matching watch after a change this registry cannot see: a subscriber
    /// declared or undeclared on THIS session. `local_matching` supplies the local half. Returns
    /// the number of watches whose verdict flipped. An inbound declaration needs no such call:
    /// `Self::dispatch_declare_with_local` re-evaluates.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn reevaluate_matching<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableView<'_, RemoteSubscribers<Q>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) -> usize {
        let (peer, keys) = peer.parts();
        self.0.reevaluate_matching(
            KIND,
            &peer.0,
            keys,
            super::remote::LocalMatch::new(&publisher_half(local_matching)),
        )
    }

    /// The peer's link died: drop every declaration it had made and re-evaluate the matching
    /// watches. Returns the number of declarations dropped. The decl-listener surface
    /// (`on_subscriber_undeclared`) is not fired: pico's connection-dropped arm touches the
    /// write-filter targets and nothing else (`vendor/zenoh-pico/src/net/filtering.c:217-220`).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteSubscribers<Q>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) -> usize {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        peer.final_forgotten();
        self.0.flush_declarations_on_link_loss(
            KIND,
            &mut peer.0,
            keys,
            super::remote::LocalMatch::new(&publisher_half(local_matching)),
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

    /// Route an inbound `Declare` envelope's inner body through the remote-subscriber callbacks.
    /// Arms other than `DeclSubscriber` / `UndeclSubscriber` are other tables'. A keyexpr whose
    /// mapping id is not declared yet drops the dispatch rather than firing on a partial keyexpr.
    /// `peer` is the declaring peer's side, passed in so one table serves many sessions.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteSubscribers<Q>>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_declare_with_local(peer, body, peer_keyexpr_table, &|_| false)
    }

    /// [`Self::dispatch_declare`] with the SESSION-LOCAL half of the matching verdict supplied by
    /// the caller: a watch held `true` by a local subscriber must not be flipped to `false` by an
    /// unrelated remote undeclaration. A `DeclSubscriber` the peer's table has no room for, or
    /// whose keyexpr is longer than a row's text, is refused: counted
    /// (`RemoteSubscribers::refusals`), not recorded and not announced.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteSubscribers<Q>>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        self.0.dispatch_declare_with_local(
            KIND,
            &mut peer.0,
            keys,
            body,
            peer_keyexpr_table,
            super::remote::LocalMatch::new(&publisher_half(local_matching)),
        );
    }

    /// `Self::dispatch_declare_with_local` for a `Declare` the in-place receive path lends
    /// ([`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)): the same arms, refusals and fan-out over the declaration
    /// as it is decoded where its frame lies.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_declare_view_with_local<'a, 'f, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteSubscribers<Q>>,
        body: &DeclareVariant<'f>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        self.0.dispatch_declare_view_with_local(
            KIND,
            &mut peer.0,
            keys,
            body,
            peer_keyexpr_table,
            crate::declare::remote::Reads::every(super::remote::LocalMatch::new(&publisher_half(
                local_matching,
            ))),
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
    }

    /// Drain a `Vec<NetworkMessage>` (typically the `FramePayload.messages` field the
    /// production driver loop surfaces) through [`Self::dispatch_declare`].
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteSubscribers<Q>>,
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
        peer: crate::table_view::TableViewMut<'_, RemoteSubscribers<Q>>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        let ended = self.0.dispatch_messages_with_local(
            KIND,
            &mut peer.0,
            keys,
            messages,
            peer_keyexpr_table,
            super::remote::LocalMatch::new(&publisher_half(local_matching)),
        );
        peer.final_arrived(ended);
    }

    /// [`Self::dispatch_messages_with_local`] with the session's own half of every kind's verdict,
    /// as [`Self::dispatch_record_of_kind`] takes it.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_of_kind<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteSubscribers<Q>>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local: super::remote::LocalMatch<'_>,
    ) {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        let ended = self.0.dispatch_messages_with_local(
            KIND,
            &mut peer.0,
            keys,
            messages,
            peer_keyexpr_table,
            local,
        );
        peer.final_arrived(ended);
    }

    /// [`Self::flush_declarations_on_link_loss`] with the session's own half of every kind's
    /// verdict, as [`Self::dispatch_record_of_kind`] takes it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss_of_kind<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteSubscribers<Q>>,
        local: super::remote::LocalMatch<'_>,
    ) -> usize {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        peer.final_forgotten();
        self.0
            .flush_declarations_on_link_loss(KIND, &mut peer.0, keys, local)
    }

    /// One Declare lent where its frame lies, through this kind's table with the session's own half
    /// of every kind's verdict: what a dispatch that tells the record's kind hands a Declare to.
    /// Whether it moved what the session reads the peer's declarations for, its rows read against
    /// `watches`.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_record_of_kind<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, RemoteSubscribers<Q>>,
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local: super::remote::LocalMatch<'_>,
        watches: crate::declare::remote::Watches<'_>,
    ) -> bool {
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

/// R311gb-3d — AP / `alloc`-profile convenience constructors. The
/// closure-taking `on_subscriber_declared` / `on_subscriber_undeclared`
/// wrappers live here (on the `BoxedDeclSink` / `BoxedUndeclSink`
/// instantiation only) because they heap-box the closures; the no-`alloc`
/// profile installs consumer-supplied sinks through the generic
/// [`on_subscriber_declared_sink`](RemoteSubscriberTable::on_subscriber_declared_sink)
/// / [`on_subscriber_undeclared_sink`](RemoteSubscriberTable::on_subscriber_undeclared_sink)
/// instead.
///
/// R311gb (Track 2) — gated on `alloc` only (not `codec-declare`): the
/// closure installers funnel through the un-gated `on_*_declared_sink`, so
/// the AP observer-install surface composes in any `alloc` subset
/// (`BoxedDeclSink` / `BoxedUndeclSink` are themselves `alloc`-gated).
#[cfg(feature = "alloc")]
impl RemoteSubscriberRegistry<BoxedDeclSink, BoxedUndeclSink> {
    /// New empty AP registry backed by heap-boxed closures. The inferring
    /// shorthand for
    /// [`with_sink_backing`](RemoteSubscriberRegistry::with_sink_backing):
    /// `RemoteSubscriberRegistry::new()` fixes `D = BoxedDeclSink` /
    /// `U = BoxedUndeclSink` so the closure-taking wrappers are in reach
    /// without a turbofish.
    pub fn new() -> Self {
        Self::with_sink_backing()
    }
}

/// The closure installers on the application's table, so a caller that holds the table alone (a
/// session whose table is shared with other faces) installs as one that holds the registry does.
#[cfg(feature = "alloc")]
impl RemoteSubscriberTable<BoxedDeclSink, BoxedUndeclSink> {
    /// Install a closure fired on every inbound `Declare(DeclSubscriber)`
    /// whose keyexpr resolves through the peer keyexpr table. The closure
    /// receives `&dyn DeclView` (the peer-declared `id` + resolved
    /// keyexpr) — the R311gb-3d seam contract replaces the prior
    /// `(&DeclSubscriberOwned, &str)`; this is the
    /// `feedback_signature_stability` wire-data principled exemption.
    /// Duplicate callbacks are allowed; dispatch fires them in
    /// registration order. The closure is heap-boxed via [`BoxedDeclSink`].
    /// R311lb — returns the registry-local observer id (see
    /// [`RemoteSubscriberTable::remove_subscriber_declared_sink`]); existing callers that
    /// never remove may ignore it.
    ///
    /// Admission is a partial operation, so this returns what
    /// [`RemoteSubscriberTable::on_subscriber_declared_sink`] returns on every
    /// backing: a fixed list fills, and a growable one is held to the quota
    /// its creator stated ([`RemoteSubscriberTable::limit_observers_to`]).
    pub fn on_subscriber_declared(
        &mut self,
        callback: impl FnMut(&dyn crate::decl_sink::DeclView) + Send + 'static,
    ) -> Result<u64, RegisterError> {
        self.on_subscriber_declared_sink(BoxedDeclSink::new(callback))
    }

    /// Install a closure fired on every inbound
    /// `Declare(UndeclSubscriber)`. The closure receives the bare `id`
    /// (`u64`) — the undeclaration carries no keyexpr. Same registration-
    /// order + duplicates-allowed contract as
    /// [`Self::on_subscriber_declared`]. The closure is heap-boxed via
    /// [`BoxedUndeclSink`]. R311lb — returns the registry-local observer
    /// id (see [`RemoteSubscriberTable::remove_subscriber_undeclared_sink`]).
    ///
    /// It refuses as [`Self::on_subscriber_declared`] does.
    pub fn on_subscriber_undeclared(
        &mut self,
        callback: impl FnMut(u64) + Send + 'static,
    ) -> Result<u64, RegisterError> {
        self.on_subscriber_undeclared_sink(BoxedUndeclSink::new(callback))
    }
}

// R311gb (Track 2) — the behavioural tests exercise `dispatch_declare`
// (owned `DeclareOwnedVariant`) + `has_matching`, now
// `all(codec-declare, alloc)`-gated; the module un-gated from
// `codec-declare`, so the test gate is now explicit (was inherited).
#[cfg(all(test, feature = "alloc", feature = "codec-declare"))]
mod tests {
    //! R311ds — wider behavioural tests migrated here from the
    //! wz-runtime-tokio `declare/subscriber.rs` shell (R311dr-wider-tests
    //! carry closure). They exercise the callback fan-out value capture
    //! through `Arc<Mutex<Vec<…>>>`; the `Mutex` comes from `std` under
    //! `#[cfg(test)]` per the wz-codecs sibling-crate convention (see
    //! `crate` root `extern crate std`). Production stays no_std.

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

    #[test]
    fn empty_registry_dispatch_is_noop() {
        let mut reg = RemoteSubscriberRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(7, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(reg.on_decl_len(), 0);
        assert_eq!(reg.on_undecl_len(), 0);
    }

    #[test]
    fn declare_callback_fires_on_literal_keyexpr() {
        let mut reg = RemoteSubscriberRegistry::new();
        let captured: Arc<Mutex<Vec<(u64, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_subscriber_declared(move |decl| {
            captured_for_cb
                .lock()
                .unwrap()
                .push((decl.id(), decl.keyexpr().to_string()));
        })
        .expect("no quota is stated on this table");

        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(7, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());

        let captured = captured.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0], (7, "home/temp".to_string()));
    }

    #[test]
    fn declare_callback_resolves_mapping_id_against_peer_table() {
        let mut reg = RemoteSubscriberRegistry::new();
        let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_subscriber_declared(move |decl| {
            captured_for_cb
                .lock()
                .unwrap()
                .push(decl.keyexpr().to_string());
        })
        .expect("no quota is stated on this table");

        let mut peer_table = HashMap::new();
        peer_table.insert(11u64, "sensors/temp".to_string());

        // mapping_id=11, no suffix -> table lookup -> "sensors/temp"
        let body = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(1, 11, None));
        reg.dispatch_declare(&body, &peer_table);
        // mapping_id=11, suffix="/extra" -> concat
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(2, 11, Some("/extra")));
        reg.dispatch_declare(&body, &peer_table);

        let captured = captured.lock().unwrap();
        assert_eq!(
            *captured,
            vec!["sensors/temp".to_string(), "sensors/temp/extra".to_string()]
        );
    }

    #[test]
    fn declare_callback_skipped_on_unresolvable_mapping_id() {
        let mut reg = RemoteSubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_for_cb = fired.clone();
        reg.on_subscriber_declared(move |_decl| {
            fired_for_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        // mapping_id=99 not in (empty) peer table -> skip.
        let body = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(1, 99, None));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "unresolvable mapping id must skip the callback (no partial keyexpr fire)"
        );
    }

    /// R311y740 (N37) — the own-space WITNESS for this plane.
    ///
    /// R311y739 wired both id spaces into the observer fan and proved the
    /// resolution end-to-end on the Push plane only; every other plane was
    /// *argued* correct from sharing `resolve_wireexpr_in` rather than
    /// measured. This is that measurement for the peer-DECLARE(Subscriber)
    /// plane, and it is not redundant with the shared-resolver tests: what it
    /// rules out is this registry reaching for the peer table by some other
    /// route, which no test of the resolver in isolation can see.
    ///
    /// R311y750 (carry N38) — the route this named, `SubscriberRegistry`'s bare
    /// `peer_keyexpr_table()`, is gone; the raw peer half is now reachable only
    /// through the pair. That narrows what this test has to watch for without
    /// retiring it: a registry can still read the peer half through
    /// `MappingSpaces::peer` after being handed both.
    ///
    /// THE DISCRIMINATOR is the collision: id 7 exists in BOTH spaces under
    /// different literals, so reading the wrong one is a confident WRONG
    /// keyexpr rather than a silent `None`. Both upstreams number their
    /// mappings from 1, so that is the realistic failure.
    #[test]
    fn an_own_space_alias_resolves_in_our_space_on_the_declare_subscriber_plane() {
        let mut reg = RemoteSubscriberRegistry::new();
        let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_subscriber_declared(move |decl| {
            captured_for_cb
                .lock()
                .unwrap()
                .push(decl.keyexpr().to_string());
        })
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/sub".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/sub".to_string());

        // M=0 (`WireexprNonlocal`) names OUR space.
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber_nonlocal(1, 7, None));
        reg.dispatch_declare(&body, MappingSpaces::with_own(&peer, &own));

        assert_eq!(
            *captured.lock().unwrap(),
            vec!["ours/sub".to_string()],
            "an M=0 alias names OUR space; reading the peer's would have \
             resolved `theirs/sub`",
        );
    }

    /// ANTI-VACUITY twin of
    /// [`an_own_space_alias_resolves_in_our_space_on_the_declare_subscriber_plane`].
    /// With only the peer's space the SAME record resolves nothing, so the
    /// witness above is measuring the installed own space rather than any
    /// table happening to hold id 7.
    #[test]
    fn without_an_own_space_the_declare_subscriber_plane_refuses_the_same_alias() {
        let mut reg = RemoteSubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_for_cb = fired.clone();
        reg.on_subscriber_declared(move |_decl| {
            fired_for_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/sub".to_string());

        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber_nonlocal(1, 7, None));
        reg.dispatch_declare(&body, &peer);

        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "with no own space an M=0 alias must refuse -- never fall back to \
             the peer's table",
        );
    }

    /// An undeclaration of an id the table does not hold is counted and told to no one, as
    /// upstream drops it; the same undeclaration once the id is held is told (the CONTROL), and a
    /// second one of it is counted again. Turned red by an `apply_undeclared` that dispatches
    /// whatever `unbind` returned, or one that does not count the miss.
    #[cfg(feature = "unknown-retraction-count")]
    #[test]
    fn an_undeclaration_of_an_id_not_held_is_counted_and_told_to_no_one() {
        let mut reg = RemoteSubscriberRegistry::new();
        let captured: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_subscriber_undeclared(move |id| {
            captured_for_cb.lock().unwrap().push(id);
        })
        .expect("no quota is stated on this table");

        let undeclare = DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(42));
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

        let declare = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
            42,
            0,
            Some("home/temp"),
        ));
        reg.dispatch_declare(&declare, &HashMap::new());
        reg.dispatch_declare(&undeclare, &HashMap::new());
        assert_eq!(*captured.lock().unwrap(), vec![42], "a held id is told");
        assert_eq!(reg.peer().unknown_undeclares(), 1, "and not counted");

        reg.dispatch_declare(&undeclare, &HashMap::new());
        assert_eq!(
            *captured.lock().unwrap(),
            vec![42],
            "an id already withdrawn is told to no one"
        );
        assert_eq!(reg.peer().unknown_undeclares(), 2);
    }

    /// A peer says one keyexpr twice when it announces a subscriber and then answers an
    /// interest for it (a member of a multicast group does both). The application is told the
    /// keyexpr once, and told it is gone when the last declaration of it goes, under the id it
    /// was told it by, whichever id is withdrawn first.
    #[cfg(feature = "declaration-repeats-once")]
    #[test]
    fn a_keyexpr_declared_twice_is_told_once_and_gone_when_the_last_goes() {
        let mut reg = RemoteSubscriberRegistry::new();
        let declared: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let undeclared: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let declared_for_cb = declared.clone();
        reg.on_subscriber_declared(move |decl| declared_for_cb.lock().unwrap().push(decl.id()))
            .expect("no quota is stated on this table");
        let undeclared_for_cb = undeclared.clone();
        reg.on_subscriber_undeclared(move |id| undeclared_for_cb.lock().unwrap().push(id))
            .expect("no quota is stated on this table");

        let declare = |id: u64| {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(id, 0, Some("home/temp")))
        };
        let undeclare =
            |id: u64| DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(id));
        reg.dispatch_declare(&declare(1), &HashMap::new());
        // The answer to an interest repeats the announcement under the same id...
        reg.dispatch_declare(&declare(1), &HashMap::new());
        // ...or names the keyexpr under another.
        reg.dispatch_declare(&declare(2), &HashMap::new());
        assert_eq!(*declared.lock().unwrap(), vec![1], "told once, under id 1");
        assert!(reg.has_matching("home/temp"), "both rows are held");

        reg.dispatch_declare(&undeclare(1), &HashMap::new());
        assert!(
            undeclared.lock().unwrap().is_empty(),
            "id 2 still declares the keyexpr"
        );
        assert!(reg.has_matching("home/temp"));

        reg.dispatch_declare(&undeclare(2), &HashMap::new());
        assert_eq!(
            *undeclared.lock().unwrap(),
            vec![1],
            "gone when the last declaration goes, under the id it was told by"
        );
        assert!(!reg.has_matching("home/temp"));
    }

    /// A retraction is told with the key its id was declared on, read off the row the table lets
    /// go of, under the id the entity was told by: an observer that judges a declaration by its
    /// key judges the retraction by the same key. An observer of the bare id is told the id
    /// (the CONTROL). Turned red by an `apply_undeclared` that drops the row before it tells
    /// the observers, which then hear an empty key.
    #[test]
    fn a_retraction_is_told_with_the_key_its_id_was_declared_on() {
        let mut reg = RemoteSubscriberRegistry::new();
        let told: Arc<Mutex<Vec<(u64, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let told_for_cb = told.clone();
        reg.on_subscriber_undeclared_sink(BoxedUndeclSink::of_view(move |undecl| {
            told_for_cb
                .lock()
                .unwrap()
                .push((undecl.id(), undecl.keyexpr().to_string()));
        }))
        .expect("no quota is stated on this table");
        let ids: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let ids_for_cb = ids.clone();
        reg.on_subscriber_undeclared(move |id| ids_for_cb.lock().unwrap().push(id))
            .expect("no quota is stated on this table");

        let declare = |id: u64, key: &str| {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(id, 0, Some(key)))
        };
        let undeclare =
            |id: u64| DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(id));
        reg.dispatch_declare(&declare(7, "home/temp"), &HashMap::new());
        reg.dispatch_declare(&declare(8, "home/hum"), &HashMap::new());
        reg.dispatch_declare(&undeclare(8), &HashMap::new());
        reg.dispatch_declare(&undeclare(7), &HashMap::new());
        assert_eq!(
            *told.lock().unwrap(),
            vec![(8, "home/hum".to_string()), (7, "home/temp".to_string())]
        );
        assert_eq!(*ids.lock().unwrap(), vec![8, 7], "CONTROL: the bare id");

        // An entity declared under two ids is told gone under the first, with its key, where the
        // build tells one entity once; without `declaration-repeats-once` each id is an entity of
        // its own, as zenoh-pico's session holds a declaration by its id, told gone under it.
        told.lock().unwrap().clear();
        reg.dispatch_declare(&declare(1, "home/door"), &HashMap::new());
        reg.dispatch_declare(&declare(2, "home/door"), &HashMap::new());
        reg.dispatch_declare(&undeclare(2), &HashMap::new());
        reg.dispatch_declare(&undeclare(1), &HashMap::new());
        #[cfg(feature = "declaration-repeats-once")]
        let gone = vec![(1, "home/door".to_string())];
        #[cfg(not(feature = "declaration-repeats-once"))]
        let gone = vec![(2, "home/door".to_string()), (1, "home/door".to_string())];
        assert_eq!(*told.lock().unwrap(), gone);
    }

    /// The same keyexpr under another id after a withdrawal is news again.
    #[test]
    fn a_keyexpr_declared_again_after_its_withdrawal_is_told_again() {
        let mut reg = RemoteSubscriberRegistry::new();
        let declared: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let declared_for_cb = declared.clone();
        reg.on_subscriber_declared(move |decl| declared_for_cb.lock().unwrap().push(decl.id()))
            .expect("no quota is stated on this table");
        let declare = |id: u64| {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(id, 0, Some("home/temp")))
        };
        reg.dispatch_declare(&declare(1), &HashMap::new());
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(1)),
            &HashMap::new(),
        );
        reg.dispatch_declare(&declare(2), &HashMap::new());
        assert_eq!(*declared.lock().unwrap(), vec![1, 2]);
    }

    /// A table whose holder names its own matching sink keeps that value for each listener, with
    /// no box: a registration already matching hands it `true`, as it hands a boxed one.
    #[cfg(feature = "session-matching")]
    #[test]
    fn a_table_hands_flips_to_the_sink_type_its_holder_names() {
        let keys = crate::bounded::InlineKeys;
        struct Counted(Arc<Mutex<Vec<bool>>>);
        impl crate::declare::matching::MatchingSink for Counted {
            fn on_matching_changed(&mut self, matching: bool) {
                self.0.lock().unwrap().push(matching);
            }
        }
        let mut table: RemoteSubscriberTable<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
            crate::bounded::Profile,
            Counted,
        > = RemoteSubscriberTable::default();
        let peer: RemoteDeclPeer = RemoteDeclPeer::default();
        let log = Arc::new(Mutex::new(Vec::new()));
        // Already matching by the seed, so the registration hands the sink `true`.
        let id = table.declare_matching_listener_seeded(
            crate::table_view::TableView::new(peer.kind(), &keys),
            PublisherCriterion::any_locality("home/temp").expect("a short key"),
            true,
            Counted(log.clone()),
        );
        assert_eq!(*log.lock().unwrap(), vec![true]);
        assert_eq!(table.matching_listener_len(), 1);
        assert!(table.undeclare_matching_listener(id));
        assert_eq!(table.matching_listener_len(), 0);
    }

    /// One table's watch over two peers matches while either declares a subscriber for it: the
    /// first peer's withdrawal, while the second still declares one, tells the listener nothing,
    /// and the second's tells it `false`. Red on a watch whose one verdict is re-judged against
    /// whichever peer's declaration arrived last.
    #[cfg(all(feature = "session-matching", feature = "shared-application-half"))]
    #[test]
    fn a_watch_over_two_peers_matches_while_either_declares() {
        let keys = crate::bounded::InlineKeys;
        let mut table: RemoteSubscriberTable<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        > = RemoteSubscriberTable::default();
        let mut first: RemoteDeclPeer = RemoteDeclPeer::default();
        let mut second: RemoteDeclPeer = RemoteDeclPeer::default();
        let log = Arc::new(Mutex::new(Vec::new()));
        let log_cb = log.clone();
        table
            .declare_matching_listener(
                crate::table_view::TableView::new(first.kind(), &keys),
                "home/temp",
                crate::declare::matching::BoxedMatchingSink::new(move |matching| {
                    log_cb.lock().unwrap().push(matching);
                }),
            )
            .expect("a short key");
        let declare =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(1, 0, Some("home/temp")));
        let undeclare = DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(1));
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(first.kind_mut(), &keys),
            &declare,
            &HashMap::new(),
        );
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(second.kind_mut(), &keys),
            &declare,
            &HashMap::new(),
        );
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(first.kind_mut(), &keys),
            &undeclare,
            &HashMap::new(),
        );
        assert_eq!(
            *log.lock().unwrap(),
            vec![true],
            "the second peer still declares one"
        );
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(second.kind_mut(), &keys),
            &undeclare,
            &HashMap::new(),
        );
        assert_eq!(*log.lock().unwrap(), vec![true, false]);
    }

    /// A criterion holds its keyexpr in place: a key of the bound is held, one byte more is
    /// refused, and the poll asked over a borrowed key answers as the criterion of the same knobs.
    #[test]
    fn a_publisher_criterion_holds_its_key_to_the_bound_and_a_poll_needs_none() {
        use crate::locality::Locality;

        let fits = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES);
        let past = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES + 1);
        let held = PublisherCriterion::new(&fits, Locality::Any).expect("a key of the bound");
        assert_eq!(held.keyexpr.as_str(), fits.as_str());
        assert_eq!(
            PublisherCriterion::new(&past, Locality::Any),
            Err(RegisterError::KeyexprTooLong)
        );

        let mut reg = RemoteSubscriberRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(1, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
        for key in ["home/temp", "garage/door"] {
            for locality in [Locality::Any, Locality::Remote, Locality::SessionLocal] {
                assert_eq!(
                    reg.peer().has_matching_at(key, locality),
                    reg.has_matching_for(
                        &PublisherCriterion::new(key, locality).expect("a short key")
                    ),
                    "{key} {locality:?}",
                );
            }
        }
        assert!(reg.peer().has_matching_at("home/temp", Locality::Remote));
        assert!(!reg
            .peer()
            .has_matching_at("home/temp", Locality::SessionLocal));
        assert!(!reg.peer().has_matching_at("garage/door", Locality::Any));
    }

    /// A matching listener on a key longer than a criterion holds is refused, and no watch is
    /// left registered. CONTROL: the same listener on a short key registers.
    #[cfg(feature = "session-matching")]
    #[test]
    fn a_matching_listener_past_the_key_bound_is_refused_with_no_watch() {
        use crate::declare::matching::BoxedMatchingSink;

        let mut reg = RemoteSubscriberRegistry::new();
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

    /// R311kh — matching listener flip-fires through the production
    /// dispatch: a matching DeclSubscriber flips false->true, the
    /// matching UndeclSubscriber flips back true->false, a NON-matching
    /// declare never fires, and registration itself is silent (pico
    /// transition-only semantics).
    #[cfg(feature = "session-matching")]
    #[test]
    fn matching_listener_flips_on_membership_mutation() {
        use crate::declare::matching::BoxedMatchingSink;

        let mut reg = RemoteSubscriberRegistry::new();
        let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
        let log_cb = log.clone();
        let id = reg
            .declare_matching_listener(
                "home/temp",
                BoxedMatchingSink::new(move |m| log_cb.lock().unwrap().push(m)),
            )
            .expect("a short key");
        assert_eq!(reg.matching_listener_len(), 1);
        assert!(log.lock().unwrap().is_empty(), "registration never fires");

        // Non-matching peer subscriber: membership changes, verdict does not.
        let body = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
            1,
            0,
            Some("garage/door"),
        ));
        reg.dispatch_declare(&body, &HashMap::new());
        assert!(
            log.lock().unwrap().is_empty(),
            "non-matching declare is silent"
        );

        // Matching peer subscriber (literal-literal byte-equal — no
        // wildcard feature dependency): false -> true fires once.
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(2, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(*log.lock().unwrap(), vec![true]);

        // Its undeclare: true -> false fires once more.
        let body = DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(2));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(*log.lock().unwrap(), vec![true, false]);

        // After undeclare-listener, further mutations are silent.
        assert!(reg.undeclare_matching_listener(id));
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(3, 0, Some("home/x")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(*log.lock().unwrap(), vec![true, false]);
    }

    /// R311y800 — the SUBSCRIBER-plane twin of
    /// `RemoteQueryableRegistry`'s `a_link_loss_drops_the_peers_declarations_
    /// and_flips_the_watch`, and it is new because that twin did not exist.
    ///
    /// R311y799 built `flush_declarations_on_link_loss` on BOTH planes and
    /// wrote "its two tests are registry-tier" — but both of those tests are
    /// on the QUERYABLE registry. This plane had none, and the gap was
    /// MEASURED rather than noticed: deleting the `reevaluate` call from this
    /// file's flush leaves all 527 tests of `cargo test -p wz-session-core
    /// --features session-matching,declare-subscriber,declare-queryable,
    /// query-queryable,codec-declare` GREEN. Only the e2e gate reds.
    ///
    /// The `matching=false` fire is the discriminator, not the emptied table:
    /// a flush that cleared the map without re-evaluating would leave every
    /// listener believing it still matched, which is the exact failure the
    /// surviving table produced.
    #[cfg(feature = "session-matching")]
    #[test]
    fn a_link_loss_drops_the_peers_subscribers_and_flips_the_watch() {
        use crate::declare::matching::BoxedMatchingSink;

        let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
        let log_cb = log.clone();
        let mut reg = RemoteSubscriberRegistry::new();
        reg.declare_matching_listener(
            "home/temp",
            BoxedMatchingSink::new(move |m| log_cb.lock().unwrap().push(m)),
        )
        .expect("a short key");

        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(1, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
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
    /// subscriber is holding must NOT be flipped by a remote link dying.
    /// Same fixture as above, one predicate apart — the pair is what proves
    /// the flush consults the local half rather than flipping everything.
    #[cfg(feature = "session-matching")]
    #[test]
    fn a_link_loss_does_not_flip_a_watch_a_local_subscriber_holds() {
        use crate::declare::matching::BoxedMatchingSink;

        let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
        let log_cb = log.clone();
        let mut reg = RemoteSubscriberRegistry::new();
        reg.declare_matching_listener_seeded(
            PublisherCriterion::any_locality("home/temp").expect("a short key"),
            /*local_matching=*/ true,
            BoxedMatchingSink::new(move |m| log_cb.lock().unwrap().push(m)),
        );
        assert_eq!(*log.lock().unwrap(), vec![true]);

        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(1, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(reg.flush_declarations_on_link_loss(&|_| true), 1);
        assert_eq!(
            *log.lock().unwrap(),
            vec![true],
            "the local subscriber still receives, so the link loss flips nothing"
        );
    }

    /// The observer's one local half reaches the subscriber table by its kind: the table asks it
    /// of its publishers' criteria alone, so a half that answers publishers holds a watch through
    /// a peer's undeclaration, and one that answers only queriers lets the watch fall.
    ///
    /// # Control
    ///
    /// A `dispatch_messages_of_kind` that handed the table the other kind reads no
    /// subscriber's undeclaration and reds `falls`.
    #[cfg(all(feature = "session-matching", feature = "storage-profile"))]
    #[test]
    fn the_one_local_half_is_asked_of_this_kinds_criteria() {
        use crate::declare::matching::BoxedMatchingSink;
        use crate::declare::remote::Criterion;

        let undeclared = [NetworkMessage::Declare(Box::new(
            declare_envelope_undecl_subscriber(undecl_subscriber(1)),
        ))];
        let watched = |local: crate::declare::remote::LocalMatch<'_>| -> Arc<Mutex<Vec<bool>>> {
            let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
            let log_cb = log.clone();
            let mut reg = RemoteSubscriberRegistry::new();
            reg.declare_matching_listener_seeded(
                PublisherCriterion::any_locality("home/temp").expect("a short key"),
                /*local_matching=*/ true,
                BoxedMatchingSink::new(move |m| log_cb.lock().unwrap().push(m)),
            );
            let body = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
                1,
                0,
                Some("home/temp"),
            ));
            reg.dispatch_declare(&body, &HashMap::new());
            reg.table.dispatch_messages_of_kind(
                crate::table_view::TableViewMut::new(reg.peer.kind_mut(), &reg.keys),
                &undeclared,
                &HashMap::new(),
                local,
            );
            log
        };
        assert_eq!(
            *watched(crate::declare::remote::LocalMatch::new(&|c| matches!(
                c,
                Criterion::Publisher(_)
            )))
            .lock()
            .unwrap(),
            vec![true],
            "holds"
        );
        assert_eq!(
            *watched(crate::declare::remote::LocalMatch::new(&|c| matches!(
                c,
                Criterion::Querier(_)
            )))
            .lock()
            .unwrap(),
            vec![true, false],
            "falls"
        );
    }

    #[test]
    fn multiple_decl_callbacks_fire_in_registration_order() {
        let mut reg = RemoteSubscriberRegistry::new();
        let order: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
        let order_a = order.clone();
        let order_b = order.clone();
        reg.on_subscriber_declared(move |_d| order_a.lock().unwrap().push(1))
            .expect("no quota is stated on this table");
        reg.on_subscriber_declared(move |_d| order_b.lock().unwrap().push(2))
            .expect("no quota is stated on this table");
        assert_eq!(reg.on_decl_len(), 2);

        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(3, 0, Some("a/b")));
        reg.dispatch_declare(&body, &HashMap::new());

        assert_eq!(*order.lock().unwrap(), vec![1, 2]);
    }

    #[test]
    fn nonlocal_keyexpr_arm_resolves_identically_to_local_arm() {
        let mut reg = RemoteSubscriberRegistry::new();
        let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_subscriber_declared(move |d| {
            captured_for_cb
                .lock()
                .unwrap()
                .push(d.keyexpr().to_string())
        })
        .expect("no quota is stated on this table");

        let body = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber_nonlocal(
            9,
            0,
            Some("zone/1"),
        ));
        reg.dispatch_declare(&body, &HashMap::new());

        let captured = captured.lock().unwrap();
        assert_eq!(*captured, vec!["zone/1".to_string()]);
    }

    #[test]
    fn other_declare_arms_are_silently_dropped_here() {
        let mut reg = RemoteSubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_for_cb = fired.clone();
        reg.on_subscriber_declared(move |_d| {
            fired_for_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        // A DeclFinal envelope must not fire the subscriber callback
        // — it lives in the SubscriberRegistry's path (DeclKexpr /
        // UndeclKexpr) or the future RemoteQueryableRegistry path
        // (DeclQueryable).
        let body = DeclareOwnedVariant::CodecZenohDeclFinal(
            wz_codecs::lent::DeclFinal::default()
                .try_into_owned_in::<crate::transport_profile::TransportStorage>()
                .expect("DeclFinal::default owns no borrowed data"),
        );
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "Subscriber callback must not fire on DeclFinal body"
        );
    }

    #[test]
    fn dispatch_messages_routes_only_declare_variants() {
        let mut reg = RemoteSubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_for_cb = counter.clone();
        reg.on_subscriber_declared(move |_d| {
            counter_for_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let messages =
            vec![
                NetworkMessage::Declare(Box::new(declare_envelope_decl_subscriber(
                    decl_subscriber(1, 0, Some("home/a")),
                ))),
                NetworkMessage::Declare(Box::new(declare_envelope_decl_subscriber(
                    decl_subscriber(2, 0, Some("home/b")),
                ))),
            ];
        reg.dispatch_messages(&messages, &HashMap::new());
        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn dispatch_messages_undecl_and_decl_route_independently() {
        let mut reg = RemoteSubscriberRegistry::new();
        let decl_count = Arc::new(AtomicUsize::new(0));
        let undecl_count = Arc::new(AtomicUsize::new(0));
        let d = decl_count.clone();
        let u = undecl_count.clone();
        reg.on_subscriber_declared(move |_d| {
            d.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");
        reg.on_subscriber_undeclared(move |_u| {
            u.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let messages =
            vec![
                NetworkMessage::Declare(Box::new(declare_envelope_decl_subscriber(
                    decl_subscriber(1, 0, Some("a")),
                ))),
                NetworkMessage::Declare(Box::new(declare_envelope_undecl_subscriber(
                    undecl_subscriber(1),
                ))),
                NetworkMessage::Declare(Box::new(declare_envelope_decl_subscriber(
                    decl_subscriber(2, 0, Some("b")),
                ))),
            ];
        reg.dispatch_messages(&messages, &HashMap::new());
        assert_eq!(decl_count.load(Ordering::SeqCst), 2);
        assert_eq!(undecl_count.load(Ordering::SeqCst), 1);
    }

    /// A sender may read an absent subscriber as no subscriber only after the peer has ended
    /// its first declarations, and only the `DeclareFinal` of the INITIAL interest does that:
    /// another interest's final answers some other question, and an unsolicited one ends
    /// nothing.
    #[cfg(feature = "declare-final")]
    #[test]
    fn only_the_initial_interests_final_ends_the_peers_first_declarations() {
        let mut reg = RemoteSubscriberRegistry::new();
        assert!(!reg.peer().initial_declarations_final());

        let others =
            vec![
                NetworkMessage::Declare(Box::new(fx::stamped(fx::answering(
                    fx::declare(fx::decl_final()),
                    7,
                )))),
                NetworkMessage::Declare(Box::new(fx::stamped(fx::declare(fx::decl_final())))),
                NetworkMessage::Declare(Box::new(declare_envelope_decl_subscriber(
                    decl_subscriber(1, 0, Some("a")),
                ))),
            ];
        reg.dispatch_messages(&others, &HashMap::new());
        assert!(
            !reg.peer().initial_declarations_final(),
            "a final of another interest, an unsolicited one and a declaration end nothing"
        );

        let initial = vec![NetworkMessage::Declare(Box::new(fx::stamped(
            fx::answering(
                fx::declare(fx::decl_final()),
                crate::extbound::INITIAL_INTEREST_ID,
            ),
        )))];
        reg.dispatch_messages(&initial, &HashMap::new());
        assert!(reg.peer().initial_declarations_final());

        // The peer's link was lost: it declares again from the start, and ends it again.
        reg.flush_declarations_on_link_loss(&|_| false);
        assert!(!reg.peer().initial_declarations_final());
    }

    /// A peer that has answered an Interest of the session's (a Declare naming an Interest other
    /// than the initial one) has its subscribers read by equality under `KeyRule::Aggregated`, and
    /// one that has only pushed what it holds, under the initial interest or none, by
    /// intersection; a lost link forgets which it was. The CONTROL is `KeyRule::Equals`, which
    /// reads the pushed wider key as no subscriber on the key throughout. Turned red by
    /// `KeyRule::for_peer` reading `Aggregated` as `Equals` for every peer, by a dispatch that
    /// does not hand the Declare's Interest to the peer (`RemoteDeclPeer::interest_named`), by one
    /// that takes the initial interest for an answer (`answers_an_interest`), or by a link loss
    /// that keeps it (`RemoteDeclPeer::final_forgotten`).
    #[cfg(all(feature = "declare-final", feature = "keyexpr-wildcard-double"))]
    #[test]
    fn a_peer_that_answers_no_interest_is_read_by_intersection_under_an_aggregated_rule() {
        use crate::declare::remote::KeyRule;
        let pushed =
            || {
                vec![
                    NetworkMessage::Declare(Box::new(fx::stamped(fx::declare(
                        fx::decl_subscriber(1, 0, Some("home/**")),
                    )))),
                    NetworkMessage::Declare(Box::new(fx::stamped(fx::answering(
                        fx::declare(fx::decl_final()),
                        crate::extbound::INITIAL_INTEREST_ID,
                    )))),
                ]
            };
        let mut reg = RemoteSubscriberRegistry::new();
        reg.dispatch_messages(&pushed(), &HashMap::new());
        assert!(
            !reg.peer().has_by("home/temp", KeyRule::Equals),
            "CONTROL: the wider key is no subscriber on the key itself"
        );
        assert!(
            reg.peer().has_by("home/temp", KeyRule::Aggregated),
            "a peer that only pushed is read by intersection"
        );

        let answer = vec![NetworkMessage::Declare(Box::new(fx::stamped(
            fx::answering(fx::declare(fx::decl_final()), 7),
        )))];
        reg.dispatch_messages(&answer, &HashMap::new());
        assert!(
            !reg.peer().has_by("home/temp", KeyRule::Aggregated),
            "once it answered an Interest, by equality"
        );
        assert!(
            reg.peer().has_by("home/**", KeyRule::Aggregated),
            "which its own key meets"
        );

        assert_eq!(reg.flush_declarations_on_link_loss(&|_| false), 1);
        reg.dispatch_messages(&pushed(), &HashMap::new());
        assert!(
            reg.peer().has_by("home/temp", KeyRule::Aggregated),
            "a lost link forgets the answer, and the peer reached again only pushed"
        );
    }

    /// The forms a dispatch that tells each record's kind takes end the peer's first declarations
    /// as the registry's do: the initial interest's final moves the counter a write filter keeps
    /// its answer by, a repeat of it moves nothing, and the link's loss clears it.
    #[cfg(all(
        feature = "declare-final",
        not(feature = "bounded-heapless"),
        target_has_atomic = "64"
    ))]
    #[test]
    fn the_kind_forms_end_the_first_declarations_once_and_a_link_loss_clears_it() {
        use core::sync::atomic::Ordering::Acquire;
        let mut reg = RemoteSubscriberRegistry::new();
        let counter = reg.peer().epoch();
        let initial = vec![NetworkMessage::Declare(Box::new(fx::stamped(
            fx::answering(
                fx::declare(fx::decl_final()),
                crate::extbound::INITIAL_INTEREST_ID,
            ),
        )))];
        let start = counter.load(Acquire);

        reg.table.dispatch_messages_of_kind(
            crate::table_view::TableViewMut::new(reg.peer.kind_mut(), &reg.keys),
            &initial,
            &HashMap::new(),
            crate::declare::remote::LocalMatch::new(&|_| false),
        );
        assert!(reg.peer().initial_declarations_final());
        let ended = counter.load(Acquire);
        assert!(ended > start, "the final moves the counter");

        reg.table.dispatch_messages_of_kind(
            crate::table_view::TableViewMut::new(reg.peer.kind_mut(), &reg.keys),
            &initial,
            &HashMap::new(),
            crate::declare::remote::LocalMatch::new(&|_| false),
        );
        assert_eq!(counter.load(Acquire), ended, "a repeat of it moves nothing");

        reg.table.flush_declarations_on_link_loss_of_kind(
            crate::table_view::TableViewMut::new(reg.peer.kind_mut(), &reg.keys),
            crate::declare::remote::LocalMatch::new(&|_| false),
        );
        assert!(
            !reg.peer().initial_declarations_final(),
            "the link's loss clears it"
        );
    }

    // ── R290 declared / has_matching membership surface ──

    #[test]
    fn subscriber_declared_count_starts_at_zero_and_tracks_decl_undecl_lifecycle() {
        let mut reg = RemoteSubscriberRegistry::new();
        assert_eq!(reg.declared_count(), 0);

        let decl1 = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
            10,
            0,
            Some("home/temp"),
        ));
        reg.dispatch_declare(&decl1, &HashMap::new());
        assert_eq!(reg.declared_count(), 1);

        let decl2 = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
            11,
            0,
            Some("home/door"),
        ));
        reg.dispatch_declare(&decl2, &HashMap::new());
        assert_eq!(reg.declared_count(), 2);

        let undecl1 = DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(10));
        reg.dispatch_declare(&undecl1, &HashMap::new());
        assert_eq!(reg.declared_count(), 1);
        let remaining: Vec<(u64, &str)> = reg.iter_declared().collect();
        assert_eq!(remaining, vec![(11, "home/door")]);

        let undecl2 = DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(11));
        reg.dispatch_declare(&undecl2, &HashMap::new());
        assert_eq!(reg.declared_count(), 0);
    }

    /// The counter a reader without the lock keeps its answers by moves after EVERY change
    /// to what the peer has declared (a declaration, a replacement under the same id, an
    /// undeclaration, the whole table forgotten) and stands still when nothing changed: an
    /// undeclaration of an id the table does not hold changes nothing and does not move it, and
    /// reading does not.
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
        let mut reg = RemoteSubscriberRegistry::new();
        let counter = reg.peer().epoch();
        let at = |c: &crate::declare::DeclEpoch| c.load(Acquire);
        let start = at(&counter);

        let _ = reg.has_matching("home/temp");
        let _ = reg.declared_count();
        assert_eq!(at(&counter), start, "reading moves nothing");

        let declare = |id, key: &str| {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(id, 0, Some(key)))
        };
        reg.dispatch_declare(&declare(1, "home/temp"), &HashMap::new());
        let after_declare = at(&counter);
        assert!(after_declare > start, "a declaration moves it");

        reg.dispatch_declare(&declare(1, "home/door"), &HashMap::new());
        let after_replace = at(&counter);
        assert!(
            after_replace > after_declare,
            "a replacement under the same id moves it"
        );

        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(1)),
            &HashMap::new(),
        );
        let after_undeclare = at(&counter);
        assert!(after_undeclare > after_replace, "an undeclaration moves it");

        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(1)),
            &HashMap::new(),
        );
        assert_eq!(
            at(&counter),
            after_undeclare,
            "an undeclaration of an id not held moves nothing"
        );

        reg.dispatch_declare(&declare(2, "home/a"), &HashMap::new());
        let before_forget = at(&counter);
        // `forget` is the peer's own (a link loss).
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let subscribers: &mut RemoteSubscribers = peer.kind_mut();
        let other = subscribers.epoch();
        assert_eq!(other.load(Acquire), 0, "a new peer starts at zero");
        assert_eq!(subscribers.forget(&keys,), 0);
        assert!(other.load(Acquire) > 0, "forgetting the table moves it");
        assert_eq!(
            at(&counter),
            before_forget,
            "and a peer's counter is its own"
        );
    }

    #[test]
    fn subscriber_has_matching_false_on_empty_registry() {
        let reg = RemoteSubscriberRegistry::new();
        assert!(!reg.has_matching("home/temp"));
        assert!(!reg.has_matching("anything"));
    }

    #[test]
    fn subscriber_has_matching_true_on_literal_keyexpr_equality() {
        let mut reg = RemoteSubscriberRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(7, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert!(reg.has_matching("home/temp"));
        assert!(!reg.has_matching("home/door"));
    }

    /// A subscriber on a wider key meets a publisher's key and lies on another: it is no
    /// subscriber on the key itself (`has_by` under `KeyRule::Equals`), which one on the key
    /// exactly is. The CONTROL is the intersection, which the wider key answers. Turned red by an
    /// `Equals` arm of `reach_of` that reads the keys as `has_matching` does.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_subscriber_on_a_wider_key_is_no_subscriber_on_the_key_itself() {
        use crate::declare::remote::KeyRule;
        let mut reg = RemoteSubscriberRegistry::new();
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(8, 0, Some("home/**"))),
            &HashMap::new(),
        );
        assert!(
            reg.has_matching("home/temp"),
            "CONTROL: the wider key meets it"
        );
        assert!(
            !reg.peer().has_by("home/temp", KeyRule::Equals),
            "and lies on another"
        );
        assert!(
            reg.peer().has_by("home/**", KeyRule::Equals),
            "it lies on its own"
        );
        reg.dispatch_declare(
            &DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
                9,
                0,
                Some("home/temp"),
            )),
            &HashMap::new(),
        );
        assert!(
            reg.peer().has_by("home/temp", KeyRule::Equals),
            "one on the key exactly"
        );
    }

    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn subscriber_has_matching_true_when_peer_pattern_covers_publish_literal() {
        let mut reg = RemoteSubscriberRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(8, 0, Some("home/**")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert!(reg.has_matching("home/temp"));
        assert!(reg.has_matching("home/door/inner"));
        assert!(!reg.has_matching("other/x"));
    }

    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn subscriber_has_matching_false_on_a_malformed_published_key() {
        // The LOCAL delivery membership check (zenoh compute_data_route parity):
        // a `home/**` subscriber must NOT match a malformed published key (an
        // empty `/`-delimited chunk). This is the local-delivery twin of the
        // mesh-forward drop — both route through the matcher's refusal of
        // a text with an empty chunk, so a stray `home/temp/` /
        // `home//temp` / `/home/temp` / `""` reaches no subscriber on any path.
        let mut reg = RemoteSubscriberRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(13, 0, Some("home/**")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert!(reg.has_matching("home/temp"), "well-formed key matches");
        for malformed in ["home/temp/", "home//temp", "/home/temp", ""] {
            assert!(
                !reg.has_matching(malformed),
                "`home/**` must not match malformed `{malformed}`"
            );
        }
    }

    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn subscriber_has_matching_true_when_publish_pattern_covers_peer_literal() {
        let mut reg = RemoteSubscriberRegistry::new();
        let body =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(9, 0, Some("home/temp")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert!(reg.has_matching("home/**"));
        assert!(reg.has_matching("**"));
        assert!(!reg.has_matching("other/**"));
    }

    #[test]
    fn subscriber_has_matching_false_after_undeclare() {
        let mut reg = RemoteSubscriberRegistry::new();
        let decl = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
            12,
            0,
            Some("home/temp"),
        ));
        reg.dispatch_declare(&decl, &HashMap::new());
        assert!(reg.has_matching("home/temp"));
        let undecl = DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(12));
        reg.dispatch_declare(&undecl, &HashMap::new());
        assert!(!reg.has_matching("home/temp"));
    }

    // ── R293 — honest two-pattern overlap (Pub-side mirror) ──

    #[cfg(feature = "keyexpr-wildcard-single")]
    #[test]
    fn subscriber_has_matching_true_when_two_patterns_share_literal_via_mid_star() {
        // Pub-side mirror of the Q-side test
        // `queryable_has_matching_true_when_two_patterns_share_literal_via_mid_star`.
        // `home/*/temp` peer subscriber + `*/sensor/temp` publish
        // keyexpr share `home/sensor/temp` — pre-R293 the matcher
        // missed this; R293 honest intersection fires.
        let mut reg = RemoteSubscriberRegistry::new();
        let d = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
            30,
            0,
            Some("home/*/temp"),
        ));
        reg.dispatch_declare(&d, &HashMap::new());
        assert!(reg.has_matching("*/sensor/temp"));
        assert!(reg.has_matching("*/*/temp"));
    }

    #[test]
    fn subscriber_has_matching_false_when_two_patterns_have_disjoint_anchors() {
        // Pub-side mirror of the Q-side disjoint-anchor negative test.
        let mut reg = RemoteSubscriberRegistry::new();
        let d = DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(
            31,
            0,
            Some("home/**/temp"),
        ));
        reg.dispatch_declare(&d, &HashMap::new());
        assert!(!reg.has_matching("kitchen/**/temp"));
    }

    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn subscriber_has_matching_true_when_double_star_intersects_either_direction() {
        // Pub-side mirror — `home/** ∩ **/temp` shares `home/temp`
        // and any `home/<x>.../temp`. Backtracking on both sides.
        let mut reg = RemoteSubscriberRegistry::new();
        let d =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(32, 0, Some("home/**")));
        reg.dispatch_declare(&d, &HashMap::new());
        assert!(reg.has_matching("**/temp"));
        assert!(reg.has_matching("**"));
    }
}
