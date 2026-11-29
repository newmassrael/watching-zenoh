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

// R311gb (Track 2) — String / Vec back the `alloc` wire side
// (the dispatch params); the peer `declared` membership table is a
// `DeclaredKeys` (S9a): the map it always was on the growable backing and a
// bounded table on the fixed one. The no-alloc control plane stores observers in a
// `BoundedVec` and fires through the borrowed `DeclView` seam.
#[cfg(feature = "storage-profile")]
use crate::bounded::EpochCounter;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::bounded::KeyUnkept;
use crate::bounded::{Profile, Static, Storage};
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::id_map::key_text_within;
#[cfg(feature = "storage-profile")]
use crate::id_map::{DeclaredKeys, FixedIdMap, IdMap, IdRead, KeyText, PeerIds};
#[cfg(feature = "storage-profile")]
use crate::row_pool::PeerSlot;

#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::transport_profile::owned::DeclareOwnedVariant;
#[cfg(all(
    feature = "codec-declare",
    feature = "storage-profile",
    feature = "rx-lent-control"
))]
use wz_codecs::lent::DeclareVariant;

// The shared [`DeclObserverPair`] holds the bounded observer lists +
// install/fire SSOT; `DeclSink` / `UndeclSink` (bounds) + `DeclView`
// (no-heap fire currency) are unconditional; the `BorrowedDecl` builder +
// `Boxed*` adapters + the wire-codec / envelope imports carry the
// narrower gates.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::decl_sink::BorrowedDecl;
#[cfg(feature = "alloc")]
use crate::decl_sink::{BoxedDeclSink, BoxedUndeclSink};
use crate::decl_sink::{DeclObserverPair, DeclSink, DeclView, UndeclSink};
#[cfg(feature = "storage-profile")]
use crate::declare::declared_intersects;
#[cfg(all(feature = "session-matching", feature = "alloc"))]
use crate::declare::matching::{BoxedMatchingSink, MatchingWatchList};
use crate::declare::{DefaultMatchingReport, MatchingReport};
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::driver_loop::DriverLoopOutcome;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::driver_loop::IterationEvent;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::network_message::NetworkMessage;
use crate::registry_error::RegisterError;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::wireexpr_resolve::resolve_wireexpr_into;
#[cfg(all(
    feature = "codec-declare",
    feature = "storage-profile",
    feature = "rx-lent-control"
))]
use crate::wireexpr_resolve::resolve_wireexpr_view;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::wireexpr_resolve::{KeyexprBuf, MappingSpaces};

