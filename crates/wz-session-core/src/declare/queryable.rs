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

// R311gb (Track 2) — String / Vec back the `alloc` wire side (the dispatch
// params); the peer `declared` membership table is a `DeclaredQueryables` (S9a):
// the map it always was on the growable backing and a bounded table on the fixed
// one. The no-alloc control plane stores observers in a `BoundedVec` and fires
// through the borrowed `DeclView` seam.
#[cfg(feature = "storage-profile")]
use crate::bounded::EpochCounter;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::bounded::KeyUnkept;
use crate::bounded::{Profile, Static, Storage};
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::id_map::key_text_within;
#[cfg(feature = "storage-profile")]
use crate::id_map::{DeclaredQueryable, DeclaredQueryables, FixedIdMap, IdMap, IdRead, PeerIds};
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

#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::decl_sink::BorrowedDecl;
#[cfg(feature = "alloc")]
use crate::decl_sink::{BoxedDeclSink, BoxedUndeclSink};
use crate::decl_sink::{DeclObserverPair, DeclSink, DeclView, UndeclSink};
#[cfg(all(feature = "session-matching", feature = "alloc"))]
use crate::declare::matching::{BoxedMatchingSink, MatchingWatchList};
use crate::declare::{DefaultMatchingReport, MatchingReport};
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::driver_loop::DriverLoopOutcome;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::driver_loop::IterationEvent;
#[cfg(feature = "storage-profile")]
use crate::locality::Locality;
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

// R311y797 — one peer-declared queryable, as the membership table holds
// it, is a `DeclaredQueryable` (`crate::id_map`, S9a): the resolved keyexpr
// AND the completeness the peer advertised on the declaration's
// `QueryableInfo` ext.
//
// `complete` is not decoration. A querier targeting
// [`QueryTarget::AllComplete`](crate::query_mode::QueryTarget) is asking
// for responders that can answer its WHOLE keyexpr by themselves, so an
// incomplete peer queryable is not a match for it however well the
// keyexprs overlap — pico drops such a declaration from the write
// filter's target list outright
// (`vendor/zenoh-pico/src/net/filtering.c:206-207`). Until this round wz
// stored the keyexpr alone, so every peer queryable read as complete and
// an `AllComplete` querier was told `true` by responders that would
// answer it partially or not at all. The flag is zenoh's
// `ext_info.complete` bit on `DeclareQueryable`
// (`zenoh-protocol/src/network/declare.rs:440-460`); a declaration carrying
// no such ext reads as `false`, which is upstream's own default
// (`QueryableInfoType::DEFAULT`).

