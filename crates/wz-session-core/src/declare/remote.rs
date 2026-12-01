// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The subscribers, queryables and liveliness tokens a peer declares, as one row
//! ([`PeerDeclaration`]), one peer
//! side ([`RemoteDeclPeer`]) and one application side ([`RemoteDeclTable`]), each step one body
//! over a kind given as a value ([`DeclKind`]). The `RemoteSubscriber*` and `RemoteQueryable*`
//! types wrap these and pass their kind, so a body has one instance per storage policy.
//!
//! The kind is passed, not held: a region's tables are made by zeroing them
//! ([`ZeroEmpty`](crate::bounded::ZeroEmpty)), and a held kind would read as one kind in both.

#[cfg(feature = "storage-profile")]
use crate::bounded::EpochCounter;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::bounded::KeyUnkept;
use crate::bounded::{Profile, Static, Storage};
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::id_map::key_text_within;
#[cfg(feature = "storage-profile")]
use crate::id_map::{IdMap, IdRead, PeerDeclaration, PeerDeclarations, PeerIds};
#[cfg(feature = "storage-profile")]
use crate::row_pool::PeerSlot;

#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::transport_profile::owned::DeclareOwnedVariant;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use wz_codecs::declare::DeclareViewVariant as DeclareVariant;

#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::decl_sink::BorrowedDecl;
use crate::decl_sink::{DeclObserverPair, DeclSink, DeclView, UndeclSink};
#[cfg(all(feature = "session-matching", feature = "alloc"))]
use crate::declare::matching::MatchingWatchList;
use crate::declare::{DefaultMatchingReport, MatchingReport};
#[cfg(feature = "storage-profile")]
use crate::locality::Locality;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::network_message::NetworkMessage;
use crate::registry_error::RegisterError;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::wireexpr_resolve::resolve_wireexpr_into;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::wireexpr_resolve::resolve_wireexpr_viewed;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::wireexpr_resolve::{KeyexprBuf, MappingSpaces};

#[cfg(feature = "storage-profile")]
use super::queryable::QuerierCriterion;
#[cfg(feature = "storage-profile")]
use super::subscriber::PublisherCriterion;

/// Which of a peer's declarations a table holds: what names the Declare variants it reads, the
/// slots its rows and their repeats are lent, and whether the peer's first declarations end, for
/// it, on the initial interest's final.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclKind {
    /// The subscribers the peer declared.
    Subscriber,
    /// The queryables the peer declared.
    Queryable,
    /// The liveliness tokens the peer declared, one row each, held by their own id: a token is
    /// told per token, so it keeps no repeats (`Self::repeats`).
    Token,
}

impl DeclKind {
    /// The slot the rows of this kind are lent.
    #[cfg(feature = "storage-profile")]
    const fn rows(self) -> PeerSlot {
        match self {
            Self::Subscriber => PeerSlot::Subscribers,
            Self::Queryable => PeerSlot::Queryables,
            Self::Token => PeerSlot::Tokens,
        }
    }

    /// The slot the repeats of this kind are lent: none for a token, which keeps none, as both
    /// references tell every token of a peer apart (`zenoh/src/api/session.rs` @
    /// `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id) {`).
    #[cfg(feature = "alloc")]
    const fn repeats(self) -> Option<PeerSlot> {
        match self {
            Self::Subscriber => Some(PeerSlot::SubRepeats),
            Self::Queryable => Some(PeerSlot::QueryableRepeats),
            Self::Token => None,
        }
    }

    /// Whether the initial interest's final ends the peer's first declarations of this kind: a
    /// write filter reads an absent subscriber as none only after it, and nothing waits on it for
    /// a queryable.
    #[cfg(all(
        feature = "codec-declare",
        any(feature = "alloc", feature = "storage-profile")
    ))]
    const fn waits_for_final(self) -> bool {
        matches!(self, Self::Subscriber)
    }
}

/// What a matching verdict depends on, of either kind: the watch key of a table's matching
/// listeners and what the session's own half of the verdict is asked about.
#[cfg(feature = "storage-profile")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Criterion {
    /// A publisher's: reached by any intersecting subscriber.
    Publisher(PublisherCriterion),
    /// A querier's: answered as [`QuerierCriterion`] states, completeness included.
    Querier(QuerierCriterion),
}

/// What the membership consult reads of a declared row, whichever storage policy holds it.
#[cfg(feature = "storage-profile")]
trait RowFacts {
    fn keyexpr(&self) -> &str;
    /// Read only by the inclusion test, which `keyexpr-includes` builds.
    #[cfg(feature = "keyexpr-includes")]
    fn complete(&self) -> bool;
}

#[cfg(feature = "storage-profile")]
impl<P: Storage> RowFacts for PeerDeclaration<P> {
    fn keyexpr(&self) -> &str {
        crate::bounded::KeyBacking::as_str(&self.keyexpr)
    }

    #[cfg(feature = "keyexpr-includes")]
    fn complete(&self) -> bool {
        self.complete
    }
}