/// R311y797 — everything a publisher's matching verdict depends on, as
/// one value: the keyexpr it publishes on and the locality it is willing
/// to reach. The watch key of the subscriber-side
/// `MatchingWatchList` (a code span, not a link: that type lives behind
/// `session-matching` and this one does not) and the argument of
/// [`RemoteSubscriberRegistry::has_matching_for`]; the pub-side sibling of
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
        })
    }

    /// This criterion with [`Self::local_any_origin`] set as `any_origin` says.
    #[cfg(feature = "shared-application-half")]
    pub fn with_local_any_origin(mut self, any_origin: bool) -> Self {
        self.local_any_origin = any_origin;
        self
    }

    /// The local half of the verdict: whether the publisher admits a local destination and one
    /// of the session's own subscriptions in `tables` intersects its key, counted by the rule
    /// the criterion names. Every re-evaluation reads it, so the seed, the declarations of the
    /// session and those of its peers judge alike.
    #[inline]
    pub fn matches_local<T: crate::pubsub::LocalSubscribers>(&self, tables: &T) -> bool {
        if !self.locality.allows_local() {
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

/// R311y797 — the REMOTE half of a publisher's verdict: does any
/// currently-declared peer subscriber intersect `criterion.keyexpr`, AND
/// does the publisher admit a remote destination at all? A free fn for
/// the same reason [`declared_intersects`] is one — the watch-list sweep
/// consults the membership table while the watch list itself is mutably
/// borrowed.
#[cfg(feature = "alloc")]
fn declared_reaches<'a, M, K>(declared: &M, criterion: &PublisherCriterion) -> bool
where
    M: IdRead<'a, K>,
    K: AsRef<str> + 'a,
{
    criterion.locality.allows_remote() && declared_intersects(declared, &criterion.keyexpr)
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
/// lists, the matching watches) and one peer's [`RemoteSubscriberPeer`] (what that
/// peer has declared) together, the shape every AP session has always had. A
/// process that serves several sessions holds the table once and one peer side
/// per session, since the ids a peer declares are scoped to its own session.
pub struct RemoteSubscriberRegistry<D: DeclSink, U: UndeclSink, P: Storage = Profile> {
    table: RemoteSubscriberTable<D, U, P>,
    peer: RemoteSubscriberPeer<P>,
}

/// The application's half of [`RemoteSubscriberRegistry`]: the observer lists and
/// the matching watches. Nothing a peer writes is here.
pub struct RemoteSubscriberTable<
    D: DeclSink,
    U: UndeclSink,
    P: Storage = Profile,
    M: MatchingReport = DefaultMatchingReport,
> {
    /// R311gb (Track 2) — the shared 2-list observer machinery
    /// (`on_decl` + `on_undecl`, install + fire), composed from
    /// [`crate::decl_sink::DeclObserverPair`] so the fan-out logic lives
    /// once across the three `DeclSink` registries. `D = BoxedDeclSink` /
    /// `U = BoxedUndeclSink` on AP (heap closures), consumer-supplied
    /// closed `enum`s on MCU.
    observers: DeclObserverPair<D, U, P>,
    /// R311kh — matching-listener watches (pico `Z_FEATURE_MATCHING`):
    /// re-evaluated against the peer's `declared` table on every membership
    /// mutation, firing each watch's sink on a verdict flip. The
    /// listener form of the polling `has_matching` consult.
    ///
    /// A table that serves several peers keeps each watch's votes by peer
    /// ([`RemoteSubscriberPeer`]'s voter): a re-evaluation records the vote of
    /// the peer whose declaration just arrived, and the verdict is the union of
    /// the votes and the session's own entities. A build that shares no half
    /// (`shared-application-half` off) judges a watch by the peer re-evaluated
    /// last.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    matching_watches: MatchingWatchList<M, PublisherCriterion>,
    /// The sink type of a build with no matching listener, which keeps none.
    #[cfg(not(all(feature = "session-matching", feature = "alloc")))]
    matching_watches: core::marker::PhantomData<M>,
}

/// What ONE peer has declared as subscribers to this session: the table a peer
/// writes. See [`RemoteSubscriberRegistry`].
pub struct RemoteSubscriberPeer<P: Storage = Profile> {
    /// R290 — peer-declared subscribers tracked by `{id -> resolved
    /// keyexpr}`. Pub-side analogue of the `declared` map landed on
    /// [`crate::declare::queryable::RemoteQueryableRegistry`] in R288.
    /// Populated on every inbound `DeclSubscriber` whose keyexpr
    /// resolves through the peer's alias table, and entries removed on
    /// the matching `UndeclSubscriber`. Backbone for the publisher-
    /// side `get_matching_status` consult which iterates this map at
    /// query time to decide whether any currently-declared peer
    /// subscriber's keyexpr intersects the publisher's keyexpr.
    ///
    /// Same by-id rationale as the Q-side: by-id membership
    /// invariant, by-id Undecl removal, no ordering dependency on
    /// the rare full-iteration consult path.
    ///
    /// R311gb (Track 2) — wire-side membership state (populated by
    /// `dispatch_declare` consuming owned `Declare` records, read by
    /// `has_matching`); `alloc`-gated per the borrow boundary. The
    /// no-alloc control plane (observer lists + fan-out) does not depend
    /// on it.
    ///
    /// S9a — a [`DeclaredKeys`]: a `HashMap` on the growable backing and, on the
    /// fixed one, a table of [`crate::caps::MAX_REMOTE_DECLS`] rows whose full
    /// state refuses a NEW id, counts it, and announces nothing for it.
    #[cfg(feature = "storage-profile")]
    declared: DeclaredKeys<P>,
    /// The most declarations `declared` holds (`MAX_REMOTE_DECLS`): what the creator of the
    /// session's tables resolved ([`Self::limit_to`]), the build's value until it does. A
    /// growable table refuses nothing by its room, so this is what bounds it; where the build
    /// fixes the bound to the table's capacity it is held in no byte and the table refuses
    /// alone.
    #[cfg(feature = "storage-profile")]
    quota: crate::limits::MaxRemoteDeclsHeld,
    /// The longest keyexpr a row holds (`MAX_KEYEXPR_BYTES`): what the creator of the session's
    /// tables resolved ([`Self::limit_keys_to`]), the build's value until it does. A
    /// `DeclSubscriber` whose keyexpr is longer is refused and counted in `oversize`, as one a
    /// fixed row cannot hold is.
    #[cfg(feature = "storage-profile")]
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// `DeclSubscriber`s refused because their keyexpr is longer than the table's
    /// text (a [`DeclaredKeys`] row holds [`crate::caps::MAX_KEYEXPR_BYTES`] bytes
    /// on the fixed backing). Counted with the table's own refusals.
    #[cfg(feature = "storage-profile")]
    oversize: u32,
    /// `UndeclSubscriber`s that named an id the table does not hold ([`Self::unknown_undeclares`]).
    #[cfg(feature = "storage-profile")]
    unknown_undeclares: u32,
    /// Where the rows keep their keys ([`Storage::Keys`]): the session's key arena on the lent
    /// policy, handed over with the session's other tables ([`Self::keep_keys_in`]). A
    /// `DeclSubscriber` whose key finds no room there is dropped and counted with the table's
    /// refusals, as one the table has no room for is.
    #[cfg(feature = "storage-profile")]
    keys: P::Keys,
    /// Whether the peer has ended its initial declarations: it sent the `DeclareFinal` of
    /// the initial interest ([`crate::extbound::INITIAL_INTEREST_ID`]). Until then `declared`
    /// is what has ARRIVED, not what the peer holds, and a sender must not read an absent
    /// subscriber as no subscriber. Cleared with the table when the link is lost.
    #[cfg(feature = "storage-profile")]
    initial_final: bool,
    /// Moves after every change to `declared`: a shared counter on a policy that can
    /// share one ([`crate::declare::DeclEpoch`]), nothing on one that cannot.
    #[cfg(feature = "storage-profile")]
    epoch: P::Epoch,
    /// The declarations that name a keyexpr the peer had already declared under another id,
    /// `{id -> the id the application was told the keyexpr under}`. A peer says one entity
    /// twice when it announces a subscriber and then answers an interest for it (a member of a
    /// multicast group does both), and the application is told the entity once: what a peer
    /// has declared is a set of keyexprs, as upstream's hat holds one registration per face and
    /// resource (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn register_subscriber`). The
    /// rows stay in `declared`, so a withdrawal by either id and the matching watches read what
    /// they always read; only the events the observers hear are one per entity.
    #[cfg(feature = "alloc")]
    aliases: crate::id_map::DeclaredAliases<P>,
    /// The vote this peer's declarations give the matching watches of the application half it is
    /// dispatched with: a half several faces share counts each face's peer apart. A build that
    /// shares no half keeps none (`Self::voter`).
    #[cfg(all(feature = "shared-application-half", feature = "session-matching"))]
    voter: crate::declare::matching::MatchingVoter,
    /// Names the policy where no field above does (a build without the session
    /// machinery). Zero-sized.
    _policy: core::marker::PhantomData<P>,
}

impl<P: Storage> Default for RemoteSubscriberPeer<P> {
    fn default() -> Self {
        Self {
            #[cfg(feature = "storage-profile")]
            declared: DeclaredKeys::<P>::default(),
            #[cfg(feature = "storage-profile")]
            quota: crate::limits::MaxRemoteDeclsHeld::build_default(),
            #[cfg(feature = "storage-profile")]
            key_quota: crate::limits::MaxKeyexprBytesHeld::build_default(),
            #[cfg(feature = "storage-profile")]
            oversize: 0,
            #[cfg(feature = "storage-profile")]
            unknown_undeclares: 0,
            #[cfg(feature = "storage-profile")]
            keys: Default::default(),
            #[cfg(feature = "storage-profile")]
            initial_final: false,
            #[cfg(feature = "storage-profile")]
            epoch: <P::Epoch as Default>::default(),
            #[cfg(feature = "alloc")]
            aliases: crate::id_map::DeclaredAliases::default(),
            #[cfg(all(feature = "shared-application-half", feature = "session-matching"))]
            voter: crate::declare::matching::MatchingVoter::next(),
            _policy: core::marker::PhantomData,
        }
    }
}

impl<P: Storage> RemoteSubscriberPeer<P> {
    /// The vote this peer's declarations give a matching watch: its own where the build shares an
    /// application half among several faces, and the one voter every peer shares where it does not.
    #[cfg(feature = "session-matching")]
    fn voter(&self) -> crate::declare::matching::MatchingVoter {
        #[cfg(feature = "shared-application-half")]
        {
            self.voter
        }
        #[cfg(not(feature = "shared-application-half"))]
        {
            crate::declare::matching::MatchingVoter::SOLE
        }
    }
}

// SAFETY: of a policy whose peer's tables are empty at zero bytes (`ZeroTables`), at all zero bytes:
// the declared keys are its ids table and the repeated declarations its pooled sequence (both
// `ZeroEmpty`); the bounds are `Limited` (`ZeroEmpty`), bounds of nothing until the session states
// them; the key arena handle is its key handle of none; every count is zero, the initial final not
// yet seen is `false`, the epoch is its epoch of zero bytes and the matching voter is
// `MatchingVoter::SOLE`.
unsafe impl<P: crate::bounded::ZeroTables> crate::bounded::ZeroEmpty for RemoteSubscriberPeer<P> {}

#[cfg(feature = "storage-profile")]
impl<P: crate::bounded::LaidOut> RemoteSubscriberPeer<P> {
    /// Where a table at `at` keeps its handle to the key arena: the key line of a description
    /// ([`place_region`](crate::key_arena::place_region)) that hands it the arena.
    pub const fn key_line(at: usize) -> usize {
        at.wrapping_add(core::mem::offset_of!(Self, keys))
    }
}

impl RemoteSubscriberPeer<Static> {
    /// A peer of the static policy that has declared nothing. `const`, so a session
    /// slot that holds one can be a `static`.
    pub const fn new_static() -> Self {
        Self {
            #[cfg(feature = "storage-profile")]
            declared: FixedIdMap::new(),
            #[cfg(feature = "storage-profile")]
            quota: crate::limits::MaxRemoteDeclsHeld::build_default(),
            #[cfg(feature = "storage-profile")]
            key_quota: crate::limits::MaxKeyexprBytesHeld::build_default(),
            #[cfg(feature = "storage-profile")]
            oversize: 0,
            #[cfg(feature = "storage-profile")]
            unknown_undeclares: 0,
            #[cfg(feature = "storage-profile")]
            keys: crate::bounded::InlineKeys,
            #[cfg(feature = "storage-profile")]
            initial_final: false,
            #[cfg(feature = "storage-profile")]
            epoch: (),
            #[cfg(feature = "alloc")]
            aliases: crate::id_map::DeclaredAliases::new_static(),
            #[cfg(all(feature = "shared-application-half", feature = "session-matching"))]
            voter: crate::declare::matching::MatchingVoter::SOLE,
            _policy: core::marker::PhantomData,
        }
    }
}

impl RemoteSubscriberPeer<Profile> {
    /// A peer of this build's storage profile that has declared nothing. `const` where
    /// the profile is the static policy, so a session slot that holds one can be a
    /// `static`.
    #[cfg(any(not(feature = "alloc"), feature = "bounded-heapless"))]
    pub const fn new() -> Self {
        Self::new_static()
    }

    /// A peer of this build's storage profile that has declared nothing.
    #[cfg(all(feature = "alloc", not(feature = "bounded-heapless")))]
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(all(feature = "storage-profile", feature = "peer-row-pools"))]
impl RemoteSubscriberPeer<crate::bounded::Lent> {
    /// Keep the subscribers the peer declares from here on in rows of `rows`, the session's: a pool
    /// the faces share, or a span of this table's own. What the table held elsewhere is forgotten
    /// first.
    pub fn keep_rows_in(
        &mut self,
        rows: crate::row_pool::RowSpace<crate::row_pool::Keyed<crate::key_arena::KeyRef>>,
    ) {
        self.declared.attach(&rows);
    }

    /// Keep the repeats of the subscribers the peer declares from here on in rows of `repeats`, the
    /// session's: a pool the faces share, or a span of this table's own.
    #[cfg(feature = "alloc")]
    pub fn keep_repeat_rows_in(
        &mut self,
        repeats: crate::row_pool::RowSpace<crate::row_pool::Seq<(u64, u64)>>,
    ) {
        self.aliases.attach(&repeats);
    }
}

#[cfg(all(
    feature = "storage-profile",
    feature = "alloc",
    target_has_atomic = "64"
))]
impl RemoteSubscriberPeer<crate::bounded::Heap> {
    /// The counter that moves after every change to what this peer has declared, to be
    /// read without this table's lock; see [`crate::declare::DeclEpoch`].
    pub fn epoch(&self) -> crate::declare::DeclEpoch {
        self.epoch.clone()
    }
}