/// R311y797 — everything a querier's matching verdict depends on, as one
/// value: the keyexpr it queries, the locality it is willing to be
/// answered from, and whether its target demands COMPLETE responders. The
/// watch key of the queryable-side `MatchingWatchList` (a code span, not a
/// link: that type lives behind `session-matching` and this one does not),
/// and the argument of [`RemoteQueryableRegistry::has_matching_for`].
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
    /// Whether the session's own queryables count whatever origin each accepts, as zenoh's
    /// session counts them (`zenoh/src/api/session.rs` @ `fn matching_status_local`), and
    /// not only those that answer the session itself, as zenoh-pico does. Kept only where a
    /// half is shared, as the publisher's criterion keeps it.
    #[cfg(feature = "shared-application-half")]
    pub local_any_origin: bool,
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

    /// The local half of the verdict: whether the querier admits a local destination and one of
    /// the session's own queryables in `tables` answers it under its target, counted by the rule
    /// the criterion names.
    #[inline]
    pub fn matches_local<T: crate::query::LocalQueryables>(&self, tables: &T) -> bool {
        if !self.locality.allows_local() {
            return false;
        }
        #[cfg(feature = "shared-application-half")]
        if self.local_any_origin {
            return tables
                .has_local_queryable_any_origin(self.keyexpr.as_str(), self.complete_required);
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

/// R311y797 — the queryable-plane membership consult, the completeness-
/// aware counterpart of [`crate::declare::declared_intersects`]. A free fn
/// for the same reason that one is: the watch-list sweep consults the
/// membership table while the watch list itself is mutably borrowed, which
/// only disjoint FIELD borrows allow.
///
/// The two arms are upstream's, and they are NOT the same predicate:
///
/// * ordinary target — the declared keyexpr must INTERSECT the querier's
///   (some literal key both would carry). zenoh
///   `matching_status_local`'s `Queryables(false)` arm
///   (`zenoh/src/api/session.rs:1887-1890`), pico's `!ctx->is_complete`
///   short-circuit (`filtering.c:206`).
/// * `AllComplete` — the declared queryable must itself be `complete` AND
///   its keyexpr must INCLUDE the querier's (`declared ⊇ querier`), i.e.
///   it can answer the whole question alone. zenoh's `Queryables(true)`
///   arm (`session.rs:1891-1894`: `q.complete && q.key_expr.includes(..)`)
///   and pico's (`filtering.c:207`,
///   `msg->is_complete && _z_keyexpr_includes(msg->key, &ctx->key)`).
///
/// Inclusion is STRICTLY STRONGER than intersection, so a `true` under the
/// `AllComplete` arm still predicts a real delivery — the dispatch filter
/// [`Queryable::matches`](crate::query::QueryableRegistry) admits on
/// intersection plus the same completeness conjunct, and every keyexpr
/// pair this arm admits the dispatch admits too.
///
/// pico's `ctx->is_aggregate` escape (`filtering.c:207`, which waives the
/// inclusion test for an AGGREGATE interest) has no counterpart here on
/// purpose: wz never sets the AG bit — `InterestKinds` deliberately has no
/// aggregate member (see the `declare-interest` atom) — so the waiver
/// could only ever fire on a flag wz cannot emit.
#[cfg(feature = "alloc")]
fn declared_answers<'a, M, V>(declared: &M, criterion: &QuerierCriterion) -> bool
where
    M: IdRead<'a, V>,
    V: DeclaredRow + 'a,
{
    declared_answers_for(
        declared,
        &criterion.keyexpr,
        criterion.locality,
        criterion.complete_required,
        criterion.remote_includes,
    )
}

/// [`declared_answers`] over the three knobs themselves, so a build with no
/// owned [`QuerierCriterion`] (the slot profile) asks the same question with
/// a borrowed keyexpr and no allocation.
#[cfg(feature = "storage-profile")]
fn declared_answers_for<'a, M, V>(
    declared: &M,
    keyexpr: &str,
    locality: Locality,
    complete_required: bool,
    remote_includes: bool,
) -> bool
where
    M: IdRead<'a, V>,
    V: DeclaredRow + 'a,
{
    // R311y797 — the querier's own locality gates this half BEFORE the
    // membership is consulted at all: a `Locality::SessionLocal` querier
    // is not answered by any peer, so no peer declaration can make it
    // match. pico refuses the same way, per remote target
    // (`_z_write_filter_peer_allowed`, `net/filtering.c:66`).
    if !locality.allows_remote() {
        return false;
    }
    // On the fixed backing a keyexpr deeper than the chunk bound matches
    // nothing, as the sibling scans answer an over-deep key; the matcher
    // applies that bound itself, on both arms below.
    if complete_required || remote_includes {
        #[cfg(feature = "keyexpr-includes")]
        {
            IdRead::into_entries(*declared).any(|(_, candidate)| {
                (candidate.complete() || !complete_required)
                    && crate::keyexpr_match::keyexpr_includes(candidate.keyexpr(), keyexpr)
            })
        }
        // `session-matching` forwards `keyexpr-includes` (Cargo.toml), and
        // the poll's own `AllComplete` arm is reachable only through this
        // fn, so this branch is unreachable in every build that can ask the
        // question. It exists so the module still compiles for a consumer
        // depending on the registry without the matching atom.
        #[cfg(not(feature = "keyexpr-includes"))]
        {
            false
        }
    } else {
        IdRead::into_entries(*declared).any(|(_, candidate)| {
            crate::keyexpr_match::keyexpr_intersects(candidate.keyexpr(), keyexpr)
        })
    }
}

/// What the membership consult reads of a declared queryable, whichever storage policy
/// holds it: the keyexpr it answers on and whether it answers for it completely.
#[cfg(feature = "storage-profile")]
trait DeclaredRow {
    fn keyexpr(&self) -> &str;
    /// Read only by the inclusion test, which `keyexpr-includes` builds.
    #[cfg(feature = "keyexpr-includes")]
    fn complete(&self) -> bool;
}

#[cfg(feature = "storage-profile")]
impl<P: Storage> DeclaredRow for DeclaredQueryable<P> {
    fn keyexpr(&self) -> &str {
        crate::bounded::KeyBacking::as_str(&self.keyexpr)
    }

    #[cfg(feature = "keyexpr-includes")]
    fn complete(&self) -> bool {
        self.complete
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
/// [`RemoteQueryableTable`] and one peer's [`RemoteQueryablePeer`] together, the
/// shape every AP session has always had, and a process serving several sessions
/// holds the table once and a peer side per session.
pub struct RemoteQueryableRegistry<D: DeclSink, U: UndeclSink, P: Storage = Profile> {
    table: RemoteQueryableTable<D, U, P>,
    peer: RemoteQueryablePeer<P>,
}

/// The application's half of [`RemoteQueryableRegistry`]: the observer lists and
/// the matching watches. Nothing a peer writes is here.
pub struct RemoteQueryableTable<
    D: DeclSink,
    U: UndeclSink,
    P: Storage = Profile,
    M: MatchingReport = DefaultMatchingReport,
> {
    /// R311gb (Track 2) — shared 2-list observer machinery composed from
    /// [`crate::decl_sink::DeclObserverPair`] (SSOT across the three
    /// `DeclSink` registries). `D = BoxedDeclSink` / `U = BoxedUndeclSink`
    /// on AP, consumer-supplied closed `enum`s on MCU.
    observers: DeclObserverPair<D, U, P>,
    /// R311kh — matching-listener watches (pico `Z_FEATURE_MATCHING`),
    /// the Q-side mirror of the subscriber registry's list: re-evaluated
    /// against the peer's `declared` table on every membership mutation, firing
    /// each watch's sink on a verdict flip (the listener form of the
    /// polling `Querier::get_matching_status`).
    /// R311y797 — keyed by [`QuerierCriterion`] rather than a bare
    /// keyexpr, so an `AllComplete` querier's watch keeps re-evaluating
    /// under ITS target.
    ///
    /// A table that serves several peers keeps each watch's votes by peer, as
    /// the subscriber twin does.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    matching_watches: MatchingWatchList<M, QuerierCriterion>,
    /// The sink type of a build with no matching listener, which keeps none.
    #[cfg(not(all(feature = "session-matching", feature = "alloc")))]
    matching_watches: core::marker::PhantomData<M>,
}

/// What ONE peer has declared as queryables to this session: the table a peer
/// writes. See [`RemoteQueryableRegistry`].
pub struct RemoteQueryablePeer<P: Storage = Profile> {
    /// R288 — peer-declared queryables tracked by `{id -> resolved
    /// keyexpr}`. Populated on every inbound `DeclQueryable` whose
    /// keyexpr resolves through the peer's alias table, and entries
    /// removed on the matching `UndeclQueryable`. Backbone for
    /// `Querier::get_matching_status` which iterates this map at
    /// consult time to decide whether any currently-declared peer
    /// queryable's keyexpr intersects the querier's keyexpr.
    ///
    /// Why a by-id table (rather than a Vec or BTreeMap): the membership
    /// invariant is by id, undeclare removal is keyed by id, and the
    /// only iteration consumer ([`Self::has_matching`]) does not
    /// depend on ordering.
    ///
    /// R311gb (Track 2) — wire-side membership state (populated by
    /// `dispatch_declare` consuming owned `Declare` records, read by
    /// `has_matching`); `alloc`-gated per the borrow boundary.
    /// R311y797 — the value is a [`DeclaredQueryable`], not a bare keyexpr:
    /// the peer's advertised completeness is part of the membership fact.
    ///
    /// S9a — a [`DeclaredQueryables`]: a `HashMap` on the growable backing and,
    /// on the fixed one, a table of [`crate::caps::MAX_REMOTE_DECLS`] rows whose
    /// full state refuses a NEW id, counts it, and announces nothing for it.
    #[cfg(feature = "storage-profile")]
    declared: DeclaredQueryables<P>,
    /// The most declarations `declared` holds (`MAX_REMOTE_DECLS`): what the creator of the
    /// session's tables resolved ([`Self::limit_to`]), the build's value until it does. A
    /// growable table refuses nothing by its room, so this is what bounds it; where the build
    /// fixes the bound to the table's capacity it is held in no byte and the table refuses
    /// alone.
    #[cfg(feature = "storage-profile")]
    quota: crate::limits::MaxRemoteDeclsHeld,
    /// The longest keyexpr a row holds (`MAX_KEYEXPR_BYTES`): what the creator of the session's
    /// tables resolved ([`Self::limit_keys_to`]), the build's value until it does. A
    /// `DeclQueryable` whose keyexpr is longer is refused and counted in `oversize`, as one a fixed
    /// row cannot hold is.
    #[cfg(feature = "storage-profile")]
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// `DeclQueryable`s refused because their keyexpr is longer than a row's
    /// text. Counted with the table's own refusals.
    #[cfg(feature = "storage-profile")]
    oversize: u32,
    /// `UndeclQueryable`s that named an id the table does not hold ([`Self::unknown_undeclares`]).
    #[cfg(feature = "storage-profile")]
    unknown_undeclares: u32,
    /// Where the rows keep their keys ([`Storage::Keys`]): the session's key arena on the lent
    /// policy, handed over with the session's other tables ([`Self::keep_keys_in`]). A
    /// `DeclQueryable` whose key finds no room there is dropped and counted with the table's
    /// refusals, as one the table has no room for is.
    #[cfg(feature = "storage-profile")]
    keys: P::Keys,
    /// Moves after every change to `declared`: a shared counter on a policy that can
    /// share one ([`crate::declare::DeclEpoch`]), nothing on one that cannot.
    #[cfg(feature = "storage-profile")]
    epoch: P::Epoch,
    /// The declarations that name a keyexpr the peer had already declared under another id and
    /// with the same completeness, `{id -> the id the application was told it under}`: the
    /// queryable twin of `RemoteSubscriberPeer::aliases`. A change of completeness is news and
    /// is announced; a repeat of what the application knows is not.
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

impl<P: Storage> Default for RemoteQueryablePeer<P> {
    fn default() -> Self {
        Self {
            #[cfg(feature = "alloc")]
            aliases: crate::id_map::DeclaredAliases::default(),
            #[cfg(feature = "storage-profile")]
            declared: DeclaredQueryables::<P>::default(),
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
            epoch: <P::Epoch as Default>::default(),
            #[cfg(all(feature = "shared-application-half", feature = "session-matching"))]
            voter: crate::declare::matching::MatchingVoter::next(),
            _policy: core::marker::PhantomData,
        }
    }
}

impl<P: Storage> RemoteQueryablePeer<P> {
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
// the declared queryables are its ids table and the repeated declarations its pooled sequence (both
// `ZeroEmpty`); the bounds are `Limited` (`ZeroEmpty`), bounds of nothing until the session states
// them; the key arena handle is its key handle of none; every count is zero, the epoch is its
// epoch of zero bytes and the matching voter is `MatchingVoter::SOLE`.
unsafe impl<P: crate::bounded::ZeroTables> crate::bounded::ZeroEmpty for RemoteQueryablePeer<P> {}

#[cfg(feature = "storage-profile")]
impl<P: crate::bounded::LaidOut> RemoteQueryablePeer<P> {
    /// Where a table at `at` keeps its handle to the key arena: the key line of a description
    /// ([`place_region`](crate::key_arena::place_region)) that hands it the arena.
    pub const fn key_line(at: usize) -> usize {
        at.wrapping_add(core::mem::offset_of!(Self, keys))
    }
}

impl RemoteQueryablePeer<Static> {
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
            epoch: (),
            #[cfg(feature = "alloc")]
            aliases: crate::id_map::DeclaredAliases::new_static(),
            #[cfg(all(feature = "shared-application-half", feature = "session-matching"))]
            voter: crate::declare::matching::MatchingVoter::SOLE,
            _policy: core::marker::PhantomData,
        }
    }
}

impl RemoteQueryablePeer<Profile> {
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
impl RemoteQueryablePeer<crate::bounded::Lent> {
    /// Keep the queryables the peer declares from here on in rows of `rows`, the session's: a pool
    /// the faces share, or a span of this table's own. What the table held elsewhere is forgotten
    /// first.
    pub fn keep_rows_in(
        &mut self,
        rows: crate::row_pool::RowSpace<
            crate::row_pool::Keyed<DeclaredQueryable<crate::bounded::Lent>>,
        >,
    ) {
        self.declared.attach(&rows);
    }

    /// Keep the repeats of the queryables the peer declares from here on in rows of `repeats`, the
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
impl RemoteQueryablePeer<crate::bounded::Heap> {
    /// The counter that moves after every change to what this peer has declared, to be
    /// read without this table's lock; see [`crate::declare::DeclEpoch`].
    pub fn epoch(&self) -> crate::declare::DeclEpoch {
        self.epoch.clone()
    }
}

impl<P: Storage> RemoteQueryablePeer<P> {
    /// Move the counter: what a change to `declared` ends with.
    #[cfg(feature = "storage-profile")]
    #[inline]
    fn changed(&self) {
        self.epoch.moved();
    }

    /// R288 — count of currently-declared peer queryables (those whose
    /// inbound `DeclQueryable` has been dispatched and whose
    /// `UndeclQueryable` has not). Exposed for diagnostic surfaces
    /// (test fixtures, metrics) and for the `get_matching_status`
    /// implementation that wants to short-circuit when no peer is
    /// declared at all.
    #[cfg(feature = "storage-profile")]
    pub fn declared_count(&self) -> usize {
        Self::declared_ref(&self.declared, &self.keys).count()
    }

    /// R288 — iterate over currently-declared peer queryables as
    /// `(id, resolved_keyexpr)` pairs. Ordering is unspecified. Useful for
    /// debug surfaces that want to enumerate every peer-side declaration; the
    /// `has_matching` accessor below is the production consult path.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared(&self) -> impl Iterator<Item = (u64, &str)> + '_ {
        Self::declared_ref(&self.declared, &self.keys)
            .into_entries()
            .map(|(id, q)| (id, q.keyexpr.as_ref()))
    }

    /// [`Self::iter_declared`] with the key of the session's key arena each key is the whole text
    /// of, when its row keeps it there ([`crate::bounded::KeyBacking::held`]).
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared_held(
        &self,
    ) -> impl Iterator<Item = (u64, &str, Option<&crate::key_arena::KeyRef>)> + '_ {
        Self::declared_ref(&self.declared, &self.keys)
            .into_entries()
            .map(|(id, q)| {
                (
                    id,
                    q.keyexpr.as_ref(),
                    crate::bounded::KeyBacking::held(&q.keyexpr),
                )
            })
    }

    /// R311y797 — [`Self::iter_declared`] carrying the third fact the
    /// membership table now holds: the peer's advertised
    /// `QueryableInfo::complete`. Separate from `iter_declared` rather
    /// than replacing it because every existing consumer wants the pair
    /// and would otherwise have to destructure a flag it ignores.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared_info(&self) -> impl Iterator<Item = (u64, &str, bool)> + '_ {
        Self::declared_ref(&self.declared, &self.keys)
            .into_entries()
            .map(|(id, q)| (id, q.keyexpr.as_ref(), q.complete))
    }

    /// Hold the peer's table to the `MAX_REMOTE_DECLS` the creator of the session's tables
    /// resolved: a `DeclQueryable` for a NEW id that would leave more declarations than
    /// `quota` admits is refused and counted as a full table refuses it ([`Self::refusals`]),
    /// and the declarations already held are kept, as a lowered soft limit keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.quota = quota;
    }

    /// Hold the peer's table to the `MAX_KEYEXPR_BYTES` the creator of the session's tables
    /// resolved: a `DeclQueryable` whose keyexpr is longer than `quota` admits is refused and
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

    /// How many `DeclQueryable` this peer's table refused: for a NEW id because
    /// it was full ([`crate::caps::MAX_REMOTE_DECLS`]) or held the quota its creator
    /// stated ([`Self::limit_to`]), or for a keyexpr longer than a row's text. Zero on
    /// the growable backing while no quota is stated, as its room refuses nothing.
    #[cfg(feature = "storage-profile")]
    pub fn refusals(&self) -> u32 {
        Self::declared_ref(&self.declared, &self.keys)
            .refusals()
            .saturating_add(self.oversize)
    }

    /// How many `UndeclQueryable` named an id this peer's table does not hold: one the peer never
    /// declared, one it already withdrew, or one the table refused when it was declared. Each
    /// changed nothing and was told to no observer, as upstream drops it
    /// (`zenoh/src/api/session.rs` @ `Undeclare Queryable for unknown id`; `vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_undeclares(`). Kept when the table is forgotten.
    #[cfg(feature = "storage-profile")]
    pub fn unknown_undeclares(&self) -> u32 {
        self.unknown_undeclares
    }

    /// Backbone for `Querier::get_matching_status` (R288 surfaced
    /// the API; R293 lifted the underlying matcher to honest
    /// wildcard-vs-wildcard intersection). Returns `true` iff at
    /// least one currently-declared peer queryable's keyexpr
    /// intersects `query_keyexpr` under
    /// [`crate::keyexpr_match::keyexpr_intersects`] — i.e.
    /// there exists at least one literal `/`-separated keyexpr that
    /// both sides match.
    ///
    /// The semantic covers every textbook case:
    ///
    /// * both literals — intersect iff byte-equal,
    /// * one-side pattern covering the other-side literal (any
    ///   `**` / `*` / `$*` shape) — intersect via the asymmetric
    ///   pattern-vs-literal walk inside `keyexpr_intersects`,
    /// * two-pattern overlap where neither contains the other
    ///   (e.g. `home/*/temp` vs `*/sensor/temp` share
    ///   `home/sensor/temp`) — intersect via the two-side
    ///   `**`-backtracking recursion. This case was the R288
    ///   bidirectional-asymmetric approximation's gap; R293 closed
    ///   it.
    ///
    /// `peer-declared` keyexprs arrive over the wire as runtime
    /// strings (resolved by `resolve_wireexpr` against the peer
    /// keyexpr alias table); the wz spec's "compile-time fixed
    /// KeyExpr set + O(1) table lookup" promise (Appendix C of the
    /// SCE-forge RFC) governs wz's *own* declared keyexprs, not the
    /// peer-side. The matcher here is therefore the production
    /// answer for the peer-declared domain.
    /// R311y797 — `has_matching` is the ordinary-target consult; a
    /// querier whose target demands COMPLETE responders must ask through
    /// [`Self::has_matching_for`], which reads the completeness this
    /// registry now stores.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching(&self, query_keyexpr: &str) -> bool {
        let declared = Self::declared_ref(&self.declared, &self.keys);
        declared_answers_for(&declared, query_keyexpr, Locality::Any, false, false)
    }

    /// Whether a queryable the peer declared answers a querier on `query_keyexpr` that admits
    /// peers, under the pico rule: `has_matching_for` of that querier's criterion, asked
    /// from the borrowed key with no criterion built, as a poll of what the peers declare is.
    #[cfg(feature = "storage-profile")]
    pub fn answers_query(&self, query_keyexpr: &str, complete_required: bool) -> bool {
        declared_answers_for(
            &Self::declared_ref(&self.declared, &self.keys),
            query_keyexpr,
            Locality::Remote,
            complete_required,
            false,
        )
    }

    /// R311y797 — the criterion-aware consult behind
    /// `Querier::get_matching_status`: does any currently-declared peer
    /// queryable ANSWER a querier described by `criterion`? See the
    /// module-private `declared_answers` for the two arms and their
    /// upstream sites.
    #[cfg(feature = "alloc")]
    pub fn has_matching_for(&self, criterion: &QuerierCriterion) -> bool {
        declared_answers(&Self::declared_ref(&self.declared, &self.keys), criterion)
    }

    /// [`Self::has_matching_for`] over the querier's own knobs, the keyexpr borrowed: a poll
    /// asks it with no criterion made, so no keyexpr is copied and none is refused.
    #[cfg(feature = "storage-profile")]
    pub fn has_matching_at(
        &self,
        keyexpr: &str,
        locality: Locality,
        complete_required: bool,
        remote_includes: bool,
    ) -> bool {
        declared_answers_for(
            &Self::declared_ref(&self.declared, &self.keys),
            keyexpr,
            locality,
            complete_required,
            remote_includes,
        )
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
        self.changed();
        dropped
    }

    /// The id the application was told the queryable of `key` under, when the peer already holds
    /// the same keyexpr with the same completeness, under `id` itself or another id.
    #[cfg(all(
        feature = "storage-profile",
        feature = "alloc",
        feature = "codec-declare"
    ))]
    fn told_as(&self, key: &str, complete: bool) -> Option<u64> {
        Self::declared_ref(&self.declared, &self.keys)
            .into_entries()
            .find(|(_, held)| held.complete == complete && held.keyexpr.as_ref() == key)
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
impl<P: Storage> RemoteQueryablePeer<P> {
    /// The declarations lent their space, to bind and unbind.
    fn declared_mut<'a>(
        declared: &'a mut DeclaredQueryables<P>,
        keys: &'a P::Keys,
    ) -> <DeclaredQueryables<P> as PeerIds<DeclaredQueryable<P>, P::Keys>>::Mut<'a> {
        // SAFETY: the peer attaches each of its tables only to the space its keys name for that
        // table's slot (`keep_rows_in`, `keep_repeat_rows_in`), and `keep_keys_in` gives every row
        // back through the old keys before it changes them, so the keys lend each table the space
        // it was attached to.
        unsafe { PeerIds::lend(declared, keys, PeerSlot::Queryables) }
    }

    /// The declarations lent their space, to read.
    fn declared_ref<'a>(
        declared: &'a DeclaredQueryables<P>,
        keys: &'a P::Keys,
    ) -> <DeclaredQueryables<P> as PeerIds<DeclaredQueryable<P>, P::Keys>>::Ref<'a> {
        // SAFETY: as `declared_mut`'s.
        unsafe { PeerIds::lend_ref(declared, keys, PeerSlot::Queryables) }
    }

    /// The repeats lent their space, to record and forget.
    #[cfg(feature = "alloc")]
    fn aliases_mut<'a>(
        aliases: &'a mut crate::id_map::DeclaredAliases<P>,
        keys: &'a P::Keys,
    ) -> crate::id_map::LentAliases<'a, P> {
        // SAFETY: as `declared_mut`'s.
        unsafe { aliases.lend(keys, PeerSlot::QueryableRepeats) }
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
        unsafe { aliases.lend_ref(keys, PeerSlot::QueryableRepeats) }
    }

    /// Give every lent row back through the keys that name its space; rows a table keeps itself
    /// are kept.
    fn release(&mut self) {
        // SAFETY: as `declared_mut`'s.
        unsafe {
            PeerIds::release(&mut self.declared, &self.keys, PeerSlot::Queryables);
        }
        // SAFETY: as `declared_mut`'s.
        #[cfg(feature = "alloc")]
        unsafe {
            self.aliases.release(&self.keys, PeerSlot::QueryableRepeats);
        }
    }
}