/// Whether a declared row reaches an entity on `keyexpr` that admits peers as `locality` says.
///
/// Two rules, upstream's, and not the same predicate: an ordinary target needs a row whose keyexpr
/// INTERSECTS (zenoh `matching_status_local`'s `Queryables(false)` arm,
/// `zenoh/src/api/session.rs:1887-1890`; pico's `!ctx->is_complete` short-circuit,
/// `filtering.c:206`); `complete_required` needs a complete row whose keyexpr INCLUDES the
/// querier's (`session.rs:1891-1894`, pico `filtering.c:207`), and `remote_includes` the inclusion
/// alone (zenoh's router rule, `zenoh/src/net/routing/hat/broker/queries.rs` @
/// `ke.includes(key_expr)`). A subscriber's row is never complete and a publisher asks the first
/// rule only. pico's aggregate waiver has no counterpart: wz never sets the AG bit.
#[cfg(feature = "storage-profile")]
fn reach_of<'a, M, V>(
    declared: &M,
    keyexpr: &str,
    locality: Locality,
    complete_required: bool,
    remote_includes: bool,
) -> bool
where
    M: IdRead<'a, V>,
    V: RowFacts + 'a,
{
    // The entity's own locality gates this half before the rows are read: one that admits no
    // peer is reached by none (pico `_z_write_filter_peer_allowed`, `net/filtering.c:66`).
    if !locality.allows_remote() {
        return false;
    }
    // On the fixed backing a keyexpr deeper than the chunk bound matches nothing; the matcher
    // applies that bound itself, on both arms.
    if complete_required || remote_includes {
        #[cfg(feature = "keyexpr-includes")]
        {
            IdRead::into_entries(*declared).any(|(_, candidate)| {
                (candidate.complete() || !complete_required)
                    && crate::keyexpr_match::keyexpr_includes(candidate.keyexpr(), keyexpr)
            })
        }
        // `session-matching` forwards `keyexpr-includes`, and the inclusion is asked only by a
        // querier's criterion or a caller that names it, so this arm answers a build that can
        // ask nothing of it.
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

/// Whether the rows reach the entity `criterion` describes: a publisher by [`reach_of`]'s first
/// rule, a querier by the rule its target and its rule of inclusion name. A free function, as the
/// re-evaluation reads the rows while the watch list is borrowed mutably.
#[cfg(feature = "session-matching")]
fn declared_reach<'a, M, V>(declared: &M, criterion: &Criterion) -> bool
where
    M: IdRead<'a, V>,
    V: RowFacts + 'a,
{
    match criterion {
        Criterion::Publisher(publisher) => reach_of(
            declared,
            &publisher.keyexpr,
            publisher.locality,
            false,
            false,
        ),
        Criterion::Querier(querier) => reach_of(
            declared,
            &querier.keyexpr,
            querier.locality,
            querier.complete_required,
            querier.remote_includes,
        ),
    }
}

/// What ONE peer has declared of one kind to this session: the table a peer writes. The kind is
/// passed to every method that reads or writes the rows, which are lent the kind's slots.
pub struct RemoteDeclPeer<P: Storage = Profile> {
    /// The peer's declarations, `{id -> (keyexpr, completeness)}`: a `HashMap` on the growable
    /// backing and, on the fixed one, a table of [`crate::caps::MAX_REMOTE_DECLS`] rows whose full
    /// state refuses a NEW id, counts it, and announces nothing for it.
    #[cfg(feature = "storage-profile")]
    declared: PeerDeclarations<P>,
    /// The most declarations `declared` holds (`MAX_REMOTE_DECLS`): what the creator of the
    /// session's tables resolved ([`Self::limit_to`]), the build's value until it does.
    #[cfg(feature = "storage-profile")]
    quota: crate::limits::MaxRemoteDeclsHeld,
    /// The longest keyexpr a row holds (`MAX_KEYEXPR_BYTES`): what the creator of the session's
    /// tables resolved ([`Self::limit_keys_to`]), the build's value until it does. A declaration
    /// whose keyexpr is longer is refused and counted in `oversize`.
    #[cfg(feature = "storage-profile")]
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// Declarations refused because their keyexpr is longer than a row's text. Counted with the
    /// table's own refusals.
    #[cfg(feature = "storage-profile")]
    oversize: u32,
    /// Undeclarations that named an id the table does not hold ([`Self::unknown_undeclares`]).
    #[cfg(feature = "storage-profile")]
    unknown_undeclares: u32,
    /// Where the rows keep their keys ([`Storage::Keys`]): the session's key arena on the lent
    /// policy ([`Self::keep_keys_in`]). A declaration whose key finds no room there is dropped and
    /// counted with the table's refusals.
    #[cfg(feature = "storage-profile")]
    keys: P::Keys,
    /// Whether the peer has ended its initial declarations: it sent the `DeclareFinal` of the
    /// initial interest ([`crate::extbound::INITIAL_INTEREST_ID`]). Until then `declared` is what
    /// has ARRIVED, not what the peer holds. Set only for a kind that waits for it; cleared with
    /// the table when the link is lost.
    #[cfg(feature = "storage-profile")]
    initial_final: bool,
    /// Moves after every change to `declared`: a shared counter on a policy that can share one
    /// ([`crate::declare::DeclEpoch`]), nothing on one that cannot.
    #[cfg(feature = "storage-profile")]
    epoch: P::Epoch,
    /// The declarations that name an entity the peer had already declared under another id,
    /// `{id -> the id the application was told it under}`. A peer says one entity twice when it
    /// announces it and then answers an interest for it, and the application is told it once:
    /// upstream's hat holds one registration per face and resource
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn register_subscriber`). A change of
    /// completeness is news and is told.
    #[cfg(feature = "alloc")]
    aliases: crate::id_map::DeclaredAliases<P>,
    /// The vote this peer's declarations give the matching watches of the application half it is
    /// dispatched with: a half several faces share counts each face's peer apart. A build that
    /// shares no half keeps none (`Self::voter`).
    #[cfg(all(feature = "shared-application-half", feature = "session-matching"))]
    voter: crate::declare::matching::MatchingVoter,
    /// Names the policy where no field above does. Zero-sized.
    _policy: core::marker::PhantomData<P>,
}

impl<P: Storage> Default for RemoteDeclPeer<P> {
    fn default() -> Self {
        Self {
            #[cfg(feature = "storage-profile")]
            declared: PeerDeclarations::<P>::default(),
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

// SAFETY: of a policy whose peer's tables are empty at zero bytes (`ZeroTables`), at all zero bytes:
// the declarations are its ids table and the repeats its table of aliases (both `ZeroEmpty`); the
// bounds are `Limited` (`ZeroEmpty`), bounds of nothing until the session states them; the key arena
// handle is its key handle of none; every count is zero, the initial final not yet seen is
// `false`, the epoch is its epoch of zero bytes and the matching voter is `MatchingVoter::SOLE`.
unsafe impl<P: crate::bounded::ZeroTables> crate::bounded::ZeroEmpty for RemoteDeclPeer<P> {}

#[cfg(feature = "storage-profile")]
impl<P: crate::bounded::LaidOut> RemoteDeclPeer<P> {
    /// Where a table at `at` keeps its handle to the key arena: the key line of a description
    /// ([`place_region`](crate::key_arena::place_region)) that hands it the arena.
    pub const fn key_line(at: usize) -> usize {
        at.wrapping_add(core::mem::offset_of!(Self, keys))
    }
}

impl RemoteDeclPeer<Static> {
    /// A peer of the static policy that has declared nothing. `const`, so a session slot that
    /// holds one can be a `static`.
    pub const fn new_static() -> Self {
        Self {
            #[cfg(feature = "storage-profile")]
            declared: Static::ids(),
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

#[cfg(all(feature = "storage-profile", feature = "peer-row-pools"))]
impl RemoteDeclPeer<crate::bounded::Lent> {
    /// The rows of the peer's declarations, as a table of their own that keeps them where they
    /// lie in the session's pool and their keys in its key arena, held to the same quotas; this
    /// table is left holding none and taking rows of the same pool, its refusals kept. What a face
    /// that went still owes, apart from the tables it held.
    pub fn split_off(&mut self) -> Self {
        Self {
            declared: self.declared.split_off(),
            quota: self.quota,
            key_quota: self.key_quota,
            oversize: 0,
            unknown_undeclares: 0,
            keys: self.keys,
            initial_final: false,
            epoch: Default::default(),
            #[cfg(feature = "alloc")]
            aliases: crate::id_map::DeclaredAliases::default(),
            #[cfg(all(feature = "shared-application-half", feature = "session-matching"))]
            voter: crate::declare::matching::MatchingVoter::SOLE,
            _policy: core::marker::PhantomData,
        }
    }
}

#[cfg(all(
    feature = "storage-profile",
    feature = "alloc",
    target_has_atomic = "64"
))]
impl RemoteDeclPeer<crate::bounded::Heap> {
    /// The counter that moves after every change to what this peer has declared, to be read
    /// without this table's lock; see [`crate::declare::DeclEpoch`].
    pub fn epoch(&self) -> crate::declare::DeclEpoch {
        self.epoch.clone()
    }
}

impl<P: Storage> RemoteDeclPeer<P> {
    /// Give this peer a vote no other peer half has: a peer of the static policy, or one laid out
    /// in zeroed bytes, starts with the voter every such peer shares, and the faces of one shared
    /// application half must be counted apart.
    #[cfg(all(feature = "shared-application-half", feature = "session-matching"))]
    pub(crate) fn vote_apart(&mut self) {
        self.voter = crate::declare::matching::MatchingVoter::next();
    }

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

    /// Whether the peer has ended its initial declarations, which is what makes an absent entity
    /// mean none: before it, a declaration may simply not have arrived.
    #[cfg(feature = "storage-profile")]
    pub fn initial_declarations_final(&self) -> bool {
        self.initial_final
    }

    /// A `DeclareFinal` of interest `interest_id` arrived, in either form a frame's records take:
    /// only the initial interest's ends the peer's first burst of declarations. The counter moves,
    /// because an answer kept against it (a write filter's) changes with this.
    #[cfg(all(
        feature = "codec-declare",
        any(feature = "alloc", feature = "storage-profile")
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

    /// How many declarations of `kind` the peer holds now.
    #[cfg(feature = "storage-profile")]
    pub fn declared_count(&self, kind: DeclKind) -> usize {
        Self::declared_ref(&self.declared, &self.keys, kind).count()
    }

    /// The declarations of `kind` as `(id, resolved_keyexpr)` pairs, in no stated order.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared(&self, kind: DeclKind) -> impl Iterator<Item = (u64, &str)> + '_ {
        Self::declared_ref(&self.declared, &self.keys, kind)
            .into_entries()
            .map(|(id, row)| (id, row.keyexpr.as_ref()))
    }

    /// [`Self::iter_declared`] with the key of the session's key arena each key is the whole text
    /// of, when its row keeps it there ([`crate::bounded::KeyBacking::held`]).
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared_held(
        &self,
        kind: DeclKind,
    ) -> impl Iterator<Item = (u64, &str, Option<&crate::key_arena::KeyRef>)> + '_ {
        Self::declared_ref(&self.declared, &self.keys, kind)
            .into_entries()
            .map(|(id, row)| {
                (
                    id,
                    row.keyexpr.as_ref(),
                    crate::bounded::KeyBacking::held(&row.keyexpr),
                )
            })
    }

    /// [`Self::iter_declared`] with each row's completeness, which a subscriber's leaves `false`.
    #[cfg(feature = "storage-profile")]
    pub fn iter_declared_info(
        &self,
        kind: DeclKind,
    ) -> impl Iterator<Item = (u64, &str, bool)> + '_ {
        Self::declared_ref(&self.declared, &self.keys, kind)
            .into_entries()
            .map(|(id, row)| (id, row.keyexpr.as_ref(), row.complete))
    }

    /// Hold the peer's table to the `MAX_REMOTE_DECLS` the creator of the session's tables
    /// resolved: a declaration of a NEW id that would leave more than `quota` admits is refused
    /// and counted as a full table refuses it ([`Self::refusals`]); those held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, quota: crate::limits::MaxRemoteDeclsHeld) {
        self.quota = quota;
    }

    /// Hold the peer's table to the `MAX_KEYEXPR_BYTES` the creator of the session's tables
    /// resolved: a declaration whose keyexpr is longer than `quota` admits is refused and counted
    /// ([`Self::refusals`]); those held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.key_quota = quota;
    }

    /// The quota the peer's declared keyexprs are held to (`MAX_KEYEXPR_BYTES`).
    #[cfg(feature = "storage-profile")]
    pub fn key_quota(&self) -> crate::limits::MaxKeyexprBytesHeld {
        self.key_quota
    }

    /// Keep the keys of the rows the peer declares from here on in `keys`: the session's key
    /// arena, on the lent policy. Rows lent from the space the keys before name are given back
    /// first, through them, as no other keys reach them; rows a table keeps itself are kept.
    #[cfg(feature = "storage-profile")]
    pub fn keep_keys_in(&mut self, kind: DeclKind, keys: P::Keys) {
        self.release(kind);
        self.keys = keys;
    }

    /// The quota the peer's table is held to (`MAX_REMOTE_DECLS`).
    #[cfg(feature = "storage-profile")]
    pub fn quota(&self) -> crate::limits::MaxRemoteDeclsHeld {
        self.quota
    }

    /// How many declarations this peer's table refused: for a NEW id because it was full or held
    /// its quota ([`Self::limit_to`]), for a keyexpr longer than a row's text, or for a key that
    /// found no room. Zero on the growable backing while no quota is stated.
    #[cfg(feature = "storage-profile")]
    pub fn refusals(&self, kind: DeclKind) -> u32 {
        Self::declared_ref(&self.declared, &self.keys, kind)
            .refusals()
            .saturating_add(self.oversize)
    }

    /// How many undeclarations named an id this peer's table does not hold. Each changed nothing
    /// and was told to no observer, as upstream drops it
    /// (`zenoh/src/api/session.rs` @ `Undeclare Subscriber for unknown id`;
    /// `vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_undeclares(`).
    /// Kept when the table is forgotten.
    #[cfg(feature = "storage-profile")]
    pub fn unknown_undeclares(&self) -> u32 {
        self.unknown_undeclares
    }

    /// Whether a declaration of `kind` reaches an entity on `keyexpr` that admits peers as
    /// `locality` says, by the rule `complete_required` and `remote_includes` name (`reach_of`):
    /// a poll asks it with the keyexpr borrowed, so nothing is copied and nothing refused. Out of
    /// line: every kind's table and every judge of a filter asks it, by one body for each policy.
    #[cfg(feature = "storage-profile")]
    #[inline(never)]
    pub fn reaches(
        &self,
        kind: DeclKind,
        keyexpr: &str,
        locality: Locality,
        complete_required: bool,
        remote_includes: bool,
    ) -> bool {
        reach_of(
            &Self::declared_ref(&self.declared, &self.keys, kind),
            keyexpr,
            locality,
            complete_required,
            remote_includes,
        )
    }

    /// Drop everything the peer declared of `kind`, in place; the refusal count is kept. Returns
    /// how many declarations were dropped.
    #[cfg(feature = "storage-profile")]
    pub fn forget(&mut self, kind: DeclKind) -> usize {
        let dropped = {
            let mut declared = Self::declared_mut(&mut self.declared, &self.keys, kind);
            let dropped = declared.count();
            declared.reset();
            dropped
        };
        #[cfg(feature = "alloc")]
        if let Some(mut aliases) = Self::aliases_mut(&mut self.aliases, &self.keys, kind) {
            aliases.clear();
        }
        // A reconnected peer declares again from the start and ends it again.
        self.initial_final = false;
        self.changed();
        dropped
    }

    /// The id the application was told the entity on `key` of completeness `complete` under, when
    /// the peer already holds it, under `id` itself or under another id: a declaration of it adds
    /// nothing the application has not heard.
    #[cfg(all(
        feature = "storage-profile",
        feature = "alloc",
        feature = "codec-declare"
    ))]
    fn told_as(&self, kind: DeclKind, key: &str, complete: bool) -> Option<u64> {
        Self::declared_ref(&self.declared, &self.keys, kind)
            .into_entries()
            .find(|(_, held)| held.complete == complete && held.keyexpr.as_ref() == key)
            .map(|(other, _)| {
                Self::aliases_ref(&self.aliases, &self.keys, kind)
                    .and_then(|aliases| aliases.told_as(other))
                    .unwrap_or(other)
            })
    }
}

/// The peer's tables lent the space its keys name for the kind's slots: the one place a view of
/// each is made. A table and the keys are borrowed apart, so the peer's other fields stay usable
/// beside a view.
#[cfg(feature = "storage-profile")]
impl<P: Storage> RemoteDeclPeer<P> {
    /// The declarations lent their space, to bind and unbind.
    fn declared_mut<'a>(
        declared: &'a mut PeerDeclarations<P>,
        keys: &'a P::Keys,
        kind: DeclKind,
    ) -> <PeerDeclarations<P> as PeerIds<PeerDeclaration<P>, P::Keys>>::Mut<'a> {
        // SAFETY: the table's rows lie only in the space its keys name for its kind's slot, the
        // owner is passed that kind on every call, and `keep_keys_in` gives every row back through
        // the old keys before it changes them, so the keys lend the table the space its rows lie in.
        unsafe { PeerIds::lend(declared, keys, kind.rows()) }
    }

    /// The declarations lent their space, to read.
    fn declared_ref<'a>(
        declared: &'a PeerDeclarations<P>,
        keys: &'a P::Keys,
        kind: DeclKind,
    ) -> <PeerDeclarations<P> as PeerIds<PeerDeclaration<P>, P::Keys>>::Ref<'a> {
        // SAFETY: as `declared_mut`'s.
        unsafe { PeerIds::lend_ref(declared, keys, kind.rows()) }
    }

    /// The repeats lent their space, to record and forget.
    #[cfg(feature = "alloc")]
    fn aliases_mut<'a>(
        aliases: &'a mut crate::id_map::DeclaredAliases<P>,
        keys: &'a P::Keys,
        kind: DeclKind,
    ) -> Option<crate::id_map::LentAliases<'a, P>> {
        let slot = kind.repeats()?;
        // SAFETY: as `declared_mut`'s.
        Some(unsafe { aliases.lend(keys, slot) })
    }

    /// The repeats lent their space, to read.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    fn aliases_ref<'a>(
        aliases: &'a crate::id_map::DeclaredAliases<P>,
        keys: &'a P::Keys,
        kind: DeclKind,
    ) -> Option<crate::id_map::LentAliasesRef<'a, P>> {
        let slot = kind.repeats()?;
        // SAFETY: as `declared_mut`'s.
        Some(unsafe { aliases.lend_ref(keys, slot) })
    }

    /// The rows of `kind`, to read: what another table of the peer's declarations that keeps its
    /// own rule over them (the tokens') reads them through.
    pub(super) fn rows(
        &self,
        kind: DeclKind,
    ) -> <PeerDeclarations<P> as PeerIds<PeerDeclaration<P>, P::Keys>>::Ref<'_> {
        Self::declared_ref(&self.declared, &self.keys, kind)
    }

    /// The rows of `kind`, to unbind; a binding goes through [`Self::bind`].
    pub(super) fn rows_mut(
        &mut self,
        kind: DeclKind,
    ) -> <PeerDeclarations<P> as PeerIds<PeerDeclaration<P>, P::Keys>>::Mut<'_> {
        Self::declared_mut(&mut self.declared, &self.keys, kind)
    }

    /// Count a declaration whose keyexpr was longer than a composed key holds, with the refusals.
    #[cfg(feature = "codec-declare")]
    pub(super) fn count_oversize(&mut self) {
        self.oversize = self.oversize.saturating_add(1);
    }

    /// Bind `id` in the rows of `kind` to `resolved`, of completeness `complete`, replacing what it
    /// held: whether it was bound. Refused and counted past the table's room or quota, for a
    /// keyexpr longer than a row's text, and for a key the rows' key space has no room for, as
    /// zenoh-pico drops one its heap cannot hold. The one bind of every kind's rows.
    #[cfg(feature = "codec-declare")]
    #[inline(never)]
    pub(super) fn bind(&mut self, kind: DeclKind, id: u64, resolved: &str, complete: bool) -> bool {
        let text = match key_text_within::<P>(&self.keys, resolved, self.key_quota) {
            Ok(text) => text,
            Err(KeyUnkept::TooLong) => {
                self.count_oversize();
                return false;
            }
            Err(KeyUnkept::NoRoom) => {
                Self::declared_mut(&mut self.declared, &self.keys, kind).count_refused();
                return false;
            }
        };
        let quota = self.quota;
        Self::declared_mut(&mut self.declared, &self.keys, kind)
            .bind_within(
                id,
                PeerDeclaration {
                    keyexpr: text,
                    complete,
                },
                |count| quota.admits(count),
            )
            .is_ok()
    }

    /// Give every lent row back through the keys that name its space; rows a table keeps itself
    /// are kept. What the owner of a table of `kind` does before it drops it.
    pub fn release(&mut self, kind: DeclKind) {
        // SAFETY: as `declared_mut`'s.
        unsafe {
            PeerIds::release(&mut self.declared, &self.keys, kind.rows());
        }
        #[cfg(feature = "alloc")]
        if let Some(slot) = kind.repeats() {
            // SAFETY: as `declared_mut`'s.
            unsafe {
                self.aliases.release(&self.keys, slot);
            }
        }
    }
}

/// The application's half: the observer lists and the matching watches of one kind. Nothing a
/// peer writes is here.
pub struct RemoteDeclTable<
    D: DeclSink,
    U: UndeclSink,
    P: Storage = Profile,
    M: MatchingReport = DefaultMatchingReport,
> {
    /// The observer lists (`on_decl` and `on_undecl`, install and fire), the one pair every
    /// remote-declaration table composes.
    observers: DeclObserverPair<D, U, P>,
    /// The matching listeners (pico `Z_FEATURE_MATCHING`): re-evaluated against the peer's rows on
    /// every change, each watch's sink fired on a verdict flip.
    ///
    /// A table that serves several peers keeps each watch's votes by peer ([`RemoteDeclPeer`]'s
    /// voter): a re-evaluation records the vote of the peer whose declaration just arrived, and
    /// the verdict is the union of the votes and the session's own entities. A build that shares
    /// no half (`shared-application-half` off) judges a watch by the peer re-evaluated last.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    matching_watches: MatchingWatchList<M, Criterion>,
    /// The sink type of a build with no matching listener, which keeps none.
    #[cfg(not(all(feature = "session-matching", feature = "alloc")))]
    matching_watches: core::marker::PhantomData<M>,
}

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> Default
    for RemoteDeclTable<D, U, P, M>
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

/// The lines a region's description holds for one [`RemoteDeclTable`] of the region policy: its
/// watchers'.
pub const REMOTE_DECL_TABLE_LINES: usize = crate::decl_sink::DECL_OBSERVER_LINES;

// SAFETY: of the region policy, at all zero bytes: the watchers are a `DeclObserverPair` of the
// region policy (`ZeroEmpty`); the matching watches a `MatchingWatchList` of none (`ZeroEmpty`) or no
// field at all. Nothing drops a value, every list holding none.
unsafe impl<D: DeclSink, U: UndeclSink, M: MatchingReport> crate::bounded::ZeroEmpty
    for RemoteDeclTable<D, U, crate::bounded::Region, M>
{
}

impl<D: DeclSink, U: UndeclSink, P: crate::bounded::LaidOut, M: MatchingReport>
    RemoteDeclTable<D, U, P, M>
{
    /// The description of a table at `at` and, in a region, its watchers'
    /// [`DeclObserverRows`](crate::decl_sink::DeclObserverRows) at `rows`: its pair's lines.
    pub const fn places(
        at: usize,
        rows: usize,
    ) -> crate::bounded::RegionLines<REMOTE_DECL_TABLE_LINES> {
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
    RemoteDeclTable<D, U, crate::bounded::OnUse, M>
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

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> RemoteDeclTable<D, U, P, M> {
    /// Hold each observer list to the `MAX_DECL_OBSERVERS` its creator resolved
    /// ([`crate::decl_sink::DeclObserverPair::limit_to`]).
    pub fn limit_observers_to(&mut self, quota: crate::limits::MaxDeclObserversHeld) {
        self.observers.limit_to(quota);
    }

    /// Install a [`DeclSink`] observer; duplicates are allowed and fire in registration order.
    /// Returns the table-local observer id for [`Self::remove_declared_sink`].
    pub fn on_declared_sink(&mut self, sink: D) -> Result<u64, RegisterError> {
        self.observers.install_decl(sink)
    }

    /// Install an [`UndeclSink`] observer. Returns the table-local observer id for
    /// [`Self::remove_undeclared_sink`].
    pub fn on_undeclared_sink(&mut self, sink: U) -> Result<u64, RegisterError> {
        self.observers.install_undecl(sink)
    }

    /// Remove the declaration observer keyed by `id`; whether one was removed.
    pub fn remove_declared_sink(&mut self, id: u64) -> bool {
        self.observers.uninstall_decl(id)
    }

    /// Remove the undeclaration observer keyed by `id`; whether one was removed.
    pub fn remove_undeclared_sink(&mut self, id: u64) -> bool {
        self.observers.uninstall_undecl(id)
    }

    /// Number of installed declaration observers.
    pub fn on_decl_len(&self) -> usize {
        self.observers.decl_len()
    }

    /// Number of installed undeclaration observers.
    pub fn on_undecl_len(&self) -> usize {
        self.observers.undecl_len()
    }

    /// Register a matching listener under `criterion`, seeded with the verdict the poll reports
    /// now: the peer's rows of `kind` or `local_matching`, the session's own half. pico fires
    /// `true` at registration when already matching
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `z_result_t _z_write_filter_ctx_add_callback(`),
    /// so the seed is the same verdict or the two disagree about the instant the listener was
    /// made.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn declare_matching_listener_seeded<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &RemoteDeclPeer<Q>,
        criterion: Criterion,
        local_matching: bool,
        sink: M,
    ) -> u64 {
        let held = RemoteDeclPeer::<Q>::declared_ref(&peer.declared, &peer.keys, kind);
        let matching_peer = declared_reach(&held, &criterion).then_some(peer.voter());
        self.matching_watches
            .register(criterion, matching_peer, local_matching, sink)
    }

    /// Re-evaluate every matching watch after a change this table cannot see: an entity declared
    /// or undeclared on THIS session. The remote half is read from the peer's rows of `kind`,
    /// `local_matching` gives the local half. Returns the number of watches that flipped.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn reevaluate_matching<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &RemoteDeclPeer<Q>,
        local_matching: &dyn Fn(&Criterion) -> bool,
    ) -> usize {
        let held = RemoteDeclPeer::<Q>::declared_ref(&peer.declared, &peer.keys, kind);
        self.matching_watches
            .reevaluate(peer.voter(), |c| declared_reach(&held, c), local_matching)
    }

    /// The peer's link died: drop every declaration of `kind` it had made and re-evaluate the
    /// matching watches. Returns the number of declarations dropped.
    ///
    /// pico's connection-dropped arm drops ALL of that peer's write-filter targets in one sweep
    /// and then updates the filter's state
    /// (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `case _Z_INTEREST_MSG_TYPE_CONNECTION_DROPPED: {`); the side passed in is one session's,
    /// so all of it is that peer's. The observers are not told:
    /// pico's arm touches the filter targets and nothing else.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn flush_declarations_on_link_loss<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        local_matching: &dyn Fn(&Criterion) -> bool,
    ) -> usize {
        let _ = &local_matching;
        let dropped = peer.forget(kind);
        #[cfg(feature = "session-matching")]
        {
            let held = RemoteDeclPeer::<Q>::declared_ref(&peer.declared, &peer.keys, kind);
            self.matching_watches.reevaluate(
                peer.voter(),
                |c| declared_reach(&held, c),
                local_matching,
            );
        }
        dropped
    }

    /// Remove a matching-listener watch; whether one was removed.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn undeclare_matching_listener(&mut self, id: u64) -> bool {
        self.matching_watches.unregister(id)
    }

    /// Number of registered matching-listener watches.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub fn matching_listener_len(&self) -> usize {
        self.matching_watches.len()
    }

    /// Hand each installed `on_decl` observer the borrowed [`DeclView`]; the count fired.
    pub fn dispatch_declared_borrowed(&mut self, view: &dyn DeclView) -> usize {
        self.observers.fire_declared(view)
    }

    /// Hand each installed `on_undecl` observer the bare `id`; the count fired.
    pub fn dispatch_undeclared(&mut self, id: u64) -> usize {
        self.observers.fire_undeclared(id)
    }

    /// Route an inbound `Declare` body through the table of `kind`: its declaration and its
    /// undeclaration are applied, every other variant is another table's. A keyexpr that does not
    /// resolve yet drops the declaration; one longer than a composed key is refused and counted.
    /// `local_matching` is the session's own half of every matching verdict, so a watch held by a
    /// local entity is not flipped by an unrelated remote undeclaration.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&Criterion) -> bool,
    ) {
        // The completeness rides the same insert, read off the declaration's own `QueryableInfo`
        // ext: a re-declaration that only changes it updates the row in place, the case upstream
        // reuses the id for (pico `net/filtering.c:202`).
        let (id, wire, complete) = match (kind, body) {
            (DeclKind::Subscriber, DeclareOwnedVariant::CodecZenohDeclSubscriber(decl)) => {
                (decl.id, &decl.keyexpr.body, false)
            }
            (DeclKind::Queryable, DeclareOwnedVariant::CodecZenohDeclQueryable(decl)) => (
                decl.id,
                &decl.keyexpr.body,
                crate::queryable_info::read_queryable_info(decl.extensions.as_deref()).complete,
            ),
            (DeclKind::Subscriber, DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl)) => {
                self.apply_undeclared(kind, peer, undecl.id, local_matching);
                return;
            }
            (DeclKind::Queryable, DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl)) => {
                self.apply_undeclared(kind, peer, undecl.id, local_matching);
                return;
            }
            _ => return,
        };
        let peer_keyexpr_table: MappingSpaces<'a, PS, OS> = peer_keyexpr_table.into();
        let mut composed = KeyexprBuf::new();
        let resolved = match resolve_wireexpr_into(wire, peer_keyexpr_table, &mut composed) {
            Ok(Some(s)) => s,
            Ok(None) => return,
            Err(_) => {
                peer.oversize = peer.oversize.saturating_add(1);
                return;
            }
        };
        self.apply_declared(kind, peer, id, resolved, complete, local_matching);
    }

    /// [`Self::dispatch_declare_with_local`] for a `Declare` the in-place receive path lends
    /// ([`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)): the same arms, refusals and fan-out over the declaration as
    /// it is decoded where its frame lies. Only the reading differs.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_declare_view_with_local<'a, 'f, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        body: &DeclareVariant<'f>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&Criterion) -> bool,
    ) {
        let (id, wire, complete) = match (kind, body) {
            (DeclKind::Subscriber, DeclareVariant::CodecZenohDeclSubscriber(decl)) => {
                (decl.id, &decl.keyexpr.body, false)
            }
            (DeclKind::Queryable, DeclareVariant::CodecZenohDeclQueryable(decl)) => (
                decl.id,
                &decl.keyexpr.body,
                crate::queryable_info::read_queryable_info_of(crate::ext_view::walked(
                    decl.extensions.as_ref(),
                ))
                .complete,
            ),
            (DeclKind::Subscriber, DeclareVariant::CodecZenohUndeclSubscriber(undecl)) => {
                self.apply_undeclared(kind, peer, undecl.id, local_matching);
                return;
            }
            (DeclKind::Queryable, DeclareVariant::CodecZenohUndeclQueryable(undecl)) => {
                self.apply_undeclared(kind, peer, undecl.id, local_matching);
                return;
            }
            _ => return,
        };
        let peer_keyexpr_table: MappingSpaces<'a, PS, OS> = peer_keyexpr_table.into();
        let mut composed = KeyexprBuf::new();
        let resolved = match resolve_wireexpr_viewed(wire, peer_keyexpr_table, &mut composed) {
            Ok(Some(s)) => s,
            Ok(None) => return,
            Err(_) => {
                peer.oversize = peer.oversize.saturating_add(1);
                return;
            }
        };
        self.apply_declared(kind, peer, id, resolved, complete, local_matching);
    }

    /// What a declaration does once its keyexpr and completeness are read, whichever form carried
    /// it: bind it in the peer's rows (refusing and counting past the room, the quota or a row's
    /// text), tell the observers once per entity, and flip-fire the matching watches.
    // Out of line where a peer's rows are inline (no `peer-row-pools`), whose case read smaller
    // with it; inline where they are pooled, whose case read larger by the body it made.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cfg_attr(not(feature = "peer-row-pools"), inline(never))]
    fn apply_declared<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        id: u64,
        resolved: &str,
        complete: bool,
        local_matching: &dyn Fn(&Criterion) -> bool,
    ) {
        // Consumed only by the `session-matching` re-evaluation below.
        let _ = &local_matching;
        #[cfg(feature = "alloc")]
        let told_as = peer.told_as(kind, resolved, complete);
        // A repeat is kept as an alias, whose rows may be taken at their first alias: one they
        // find no memory for is refused before anything of it is kept, as a declaration the
        // table has no room for, so no id stands that the application was not told of.
        #[cfg(feature = "alloc")]
        if told_as.is_some_and(|told| told != id)
            && !RemoteDeclPeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys, kind)
                .is_some_and(|mut aliases| aliases.take_rows())
        {
            RemoteDeclPeer::<Q>::declared_mut(&mut peer.declared, &peer.keys, kind).count_refused();
            return;
        }
        // A declaration of an id already held replaces it, as zenoh-pico's does. Past the room
        // or the quota it is refused and counted by the table, and announced to no observer, so
        // what they are told is what the table holds.
        if !peer.bind(kind, id, resolved, complete) {
            return;
        }
        peer.changed();
        // An entity the peer already declared with this completeness is not news: the row is
        // kept for a withdrawal by either id and the application hears of it once.
        #[cfg(feature = "alloc")]
        match told_as {
            Some(told) => {
                if told != id {
                    if let Some(mut aliases) =
                        RemoteDeclPeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys, kind)
                    {
                        aliases.insert(id, told);
                    }
                }
                return;
            }
            None => {
                if let Some(mut aliases) =
                    RemoteDeclPeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys, kind)
                {
                    aliases.remove(id);
                }
            }
        }
        // The key as the row just bound keeps it, so a holder that reads it past the call holds
        // its block rather than copy it.
        let view = BorrowedDecl {
            id,
            keyexpr: resolved,
            held: RemoteDeclPeer::<Q>::declared_ref(&peer.declared, &peer.keys, kind)
                .find(id)
                .and_then(|row| crate::bounded::KeyBacking::held(&row.keyexpr)),
        };
        self.dispatch_declared_borrowed(&view);
        // The rows changed: flip-fire the matching watches. Disjoint field borrows: the watch
        // list is `&mut`, the rows are read through the free-function consult.
        #[cfg(feature = "session-matching")]
        {
            let held = RemoteDeclPeer::<Q>::declared_ref(&peer.declared, &peer.keys, kind);
            self.matching_watches.reevaluate(
                peer.voter(),
                |c| declared_reach(&held, c),
                local_matching,
            );
        }
    }

    /// What an undeclaration does, whichever form carried it: drop the row first (so a poll fired
    /// from inside the `on_undecl` chain observes the state after it; a missing id is counted and
    /// silent), tell the observers when the entity's last declaration goes, and flip-fire the
    /// matching watches.
    // Out of line: the owned and the lent forms of an undeclaration both apply it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[inline(never)]
    fn apply_undeclared<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        id: u64,
        local_matching: &dyn Fn(&Criterion) -> bool,
    ) {
        let _ = &local_matching;
        // Whether another declaration still names the entity `id` named, read before the row
        // goes and by reference (the receive of a record costs the heap nothing).
        #[cfg(feature = "alloc")]
        let remains = {
            let declared = RemoteDeclPeer::<Q>::declared_ref(&peer.declared, &peer.keys, kind);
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
        if RemoteDeclPeer::<Q>::declared_mut(&mut peer.declared, &peer.keys, kind)
            .unbind(id)
            .is_none()
        {
            peer.unknown_undeclares = peer.unknown_undeclares.saturating_add(1);
            return;
        }
        peer.changed();
        // Told gone when the entity's last declaration goes, under the id it was told by.
        #[cfg(feature = "alloc")]
        let report = {
            let told = RemoteDeclPeer::<Q>::aliases_mut(&mut peer.aliases, &peer.keys, kind)
                .and_then(|mut aliases| aliases.remove(id));
            if remains {
                return;
            }
            told.unwrap_or(id)
        };
        #[cfg(not(feature = "alloc"))]
        let report = id;
        self.dispatch_undeclared(report);
        // See `apply_declared`.
        #[cfg(feature = "session-matching")]
        {
            let held = RemoteDeclPeer::<Q>::declared_ref(&peer.declared, &peer.keys, kind);
            self.matching_watches.reevaluate(
                peer.voter(),
                |c| declared_reach(&held, c),
                local_matching,
            );
        }
    }

    /// Drain a batch of owned records through [`Self::dispatch_declare_with_local`]; the initial
    /// interest's final ends the peer's first declarations of a kind that waits for it.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&Criterion) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        for message in messages {
            if let NetworkMessage::Declare(decl) = message {
                if kind.waits_for_final()
                    && matches!(decl.body, DeclareOwnedVariant::CodecZenohDeclFinal(_))
                {
                    peer.final_arrived(decl.interest_id);
                }
                self.dispatch_declare_with_local(
                    kind,
                    peer,
                    &decl.body,
                    peer_keyexpr_table,
                    local_matching,
                );
            }
        }
    }

    /// One record lent where its frame lies, through the table of `kind`: a Declare read as
    /// [`Self::dispatch_declare_view_with_local`] reads it, the initial interest's final ending
    /// the peer's first declarations of a kind that waits for it; a record of any other kind is
    /// another plane's. What a dispatch that tells the record's kind hands a Declare to.
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_record_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: &dyn Fn(&Criterion) -> bool,
    ) {
        let Some(declare) = record.declare() else {
            return;
        };
        if kind.waits_for_final() && matches!(declare.body, DeclareVariant::CodecZenohDeclFinal(_))
        {
            peer.final_arrived(declare.interest_id);
        }
        self.dispatch_declare_view_with_local(
            kind,
            peer,
            &declare.body,
            MappingSpaces::from_sender(peer_keyexpr_table.into(), record.sender()),
            local_matching,
        );
    }
}