impl<P: Storage> RemoteSubscriberPeer<P> {
    /// Whether the peer has ended its initial declarations, which is what makes an absent
    /// subscriber mean no subscriber: before it, a declaration may simply not have arrived.
    #[cfg(feature = "storage-profile")]
    pub fn initial_declarations_final(&self) -> bool {
        self.initial_final
    }

    /// A `DeclareFinal` of interest `interest_id` arrived, in either form a frame's records
    /// take: only the initial interest's ends the peer's first burst of declarations, another
    /// interest's final being some other plane's answer. The counter moves, because an answer
    /// kept against it (a write filter's) changes with this.
    #[cfg(all(
        feature = "codec-declare",
        any(
            feature = "alloc",
            all(feature = "storage-profile", feature = "rx-lent-control")
        )
    ))]
    fn final_arrived(&mut self, interest_id: Option<u64>) {
        if interest_id == Some(crate::extbound::INITIAL_INTEREST_ID) && !self.initial_final {
            self.initial_final = true;
            self.changed();
        }
    }

    /// Move the counter: what a change to `declared` ends with.
    #[cfg(feature = "storage-profile")]
    #[inline]
    fn changed(&self) {
        self.epoch.moved();
    }

    /// R290 — count of currently-declared peer subscribers (those
    /// whose inbound `DeclSubscriber` has been dispatched and whose
    /// `UndeclSubscriber` has not). Pub-side mirror of the Q-side
    /// `declared_count`.
    #[cfg(feature = "storage-profile")]
    pub fn declared_count(&self) -> usize {
        Self::declared_ref(&self.declared, &self.keys).count()
    }

    /// R290 — iterate over currently-declared peer subscribers as
    /// `(id, resolved_keyexpr)` pairs. Pub-side mirror of the Q-side
    /// `iter_declared`. Ordering is unspecified.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared(&self) -> impl Iterator<Item = (u64, &str)> + '_ {
        Self::declared_ref(&self.declared, &self.keys)
            .into_entries()
            .map(|(id, ke)| (id, ke.as_ref()))
    }

    /// [`Self::iter_declared`] with the key of the session's key arena each key is the whole text
    /// of, when its row keeps it there ([`crate::bounded::KeyBacking::held`]): what a holder that
    /// reads the key past the call holds a count of rather than copy it.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared_held(
        &self,
    ) -> impl Iterator<Item = (u64, &str, Option<&crate::key_arena::KeyRef>)> + '_ {
        Self::declared_ref(&self.declared, &self.keys)
            .into_entries()
            .map(|(id, ke)| (id, ke.as_ref(), crate::bounded::KeyBacking::held(ke)))
    }

    /// Hold the peer's table to the `MAX_REMOTE_DECLS` the creator of the session's tables
    /// resolved: a `DeclSubscriber` for a NEW id that would leave more declarations than
    /// `quota` admits is refused and counted as a full table refuses it ([`Self::refusals`]),
    /// and the declarations already held are kept, as a lowered soft limit keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.quota = quota;
    }

    /// Hold the peer's table to the `MAX_KEYEXPR_BYTES` the creator of the session's tables
    /// resolved: a `DeclSubscriber` whose keyexpr is longer than `quota` admits is refused and
    /// counted ([`Self::refusals`]), as one longer than a fixed row holds is, and the
    /// declarations already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.key_quota = quota;
    }

    /// The quota the peer's declared keyexprs are held to (`MAX_KEYEXPR_BYTES`): what the
    /// creator of the session's tables stated ([`Self::limit_keys_to`]), the build's value until
    /// it did.
    #[cfg(feature = "storage-profile")]
    pub fn key_quota(&self) -> crate::limits::MaxKeyexprBytesHeld {
        self.key_quota
    }

    /// Keep the keys of the rows the peer declares from here on in `keys`: the session's key
    /// arena, on the lent policy. Rows lent from the space the keys before name are given back
    /// first, through them, as no other keys reach them; rows a table keeps itself are kept.
    #[cfg(feature = "storage-profile")]
    pub fn keep_keys_in(&mut self, keys: P::Keys) {
        self.release();
        self.keys = keys;
    }

    /// The quota the peer's table is held to (`MAX_REMOTE_DECLS`): what the creator of the
    /// session's tables stated ([`Self::limit_to`]), the build's value until it did.
    #[cfg(feature = "storage-profile")]
    pub fn quota(&self) -> crate::limits::MaxRemoteDeclsHeld {
        self.quota
    }

    /// How many `DeclSubscriber` this peer's table refused: for a NEW id because
    /// it was full ([`crate::caps::MAX_REMOTE_DECLS`]) or held the quota its creator
    /// stated ([`Self::limit_to`]), or for a keyexpr longer than a row's text. Zero on
    /// the growable backing while no quota is stated, as its room refuses nothing.
    #[cfg(feature = "storage-profile")]
    pub fn refusals(&self) -> u32 {
        Self::declared_ref(&self.declared, &self.keys)
            .refusals()
            .saturating_add(self.oversize)
    }

    /// How many `UndeclSubscriber` named an id this peer's table does not hold: one the peer
    /// never declared, one it already withdrew, or one the table refused when it was declared.
    /// Each changed nothing and was told to no observer, as upstream drops it
    /// (`zenoh/src/api/session.rs` @ `Undeclare Subscriber for unknown id`; `vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_undeclares(`). Kept when the table is forgotten.
    #[cfg(feature = "storage-profile")]
    pub fn unknown_undeclares(&self) -> u32 {
        self.unknown_undeclares
    }

    /// Backbone for `Publisher::get_matching_status` (R290 surfaced
    /// the API; R293 lifted the underlying matcher to honest
    /// wildcard-vs-wildcard intersection). Pub-side mirror of the
    /// Q-side `has_matching`; returns `true` iff at least one
    /// currently-declared peer subscriber's keyexpr intersects
    /// `publish_keyexpr` under
    /// [`crate::keyexpr_match::keyexpr_intersects`] — i.e.
    /// there exists at least one literal `/`-separated keyexpr that
    /// both sides match. The Q-side has_matching doc-comment carries
    /// the per-case textbook expansion (literal-literal byte-equal,
    /// one-side wildcard, two-side wildcard overlap); the semantic
    /// is symmetric across Pub-side and Q-side because the matcher
    /// itself is symmetric.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching(&self, publish_keyexpr: &str) -> bool {
        declared_intersects(
            &Self::declared_ref(&self.declared, &self.keys),
            publish_keyexpr,
        )
    }

    /// R311y797 — the criterion-aware consult: the REMOTE half of a
    /// publisher's matching verdict, gated by that publisher's own
    /// locality. [`Self::has_matching`] is the locality-blind membership
    /// question and stays exactly that for its other callers.
    #[cfg(feature = "alloc")]
    pub fn has_matching_for(&self, criterion: &PublisherCriterion) -> bool {
        declared_reaches(&Self::declared_ref(&self.declared, &self.keys), criterion)
    }

    /// [`Self::has_matching_for`] over the publisher's own two knobs, the keyexpr borrowed: a
    /// poll asks it with no criterion made, so no keyexpr is copied and none is refused.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching_at(&self, keyexpr: &str, locality: crate::locality::Locality) -> bool {
        locality.allows_remote()
            && declared_intersects(&Self::declared_ref(&self.declared, &self.keys), keyexpr)
    }

    /// Drop everything the peer declared, in place; the refusal count is kept.
    /// Returns how many declarations were dropped.
    #[cfg(feature = "storage-profile")]
    pub fn forget(&mut self) -> usize {
        let dropped = {
            let mut declared = Self::declared_mut(&mut self.declared, &self.keys);
            let dropped = declared.count();
            declared.reset();
            dropped
        };
        #[cfg(feature = "alloc")]
        Self::aliases_mut(&mut self.aliases, &self.keys).clear();
        // A reconnected peer declares again from the start and ends it again.
        self.initial_final = false;
        self.changed();
        dropped
    }

    /// The id the application was told `key` under, when the peer already holds `key`, under
    /// `id` itself (a declaration repeated, as an answer repeats an announcement that used the
    /// subscriber's own id) or under another id: a declaration of it adds nothing the
    /// application has not heard.
    #[cfg(all(
        feature = "storage-profile",
        feature = "alloc",
        feature = "codec-declare"
    ))]
    fn told_as(&self, key: &str) -> Option<u64> {
        Self::declared_ref(&self.declared, &self.keys)
            .into_entries()
            .find(|(_, held)| held.as_ref() == key)
            .map(|(other, _)| {
                Self::aliases_ref(&self.aliases, &self.keys)
                    .told_as(other)
                    .unwrap_or(other)
            })
    }
}