/// The rows of a lent table lie in the session's space, which the table cannot reach without the
/// peer's keys: they are given back here, through them, as the table itself gives nothing back.
#[cfg(feature = "storage-profile")]
impl<P: Storage> Drop for RemoteQueryablePeer<P> {
    fn drop(&mut self) {
        self.release();
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> Default for RemoteQueryableRegistry<D, U, P> {
    fn default() -> Self {
        Self {
            table: RemoteQueryableTable::default(),
            peer: RemoteQueryablePeer::default(),
        }
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> Default
    for RemoteQueryableTable<D, U, P, M>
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
    /// [`new`](RemoteQueryableRegistry::new) shorthand, which fixes
    /// `D = BoxedDeclSink` / `U = BoxedUndeclSink`. Defined for the profile alone, so
    /// it names its storage policy by itself.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> RemoteQueryableRegistry<D, U, P> {
    /// The peer's side of this registry, for a caller that wants its table or its
    /// counters by name.
    pub fn peer(&self) -> &RemoteQueryablePeer<P> {
        &self.peer
    }

    /// The two halves apart: the application's `RemoteQueryableTable<D, U, P>` and the peer's `RemoteQueryablePeer<P>`, for a caller
    /// that hands the second to a method of the first, as a session whose application half is
    /// shared with other faces must.
    pub fn split_mut(
        &mut self,
    ) -> (
        &mut RemoteQueryableTable<D, U, P>,
        &mut RemoteQueryablePeer<P>,
    ) {
        (&mut self.table, &mut self.peer)
    }

    /// The two halves apart, to read ([`Self::split_mut`]).
    pub fn split(&self) -> (&RemoteQueryableTable<D, U, P>, &RemoteQueryablePeer<P>) {
        (&self.table, &self.peer)
    }

    /// [`RemoteQueryablePeer::limit_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.peer.limit_to(quota);
    }

    /// [`RemoteQueryablePeer::limit_keys_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.peer.limit_keys_to(quota);
    }

    /// R288 — count of currently-declared peer queryables; see
    /// [`RemoteQueryablePeer::declared_count`].
    #[cfg(feature = "storage-profile")]
    pub fn declared_count(&self) -> usize {
        self.peer.declared_count()
    }

    /// R288 — iterate over currently-declared peer queryables; see
    /// [`RemoteQueryablePeer::iter_declared`].
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared(&self) -> impl Iterator<Item = (u64, &str)> + '_ {
        self.peer.iter_declared()
    }