#[cfg(all(test, feature = "alloc", feature = "codec-declare"))]
mod tests {
    use super::*;
    use crate::decl_sink::{BoxedDeclSink, BoxedUndeclSink};
    use crate::transport_profile::owned::DeclareOwnedVariant;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};
    use wz_codecs::decl_queryable::DeclQueryableView;
    use wz_codecs::decl_subscriber::DeclSubscriberView;
    use wz_codecs::wireexpr::{WireexprView, WireexprViewVariant};
    use wz_codecs::wireexpr_nonlocal::WireexprNonlocalView;
    use wz_session_core_test_support::*;

    type Table = RemoteDeclTable<BoxedDeclSink, BoxedUndeclSink>;

    /// One table body serves both kinds, and the kind passed is what decides which declarations
    /// it takes: a subscriber's declaration is nothing to a queryable table and the other way
    /// round, and each lands in the table of its own kind.
    #[test]
    fn one_table_reads_only_its_kinds_declarations() {
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let subscriber =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(7, 0, Some("home/sub")));
        let queryable =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(8, 0, Some("home/q")));

        table.dispatch_declare_with_local(
            DeclKind::Queryable,
            &mut peer,
            &subscriber,
            &HashMap::new(),
            &|_| false,
        );
        assert_eq!(
            peer.declared_count(DeclKind::Queryable),
            0,
            "not a queryable"
        );
        table.dispatch_declare_with_local(
            DeclKind::Subscriber,
            &mut peer,
            &queryable,
            &HashMap::new(),
            &|_| false,
        );
        assert_eq!(
            peer.declared_count(DeclKind::Subscriber),
            0,
            "not a subscriber"
        );

        table.dispatch_declare_with_local(
            DeclKind::Subscriber,
            &mut peer,
            &subscriber,
            &HashMap::new(),
            &|_| false,
        );
        assert_eq!(
            peer.iter_declared_info(DeclKind::Subscriber)
                .collect::<alloc::vec::Vec<_>>(),
            alloc::vec![(7, "home/sub", false)],
            "a subscriber's row, never complete"
        );
    }

    /// The one reach reads the criterion's kind: a publisher is reached by an intersecting row
    /// whatever its completeness, and a querier that asks for complete answers is not answered by
    /// an incomplete one, while an ordinary querier is.
    #[cfg(feature = "session-matching")]
    #[test]
    fn a_querier_is_answered_by_completeness_and_a_publisher_by_intersection() {
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let incomplete =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(3, 0, Some("home/**")));
        table.dispatch_declare_with_local(
            DeclKind::Queryable,
            &mut peer,
            &incomplete,
            &HashMap::new(),
            &|_| false,
        );
        let held = RemoteDeclPeer::<Profile>::declared_ref(
            &peer.declared,
            &peer.keys,
            DeclKind::Queryable,
        );
        let publisher = Criterion::Publisher(
            PublisherCriterion::any_locality("home/temp").expect("a short key"),
        );
        let complete_querier = Criterion::Querier(
            QuerierCriterion::new("home/temp", Locality::Any, true).expect("a short key"),
        );
        let ordinary_querier = Criterion::Querier(
            QuerierCriterion::new("home/temp", Locality::Any, false).expect("a short key"),
        );
        assert!(
            declared_reach(&held, &publisher),
            "intersection reaches a publisher"
        );
        assert!(
            !declared_reach(&held, &complete_querier),
            "an incomplete row does not answer a complete querier"
        );
        assert!(
            declared_reach(&held, &ordinary_querier),
            "but answers an ordinary one"
        );
    }

    /// What a peer's declaration leaves in the table and the peer side it is dispatched into: the
    /// rows as `RemoteDeclPeer::iter_declared_info` reads them, every key the observers were told,
    /// and the count of keys refused as too long.
    #[derive(Debug, PartialEq)]
    struct Left {
        rows: Vec<(u64, String)>,
        told: Vec<(u64, String)>,
        oversize: u32,
    }

    /// A peer's declaration of `kind` (id 1) on the `M=0` id 7, an id of OUR space the peer read
    /// off a declaration of ours, dispatched through `spaces` into a fresh table and a fresh peer
    /// side of that kind (a peer side holds one kind): as an owned record, or as the in-place
    /// receive lends it.
    fn declare_on_our_id_seven(
        spaces: MappingSpaces<'_, crate::bounded::Heap>,
        kind: DeclKind,
        lent: bool,
    ) -> Left {
        let told: Arc<Mutex<Vec<(u64, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let told_for_sink = Arc::clone(&told);
        let mut table = Table::default();
        table
            .on_declared_sink(BoxedDeclSink::new(move |decl: &dyn DeclView| {
                told_for_sink
                    .lock()
                    .unwrap()
                    .push((decl.id(), decl.keyexpr().to_string()));
            }))
            .expect("no quota is stated on this table");
        let mut peer = RemoteDeclPeer::<Profile>::default();
        if lent {
            let keyexpr = WireexprView {
                body: WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView {
                    id: 7,
                    suffix_len: None,
                    suffix: None,
                }),
            };
            let body = match kind {
                DeclKind::Subscriber => {
                    DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
                        id: 1,
                        keyexpr,
                        ..Default::default()
                    })
                }
                DeclKind::Queryable => DeclareVariant::CodecZenohDeclQueryable(DeclQueryableView {
                    id: 1,
                    keyexpr,
                    ..Default::default()
                }),
                DeclKind::Token => unreachable!("a token is declared to another table"),
            };
            table.dispatch_declare_view_with_local(kind, &mut peer, &body, spaces, &|_| false);
        } else {
            let body = match kind {
                DeclKind::Subscriber => DeclareOwnedVariant::CodecZenohDeclSubscriber(
                    decl_subscriber_nonlocal(1, 7, None),
                ),
                DeclKind::Queryable => DeclareOwnedVariant::CodecZenohDeclQueryable(
                    decl_queryable_nonlocal(1, 7, None),
                ),
                DeclKind::Token => unreachable!("a token is declared to another table"),
            };
            table.dispatch_declare_with_local(kind, &mut peer, &body, spaces, &|_| false);
        }
        let rows = peer
            .iter_declared_info(kind)
            .map(|(id, key, _)| (id, key.to_string()))
            .collect();
        let told = told.lock().unwrap().clone();
        Left {
            rows,
            told,
            oversize: peer.oversize,
        }
    }

    /// The own-space witness of the table a peer's subscribers and queryables are kept in, for
    /// both kinds and in the owned and the lent form of a Declare alike: an `M=0` id names OUR
    /// space, and id 7 is in both spaces under different literals, so a dispatch that read the
    /// peer's space would keep and tell `theirs/7` as confidently as `ours/7`. Red on a dispatch
    /// of either form that resolves the key through the peer's half of the pair alone.
    #[test]
    fn an_own_space_alias_keeps_and_tells_our_literal_in_the_remote_table() {
        let mut theirs = HashMap::new();
        theirs.insert(7u64, "theirs/7".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/7".to_string());
        for kind in [DeclKind::Subscriber, DeclKind::Queryable] {
            for lent in [false, true] {
                assert_eq!(
                    declare_on_our_id_seven(MappingSpaces::with_own(&theirs, &own), kind, lent),
                    Left {
                        rows: alloc::vec![(1, "ours/7".to_string())],
                        told: alloc::vec![(1, "ours/7".to_string())],
                        oversize: 0,
                    },
                    "{kind:?}, lent {lent}: an M=0 alias names OUR space, not the peer's `theirs/7`"
                );
            }
        }
    }

    /// The anti-vacuity twin of the witness above: with only the peer's space the same
    /// declarations keep and tell nothing and are not counted as too long, so the witness measures
    /// the own space it is given rather than a table that holds id 7 whichever space is read.
    #[test]
    fn without_an_own_space_the_remote_table_keeps_and_tells_nothing_for_the_same_alias() {
        let mut theirs = HashMap::new();
        theirs.insert(7u64, "theirs/7".to_string());
        for kind in [DeclKind::Subscriber, DeclKind::Queryable] {
            for lent in [false, true] {
                assert_eq!(
                    declare_on_our_id_seven(MappingSpaces::from(&theirs), kind, lent),
                    Left {
                        rows: Vec::new(),
                        told: Vec::new(),
                        oversize: 0,
                    },
                    "{kind:?}, lent {lent}: with no own space an M=0 alias resolves to nothing"
                );
            }
        }
    }
}