/// The peer's tables lent the space its keys name for each: the one place a view of each is made.
/// A table and the keys are borrowed apart, so the peer's other fields stay usable beside a view.
#[cfg(feature = "storage-profile")]
impl<P: Storage> RemoteSubscriberPeer<P> {
    /// The declarations lent their space, to bind and unbind.
    fn declared_mut<'a>(
        declared: &'a mut DeclaredKeys<P>,
        keys: &'a P::Keys,
    ) -> <DeclaredKeys<P> as PeerIds<KeyText<P>, P::Keys>>::Mut<'a> {
        // SAFETY: the peer attaches each of its tables only to the space its keys name for that
        // table's slot (`keep_rows_in`, `keep_repeat_rows_in`), and `keep_keys_in` gives every row
        // back through the old keys before it changes them, so the keys lend each table the space
        // it was attached to.
        unsafe { PeerIds::lend(declared, keys, PeerSlot::Subscribers) }
    }

    /// The declarations lent their space, to read.
    fn declared_ref<'a>(
        declared: &'a DeclaredKeys<P>,
        keys: &'a P::Keys,
    ) -> <DeclaredKeys<P> as PeerIds<KeyText<P>, P::Keys>>::Ref<'a> {
        // SAFETY: as `declared_mut`'s.
        unsafe { PeerIds::lend_ref(declared, keys, PeerSlot::Subscribers) }
    }

    /// The repeats lent their space, to record and forget.
    #[cfg(feature = "alloc")]
    fn aliases_mut<'a>(
        aliases: &'a mut crate::id_map::DeclaredAliases<P>,
        keys: &'a P::Keys,
    ) -> crate::id_map::LentAliases<'a, P> {
        // SAFETY: as `declared_mut`'s.
        unsafe { aliases.lend(keys, PeerSlot::SubRepeats) }
    }

    /// The repeats lent their space, to read.
    #[cfg(all(
        feature = "storage-profile",
        feature = "alloc",
        feature = "codec-declare"
    ))]
    fn aliases_ref<'a>(
        aliases: &'a crate::id_map::DeclaredAliases<P>,
        keys: &'a P::Keys,
    ) -> crate::id_map::LentAliasesRef<'a, P> {
        // SAFETY: as `declared_mut`'s.
        unsafe { aliases.lend_ref(keys, PeerSlot::SubRepeats) }
    }

    /// Give every lent row back through the keys that name its space; rows a table keeps itself
    /// are kept.
    fn release(&mut self) {
        // SAFETY: as `declared_mut`'s.
        unsafe {
            PeerIds::release(&mut self.declared, &self.keys, PeerSlot::Subscribers);
        }
        // SAFETY: as `declared_mut`'s.
        #[cfg(feature = "alloc")]
        unsafe {
            self.aliases.release(&self.keys, PeerSlot::SubRepeats);
        }
    }
}