    /// R311y797 — see [`RemoteQueryablePeer::iter_declared_info`].
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared_info(&self) -> impl Iterator<Item = (u64, &str, bool)> + '_ {
        self.peer.iter_declared_info()
    }

    /// Backbone for `Querier::get_matching_status`; see
    /// [`RemoteQueryablePeer::has_matching`].
    #[cfg(feature = "storage-profile")]
    pub fn has_matching(&self, query_keyexpr: &str) -> bool {
        self.peer.has_matching(query_keyexpr)
    }

    /// R311y797 — the criterion-aware consult; see
    /// [`RemoteQueryablePeer::has_matching_for`].
    #[cfg(feature = "alloc")]
    pub fn has_matching_for(&self, criterion: &QuerierCriterion) -> bool {
        self.peer.has_matching_for(criterion)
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
        self.table
            .declare_matching_listener(&self.peer, keyexpr, sink)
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
        self.table
            .declare_matching_listener_seeded(&self.peer, criterion, local_matching, sink)
    }

    /// R311y797 — re-evaluate every matching watch after a change this registry
    /// cannot see; see [`RemoteQueryableTable::reevaluate_matching`].
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn reevaluate_matching(
        &mut self,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) -> usize {
        self.table.reevaluate_matching(&self.peer, local_matching)
    }

    /// R311y799 — the peer's link died: drop every declaration it had made; see
    /// [`RemoteQueryableTable::flush_declarations_on_link_loss`].
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss(
        &mut self,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) -> usize {
        self.table
            .flush_declarations_on_link_loss(&mut self.peer, local_matching)
    }

    /// Route an inbound `Declare` envelope's inner body through the
    /// remote-queryable callbacks; see [`RemoteQueryableTable::dispatch_declare`].
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.table
            .dispatch_declare(&mut self.peer, body, peer_keyexpr_table);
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

    /// R311y797 — [`Self::dispatch_messages`] threading the session-local half.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_with_local<'a, PS: Storage, OS: Storage>(
        &mut self,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        self.table.dispatch_messages_with_local(
            &mut self.peer,
            messages,
            peer_keyexpr_table,
            local_matching,
        );
    }

    /// `IterationEvent` adapter; mirror of the sibling registries.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event<'a, PS: Storage, OS: Storage>(
        &mut self,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.table
            .dispatch_iteration_event(&mut self.peer, event, peer_keyexpr_table);
    }

    /// R311y797 — [`Self::dispatch_iteration_event`] threading the session-local
    /// half.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event_with_local<'a, PS: Storage, OS: Storage>(
        &mut self,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        self.table.dispatch_iteration_event_with_local(
            &mut self.peer,
            event,
            peer_keyexpr_table,
            local_matching,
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

/// The lines a region's description holds for one [`RemoteQueryableTable`] of the region policy: its
/// watchers'.
pub const REMOTE_QUERYABLE_TABLE_LINES: usize = crate::decl_sink::DECL_OBSERVER_LINES;

// SAFETY: of the region policy, at all zero bytes: the watchers are a `DeclObserverPair` of the
// region policy (`ZeroEmpty`); the matching watches a `MatchingWatchList` of none (`ZeroEmpty`) or no
// field at all. Nothing drops a value, every list holding none.
unsafe impl<D: DeclSink, U: UndeclSink, M: MatchingReport> crate::bounded::ZeroEmpty
    for RemoteQueryableTable<D, U, crate::bounded::Region, M>
{
}

impl<D: DeclSink, U: UndeclSink, P: crate::bounded::LaidOut, M: MatchingReport>
    RemoteQueryableTable<D, U, P, M>
{
    /// The description of a table at `at` and, in a region, its watchers'
    /// [`DeclObserverRows`](crate::decl_sink::DeclObserverRows) at `rows`: its pair's lines.
    pub const fn places(
        at: usize,
        rows: usize,
    ) -> crate::bounded::RegionLines<REMOTE_QUERYABLE_TABLE_LINES> {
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
    RemoteQueryableTable<D, U, crate::bounded::OnUse, M>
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

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> RemoteQueryableTable<D, U, P, M> {
    /// Hold each observer list to the `MAX_DECL_OBSERVERS` its creator resolved
    /// ([`crate::decl_sink::DeclObserverPair::limit_to`]).
    pub fn limit_observers_to(&mut self, quota: crate::limits::MaxDeclObserversHeld) {
        self.observers.limit_to(quota);
    }

    /// R311gb-3d — install an explicit [`DeclSink`] observer (the
    /// seam-native entry point; works on every profile). The `alloc`-only
    /// [`on_queryable_declared`](RemoteQueryableTable::on_queryable_declared)
    /// convenience wrapper funnels through here. Duplicate sinks allowed;
    /// dispatch fires them in registration order. R311lb — returns the
    /// registry-local observer id for
    /// [`remove_queryable_declared_sink`](Self::remove_queryable_declared_sink).
    pub fn on_queryable_declared_sink(&mut self, sink: D) -> Result<u64, RegisterError> {
        self.observers.install_decl(sink)
    }

    /// R311gb-3d — install an explicit [`UndeclSink`] observer. The
    /// `alloc`-only
    /// [`on_queryable_undeclared`](RemoteQueryableTable::on_queryable_undeclared)
    /// convenience wrapper funnels through here. R311lb — returns the
    /// registry-local observer id for
    /// [`remove_queryable_undeclared_sink`](Self::remove_queryable_undeclared_sink).
    pub fn on_queryable_undeclared_sink(&mut self, sink: U) -> Result<u64, RegisterError> {
        self.observers.install_undecl(sink)
    }

    /// R311lb — remove the declaration observer keyed by `id` (the
    /// return of
    /// [`on_queryable_declared_sink`](Self::on_queryable_declared_sink)).
    /// Returns whether one was removed; double removal is a `false`
    /// no-op. The removal half of the Session-tier decl-listener
    /// surface (R311lc).
    pub fn remove_queryable_declared_sink(&mut self, id: u64) -> bool {
        self.observers.uninstall_decl(id)
    }

    /// R311lb — remove the undeclaration observer keyed by `id`. Same
    /// contract as
    /// [`remove_queryable_declared_sink`](Self::remove_queryable_declared_sink).
    pub fn remove_queryable_undeclared_sink(&mut self, id: u64) -> bool {
        self.observers.uninstall_undecl(id)
    }

    /// Number of installed `on_queryable_declared` callbacks.
    pub fn on_decl_len(&self) -> usize {
        self.observers.decl_len()
    }

    /// Number of installed `on_queryable_undeclared` callbacks.
    pub fn on_undecl_len(&self) -> usize {
        self.observers.undecl_len()
    }

    /// R311kh — register a matching-listener watch over `keyexpr`, the
    /// Q-side mirror of the subscriber registry's
    /// `declare_matching_listener`: fires on every verdict flip of
    /// [`RemoteQueryablePeer::has_matching`]`(keyexpr)` caused by an inbound
    /// `DeclQueryable` / `UndeclQueryable`, seeded with the current
    /// verdict (registration fires only when already matching).
    ///
    /// # Errors
    ///
    /// [`RegisterError::KeyexprTooLong`], with no watch registered, as
    /// [`QuerierCriterion::new`] refuses `keyexpr`.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener<Q: Storage>(
        &mut self,
        peer: &RemoteQueryablePeer<Q>,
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

    /// R311y797 — [`Self::declare_matching_listener`] carrying the
    /// querier's full criterion and the SESSION-LOCAL half of the current
    /// verdict, the queryable-plane twin of the subscriber registry's
    /// `declare_matching_listener_seeded` (R311y788).
    ///
    /// The seed decides whether registration fires (pico fires `true` at
    /// registration when already matching,
    /// `vendor/zenoh-pico/src/net/filtering.c:341-357`), so it must be the
    /// SAME verdict the poll reports — including the local half, or a
    /// querier whose only match is a queryable on its own session polls
    /// `true` and is then told `true` again by a spurious registration
    /// fire.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener_seeded<Q: Storage>(
        &mut self,
        peer: &RemoteQueryablePeer<Q>,
        criterion: QuerierCriterion,
        local_matching: bool,
        sink: M,
    ) -> u64 {
        let matching_peer = peer.has_matching_for(&criterion).then_some(peer.voter());
        self.matching_watches
            .register(criterion, matching_peer, local_matching, sink)
    }

    /// R311y797 — re-evaluate every matching watch after a change this
    /// registry cannot see: a queryable declared or undeclared on THIS
    /// session. The remote half is read from this registry's own
    /// membership; `local_matching` supplies the local half, and receives
    /// the watch's whole criterion because the local answer depends on the
    /// querier's target too. Returns the number of watches that flipped.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn reevaluate_matching<Q: Storage>(
        &mut self,
        peer: &RemoteQueryablePeer<Q>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) -> usize {
        let held = RemoteQueryablePeer::<Q>::declared_ref(&peer.declared, &peer.keys);
        self.matching_watches.reevaluate(
            peer.voter(),
            |c| declared_answers(&held, c),
            local_matching,
        )
    }

    /// R311y799 — the queryable-plane twin of
    /// [`RemoteSubscriberRegistry::flush_declarations_on_link_loss`](crate::declare::subscriber::RemoteSubscriberRegistry::flush_declarations_on_link_loss);
    /// read that one for pico's arm, for why a purge needs no `peer` key (the
    /// side passed in is one session's), and for why the decl-listener surface
    /// stays silent. pico makes no distinction between the two planes here — its
    /// connection-dropped sweep drops SUBSCRIBER and QUERYABLE targets
    /// alike, because both live in the same target list.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss<Q: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) -> usize {
        let _ = &local_matching;
        let dropped = peer.forget();
        #[cfg(feature = "session-matching")]
        {
            let held = RemoteQueryablePeer::<Q>::declared_ref(&peer.declared, &peer.keys);
            self.matching_watches.reevaluate(
                peer.voter(),
                |c| declared_answers(&held, c),
                local_matching,
            );
        }
        dropped
    }

    /// R311kh — remove a matching-listener watch. Returns whether one
    /// was removed.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn undeclare_matching_listener(&mut self, id: u64) -> bool {
        self.matching_watches.unregister(id)
    }

    /// Number of registered matching-listener watches.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn matching_listener_len(&self) -> usize {
        self.matching_watches.len()
    }

    /// Route an inbound `Declare` envelope's inner body through the
    /// remote-queryable callbacks. Same scope rules as
    /// [`crate::declare::subscriber::RemoteSubscriberRegistry::dispatch_declare`]:
    /// only `DeclQueryable` / `UndeclQueryable` arms route here,
    /// others (Subscriber, Token, Kexpr, Final) are no-ops at this
    /// layer.
    /// R311gb (Track 2) — no-heap declaration fire: hand each installed
    /// `on_decl` observer the borrowed [`DeclView`]. The MCU no-heap
    /// fan-out SSOT; the wire path
    /// ([`dispatch_declare`](Self::dispatch_declare)) funnels through here
    /// after updating the `declared` table. Returns the count fired.
    pub fn dispatch_declared_borrowed(&mut self, view: &dyn DeclView) -> usize {
        self.observers.fire_declared(view)
    }

    /// R311gb (Track 2) — no-heap undeclaration fire: hand each installed
    /// `on_undecl` observer the bare `id`. Returns the count fired.
    pub fn dispatch_undeclared(&mut self, id: u64) -> usize {
        self.observers.fire_undeclared(id)
    }

    /// R311gb (Track 2) — `all(codec-declare, alloc)`-gated wire dispatch;
    /// updates the `alloc` `declared` table then funnels through the
    /// no-heap fire SSOT.
    ///
    /// S9a — `peer` is the declaring peer's side (its `declared` table), passed in
    /// so one table serves many sessions.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_declare_with_local(peer, body, peer_keyexpr_table, &|_| false)
    }

    /// R311y797 — [`Self::dispatch_declare`] with the SESSION-LOCAL half
    /// of the matching verdict supplied by the caller; the queryable-plane
    /// twin of the subscriber registry's `dispatch_declare_with_local`
    /// (R311y788).
    ///
    /// It is needed for the same reason that one is, and the failure it
    /// prevents is the same: a watch is a predicate over "does ANYTHING
    /// answer", so an inbound REMOTE undeclare that leaves a session-local
    /// queryable still answering must not flip the watch to `false`. The
    /// local half lives in a sibling observer field and is passed in
    /// rather than mirrored here, so the fact stays in one place.
    ///
    /// S9a — a `DeclQueryable` the peer's table has no room for, or whose keyexpr
    /// is longer than a row's text, is REFUSED: counted
    /// ([`RemoteQueryablePeer::refusals`]), not recorded and not announced, so what
    /// the application is told is what the table holds. The keyexpr resolves into
    /// a bounded buffer, so the fixed backing absorbs a declaration without the
    /// heap.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        match body {
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl) => {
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
                // R311y797 — the completeness rides the SAME insert, read
                // off this declaration's own `QueryableInfo` ext through
                // the production `read_queryable_info` SSOT. A re-declare
                // that only flips completeness (`false -> true`) therefore
                // updates the stored flag in place, which is exactly the
                // case upstream reuses the id for
                // (`build_declare_queryable_reply_with_id`, pico
                // `net/filtering.c:202`).
                let complete =
                    crate::queryable_info::read_queryable_info(decl.extensions.as_deref()).complete;
                self.apply_declared(peer, decl.id, resolved, complete, local_matching);
            }
            DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl) => {
                self.apply_undeclared(peer, undecl.id, local_matching);
            }
            // Other sub-variants do not reach this registry.
            _ => {}
        }
    }

    /// [`Self::dispatch_declare_with_local`] for a `Declare` the in-place receive
    /// path lends ([`IterationEvent::InPlace`]): the same two arms, refusals and
    /// fan-out over the declaration as it is decoded where its frame lies. The
    /// keyexpr is resolved by [`resolve_wireexpr_view`] and the completeness is
    /// read by the projection both forms share
    /// ([`crate::queryable_info::read_queryable_info_in`]); what is done with them
    /// is `apply_declared` for both.
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        feature = "rx-lent-control"
    ))]
    pub fn dispatch_declare_view_with_local<'a, 'f, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        body: &DeclareVariant<'f>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        match body {
            DeclareVariant::CodecZenohDeclQueryable(decl) => {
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
                let complete = crate::queryable_info::read_queryable_info_in(
                    crate::held_list::HeldList::entries(&decl.extensions),
                )
                .complete;
                self.apply_declared(peer, decl.id, resolved, complete, local_matching);
            }
            DeclareVariant::CodecZenohUndeclQueryable(undecl) => {
                self.apply_undeclared(peer, undecl.id, local_matching);
            }
            // Other sub-variants do not reach this registry.
            _ => {}
        }
    }

    /// What a declared peer queryable does once its keyexpr and completeness are
    /// read, whichever form carried the declaration: bind it in the peer's table
    /// (refusing and counting past the table's room or a row's text), fan it to the
    /// observers through the no-heap SSOT, and flip-fire the matching watches.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn apply_declared<Q: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        id: u64,
        resolved: &str,
        complete: bool,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        // Consumed only by the `session-matching` re-evaluation below.
        let _ = &local_matching;
        #[cfg(feature = "alloc")]
        let told_as = peer.told_as(resolved, complete);
        // A repeat is kept as an alias, whose rows may be taken at their first alias: one they
        // find no memory for is refused before anything of it is kept, as a declaration the
        // table has no room for, so no id stands that the application was not told of.
        #[cfg(feature = "alloc")]
        if told_as.is_some_and(|told| told != id)
            && !RemoteQueryablePeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys).take_rows()
        {
            RemoteQueryablePeer::<Q>::declared_mut(&mut peer.declared, &peer.keys).count_refused();
            return;
        }
        // R288 — track peer-declared queryable so
        // get_matching_status can consult the membership at
        // a later point. Late-arrival semantics — a
        // subsequent declare with the same id overwrites
        // the prior entry (peer renamed the keyexpr), which
        // matches zenoh-pico's same-id-replaces behaviour.
        let text = match key_text_within::<Q>(&peer.keys, resolved, peer.key_quota) {
            Ok(text) => text,
            Err(KeyUnkept::TooLong) => {
                peer.oversize = peer.oversize.saturating_add(1);
                return;
            }
            // No room where the rows keep their keys: dropped and counted as a declaration the
            // table has no room for, as zenoh-pico drops one its heap cannot hold.
            Err(KeyUnkept::NoRoom) => {
                RemoteQueryablePeer::<Q>::declared_mut(&mut peer.declared, &peer.keys)
                    .count_refused();
                return;
            }
        };
        // Past the room or the quota: refused and counted by the table, and announced to no
        // observer, so what they are told is what the table holds.
        let quota = peer.quota;
        if RemoteQueryablePeer::<Q>::declared_mut(&mut peer.declared, &peer.keys)
            .bind_within(
                id,
                DeclaredQueryable {
                    keyexpr: text,
                    complete,
                },
                |count| quota.admits(count),
            )
            .is_err()
        {
            return;
        }
        peer.changed();
        // A queryable the peer already declared with this completeness is not news: the row is
        // kept for a withdrawal by either id and the application hears of it once.
        #[cfg(feature = "alloc")]
        match told_as {
            Some(told) => {
                if told != id {
                    RemoteQueryablePeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys)
                        .insert(id, told);
                }
                return;
            }
            None => {
                RemoteQueryablePeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys).remove(id);
            }
        }
        // The key as the row just bound keeps it, so a holder that reads it past the call holds
        // its block rather than copy it.
        let view = BorrowedDecl {
            id,
            keyexpr: resolved,
            held: RemoteQueryablePeer::<Q>::declared_ref(&peer.declared, &peer.keys)
                .find(id)
                .and_then(|row| crate::bounded::KeyBacking::held(&row.keyexpr)),
        };
        self.dispatch_declared_borrowed(&view);
        // R311kh — membership changed: flip-fire the matching
        // watches (disjoint field borrows via the free-fn consult).
        #[cfg(feature = "session-matching")]
        {
            let held = RemoteQueryablePeer::<Q>::declared_ref(&peer.declared, &peer.keys);
            self.matching_watches.reevaluate(
                peer.voter(),
                |c| declared_answers(&held, c),
                local_matching,
            );
        }
    }

    /// What an undeclared peer queryable does, whichever form carried the
    /// undeclaration: drop the membership entry first (so a `get_matching_status`
    /// fired from inside the `on_undecl` chain observes the post-undeclare state;
    /// a missing id is counted and silent), fan it to the observers, and flip-fire the
    /// matching watches.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn apply_undeclared<Q: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        id: u64,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        let _ = &local_matching;
        // Whether another declaration still names the queryable `id` named, read before the row
        // goes and by reference (the receive of a record costs the heap nothing).
        #[cfg(feature = "alloc")]
        let remains = {
            let declared = RemoteQueryablePeer::<Q>::declared_ref(&peer.declared, &peer.keys);
            declared.find(id).is_some_and(|row| {
                declared.into_entries().any(|(other, held)| {
                    other != id
                        && held.complete == row.complete
                        && held.keyexpr.as_ref() == row.keyexpr.as_ref()
                })
            })
        };
        // An id the table does not hold changes nothing, so neither the observers nor the
        // matching watches hear of it and the counter stands.
        if RemoteQueryablePeer::<Q>::declared_mut(&mut peer.declared, &peer.keys)
            .unbind(id)
            .is_none()
        {
            peer.unknown_undeclares = peer.unknown_undeclares.saturating_add(1);
            return;
        }
        peer.changed();
        // Told gone when the last declaration of the queryable goes, under the id it was told
        // by (`RemoteSubscriberPeer::aliases` for the reading).
        #[cfg(feature = "alloc")]
        let report = {
            let told =
                RemoteQueryablePeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys).remove(id);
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
            let held = RemoteQueryablePeer::<Q>::declared_ref(&peer.declared, &peer.keys);
            self.matching_watches.reevaluate(
                peer.voter(),
                |c| declared_answers(&held, c),
                local_matching,
            );
        }
    }

    /// Drain a `Vec<NetworkMessage>` through [`Self::dispatch_declare`].
    /// Mirror of the sibling registries.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_messages_with_local(peer, messages, peer_keyexpr_table, &|_| false)
    }

    /// R311y797 — [`Self::dispatch_messages`] threading the session-local
    /// half through to [`Self::dispatch_declare_with_local`].
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        for message in messages {
            if let NetworkMessage::Declare(decl) = message {
                self.dispatch_declare_with_local(
                    peer,
                    &decl.body,
                    peer_keyexpr_table,
                    local_matching,
                );
            }
        }
    }

    /// `IterationEvent` adapter; mirror of the sibling registries.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_iteration_event_with_local(peer, event, peer_keyexpr_table, &|_| false)
    }

    /// R311y797 — [`Self::dispatch_iteration_event`] threading the
    /// session-local half; the entry point the observer fan uses, so an
    /// inbound frame's declarations re-evaluate against BOTH halves.
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        peer: &mut RemoteQueryablePeer<Q>,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&QuerierCriterion) -> bool,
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

        let mut peer = RemoteQueryablePeer::new();
        let other = peer.epoch();
        assert_eq!(other.load(Acquire), 0, "a new peer starts at zero");
        assert_eq!(peer.forget(), 0);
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
                    reg.peer.answers_query(key, complete_required),
                    reg.has_matching_for(
                        &QuerierCriterion::new(key, Locality::Remote, complete_required)
                            .expect("a short key")
                    ),
                    "{key} complete {complete_required}",
                );
            }
        }
        assert!(reg.peer.answers_query("home/door", false));
        assert!(!reg.peer.answers_query("home/other", false));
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
                            reg.peer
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
            .peer
            .has_matching_at("home/door", Locality::Remote, false, false));
        assert!(!reg
            .peer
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
    /// positive arm needs; `session-matching` forwards it, so every build
    /// that can ask this question runs this test.
    #[cfg(feature = "keyexpr-includes")]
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