/// The rows of a lent table lie in the session's space, which the table cannot reach without the
/// peer's keys: they are given back here, through them, as the table itself gives nothing back.
#[cfg(feature = "storage-profile")]
impl<P: Storage> Drop for RemoteSubscriberPeer<P> {
    fn drop(&mut self) {
        self.release();
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> Default for RemoteSubscriberRegistry<D, U, P> {
    fn default() -> Self {
        Self {
            table: RemoteSubscriberTable::default(),
            peer: RemoteSubscriberPeer::default(),
        }
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> Default
    for RemoteSubscriberTable<D, U, P, M>
{
    fn default() -> Self {
        Self {
            observers: DeclObserverPair::default(),
            #[cfg(all(feature = "session-matching", feature = "alloc"))]
            matching_watches: MatchingWatchList::new(),
            #[cfg(not(all(feature = "session-matching", feature = "alloc")))]
            matching_watches: core::marker::PhantomData,
        }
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
    /// AP callers use the inferring [`new`](RemoteSubscriberRegistry::new)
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
    pub fn peer(&self) -> &RemoteSubscriberPeer<P> {
        &self.peer
    }

    /// The two halves apart: the application's `RemoteSubscriberTable<D, U, P>` and the peer's `RemoteSubscriberPeer<P>`, for a caller
    /// that hands the second to a method of the first, as a session whose application half is
    /// shared with other faces must.
    pub fn split_mut(
        &mut self,
    ) -> (
        &mut RemoteSubscriberTable<D, U, P>,
        &mut RemoteSubscriberPeer<P>,
    ) {
        (&mut self.table, &mut self.peer)
    }

    /// The two halves apart, to read ([`Self::split_mut`]).
    pub fn split(&self) -> (&RemoteSubscriberTable<D, U, P>, &RemoteSubscriberPeer<P>) {
        (&self.table, &self.peer)
    }

    /// [`RemoteSubscriberPeer::limit_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.peer.limit_to(quota);
    }

    /// [`RemoteSubscriberPeer::limit_keys_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.peer.limit_keys_to(quota);
    }

    /// R290 — count of currently-declared peer subscribers; see
    /// [`RemoteSubscriberPeer::declared_count`].
    #[cfg(feature = "storage-profile")]
    pub fn declared_count(&self) -> usize {
        self.peer.declared_count()
    }

    /// R290 — iterate over currently-declared peer subscribers; see
    /// [`RemoteSubscriberPeer::iter_declared`].
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared(&self) -> impl Iterator<Item = (u64, &str)> + '_ {
        self.peer.iter_declared()
    }

    /// Backbone for `Publisher::get_matching_status`; see
    /// [`RemoteSubscriberPeer::has_matching`].
    #[cfg(feature = "storage-profile")]
    pub fn has_matching(&self, publish_keyexpr: &str) -> bool {
        self.peer.has_matching(publish_keyexpr)
    }

    /// R311y797 — the criterion-aware consult; see
    /// [`RemoteSubscriberPeer::has_matching_for`].
    #[cfg(feature = "alloc")]
    pub fn has_matching_for(&self, criterion: &PublisherCriterion) -> bool {
        self.peer.has_matching_for(criterion)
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
        self.table
            .declare_matching_listener(&self.peer, keyexpr, sink)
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
        self.table
            .declare_matching_listener_seeded(&self.peer, criterion, local_matching, sink)
    }

    /// R311y788 — re-evaluate every matching watch after a change this
    /// registry cannot see; see [`RemoteSubscriberTable::reevaluate_matching`].
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn reevaluate_matching(
        &mut self,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) -> usize {
        self.table.reevaluate_matching(&self.peer, local_matching)
    }

    /// R311y799 — the peer's link died: drop every declaration it had made; see
    /// [`RemoteSubscriberTable::flush_declarations_on_link_loss`].
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss(
        &mut self,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) -> usize {
        self.table
            .flush_declarations_on_link_loss(&mut self.peer, local_matching)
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
        self.table
            .dispatch_declare(&mut self.peer, body, peer_keyexpr_table);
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
            &mut self.peer,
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
        self.table
            .dispatch_messages(&mut self.peer, messages, peer_keyexpr_table);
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
            &mut self.peer,
            messages,
            peer_keyexpr_table,
            local_matching,
        );
    }

    /// Convenience adapter over an `IterationEvent`; see
    /// [`RemoteSubscriberTable::dispatch_iteration_event`].
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event<'a, PS: Storage, OS: Storage>(
        &mut self,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.table
            .dispatch_iteration_event(&mut self.peer, event, peer_keyexpr_table);
    }

    /// R311y788 — [`Self::dispatch_iteration_event`] carrying the
    /// session-local half of the matching verdict.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event_with_local<'a, PS: Storage, OS: Storage>(
        &mut self,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        self.table.dispatch_iteration_event_with_local(
            &mut self.peer,
            event,
            peer_keyexpr_table,
            local_matching,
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

/// The lines a region's description holds for one [`RemoteSubscriberTable`] of the region policy: its
/// watchers'.
pub const REMOTE_SUBSCRIBER_TABLE_LINES: usize = crate::decl_sink::DECL_OBSERVER_LINES;

// SAFETY: of the region policy, at all zero bytes: the watchers are a `DeclObserverPair` of the
// region policy (`ZeroEmpty`); the matching watches a `MatchingWatchList` of none (`ZeroEmpty`) or no
// field at all. Nothing drops a value, every list holding none.
unsafe impl<D: DeclSink, U: UndeclSink, M: MatchingReport> crate::bounded::ZeroEmpty
    for RemoteSubscriberTable<D, U, crate::bounded::Region, M>
{
}

impl<D: DeclSink, U: UndeclSink, P: crate::bounded::LaidOut, M: MatchingReport>
    RemoteSubscriberTable<D, U, P, M>
{
    /// The description of a table at `at` and, in a region, its watchers'
    /// [`DeclObserverRows`](crate::decl_sink::DeclObserverRows) at `rows`: its pair's lines.
    pub const fn places(
        at: usize,
        rows: usize,
    ) -> crate::bounded::RegionLines<REMOTE_SUBSCRIBER_TABLE_LINES> {
        crate::bounded::RegionLines::EMPTY.with(
            &DeclObserverPair::<D, U, P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, observers)),
                rows,
            ),
            0,
        )
    }
}

#[cfg(feature = "alloc")]
impl<D: DeclSink, U: UndeclSink, M: MatchingReport>
    RemoteSubscriberTable<D, U, crate::bounded::OnUse, M>
{
    /// A table with no observer whose two observer lists hold at most `rows` rows each, taken at
    /// each list's first observer ([`DeclObserverPair::counted`]).
    pub fn counted(rows: usize) -> Self {
        Self {
            observers: DeclObserverPair::counted(rows),
            #[cfg(all(feature = "session-matching", feature = "alloc"))]
            matching_watches: MatchingWatchList::new(),
            #[cfg(not(all(feature = "session-matching", feature = "alloc")))]
            matching_watches: core::marker::PhantomData,
        }
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> RemoteSubscriberTable<D, U, P, M> {
    /// Hold each observer list to the `MAX_DECL_OBSERVERS` its creator resolved
    /// ([`crate::decl_sink::DeclObserverPair::limit_to`]).
    pub fn limit_observers_to(&mut self, quota: crate::limits::MaxDeclObserversHeld) {
        self.observers.limit_to(quota);
    }

    /// R311gb-3d — install an explicit [`DeclSink`] observer (the
    /// seam-native entry point; works on every profile). The `alloc`-only
    /// [`on_subscriber_declared`](RemoteSubscriberTable::on_subscriber_declared)
    /// convenience wrapper funnels through here after wrapping a closure
    /// in a [`BoxedDeclSink`]. Duplicate sinks are explicitly allowed;
    /// dispatch fires them in registration order. R311lb — returns the
    /// registry-local observer id for
    /// [`remove_subscriber_declared_sink`](Self::remove_subscriber_declared_sink).
    pub fn on_subscriber_declared_sink(&mut self, sink: D) -> Result<u64, RegisterError> {
        self.observers.install_decl(sink)
    }

    /// R311gb-3d — install an explicit [`UndeclSink`] observer. The
    /// `alloc`-only
    /// [`on_subscriber_undeclared`](RemoteSubscriberTable::on_subscriber_undeclared)
    /// convenience wrapper funnels through here. R311lb — returns the
    /// registry-local observer id for
    /// [`remove_subscriber_undeclared_sink`](Self::remove_subscriber_undeclared_sink).
    pub fn on_subscriber_undeclared_sink(&mut self, sink: U) -> Result<u64, RegisterError> {
        self.observers.install_undecl(sink)
    }

    /// R311lb — remove the declaration observer keyed by `id` (the
    /// return of
    /// [`on_subscriber_declared_sink`](Self::on_subscriber_declared_sink)).
    /// Returns whether one was removed; double removal is a `false`
    /// no-op. The removal half of the Session-tier decl-listener
    /// surface (R311lc).
    pub fn remove_subscriber_declared_sink(&mut self, id: u64) -> bool {
        self.observers.uninstall_decl(id)
    }

    /// R311lb — remove the undeclaration observer keyed by `id`. Same
    /// contract as
    /// [`remove_subscriber_declared_sink`](Self::remove_subscriber_declared_sink).
    pub fn remove_subscriber_undeclared_sink(&mut self, id: u64) -> bool {
        self.observers.uninstall_undecl(id)
    }

    /// Number of installed `on_subscriber_declared` callbacks.
    pub fn on_decl_len(&self) -> usize {
        self.observers.decl_len()
    }

    /// Number of installed `on_subscriber_undeclared` callbacks.
    pub fn on_undecl_len(&self) -> usize {
        self.observers.undecl_len()
    }

    /// R311kh — register a matching-listener watch over `keyexpr` (pico
    /// `Z_FEATURE_MATCHING`): the sink fires on every VERDICT FLIP of
    /// [`RemoteSubscriberPeer::has_matching`]`(keyexpr)` caused by an inbound
    /// `DeclSubscriber` / `UndeclSubscriber`, seeded with the CURRENT
    /// verdict so registration itself never fires (pico transition-only
    /// semantics; `get_matching_status` remains the poll for the current
    /// value). Returns the watch id for
    /// [`Self::undeclare_matching_listener`].
    ///
    /// # Errors
    ///
    /// [`RegisterError::KeyexprTooLong`], with no watch registered, as
    /// [`PublisherCriterion::new`] refuses `keyexpr`.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener<Q: Storage>(
        &mut self,
        peer: &RemoteSubscriberPeer<Q>,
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

    /// R311y788 — [`Self::declare_matching_listener`] with the
    /// session-local half of the current verdict supplied by the caller.
    ///
    /// The seed decides whether registration fires (pico fires `true` at
    /// registration when already matching,
    /// `vendor/zenoh-pico/src/net/filtering.c:341-357`), so it has to be
    /// the SAME verdict the poll reports or the two disagree about the
    /// instant the listener was created — a publisher whose only match is
    /// a subscriber on its own session would poll `true` and then be told
    /// `true` again by a spurious registration fire.
    ///
    /// R311y797 — the seed takes the publisher's whole
    /// [`PublisherCriterion`], not a bare keyexpr, because the LOCALITY is
    /// part of the verdict too and the watch has to keep applying it. See
    /// that type for the divergence this closed.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener_seeded<Q: Storage>(
        &mut self,
        peer: &RemoteSubscriberPeer<Q>,
        criterion: PublisherCriterion,
        local_matching: bool,
        sink: M,
    ) -> u64 {
        let matching_peer = peer.has_matching_for(&criterion).then_some(peer.voter());
        self.matching_watches
            .register(criterion, matching_peer, local_matching, sink)
    }

    /// R311y788 — re-evaluate every matching watch after a change this
    /// registry cannot see: a subscriber declared or undeclared on THIS
    /// session. The remote half is read from this registry's own
    /// membership; `local_matching` supplies the local half. Returns the
    /// number of watches whose verdict flipped (and therefore fired).
    ///
    /// The remote counterpart needs no such entry point — an inbound
    /// declaration already arrives through
    /// [`Self::dispatch_declare_with_local`], which re-evaluates.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn reevaluate_matching<Q: Storage>(
        &mut self,
        peer: &RemoteSubscriberPeer<Q>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) -> usize {
        let held = RemoteSubscriberPeer::<Q>::declared_ref(&peer.declared, &peer.keys);
        self.matching_watches.reevaluate(
            peer.voter(),
            |c| declared_reaches(&held, c),
            local_matching,
        )
    }

    /// R311y799 — the peer's link died: drop every declaration it had made
    /// and re-evaluate the matching watches. Returns the number of
    /// declarations dropped.
    ///
    /// pico's own arm, and the reason this is a purge rather than a
    /// per-declaration undeclare: `_Z_INTEREST_MSG_TYPE_CONNECTION_DROPPED`
    /// drops ALL of that peer's write-filter targets in one sweep and then
    /// runs `_z_write_filter_ctx_update_state`
    /// (`vendor/zenoh-pico/src/net/filtering.c:217-220`), which is what
    /// flips a matching listener back to `false`.
    ///
    /// WHY "ALL" IS THE SAME AS "THIS PEER'S" HERE, and why wz needs no
    /// `peer` key to do it: the `peer` side passed in is ONE session's, and what
    /// it holds is `{declaration id -> keyexpr}` for the one peer on that link.
    /// (Until S9a this registry sat on an
    /// [`ApplicationLayerObserver`](crate::observer) whose single alias table
    /// two peers' id spaces would have collided in, so the observer was
    /// single-peer by construction; each session now has a side of its own, and
    /// the flush is of the side whose link just died.) pico keys its targets by
    /// peer because its write-filter ctx spans a session that really can hold
    /// several transport peers.
    ///
    /// The decl-listener surface (`on_subscriber_undeclared`) is
    /// deliberately NOT fired: pico's connection-dropped arm touches the
    /// filter targets and nothing else, so firing it would be a wz
    /// superset rather than parity. The liveliness plane's link-loss flush
    /// (R311y521) DOES deliver to the application, and that asymmetry is
    /// upstream's too — `_z_liveliness_subscription_undeclare_all` calls
    /// the subscriber callbacks where the write filter does not.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss<Q: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) -> usize {
        let _ = &local_matching;
        let dropped = peer.forget();
        #[cfg(feature = "session-matching")]
        {
            let held = RemoteSubscriberPeer::<Q>::declared_ref(&peer.declared, &peer.keys);
            self.matching_watches.reevaluate(
                peer.voter(),
                |c| declared_reaches(&held, c),
                local_matching,
            );
        }
        dropped
    }

    /// R311kh — remove a matching-listener watch. Returns whether one
    /// was removed (pico `_z_matching_listener_undeclare`).
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn undeclare_matching_listener(&mut self, id: u64) -> bool {
        self.matching_watches.unregister(id)
    }

    /// Number of registered matching-listener watches (observability /
    /// test helper).
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn matching_listener_len(&self) -> usize {
        self.matching_watches.len()
    }

    /// R311gb (Track 2) — no-heap declaration fire: hand each installed
    /// `on_decl` observer the borrowed [`DeclView`]. Borrow-driven (the
    /// caller owns the view), so it is the MCU no-heap fan-out; the wire
    /// path ([`dispatch_declare`](Self::dispatch_declare)) builds a
    /// [`BorrowedDecl`] from the resolved keyexpr and funnels through here
    /// after updating the `declared` membership table. Returns the count
    /// of observers fired.
    pub fn dispatch_declared_borrowed(&mut self, view: &dyn DeclView) -> usize {
        self.observers.fire_declared(view)
    }

    /// R311gb (Track 2) — no-heap undeclaration fire: hand each installed
    /// `on_undecl` observer the bare `id` (the undeclaration carries no
    /// keyexpr). Returns the count of observers fired.
    pub fn dispatch_undeclared(&mut self, id: u64) -> usize {
        self.observers.fire_undeclared(id)
    }

    /// Route an inbound `Declare` envelope's inner body through the
    /// remote-subscriber callbacks. `DeclareOwnedVariant` arms other than
    /// `DeclSubscriber` / `UndeclSubscriber` are no-ops here — the
    /// queryable / token / kexpr / final arms route through their own
    /// dedicated registries.
    ///
    /// `peer_keyexpr_table` is the same table maintained by the
    /// session-level `SubscriberRegistry` from inbound
    /// `Declare(DeclKexpr)` records. Unresolvable keyexprs (mapping
    /// id not yet declared) drop the dispatch silently rather than
    /// firing on a partial keyexpr.
    ///
    /// R311gb (Track 2) — `all(codec-declare, alloc)`-gated: it consumes
    /// the owned `DeclareOwnedVariant` (codec) and updates the `alloc`
    /// `declared` table, then funnels the fan-out through the no-heap
    /// [`dispatch_declared_borrowed`](Self::dispatch_declared_borrowed) /
    /// [`dispatch_undeclared`](Self::dispatch_undeclared) SSOT.
    ///
    /// S9a — `peer` is the declaring peer's side (its `declared` table), passed
    /// in so one table serves many sessions.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_declare_with_local(peer, body, peer_keyexpr_table, &|_| false)
    }

    /// R311y788 — [`Self::dispatch_declare`] with the SESSION-LOCAL half
    /// of the matching verdict supplied by the caller.
    ///
    /// A matching watch is a predicate over "does anything match", and
    /// this registry only knows the REMOTE half; the local subscriptions
    /// live on the sibling
    /// [`SubscriberRegistry`](crate::pubsub::SubscriberRegistry). Passing
    /// the local half in rather than mirroring it here keeps one copy of
    /// that fact — and it has to be passed on THIS path, not only at
    /// registration, because a watch held `true` by a local subscriber
    /// must not be flipped to `false` by an unrelated remote undeclare.
    ///
    /// [`Self::dispatch_declare`] delegates here with a `false` local
    /// half, which is the honest answer for a caller that has no local
    /// subscriber table in reach. The production fan
    /// (`crate::observer::SessionObserver`) passes the real one.
    ///
    /// S9a — a `DeclSubscriber` whose id the peer's table has no room for, or whose
    /// keyexpr is longer than the table's text, is REFUSED: counted
    /// ([`RemoteSubscriberPeer::refusals`]), not recorded, and not announced to
    /// the observers, so what the application is told is what the table holds.
    /// The keyexpr is resolved into a bounded buffer, so on the fixed backing the
    /// whole absorb allocates nothing.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        match body {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl) => {
                let mut composed = KeyexprBuf::new();
                let resolved = match resolve_wireexpr_into(
                    &decl.keyexpr.body,
                    peer_keyexpr_table,
                    &mut composed,
                ) {
                    Ok(Some(s)) => s,
                    Ok(None) => return,
                    Err(_) => {
                        peer.oversize = peer.oversize.saturating_add(1);
                        return;
                    }
                };
                self.apply_declared(peer, decl.id, resolved, local_matching);
            }
            DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl) => {
                self.apply_undeclared(peer, undecl.id, local_matching);
            }
            // Other sub-variants do not reach this registry.
            _ => {}
        }
    }

    /// [`Self::dispatch_declare_with_local`] for a `Declare` the in-place receive
    /// path lends ([`IterationEvent::InPlace`]): the same two arms, the same
    /// refusals and the same fan-out, over the declaration as it is decoded where
    /// its frame lies. Only the reading differs (the keyexpr is resolved by
    /// [`resolve_wireexpr_view`], the rule the owned form's resolver shares); what is
    /// done with the resolved keyexpr is `apply_declared` for both, so a
    /// rule lives in one place.
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        feature = "rx-lent-control"
    ))]
    pub fn dispatch_declare_view_with_local<'a, 'f, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        body: &DeclareVariant<'f>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        match body {
            DeclareVariant::CodecZenohDeclSubscriber(decl) => {
                let mut composed = KeyexprBuf::new();
                let resolved = match resolve_wireexpr_view(
                    &decl.keyexpr.body,
                    peer_keyexpr_table,
                    &mut composed,
                ) {
                    Ok(Some(s)) => s,
                    Ok(None) => return,
                    Err(_) => {
                        peer.oversize = peer.oversize.saturating_add(1);
                        return;
                    }
                };
                self.apply_declared(peer, decl.id, resolved, local_matching);
            }
            DeclareVariant::CodecZenohUndeclSubscriber(undecl) => {
                self.apply_undeclared(peer, undecl.id, local_matching);
            }
            // Other sub-variants do not reach this registry.
            _ => {}
        }
    }

    /// What a declared peer subscriber does once its keyexpr is resolved, whichever
    /// form carried the declaration: bind it in the peer's table (refusing and
    /// counting past the table's room or a row's text), fan it to the observers
    /// through the no-heap SSOT, and re-evaluate the matching watches.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn apply_declared<Q: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        id: u64,
        resolved: &str,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        // Consumed only by the `session-matching` re-evaluation below.
        let _ = &local_matching;
        #[cfg(feature = "alloc")]
        let told_as = peer.told_as(resolved);
        // A repeat is kept as an alias, whose rows may be taken at their first alias: one they
        // find no memory for is refused before anything of it is kept, as a declaration the
        // table has no room for, so no id stands that the application was not told of.
        #[cfg(feature = "alloc")]
        if told_as.is_some_and(|told| told != id)
            && !RemoteSubscriberPeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys).take_rows()
        {
            RemoteSubscriberPeer::<Q>::declared_mut(&mut peer.declared, &peer.keys).count_refused();
            return;
        }
        // R290 — same membership-tracking pattern as the
        // Q-side registry: same-id-replaces semantic, no
        // explicit conflict surfacing.
        let text = match key_text_within::<Q>(&peer.keys, resolved, peer.key_quota) {
            Ok(text) => text,
            Err(KeyUnkept::TooLong) => {
                peer.oversize = peer.oversize.saturating_add(1);
                return;
            }
            // No room where the rows keep their keys: dropped and counted as a declaration the
            // table has no room for, as zenoh-pico drops one its heap cannot hold.
            Err(KeyUnkept::NoRoom) => {
                RemoteSubscriberPeer::<Q>::declared_mut(&mut peer.declared, &peer.keys)
                    .count_refused();
                return;
            }
        };
        // Past the room or the quota: refused and counted by the table, and announced to no
        // observer, so what they are told is what the table holds.
        let quota = peer.quota;
        if RemoteSubscriberPeer::<Q>::declared_mut(&mut peer.declared, &peer.keys)
            .bind_within(id, text, |count| quota.admits(count))
            .is_err()
        {
            return;
        }
        peer.changed();
        // The peer declares a keyexpr it already declared (an announcement, then the answer to
        // an interest): the row is kept, so that either id withdraws it, and the application
        // hears of the keyexpr once ([`RemoteSubscriberPeer::aliases`]).
        #[cfg(feature = "alloc")]
        match told_as {
            Some(told) => {
                if told != id {
                    RemoteSubscriberPeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys)
                        .insert(id, told);
                }
                return;
            }
            None => {
                RemoteSubscriberPeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys).remove(id);
            }
        }
        // R311gb-3d / Track 2 — fan through the DeclSink seam via
        // the no-heap SSOT: build the `(id, resolved-keyexpr)`
        // view once and hand each observer `&dyn DeclView`.
        // The key as the row just bound keeps it, so a holder that reads it past the call holds
        // its block rather than copy it.
        let view = BorrowedDecl {
            id,
            keyexpr: resolved,
            held: RemoteSubscriberPeer::<Q>::declared_ref(&peer.declared, &peer.keys)
                .find(id)
                .and_then(crate::bounded::KeyBacking::held),
        };
        self.dispatch_declared_borrowed(&view);
        // R311kh — membership changed: re-evaluate the matching
        // watches (flip-fire only). Disjoint field borrows: the
        // watch list is &mut, the membership table is read
        // through the free-fn consult.
        #[cfg(feature = "session-matching")]
        {
            let held = RemoteSubscriberPeer::<Q>::declared_ref(&peer.declared, &peer.keys);
            self.matching_watches.reevaluate(
                peer.voter(),
                |c| declared_reaches(&held, c),
                local_matching,
            );
        }
    }

    /// What an undeclared peer subscriber does, whichever form carried the
    /// undeclaration: drop the membership entry first (so a `get_matching_status`
    /// fired from inside the `on_undecl` chain observes the post-undeclare state),
    /// fan it to the observers, and re-evaluate the matching watches.
    // Out of line: the owned and the lent forms of an undeclaration both apply it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[inline(never)]
    fn apply_undeclared<Q: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        id: u64,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        let _ = &local_matching;
        // R290 — drop the membership entry first so a
        // get_matching_status fired from inside the
        // on_undecl callback chain observes the post-
        // undeclare state.
        // Whether another declaration still names the keyexpr `id` named, read before the row
        // goes and by reference (the receive of a record costs the heap nothing).
        #[cfg(feature = "alloc")]
        let remains = {
            let declared = RemoteSubscriberPeer::<Q>::declared_ref(&peer.declared, &peer.keys);
            declared.find(id).is_some_and(|key| {
                declared
                    .into_entries()
                    .any(|(other, held)| other != id && held.as_ref() == key.as_ref())
            })
        };
        // An id the table does not hold changes nothing, so neither the observers nor the
        // matching watches hear of it and the counter stands.
        if RemoteSubscriberPeer::<Q>::declared_mut(&mut peer.declared, &peer.keys)
            .unbind(id)
            .is_none()
        {
            peer.unknown_undeclares = peer.unknown_undeclares.saturating_add(1);
            return;
        }
        peer.changed();
        // The application is told a keyexpr is gone when its last declaration goes, under the
        // id it was told it by ([`RemoteSubscriberPeer::aliases`]).
        #[cfg(feature = "alloc")]
        let report = {
            let told =
                RemoteSubscriberPeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys).remove(id);
            if remains {
                return;
            }
            told.unwrap_or(id)
        };
        #[cfg(not(feature = "alloc"))]
        let report = id;
        self.dispatch_undeclared(report);
        // R311kh — see `apply_declared`.
        #[cfg(feature = "session-matching")]
        {
            let held = RemoteSubscriberPeer::<Q>::declared_ref(&peer.declared, &peer.keys);
            self.matching_watches.reevaluate(
                peer.voter(),
                |c| declared_reaches(&held, c),
                local_matching,
            );
        }
    }

    /// Drain a `Vec<NetworkMessage>` (typically the
    /// `FramePayload.messages` field surfaced by the production
    /// driver loop) through [`Self::dispatch_declare`]. Mirrors the
    /// sibling registries so the observer in production code can fan
    /// one event into every registry uniformly.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_messages_with_local(peer, messages, peer_keyexpr_table, &|_| false)
    }

    /// R311y788 — [`Self::dispatch_messages`] carrying the session-local
    /// half of the matching verdict; see
    /// [`Self::dispatch_declare_with_local`].
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        for message in messages {
            if let NetworkMessage::Declare(decl) = message {
                if matches!(decl.body, DeclareOwnedVariant::CodecZenohDeclFinal(_)) {
                    peer.final_arrived(decl.interest_id);
                }
                self.dispatch_declare_with_local(
                    peer,
                    &decl.body,
                    peer_keyexpr_table,
                    local_matching,
                );
            }
        }
    }

    /// Convenience adapter that pulls the `FramePayload.messages` out
    /// of an `IterationEvent::Poll(DriverLoopOutcome::FramePayload)`
    /// and forwards to [`Self::dispatch_messages`]. Mirror of the
    /// sibling registries. Other `IterationEvent` variants (`Lease`,
    /// non-FramePayload `Poll` outcomes) are no-ops.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_iteration_event_with_local(peer, event, peer_keyexpr_table, &|_| false)
    }

    /// R311y788 — [`Self::dispatch_iteration_event`] carrying the
    /// session-local half of the matching verdict; see
    /// [`Self::dispatch_declare_with_local`]. This is the entry point the
    /// production observer fan uses, so both runtime profiles get the
    /// local half without either of them mirroring the local table.
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteSubscriberPeer<Q>,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&PublisherCriterion) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        match event {
            #[cfg(feature = "alloc")]
            IterationEvent::Poll(DriverLoopOutcome::FramePayload { messages, .. }) => {
                if let Some(messages) = crate::driver_loop::owned_records(messages) {
                    self.dispatch_messages_with_local(
                        peer,
                        messages,
                        peer_keyexpr_table,
                        local_matching,
                    );
                }
            }
            // A Declare the in-place receive path lends where its frame lies.
            #[cfg(feature = "rx-lent-control")]
            IterationEvent::InPlace(record) => {
                if let Some(declare) = record.declare() {
                    if matches!(declare.body, DeclareVariant::CodecZenohDeclFinal(_)) {
                        peer.final_arrived(declare.interest_id);
                    }
                    self.dispatch_declare_view_with_local(
                        peer,
                        &declare.body,
                        MappingSpaces::from_sender(peer_keyexpr_table, record.sender()),
                        local_matching,
                    );
                }
            }
            _ => {}
        }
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
        let peer: RemoteSubscriberPeer = RemoteSubscriberPeer::default();
        let log = Arc::new(Mutex::new(Vec::new()));
        // Already matching by the seed, so the registration hands the sink `true`.
        let id = table.declare_matching_listener_seeded(
            &peer,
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
        let mut table: RemoteSubscriberTable<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        > = RemoteSubscriberTable::default();
        let mut first: RemoteSubscriberPeer = RemoteSubscriberPeer::default();
        let mut second: RemoteSubscriberPeer = RemoteSubscriberPeer::default();
        let log = Arc::new(Mutex::new(Vec::new()));
        let log_cb = log.clone();
        table
            .declare_matching_listener(
                &first,
                "home/temp",
                crate::declare::matching::BoxedMatchingSink::new(move |matching| {
                    log_cb.lock().unwrap().push(matching);
                }),
            )
            .expect("a short key");
        let declare =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(1, 0, Some("home/temp")));
        let undeclare = DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(1));
        table.dispatch_declare(&mut first, &declare, &HashMap::new());
        table.dispatch_declare(&mut second, &declare, &HashMap::new());
        table.dispatch_declare(&mut first, &undeclare, &HashMap::new());
        assert_eq!(
            *log.lock().unwrap(),
            vec![true],
            "the second peer still declares one"
        );
        table.dispatch_declare(&mut second, &undeclare, &HashMap::new());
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
                    reg.peer.has_matching_at(key, locality),
                    reg.has_matching_for(
                        &PublisherCriterion::new(key, locality).expect("a short key")
                    ),
                    "{key} {locality:?}",
                );
            }
        }
        assert!(reg.peer.has_matching_at("home/temp", Locality::Remote));
        assert!(!reg
            .peer
            .has_matching_at("home/temp", Locality::SessionLocal));
        assert!(!reg.peer.has_matching_at("garage/door", Locality::Any));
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
        use crate::declare_build::{build_declare_final, build_declare_final_reply};
        let mut reg = RemoteSubscriberRegistry::new();
        assert!(!reg.peer().initial_declarations_final());

        let others =
            vec![
                NetworkMessage::Declare(Box::new(build_declare_final_reply(7))),
                NetworkMessage::Declare(Box::new(build_declare_final())),
                NetworkMessage::Declare(Box::new(declare_envelope_decl_subscriber(
                    decl_subscriber(1, 0, Some("a")),
                ))),
            ];
        reg.dispatch_messages(&others, &HashMap::new());
        assert!(
            !reg.peer().initial_declarations_final(),
            "a final of another interest, an unsolicited one and a declaration end nothing"
        );

        let initial = vec![NetworkMessage::Declare(Box::new(
            build_declare_final_reply(crate::extbound::INITIAL_INTEREST_ID),
        ))];
        reg.dispatch_messages(&initial, &HashMap::new());
        assert!(reg.peer().initial_declarations_final());

        // The peer's link was lost: it declares again from the start, and ends it again.
        reg.flush_declarations_on_link_loss(&|_| false);
        assert!(!reg.peer().initial_declarations_final());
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
        let mut peer = RemoteSubscriberPeer::new();
        let other = peer.epoch();
        assert_eq!(other.load(Acquire), 0, "a new peer starts at zero");
        assert_eq!(peer.forget(), 0);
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
