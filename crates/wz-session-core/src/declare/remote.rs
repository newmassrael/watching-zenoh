// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The subscribers, queryables and liveliness tokens a peer declares, as one row
//! (`PeerDeclaration`), one peer side for every kind ([`RemoteDeclPeer`]) and one application
//! side ([`RemoteDeclTable`]), each step one body over a kind given as a value ([`DeclKind`]).
//! Each kind reaches the peer side through its view ([`KindDecls`]), which passes its kind, so a
//! body has one instance per storage policy.
//!
//! The kind is passed, not held: a region's tables are made by zeroing them
//! ([`ZeroEmpty`](crate::bounded::ZeroEmpty)), and a held kind would read as one kind in both.

#[cfg(feature = "storage-profile")]
use crate::bounded::EpochCounter;
use crate::bounded::{Profile, Static, Storage};
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::declare_ext_keyexpr::{resolve_ext_keyexpr_in, ExtKeyexpr};
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::id_map::key_text_within;
#[cfg(feature = "storage-profile")]
use crate::id_map::{IdRead, PairedIds, PeerDeclaration, PeerDeclarations, PeerIds};
#[cfg(feature = "storage-profile")]
use crate::row_pool::PeerSlot;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::thin_call::Consult;

#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::transport_profile::owned::DeclareOwnedVariant;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use wz_codecs::declare::DeclareViewVariant as DeclareVariant;

#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::decl_sink::BorrowedDecl;
use crate::decl_sink::{DeclObserverPair, DeclSink, DeclView, OwnDeclSink, UndeclSink};
#[cfg(all(feature = "session-matching", feature = "alloc"))]
use crate::declare::matching::MatchingWatchList;
use crate::declare::{DefaultMatchingReport, MatchingReport};
#[cfg(feature = "storage-profile")]
use crate::locality::Locality;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::network_message::NetworkMessage;
use crate::registry_error::RegisterError;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::wireexpr_resolve::{resolve_wireexpr_into, KeyexprBuf};
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::wireexpr_resolve::{resolve_wireexpr_viewed, KeyexprOut, MappingSpaces};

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
    /// The kind of declaration `body` makes or retracts: none for a key's declaration, which the
    /// subscribers' side binds, and for a Final, which declares nothing.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub const fn named_by(body: &DeclareVariant<'_>) -> Option<Self> {
        match body {
            DeclareVariant::CodecZenohDeclSubscriber(_)
            | DeclareVariant::CodecZenohUndeclSubscriber(_) => Some(Self::Subscriber),
            DeclareVariant::CodecZenohDeclQueryable(_)
            | DeclareVariant::CodecZenohUndeclQueryable(_) => Some(Self::Queryable),
            DeclareVariant::CodecZenohDeclToken(_) | DeclareVariant::CodecZenohUndeclToken(_) => {
                Some(Self::Token)
            }
            DeclareVariant::CodecZenohDeclKexpr(_)
            | DeclareVariant::CodecZenohUndeclKexpr(_)
            | DeclareVariant::CodecZenohDeclFinal(_)
            | DeclareVariant::Default { .. } => None,
        }
    }

    /// This kind as one a [`RemoteDeclTable`] dispatches: the kinds whose repeat under another id
    /// is one entity told once, whose retraction of an unknown id is counted, and whose changes a
    /// reader watches by a counter. None for a token, whose rules are its own.
    #[cfg(feature = "storage-profile")]
    pub(crate) const fn tabled(self) -> Option<Tabled> {
        match self {
            Self::Subscriber => Some(Tabled::Subscriber),
            Self::Queryable => Some(Tabled::Queryable),
            Self::Token => None,
        }
    }

    /// The slot the repeats of this kind are lent: none for a token, which keeps none, as both
    /// references tell every token of a peer apart (`zenoh/src/api/session.rs` @
    /// `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id) {`).
    #[cfg(feature = "declaration-repeats-once")]
    const fn repeats(self) -> Option<PeerSlot> {
        match self {
            Self::Subscriber | Self::Queryable => Some(PeerSlot::Repeats),
            Self::Token => None,
        }
    }
}

/// The first id an entity a peer declares under the id `0` is held under: above any id a peer
/// numbers its entities with, so that the two never meet in the rows.
///
/// `0` names no entity: a peer that answers an Interest it keeps no row of, and a node that brokers
/// another's token, declares under it, and what tells such an entity is its keyexpr. Each is held
/// under an id of the rows' own from here up, and found again by its keyexpr there
/// ([`RemoteDeclPeer::sourced_id`]); held under `0`, the next one's keyexpr would replace it. One of
/// a group's member is held among the member's own rows instead ([`sourced_ids`]).
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
pub(crate) const SOURCED_ID_BASE: u64 = crate::wire_id::MEMBER_IDS_END;

/// Whether an entity of `kind` declared under `id`, as it lies on the wire or under its sender's tag, is
/// named by its key alone: under a `0`, but for a token where a `0` is held as an id like any other
/// (`sourced-tokens` off).
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
pub const fn said_by_key(kind: DeclKind, id: u64) -> bool {
    names_none(id) && (cfg!(feature = "sourced-tokens") || !matches!(kind, DeclKind::Token))
}

/// Whether `id` may be a `0`, of a group's member under its tag: an entity declared by its key.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
#[inline(always)]
pub(super) const fn names_none(id: u64) -> bool {
    id & u32::MAX as u64 == 0
}

/// The ids the entities the sender of `id` declares under `0` are held under, and that sender where it
/// is a group's member; none for an `id` that names its entity. A member's lie past every id it gives
/// ([`NAMELESS`]) and under its tag, so they are counted with what it holds and end with it.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
fn sourced_ids(id: u64) -> Option<(core::ops::RangeInclusive<u64>, Option<u64>)> {
    #[cfg(feature = "session-multicast")]
    if let Some(member) = crate::wire_id::entity_member(id) {
        let first = crate::wire_id::sender_entity_id(member, 0);
        let last = crate::wire_id::sender_entity_id(member, u64::MAX);
        return (id == first).then_some((first | NAMELESS..=last, Some(member)));
    }
    (id == 0).then_some((SOURCED_ID_BASE..=u64::MAX, None))
}

/// The id the entity the rows hold under `id` was declared by on the wire: `0` for one held under
/// an id of the rows' own ([`SOURCED_ID_BASE`]), which names it to no one else; `id` for any other.
#[cfg(all(feature = "declare-relay", feature = "storage-profile"))]
pub(crate) const fn wire_entity_id(id: u64) -> u64 {
    if id >= SOURCED_ID_BASE {
        return 0;
    }
    id
}

/// What a peer's Declare came to in the tables that keep what the peer declared, as the dispatch
/// that took it answers: whether it moved what its caller reads of them, and whether the rows
/// refused the declaration, past their room, their quota or a key's bound, which they count, or it
/// named its key by a number nobody said the key of. Said
/// where the row is taken, so no caller reads the count ahead of the dispatch and again after it.
// A byte of a bit each: every step between the rows and the caller hands it on in one register, and
// a caller tests the bit it reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeclareCame(u8);

impl DeclareCame {
    /// Nothing moved, and nothing was refused.
    pub const NOTHING: Self = Self(0);
    /// What the caller reads moved.
    pub const MOVED: Self = Self(1);
    /// The rows refused the declaration and counted it.
    pub const REFUSED: Self = Self(2);
    /// The declaration names its key by a number the peer is not known to have said the key of.
    pub const UNKNOWN_NUMBER: Self = Self(4);
    /// A group's member declared a token by the id of one it holds on another key: nothing of it is
    /// taken until that id is free.
    pub const ID_HELD: Self = Self(8);
    /// The rows keep the declaration in the place of a token told gone with its member, which they
    /// hold no more: not told alive again should that member come back.
    pub const IN_PLACE_OF_A_TOKEN: Self = Self(16);

    /// [`Self::MOVED`] where `moved`, [`Self::NOTHING`] elsewhere.
    #[inline(always)]
    pub const fn moving(moved: bool) -> Self {
        Self(moved as u8)
    }

    /// Whether what the caller reads moved.
    #[inline(always)]
    pub const fn moved(self) -> bool {
        self.0 & Self::MOVED.0 != 0
    }

    /// Whether the rows refused the declaration.
    #[inline(always)]
    pub const fn refused(self) -> bool {
        self.0 & Self::REFUSED.0 != 0
    }

    /// Whether a declaration is held no more for want of a row: this one, or a token it took the place
    /// of.
    #[inline(always)]
    pub const fn lost_a_row(self) -> bool {
        self.0 & (Self::REFUSED.0 | Self::IN_PLACE_OF_A_TOKEN.0) != 0
    }

    /// Whether the declaration names its key by a number the peer is not known to have said the key
    /// of.
    #[inline(always)]
    pub const fn names_unknown_number(self) -> bool {
        self.0 & Self::UNKNOWN_NUMBER.0 != 0
    }

    /// Whether the declaration waits for the id it names, held on another key.
    #[inline(always)]
    pub const fn id_held(self) -> bool {
        self.0 & Self::ID_HELD.0 != 0
    }

    /// This, whatever moved: for a caller that reads nothing of what did.
    #[inline(always)]
    pub const fn unmoved(self) -> Self {
        Self(self.0 & !Self::MOVED.0)
    }
}

/// Both answers of one Declare, read by two of the tables.
impl core::ops::BitOr for DeclareCame {
    type Output = Self;

    #[inline(always)]
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Why the rows hold nothing of a declaration by its key alone ([`RemoteDeclPeer::resolved`]).
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NotHeld {
    /// The key could not be read: the rows miss the declaration, which came to this.
    Missed(DeclareCame),
    /// The session's closed key set has no key the declaration meets
    /// ([`crate::key_gate::DeclaredKeys::admits`]): the rows miss nothing.
    OutsideSet,
}

/// A kind a [`RemoteDeclTable`] dispatches ([`DeclKind::tabled`]): what the peer side keeps for
/// those kinds alone is reached by it ([`ByTabled`]).
#[cfg(feature = "storage-profile")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tabled {
    /// The subscribers the peer declared.
    Subscriber,
    /// The queryables the peer declared.
    Queryable,
}

/// Whether a kind's rows are all the peer holds of it.
#[cfg(feature = "storage-profile")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
enum Missing {
    /// They are, as far as the session was told.
    #[default]
    Nothing,
    /// The peer declared an entity they do not hold.
    #[cfg(feature = "codec-declare")]
    Some,
    /// As [`Self::Some`], and the peer was asked for all it declares since: once its answer ends
    /// they hold it, unless they miss another meanwhile.
    #[cfg(feature = "codec-declare")]
    Asked,
}

/// One `T` for each kind a peer declares, reached by the kind itself, so no kind reaches past
/// what is kept for the kinds there are.
#[cfg(feature = "storage-profile")]
struct ByKind<T> {
    subscriber: T,
    queryable: T,
    token: T,
}

#[cfg(feature = "storage-profile")]
impl<T> ByKind<T> {
    /// `value` for every kind.
    const fn each(value: T) -> Self
    where
        T: Copy,
    {
        Self {
            subscriber: value,
            queryable: value,
            token: value,
        }
    }

    /// What `make` makes, once for each kind.
    fn from_fn(mut make: impl FnMut() -> T) -> Self {
        Self {
            subscriber: make(),
            queryable: make(),
            token: make(),
        }
    }

    /// What is kept for `kind`.
    const fn of(&self, kind: DeclKind) -> &T {
        match kind {
            DeclKind::Subscriber => &self.subscriber,
            DeclKind::Queryable => &self.queryable,
            DeclKind::Token => &self.token,
        }
    }

    /// What is kept for `kind`, to change.
    fn of_mut(&mut self, kind: DeclKind) -> &mut T {
        match kind {
            DeclKind::Subscriber => &mut self.subscriber,
            DeclKind::Queryable => &mut self.queryable,
            DeclKind::Token => &mut self.token,
        }
    }
}

/// One `T` for each kind a [`RemoteDeclTable`] dispatches, reached by the kind ([`Tabled`]).
#[cfg(feature = "storage-profile")]
struct ByTabled<T> {
    subscriber: T,
    queryable: T,
}

#[cfg(feature = "storage-profile")]
impl<T> ByTabled<T> {
    /// `value` for every tabled kind.
    const fn each(value: T) -> Self
    where
        T: Copy,
    {
        Self {
            subscriber: value,
            queryable: value,
        }
    }

    /// What `make` makes, once for each tabled kind.
    fn from_fn(mut make: impl FnMut() -> T) -> Self {
        Self {
            subscriber: make(),
            queryable: make(),
        }
    }

    /// What is kept for `kind`.
    const fn of(&self, kind: Tabled) -> &T {
        match kind {
            Tabled::Subscriber => &self.subscriber,
            Tabled::Queryable => &self.queryable,
        }
    }

    /// What is kept for `kind`, to change: the repeats a declaration records and the unknown
    /// retractions a dispatch counts.
    #[cfg(any(
        feature = "declaration-repeats-once",
        all(feature = "unknown-retraction-count", feature = "codec-declare")
    ))]
    fn of_mut(&mut self, kind: Tabled) -> &mut T {
        match kind {
            Tabled::Subscriber => &mut self.subscriber,
            Tabled::Queryable => &mut self.queryable,
        }
    }
}

#[cfg(feature = "storage-profile")]
crate::thin_fn_mut! {
    /// Whether a peer is asked for the declarations of `kind` on `key`, or for any of the kind
    /// where no key is given.
    pub struct AsksKey: FnMut(kind: DeclKind, key: Option<&str>) -> bool;
}

/// The session's own half of every matching verdict: whether a declaration of its own answers a
/// criterion.
#[cfg(feature = "storage-profile")]
pub type LocalMatch<'f> = crate::thin_call::Consult<'f, Criterion>;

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
        self.said.complete()
    }
}

/// How a declared row's key is read against an entity's: the one choice `reach_of` makes beside
/// the completeness and the locality it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRule {
    /// The row's key meets the entity's: it intersects it, or includes it where a complete row is
    /// required.
    Meets,
    /// The row's key includes the entity's, complete or not (zenoh's router rule).
    Includes,
    /// The row's key is the entity's own: what zenoh-pico hands an aggregate Interest.
    Equals,
    /// The row's key meets the entity's or a key beneath it ([`reaches_from`]): what tells a key
    /// expression held back under the `at-first-match` value of `declared-key-announce`, which
    /// names every key it begins.
    Beneath,
}

/// Whether a peer's declaration on `declared` meets `key` or a key beneath it: whether `declared`,
/// cut at the end of one of its chunks, intersects `key`. What is left past the cut is matched by
/// what a key beneath `key` holds past it.
pub fn reaches_from(declared: &str, key: &str) -> bool {
    declared
        .match_indices('/')
        .map(|(at, _)| at)
        .chain([declared.len()])
        .filter_map(|end| declared.get(..end))
        .any(|head| crate::keyexpr_match::keyexpr_intersects(head, key))
}

impl KeyRule {
    /// [`Self::Includes`] where `remote_includes`, else [`Self::Meets`].
    pub const fn including(remote_includes: bool) -> Self {
        if remote_includes {
            Self::Includes
        } else {
            Self::Meets
        }
    }
}

/// Whether a declared row reaches an entity on `keyexpr` that admits peers as `locality` says.
///
/// Upstream's rules, and not the same predicate: an ordinary target needs a row whose keyexpr
/// INTERSECTS (zenoh `matching_status_local`'s `Queryables(false)` arm,
/// `zenoh/src/api/session.rs:1887-1890`; pico's `!ctx->is_complete` short-circuit,
/// `filtering.c:206`); `complete_required` needs a complete row whose keyexpr INCLUDES the
/// querier's (`session.rs:1891-1894`, pico `filtering.c:207`), and [`KeyRule::Includes`] the
/// inclusion alone (zenoh's router rule, `zenoh/src/net/routing/hat/broker/queries.rs` @
/// `ke.includes(key_expr)`). A subscriber's row is never complete and a publisher asks the first
/// rule only. [`KeyRule::Equals`] asks a row on the entity's own key, complete where
/// `complete_required`: what opens a write filter that asked its peers for an aggregated answer
/// under the `equals` value of `aggregate-filter-match`, as zenoh-pico hands a declaration to an
/// aggregate Interest only when its key equals the Interest's
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `? _z_keyexpr_equals(&_Z_RC_IN_VAL(intr)->_key, key)`) and its filter then asks for a complete
/// one alone where it counts complete ones (`vendor/zenoh-pico/src/net/filtering.c` @
/// `(msg->is_complete && (ctx->is_aggregate ||`). Rows that miss a declaration of the peer's
/// (`misses`) reach every entity that admits peers, as the missed one may be the one it needs.
#[cfg(feature = "storage-profile")]
fn reach_of<'a, M, V>(
    declared: &M,
    misses: bool,
    keyexpr: &str,
    locality: Locality,
    complete_required: bool,
    rule: KeyRule,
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
    if misses {
        return true;
    }
    // A row is read as complete only where the build asks inclusion (`session-matching` forwards
    // `keyexpr-includes`), so a build that cannot ask it has no complete row and answers no
    // inclusion: the inclusion is asked only by a querier's criterion or a caller that names it.
    #[cfg(not(feature = "keyexpr-includes"))]
    if complete_required || rule == KeyRule::Includes {
        return false;
    }
    // The relation is chosen once and called through its pointer, so the rows are walked by one
    // loop whatever the rule: a branch on the rule inside it is a loop-invariant test the
    // optimiser answers by a copy of the whole walk for each rule. A complete row is found by
    // inclusion, so a target that requires one meets by including. On the fixed backing a keyexpr
    // deeper than the chunk bound matches nothing; the matcher applies that bound itself.
    let relation: fn(&str, &str) -> bool = match rule {
        KeyRule::Equals => same_key,
        #[cfg(feature = "keyexpr-includes")]
        KeyRule::Includes => crate::keyexpr_match::keyexpr_includes,
        #[cfg(feature = "keyexpr-includes")]
        KeyRule::Meets if complete_required => crate::keyexpr_match::keyexpr_includes,
        KeyRule::Beneath if crate::session_tables::HOLDS_FOR_MATCH => reaches_from,
        _ => crate::keyexpr_match::keyexpr_intersects,
    };
    IdRead::into_entries(*declared).any(|(_, candidate)| {
        // `&`, not `&&`: the requirement is the same for every row, and a short circuit on it
        // is a loop-invariant branch too.
        #[cfg(feature = "keyexpr-includes")]
        if complete_required & !candidate.complete() {
            return false;
        }
        relation(candidate.keyexpr(), keyexpr)
    })
}

/// Whether a declared row's key is the entity's own: [`KeyRule::Equals`], as [`reach_of`] calls
/// it.
#[cfg(feature = "storage-profile")]
fn same_key(candidate: &str, keyexpr: &str) -> bool {
    candidate == keyexpr
}

/// Whether the rows reach the entity `criterion` describes: a publisher by [`reach_of`]'s first
/// rule, a querier by the rule its target and its rule of inclusion name; rows that miss a
/// declaration of the peer's (`misses`, [`RemoteDeclPeer::misses`]) reach every entity that
/// admits peers, as [`RemoteDeclPeer::reaches`] reads them. A free function, as the
/// re-evaluation reads the rows while the watch list is borrowed mutably.
#[cfg(feature = "session-matching")]
fn declared_reach<'a, M, V>(declared: &M, misses: bool, criterion: &Criterion) -> bool
where
    M: IdRead<'a, V>,
    V: RowFacts + 'a,
{
    match criterion {
        Criterion::Publisher(publisher) => reach_of(
            declared,
            misses,
            &publisher.keyexpr,
            publisher.locality,
            false,
            KeyRule::Meets,
        ),
        Criterion::Querier(querier) => reach_of(
            declared,
            misses,
            &querier.keyexpr,
            querier.locality,
            querier.complete_required,
            KeyRule::including(querier.remote_includes),
        ),
    }
}

/// What ONE peer has declared to this session, of every kind: the table a peer writes. The kind is
/// passed to every method that reads or writes the rows, which are lent the kind's slots, and so
/// are the keys of the peer's tables (`Storage::Keys`) that name where they lie: the peer's
/// tables keep one handle for all their tables, and lend it to each call. Each kind reaches it
/// through its view ([`KindDecls`]), and what is kept for each kind is indexed by it
/// (`ByKind`, `ByTabled`).
pub struct RemoteDeclPeer<P: Storage = Profile> {
    /// The peer's declarations of each kind, `{id -> (keyexpr, completeness)}`: a `HashMap` on
    /// the growable backing and, on the fixed one, a table of [`crate::caps::MAX_REMOTE_DECLS`]
    /// rows whose full state refuses a NEW id, counts it, and announces nothing for it; the
    /// rows then miss it (`missing`).
    #[cfg(feature = "storage-profile")]
    declared: ByKind<PeerDeclarations<P>>,
    /// The most declarations of each kind the peer's rows hold (`MAX_REMOTE_DECLS`): what the
    /// creator of the session's tables resolved ([`Self::limit_to`]), the build's value until it
    /// does. Each kind is held to its own, as the presets bound each kind's map apart: tokens up to
    /// their quota take no subscriber's room.
    #[cfg(feature = "storage-profile")]
    quota: ByKind<crate::limits::MaxRemoteDeclsHeld>,
    /// The longest keyexpr a row of each kind holds (`MAX_KEYEXPR_BYTES`): what the creator of
    /// the session's tables resolved ([`Self::limit_keys_to`]), the build's value until it does.
    /// A declaration whose keyexpr is longer is refused and counted with the rows' refusals.
    #[cfg(feature = "storage-profile")]
    key_quota: ByKind<crate::limits::MaxKeyexprBytesHeld>,
    /// Whether the peer declared an entity of each kind that its rows do not hold since the link
    /// came up ([`Self::misses`]): one refused past their room, their quota or a row's text, or
    /// one whose key did not resolve. The miss is kept until the rows are forgotten or the peer
    /// said again all it declares ([`Self::answered`]), as no retraction names which entity was
    /// missed.
    #[cfg(feature = "storage-profile")]
    missing: ByKind<Missing>,
    /// Undeclarations of each tabled kind that named an id its rows do not hold
    /// ([`Self::unknown_undeclares`]).
    #[cfg(all(feature = "storage-profile", feature = "unknown-retraction-count"))]
    unknown_undeclares: ByTabled<u32>,
    /// Moves after every change to a tabled kind's rows, one for each such kind: a shared counter
    /// on a policy that can share one ([`crate::declare::DeclEpoch`]), nothing on one that cannot.
    #[cfg(feature = "storage-profile")]
    epoch: ByTabled<P::Epoch>,
    /// For each tabled kind, the declarations that name an entity the peer had already declared
    /// under another id, `{id -> the id the application was told it under}`. A peer says one
    /// entity twice when it announces it and then answers an interest for it, and the application
    /// is told it once: upstream's hat holds one registration per face and resource
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn register_subscriber`). A change of
    /// completeness is news and is told.
    #[cfg(feature = "declaration-repeats-once")]
    aliases: ByTabled<crate::id_map::DeclaredAliases<P>>,
    /// Whether the peer has ended its initial declarations: it sent the `DeclareFinal` of the
    /// initial interest (`crate::extbound::INITIAL_INTEREST_ID`). Until then the rows are what has
    /// ARRIVED, not what the peer holds. One fact of the peer's, read by the subscriber view (a
    /// write filter reads an absent subscriber as none only after it); cleared with the
    /// subscribers when the link is lost.
    #[cfg(feature = "storage-profile")]
    initial_final: bool,
    /// The place of the peer's face among its session's, which each row on a key's list names it by
    /// ([`Self::set_place`]).
    #[cfg(wz_token_lists)]
    place: u16,
    /// Names the policy where no field above does. Zero-sized.
    _policy: core::marker::PhantomData<P>,
}

impl<P: Storage> crate::table_view::KeyedTable for RemoteDeclPeer<P> {
    type Keys = P::Keys;
}

impl<P: Storage> Default for RemoteDeclPeer<P> {
    fn default() -> Self {
        Self {
            #[cfg(feature = "storage-profile")]
            declared: ByKind::from_fn(PeerDeclarations::<P>::default),
            #[cfg(feature = "storage-profile")]
            quota: ByKind::each(crate::limits::MaxRemoteDeclsHeld::build_default()),
            #[cfg(feature = "storage-profile")]
            key_quota: ByKind::each(crate::limits::MaxKeyexprBytesHeld::build_default()),
            #[cfg(feature = "storage-profile")]
            missing: ByKind::each(Missing::Nothing),
            #[cfg(all(feature = "storage-profile", feature = "unknown-retraction-count"))]
            unknown_undeclares: ByTabled::each(0),
            #[cfg(feature = "storage-profile")]
            epoch: ByTabled::from_fn(<P::Epoch as Default>::default),
            #[cfg(feature = "declaration-repeats-once")]
            aliases: ByTabled::from_fn(crate::id_map::DeclaredAliases::default),
            #[cfg(feature = "storage-profile")]
            initial_final: false,
            #[cfg(wz_token_lists)]
            place: 0,
            _policy: core::marker::PhantomData,
        }
    }
}

// SAFETY: of a policy whose peer's tables are empty at zero bytes (`ZeroTables`), at all zero bytes:
// the declarations of each kind are its ids table and the repeats its table of aliases (both
// `ZeroEmpty`); the bounds are `Limited` (`ZeroEmpty`), bounds of nothing until the session
// states them; every count is zero with no declaration missed, the initial final not yet seen is
// `false` and each epoch is its epoch of zero bytes.
unsafe impl<P: crate::bounded::ZeroTables> crate::bounded::ZeroEmpty for RemoteDeclPeer<P> {}

impl RemoteDeclPeer<Static> {
    /// A peer of the static policy that has declared nothing. `const`, so a session slot that
    /// holds one can be a `static`.
    pub const fn new_static() -> Self {
        Self {
            #[cfg(feature = "storage-profile")]
            declared: ByKind {
                subscriber: Static::ids(),
                queryable: Static::ids(),
                token: Static::ids(),
            },
            #[cfg(feature = "storage-profile")]
            quota: ByKind::each(crate::limits::MaxRemoteDeclsHeld::build_default()),
            #[cfg(feature = "storage-profile")]
            key_quota: ByKind::each(crate::limits::MaxKeyexprBytesHeld::build_default()),
            #[cfg(feature = "storage-profile")]
            missing: ByKind::each(Missing::Nothing),
            #[cfg(all(feature = "storage-profile", feature = "unknown-retraction-count"))]
            unknown_undeclares: ByTabled::each(0),
            #[cfg(feature = "storage-profile")]
            epoch: ByTabled::each(()),
            #[cfg(feature = "declaration-repeats-once")]
            aliases: ByTabled {
                subscriber: crate::id_map::DeclaredAliases::new_static(),
                queryable: crate::id_map::DeclaredAliases::new_static(),
            },
            #[cfg(feature = "storage-profile")]
            initial_final: false,
            #[cfg(wz_token_lists)]
            place: 0,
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
    /// The counter that moves after every change to what this peer has declared of the tabled
    /// kind at `tabled` ([`DeclKind::tabled`]), to be read without this table's lock; see
    /// [`crate::declare::DeclEpoch`].
    pub(super) fn epoch(&self, tabled: Tabled) -> crate::declare::DeclEpoch {
        self.epoch.of(tabled).clone()
    }
}

impl<P: Storage> RemoteDeclPeer<P> {
    /// The view of the kind `K` names.
    pub fn kind<K: OfKind>(&self) -> &KindDecls<K, P> {
        // SAFETY: `KindDecls` is `repr(transparent)` over `RemoteDeclPeer<P>` (its other field is
        // zero-sized), so a reference to one is a reference to the other.
        unsafe { &*(self as *const Self).cast::<KindDecls<K, P>>() }
    }

    /// [`Self::kind`], to write.
    pub fn kind_mut<K: OfKind>(&mut self) -> &mut KindDecls<K, P> {
        // SAFETY: as `Self::kind`'s.
        unsafe { &mut *(self as *mut Self).cast::<KindDecls<K, P>>() }
    }

    /// Move the counter of `kind`: what a change to its rows ends with, and a change to a fact a
    /// kind keeps beside the rows (the subscribers' initial final). A token keeps none.
    #[cfg(feature = "storage-profile")]
    #[inline]
    pub(super) fn changed(&self, kind: DeclKind) {
        if let Some(at) = kind.tabled() {
            self.epoch.of(at).moved();
        }
    }

    /// Whether the peer has ended its initial declarations ([`Self::initial_final`]).
    #[cfg(feature = "storage-profile")]
    pub(crate) fn initial_declarations_final(&self) -> bool {
        self.initial_final
    }

    /// The final of the initial interest arrived, if `ended`: the peer's first declarations are
    /// ended. The subscribers' counter moves, because an answer kept against it (a write
    /// filter's) changes with this. Whether they ended by this one: a final after it moves nothing.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub(super) fn final_arrived(&mut self, ended: bool) -> bool {
        let first = ended && !self.initial_final;
        if first {
            self.initial_final = true;
            self.changed(DeclKind::Subscriber);
        }
        first
    }

    /// The link was lost: the peer declares again from the start, and ends it again.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn final_forgotten(&mut self) {
        self.initial_final = false;
    }

    /// How many declarations of `kind` the peer holds now.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn declared_count(&self, keys: &P::Keys, kind: DeclKind) -> usize {
        Self::declared_ref(&self.declared, keys, kind).count()
    }

    /// The declarations of `kind` as `(id, resolved_keyexpr)` pairs, in no stated order.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn iter_declared<'a>(
        &'a self,
        keys: &'a P::Keys,
        kind: DeclKind,
    ) -> impl Iterator<Item = (u64, &'a str)> + 'a {
        Self::declared_ref(&self.declared, keys, kind)
            .into_entries()
            .map(|(id, row)| (id, row.keyexpr.as_ref()))
    }

    /// The least id of `ids` a declaration of `kind` is held under.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn least_declared(
        &self,
        keys: &P::Keys,
        kind: DeclKind,
        ids: core::ops::RangeInclusive<u64>,
    ) -> Option<u64> {
        self.rows(keys, kind).least(ids, |_| true).map(|(id, _)| id)
    }

    /// Hold what `from` declared as `to` did from here on, two senders the ids of the rows name
    /// ([`crate::wire_id::entity_sender`]): each row under no name its node gave it, as those of
    /// `from` end with it ([`Self::set_aside`]), but a token told gone, whose row stays, and every token
    /// where not `tokens`. Whether any went over, which is then to be asked for. No key's reach
    /// changes, so nothing is told.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[cold]
    fn hand_over(&mut self, keys: &P::Keys, from: u64, to: u64, tokens: bool) -> bool {
        use crate::wire_id::sender_entity_id;
        let mut handed = false;
        let kinds = [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token];
        for kind in kinds
            .into_iter()
            .filter(|kind| tokens || *kind != DeclKind::Token)
        {
            handed |= self.set_all_aside(
                keys,
                kind,
                sender_entity_id(from, 0)..=sender_entity_id(from, u64::MAX),
                |said| !said.is_gone(),
                to,
            );
        }
        handed
    }

    /// [`Self::set_aside`] each row of `kind` held under one of `ids` that `goes`. Whether any did.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn set_all_aside(
        &mut self,
        keys: &P::Keys,
        kind: DeclKind,
        ids: core::ops::RangeInclusive<u64>,
        goes: fn(RowSaid) -> bool,
        to: u64,
    ) -> bool {
        let mut any = false;
        let mut next = *ids.start();
        loop {
            let row = self
                .rows(keys, kind)
                .least(next..=*ids.end(), |row| goes(row.said));
            let Some((id, _)) = row else {
                return any;
            };
            self.set_aside(keys, kind, id, to);
            any = true;
            // Past the last id of them none is left.
            let Some(past) = id.checked_add(1).filter(|past| past <= ids.end()) else {
                return any;
            };
            next = past;
        }
    }

    /// [`Self::iter_declared`] with each row's completeness, which a subscriber's leaves `false`.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn iter_declared_info<'a>(
        &'a self,
        keys: &'a P::Keys,
        kind: DeclKind,
    ) -> impl Iterator<Item = (u64, &'a str, bool)> + 'a {
        Self::declared_ref(&self.declared, keys, kind)
            .into_entries()
            .map(|(id, row)| (id, row.keyexpr.as_ref(), row.said.complete()))
    }

    /// Hold the peer's rows of `kind` to the `MAX_REMOTE_DECLS` the creator of the session's
    /// tables resolved: a declaration of a NEW id that would leave more than `quota` admits is
    /// refused and counted as a full table refuses it (`refusals`); those held are kept. The
    /// other kinds keep their own.
    #[cfg(feature = "storage-profile")]
    pub fn limit_to(&mut self, kind: DeclKind, quota: crate::limits::MaxRemoteDeclsHeld) {
        *self.quota.of_mut(kind) = quota;
    }

    /// Hold the peer's rows of `kind` to the `MAX_KEYEXPR_BYTES` the creator of the session's
    /// tables resolved: a declaration whose keyexpr is longer than `quota` admits is refused and
    /// counted (`refusals`); those held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, kind: DeclKind, quota: crate::limits::MaxKeyexprBytesHeld) {
        *self.key_quota.of_mut(kind) = quota;
    }

    /// The quota the peer's declared keyexprs of `kind` are held to (`MAX_KEYEXPR_BYTES`).
    #[cfg(feature = "storage-profile")]
    pub fn key_quota(&self, kind: DeclKind) -> crate::limits::MaxKeyexprBytesHeld {
        *self.key_quota.of(kind)
    }

    /// The quota the peer's rows of `kind` are held to (`MAX_REMOTE_DECLS`).
    #[cfg(feature = "storage-profile")]
    pub fn quota(&self, kind: DeclKind) -> crate::limits::MaxRemoteDeclsHeld {
        *self.quota.of(kind)
    }

    /// How many declarations of `kind` this peer's rows refused: for a NEW id because they were
    /// full or held their quota ([`Self::limit_to`]), for a keyexpr longer than a row's text, or
    /// for a key that found no room. Zero on the growable backing while no quota is stated.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn refusals(&self, keys: &P::Keys, kind: DeclKind) -> u32 {
        Self::declared_ref(&self.declared, keys, kind).refusals()
    }

    /// How many undeclarations of `kind` named an id this peer's rows do not hold. Each changed
    /// nothing and was told to no observer, as upstream drops it
    /// (`zenoh/src/api/session.rs` @ `Undeclare Subscriber for unknown id`;
    /// `vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_undeclares(`).
    /// Kept when the rows are forgotten; none for a token, whose retraction of an unknown id is
    /// told by the keyexpr it carries. A build without `unknown-retraction-count` counts none, as
    /// zenoh-pico's session answers such a retraction with an error and keeps nothing of it.
    #[cfg(all(feature = "storage-profile", feature = "unknown-retraction-count"))]
    pub fn unknown_undeclares(&self, kind: DeclKind) -> u32 {
        kind.tabled()
            .map_or(0, |at| *self.unknown_undeclares.of(at))
    }

    /// Whether the peer declared, or may have declared, an entity of `kind` that the rows do not
    /// hold since the link came up, refused by them or lost by the link: the rows are then not all the peer holds, and are read as reaching every entity that
    /// admits peers ([`Self::reaches`]), so a write is sent and a matching listener told rather
    /// than the declaration lost unseen. zenoh-pico holds every declaration a peer makes, on its
    /// heap (`vendor/zenoh-pico/src/session/interest.c` @
    /// `zn->_remote_declares = _z_declare_data_slist_push_empty(zn->_remote_declares);`), and
    /// hands each to its write filters (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `_z_write_filter_push_target(ctx, peer, msg->id);`). A token's rows answer no write: one
    /// they miss is reported to the reader of the tokens (`RemoteTokens::misses`) and told to no
    /// subscriber, as a router retracts a token by its id alone
    /// (`zenoh/src/net/routing/hat/client/token.rs` @ `ext_wire_expr: WireExprType::null(),`),
    /// so one told without its row could never be told gone.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn misses(&self, kind: DeclKind) -> bool {
        *self.missing.of(kind) != Missing::Nothing
    }

    /// A declaration of `kind` the rows do not hold, counted where it was refused: it changes
    /// what every reach of the kind answers, and so moves its counter. A flag of its own, so the
    /// mark is one store wherever a caller learns of the miss.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub(super) fn miss(&mut self, kind: DeclKind) {
        *self.missing.of_mut(kind) = Missing::Some;
        self.changed(kind);
    }

    /// Mark each row `asks` names, by its kind and its key, unheard, as the peer is asked for all it
    /// declares of them, and take back the marks of the others, as of every one where the ask came
    /// to no answer. `asks` is asked of a kind with no key whether any row of it is. The rows miss
    /// what they missed, and no key's reach changes.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn mark_unheard(&mut self, keys: &P::Keys, mut asks: AsksKey<'_>) {
        for kind in [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token] {
            self.mark_unheard_of(keys, kind, asks.reborrow());
        }
    }

    /// Hold what the member `sender` declared under no name of its own, unheard, as it began again and
    /// numbers what it declares anew; what it said by its key alone stands under none, and is unheard
    /// where it is.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn mark_member_unheard(&mut self, keys: &P::Keys, sender: u64) {
        for kind in [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token] {
            self.mark_kind_unheard(keys, kind, sender);
        }
    }

    /// Mark each row `asks` names, by its kind and its key, unheard, as a group is asked for what its
    /// members declared on keys of which one meets its own; `asks` is asked of a kind with no key whether
    /// any of it was asked for. A subscriber or a queryable on no such key keeps the mark it has: nothing
    /// is said of it by an answer that leaves it out. A token is marked apart then ([`RowSaid::apart`]), as
    /// an answer of another form may say it.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn mark_asked(&mut self, keys: &P::Keys, mut asks: AsksKey<'_>) {
        use crate::id_map::IdMap;
        for kind in [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token] {
            if !asks.call(kind, None) {
                continue;
            }
            let slot = PeerSlot::Declarations;
            // SAFETY: as `declared_ref`'s.
            let mut rows = unsafe { PeerIds::lend(self.declared.of_mut(kind), keys, slot) };
            rows.change_each(|row| {
                let asked = asks.call(kind, Some(row.keyexpr.as_ref()));
                if kind == DeclKind::Token {
                    row.said = row.said.asked_for(asked);
                } else if asked {
                    row.said = row.said.marked(true);
                }
            });
            let missing = self.missing.of_mut(kind);
            if *missing != Missing::Nothing {
                *missing = Missing::Asked;
            }
        }
    }

    /// [`Self::mark_member_unheard`] of one `kind`.
    // Out of line: the walk of the three kinds had it laid out once for each.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[inline(never)]
    fn mark_kind_unheard(&mut self, keys: &P::Keys, kind: DeclKind, sender: u64) {
        use crate::wire_id::sender_entity_id;
        let last = sender_entity_id(sender, u64::MAX);
        let mut next = sender_entity_id(sender, NAMELESS);
        while let Some(id) = self.least_declared(keys, kind, next..=last) {
            next = id.saturating_add(1);
            self.marks(keys, kind, id, |said| said.marked(true));
        }
        let named = sender_entity_id(sender, 0)..=sender_entity_id(sender, NAMELESS - 1);
        let _ = self.set_all_aside(keys, kind, named, |_| true, sender);
    }

    /// [`Self::mark_unheard`] of `kind` alone, the marks of the others left as they are.
    // Out of line: each walk of the kinds had it laid out once for each.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[inline(never)]
    fn mark_unheard_of(&mut self, keys: &P::Keys, kind: DeclKind, mut asks: AsksKey<'_>) {
        use crate::id_map::IdMap;
        let unheard = asks.call(kind, None);
        // SAFETY: as `declared_ref`'s.
        let mut rows =
            unsafe { PeerIds::lend(self.declared.of_mut(kind), keys, PeerSlot::Declarations) };
        rows.change_each(|row| {
            let asked = unheard && asks.call(kind, Some(row.keyexpr.as_ref()));
            row.said = row.said.marked(asked);
        });
        let missing = self.missing.of_mut(kind);
        if *missing != Missing::Nothing {
            *missing = if unheard {
                Missing::Asked
            } else {
                Missing::Some
            };
        }
    }

    /// The peer said the entity `id` of `kind` again, whatever came of it: its row, if the rows hold
    /// one, is unheard no more, nor in doubt.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub(super) fn heard(&mut self, keys: &P::Keys, kind: DeclKind, id: u64) {
        self.marks(keys, kind, id, |said| said.marked(false).sure(kind));
    }

    /// Have the row `id` of `kind`, if the rows hold one, state what `mark` makes of what it does.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn marks(
        &mut self,
        keys: &P::Keys,
        kind: DeclKind,
        id: u64,
        mark: impl FnOnce(RowSaid) -> RowSaid,
    ) {
        use crate::id_map::IdMap;
        // SAFETY: as `declared_ref`'s.
        let mut rows =
            unsafe { PeerIds::lend(self.declared.of_mut(kind), keys, PeerSlot::Declarations) };
        if let Some(row) = rows.find_mut(id) {
            row.said = mark(row.said);
        }
    }

    /// Whether the rows of `kind` hold `id` as one the peer said unasked ([`RowSaid::answers`]).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn holds_unasked(&self, keys: &P::Keys, kind: DeclKind, id: u64) -> bool {
        use crate::id_map::IdRead;
        (self.rows(keys, kind).find(id)).is_some_and(|row| !row.said.answers())
    }

    /// Mark the row `id` of `kind`, if the rows hold one, as said in answer to an Interest alone,
    /// where that Interest `asks` for its key.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn mark_answer(&mut self, keys: &P::Keys, kind: DeclKind, id: u64, asks: Consult<'_, str>) {
        use crate::id_map::IdMap;
        // SAFETY: as `declared_ref`'s.
        let mut rows =
            unsafe { PeerIds::lend(self.declared.of_mut(kind), keys, PeerSlot::Declarations) };
        if let Some(row) = rows
            .find_mut(id)
            .filter(|row| asks.call(row.keyexpr.as_ref()))
        {
            row.said = row.said.in_answer();
        }
    }

    /// The lowest of `ids` a row of `kind` said in answer to an Interest alone that no filter `asks` for
    /// is held under.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn least_unasked_answer(
        &self,
        keys: &P::Keys,
        kind: DeclKind,
        ids: core::ops::RangeInclusive<u64>,
        asks: Consult<'_, str>,
    ) -> Option<u64> {
        self.rows(keys, kind)
            .least(ids, |row| {
                row.said.answers() && !asks.call(row.keyexpr.as_ref())
            })
            .map(|(id, _)| id)
    }

    /// An id past [`SPARE`] the rows of `kind` hold nothing of the member `sender` under: the one below
    /// the least held there, so finding it reads no row held. Once that is the first of them, as after
    /// that many entities said by their keys and taken back, the greatest that is free.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    fn free_id(&self, keys: &P::Keys, kind: DeclKind, sender: u64) -> Option<u64> {
        use crate::wire_id::sender_entity_id;
        let (first, last) = (
            sender_entity_id(sender, SPARE),
            sender_entity_id(sender, u64::MAX),
        );
        match self.rows(keys, kind).least(first..=last, |_| true) {
            Some((least, _)) if least > first => Some(least.saturating_sub(1)),
            Some(_) => {
                let free = |id: &u64| self.rows(keys, kind).find(*id).is_none();
                (first..=last).rev().find(free)
            }
            None => Some(last),
        }
    }

    /// Hold the entity a group's member said on `keyexpr` by `id` as the one it said on that key in a
    /// life that is over ([`NAMELESS`]), if a row of it unheard is one: the member numbers what it
    /// declares anew, and that row is let go of. Whether one was. In the life it goes on in, another id
    /// is another entity: the end of the one before was lost, and the key may have been told gone since.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[cold]
    pub(super) fn heard_as(
        &mut self,
        keys: &P::Keys,
        kind: DeclKind,
        id: u64,
        keyexpr: &str,
    ) -> bool {
        use crate::id_map::IdMap;
        use crate::wire_id::{entity_sender, sender_entity_id};
        let sender = entity_sender(id);
        let nameless = sender_entity_id(sender, NAMELESS)..=sender_entity_id(sender, u64::MAX);
        let before = self.rows(keys, kind).least(nameless, |row| {
            row.said.unheard() && row.keyexpr.as_ref() == keyexpr
        });
        let before = before.map(|(at, _)| at);
        let Some(before) = before.and_then(|at| self.unbind(keys, kind, at)) else {
            return false;
        };
        // SAFETY: as `declared_ref`'s.
        let mut rows =
            unsafe { PeerIds::lend(self.declared.of_mut(kind), keys, PeerSlot::Declarations) };
        if let Some(row) = rows.find_mut(id) {
            row.said = before.said.marked(false);
        }
        true
    }

    /// Hold the row `id` of a group's member as one of the member tagged `to` under an id it declares
    /// nothing by ([`NAMELESS`]), unheard, so what `to` declares by `id` from here on is another:
    /// under [`nameless`] of it where that is free, which says by which id its node said it. Of a
    /// token its node took back the row is let go of.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub(super) fn set_aside(&mut self, keys: &P::Keys, kind: DeclKind, id: u64, to: u64) {
        let kept = crate::wire_id::sender_entity_id(to, nameless(id));
        let own = crate::wire_id::sender_entity_id(0, kept) < SPARE;
        let free = if own && self.rows(keys, kind).find(kept).is_none() {
            Some(kept)
        } else {
            self.free_id(keys, kind, to)
        };
        if let Some(free) = free {
            self.rename(keys, kind, id, free, true);
        }
    }

    /// Hold the row `id` under `now`, which no row is held under: another name its node gave what it
    /// declared, or none (`unheard`). Of a token its node took back the row is let go of. The id is read
    /// by no program, as none is told what a group's members declare (`crate::decl_watch`), so a row
    /// that repeats none makes no note of the one it had.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub(super) fn rename(
        &mut self,
        keys: &P::Keys,
        kind: DeclKind,
        id: u64,
        now: u64,
        unheard: bool,
    ) {
        use crate::id_map::IdMap;
        #[cfg(feature = "declaration-repeats-once")]
        if let Some(told) = self.alias_remove(keys, kind, id) {
            self.alias_insert(keys, kind, now, told);
        }
        let row = self.unbind(keys, kind, id);
        if let Some(mut row) = row.filter(|row| !row.said.taken_back()) {
            row.said = row.said.marked(unheard).sure(kind);
            // SAFETY: as `declared_ref`'s.
            let mut rows =
                unsafe { PeerIds::lend(self.declared.of_mut(kind), keys, PeerSlot::Declarations) };
            let kept = rows.bind(now, row).is_ok();
            debug_assert!(kept, "the row it left is free");
            #[cfg(wz_token_lists)]
            if let Some(row) = rows.find_mut(now) {
                list_token(self.place, kind, row);
            }
        }
    }

    /// The lowest of `ids` a token told gone with its member ([`RowSaid::LET_GO`]) is held under.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[cold]
    #[inline(never)]
    pub(super) fn least_let_go(
        &self,
        keys: &P::Keys,
        ids: core::ops::RangeInclusive<u64>,
    ) -> Option<u64> {
        self.rows(keys, DeclKind::Token)
            .least(ids, |row| row.said == RowSaid::LET_GO)
            .map(|(id, _)| id)
    }

    /// The lowest of `ids` a row of `kind` marked unheard still is held under, a token no ask was for
    /// ([`RowSaid::apart`]) left out where not `apart`.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub(crate) fn least_unheard(
        &self,
        keys: &P::Keys,
        kind: DeclKind,
        ids: core::ops::RangeInclusive<u64>,
        apart: bool,
    ) -> Option<u64> {
        self.rows(keys, kind)
            .least(ids, |row| {
                row.said.unheard() && (apart || !row.said.apart())
            })
            .map(|(id, _)| id)
    }

    /// The lowest of `ids` a token in doubt ([`RowSaid::in_doubt`]) is held under.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[cold]
    pub(crate) fn least_in_doubt(
        &self,
        keys: &P::Keys,
        ids: core::ops::RangeInclusive<u64>,
    ) -> Option<u64> {
        self.rows(keys, DeclKind::Token)
            .least(ids, |row| row.said.in_doubt())
            .map(|(id, _)| id)
    }

    /// The peer said again all it declares of `kind`: the rows miss nothing, unless they missed one
    /// of the answer. Whether that changes what they answer.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub(super) fn answered(&mut self, kind: DeclKind) -> bool {
        let answered = *self.missing.of(kind) == Missing::Asked;
        if answered {
            self.found_all(kind);
            self.changed(kind);
        }
        answered
    }

    /// The key a declaration of `kind` resolved to, where `declared` admits it, or else what became
    /// of the declaration: missed, its key not yet known or past the bound of a composed key, which
    /// is counted with the rows' refusals as a keyexpr longer than a row's text is; or outside the
    /// session's closed key set. A miss is the caller's to mark.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub(super) fn resolved<'k, E>(
        &mut self,
        keys: &P::Keys,
        kind: DeclKind,
        resolution: Result<Option<&'k str>, E>,
        declared: crate::key_gate::DeclaredKeys<'_>,
    ) -> Result<&'k str, NotHeld> {
        match resolution {
            Ok(Some(resolved)) if declared.admits(resolved) => Ok(resolved),
            Ok(Some(_)) => Err(NotHeld::OutsideSet),
            Ok(None) => Err(NotHeld::Missed(DeclareCame::UNKNOWN_NUMBER)),
            Err(_) => {
                core::hint::cold_path();
                self.count_refused(keys, kind);
                Err(NotHeld::Missed(DeclareCame::REFUSED))
            }
        }
    }

    /// The rows of `kind` miss nothing again: the link they were declared over is gone, and so is
    /// every entity they missed.
    #[cfg(feature = "storage-profile")]
    pub(super) fn found_all(&mut self, kind: DeclKind) {
        *self.missing.of_mut(kind) = Missing::Nothing;
    }

    /// Whether a declaration of `kind` reaches an entity on `keyexpr` that admits peers as
    /// `locality` says, by the rule `complete_required` and `rule` name (`reach_of`): a poll asks
    /// it with the keyexpr borrowed, so nothing is copied and nothing refused. Out of line: every
    /// kind's table and every judge of a filter asks it, by one body for each policy.
    #[cfg(feature = "storage-profile")]
    #[inline(never)]
    pub(crate) fn reaches(
        &self,
        keys: &P::Keys,
        kind: DeclKind,
        keyexpr: &str,
        locality: Locality,
        complete_required: bool,
        rule: KeyRule,
    ) -> bool {
        reach_of(
            &Self::declared_ref(&self.declared, keys, kind),
            self.misses(kind),
            keyexpr,
            locality,
            complete_required,
            rule,
        )
    }

    /// Whether one declaration of `kind`, and no more, is on a key that meets `keyexpr`, with none the
    /// rows miss.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn meets_one(&self, keys: &P::Keys, kind: DeclKind, keyexpr: &str) -> bool {
        let mut met = Self::declared_ref(&self.declared, keys, kind)
            .into_entries()
            .filter(|(_, held)| {
                crate::keyexpr_match::keyexpr_intersects(held.keyexpr.as_ref(), keyexpr)
            });
        !self.misses(kind) && met.next().is_some() && met.next().is_none()
    }

    /// Drop everything the peer declared of `kind`, in place; the refusal count is kept. Returns
    /// how many declarations were dropped.
    #[cfg(feature = "storage-profile")]
    // Out of line: each end of a peer inlined the drop of every kind it declared.
    #[inline(never)]
    pub(crate) fn forget(&mut self, keys: &P::Keys, kind: DeclKind) -> usize {
        // First, so the drop of the rows stays the call's last.
        self.found_all(kind);
        let dropped = Self::declared_ref(&self.declared, keys, kind).count();
        // SAFETY: as `declared_ref`'s.
        unsafe {
            PeerIds::<PeerDeclaration<P>, P::Keys>::reset_lent(
                self.declared.of_mut(kind),
                keys,
                PeerSlot::Declarations,
            );
        }
        #[cfg(feature = "declaration-repeats-once")]
        if let (Some(at), Some(slot)) = (kind.tabled(), kind.repeats()) {
            // SAFETY: as `declared_ref`'s.
            unsafe { self.aliases.of_mut(at).clear_lent(keys, slot) };
        }
        self.changed(kind);
        dropped
    }

    /// The id the application was told the entity on `key` of completeness `complete` under, when
    /// the peer already holds it, under `id` itself or under another id: a declaration of it adds
    /// nothing the application has not heard.
    #[cfg(all(
        feature = "storage-profile",
        feature = "declaration-repeats-once",
        feature = "codec-declare"
    ))]
    fn told_as(&self, keys: &P::Keys, kind: DeclKind, key: &str, complete: bool) -> Option<u64> {
        let held = self.held_as(keys, kind, key, complete)?;
        Some(self.alias_told(keys, kind, held).unwrap_or(held))
    }

    /// The id of a row of `kind` that names the entity on `key` of completeness `complete`. A
    /// peer that holds no row of the kind, as one whose one declaration of it comes and goes, is
    /// answered without its rows' space.
    #[cfg(all(
        feature = "storage-profile",
        feature = "declaration-repeats-once",
        feature = "codec-declare"
    ))]
    #[inline]
    fn held_as(&self, keys: &P::Keys, kind: DeclKind, key: &str, complete: bool) -> Option<u64> {
        if PeerIds::<PeerDeclaration<P>, P::Keys>::holds_none(self.declared.of(kind)) {
            return None;
        }
        self.held_among(keys, kind, key, complete)
    }

    /// The walk of [`Self::held_as`], one body for a declaration and an undeclaration.
    #[cfg(all(
        feature = "storage-profile",
        feature = "declaration-repeats-once",
        feature = "codec-declare"
    ))]
    #[inline(never)]
    fn held_among(&self, keys: &P::Keys, kind: DeclKind, key: &str, complete: bool) -> Option<u64> {
        Self::declared_ref(&self.declared, keys, kind)
            .into_entries()
            .find(|(_, held)| held.said.complete() == complete && held.keyexpr.as_ref() == key)
            .map(|(id, _)| id)
    }
}

/// A peer's declarations of one kind beside the keys of its tables, lent them at each read
/// ([`PairedIds`]).
#[cfg(feature = "storage-profile")]
pub(super) type DeclaredRows<'a, P> = PairedIds<'a, PeerDeclarations<P>, <P as Storage>::Keys>;

/// List `row`, a row of `kind` just bound of the peer whose face is at `place`, among the tokens on its
/// key, where the policy's keys keep such a list (`crate::key_arena::postings`): what finds the rows
/// that say a key with no other row read.
#[cfg(all(wz_token_lists, feature = "codec-declare"))]
#[inline]
fn list_token<P: Storage>(place: u16, kind: DeclKind, row: &PeerDeclaration<P>) {
    use crate::key_arena::postings::{Posting, PostingKind};
    if matches!(kind, DeclKind::Token) {
        if let Some(key) = crate::bounded::KeyBacking::held(&row.keyexpr) {
            key.join(Posting {
                kind: PostingKind::Token,
                face: place,
            });
        }
    }
}

/// The peer's tables lent the space its keys name for the kind's slots: the one place a view of
/// each is made. A table and the keys are borrowed apart, so the peer's other fields stay usable
/// beside a view.
#[cfg(feature = "storage-profile")]
impl<P: Storage> RemoteDeclPeer<P> {
    /// The declarations of `kind` beside the keys that name their space, to read: each read lends
    /// them their space for itself alone.
    fn declared_ref<'a>(
        declared: &'a ByKind<PeerDeclarations<P>>,
        keys: &'a P::Keys,
        kind: DeclKind,
    ) -> DeclaredRows<'a, P> {
        // SAFETY: the table's rows lie only in the space its keys name for its kind's slot, the
        // owner is passed that kind on every call, and the owner of the keys gives every row back
        // through the old keys before it changes them, so the keys lend the table the space its
        // rows lie in.
        unsafe { PairedIds::new(declared.of(kind), keys, PeerSlot::Declarations) }
    }

    /// The rows of `kind`, to read: what a kind that keeps its own rule over them (the tokens')
    /// reads them through.
    pub(super) fn rows<'a>(&'a self, keys: &'a P::Keys, kind: DeclKind) -> DeclaredRows<'a, P> {
        Self::declared_ref(&self.declared, keys, kind)
    }

    /// Unbind `id` from the rows of `kind` and hand back its row, the rows lent their space for
    /// this alone; a binding goes through [`Self::bind`].
    pub(super) fn unbind(
        &mut self,
        keys: &P::Keys,
        kind: DeclKind,
        id: u64,
    ) -> Option<PeerDeclaration<P>> {
        // A listed row leaves its key's list where it lies.
        #[cfg(wz_token_lists)]
        if matches!(kind, DeclKind::Token) {
            let row = self.rows(keys, kind).find(id);
            if let Some(key) = row.and_then(|row| crate::bounded::KeyBacking::held(&row.keyexpr)) {
                key.leave();
            }
        }
        // SAFETY: as `declared_ref`'s.
        unsafe {
            PeerIds::unbind_lent(self.declared.of_mut(kind), keys, PeerSlot::Declarations, id)
        }
    }

    /// Say at which place of its session's table the peer's face lies.
    #[cfg(wz_token_lists)]
    pub(crate) fn set_place(&mut self, at: usize) {
        debug_assert!(
            at < crate::key_arena::MOST_FACES,
            "a face past those a row names"
        );
        // Below `MOST_FACES`, which a `u16` holds.
        self.place = at as u16;
    }

    /// Have the row `id` of `kind` say `said`, if the rows hold one.
    #[cfg(feature = "codec-declare")]
    pub(super) fn say(&mut self, keys: &P::Keys, kind: DeclKind, id: u64, said: RowSaid) {
        use crate::id_map::IdMap;
        // SAFETY: as `declared_ref`'s.
        let mut rows =
            unsafe { PeerIds::lend(self.declared.of_mut(kind), keys, PeerSlot::Declarations) };
        if let Some(row) = rows.find_mut(id) {
            row.said = said;
        }
    }

    /// The id the entity of `kind` a peer declared under `0` on `keyexpr` is held under, or, where the
    /// rows hold none, the id the next such entity is held under: past every one held, and none when
    /// the greatest id there is is held. `from` is that `0`, under the tag of the member that said it
    /// ([`MappingSpaces::sourced`]), and any other id is the entity's own.
    ///
    /// A member may hold a row on the key said in a life that is over beside the one it says now: the
    /// one that stands is answered first.
    #[cfg(feature = "codec-declare")]
    #[cold]
    #[inline(never)]
    pub(super) fn sourced_id(
        &self,
        keys: &P::Keys,
        kind: DeclKind,
        from: u64,
        keyexpr: &str,
    ) -> Result<u64, Option<u64>> {
        let Some((ids, member)) = sourced_ids(from) else {
            return Ok(from);
        };
        let (mut last, mut before) = (None, None);
        for (id, held) in self.rows(keys, kind).into_entries() {
            if !ids.contains(&id) {
                continue;
            }
            if held.keyexpr.as_ref() == keyexpr {
                if !held.said.unheard() && !held.said.is_gone() {
                    return Ok(id);
                }
                before = Some(id);
            }
            last = last.max(Some(id));
        }
        if let Some(before) = before {
            return Ok(before);
        }
        Err(match member {
            Some(member) => self.free_id(keys, kind, member),
            None => last.map_or(Some(SOURCED_ID_BASE), |last| last.checked_add(1)),
        })
    }

    /// The id the entity an undeclaration of `0` takes is held under: the one of the key it names
    /// (`named` in `spaces`, composed in `out`), and, where it names none, the one there is. None
    /// where it names a key that no such entity is held on or that does not resolve, and where it
    /// names no key and there are several: which of them went is not said, and one kept past its end
    /// is sent what nobody reads, where one let go of early hears nothing more.
    #[cfg(feature = "codec-declare")]
    #[cold]
    #[inline(never)]
    fn sourced_undeclared<'k, PS: Storage, OS: Storage>(
        &self,
        keys: &P::Keys,
        kind: DeclKind,
        named: Option<ExtKeyexpr<'k>>,
        spaces: MappingSpaces<'k, PS, OS>,
        out: KeyexprOut<'k>,
    ) -> Option<u64> {
        let from = spaces.sourced(0);
        if named.is_none() {
            let (ids, _) = sourced_ids(from)?;
            let mut sourced = self
                .rows(keys, kind)
                .into_entries()
                .map(|(id, _)| id)
                .filter(|id| ids.contains(id));
            let first = sourced.next()?;
            return sourced.next().is_none().then_some(first);
        }
        let key = resolve_ext_keyexpr_in(named, spaces, out).ok()??;
        self.sourced_id(keys, kind, from, key).ok()
    }

    /// Count a declaration of `kind` refused before it reached the rows, with what they refuse.
    #[cfg(feature = "codec-declare")]
    pub(super) fn count_refused(&mut self, keys: &P::Keys, kind: DeclKind) {
        // SAFETY: as `declared_ref`'s.
        unsafe {
            PeerIds::<PeerDeclaration<P>, P::Keys>::count_refused_lent(
                self.declared.of_mut(kind),
                keys,
                PeerSlot::Declarations,
            );
        }
    }

    /// The id the application was told the entity of `id` under, if `id` repeats one; none for a
    /// kind that keeps no repeats.
    #[cfg(all(feature = "declaration-repeats-once", feature = "codec-declare"))]
    fn alias_told(&self, keys: &P::Keys, kind: DeclKind, id: u64) -> Option<u64> {
        let (at, slot) = (kind.tabled()?, kind.repeats()?);
        // SAFETY: as `declared_ref`'s.
        unsafe { self.aliases.of(at).told_lent(keys, slot, id) }
    }

    /// Whether the rows of the repeats of `kind` have their memory, taken now where they take it at
    /// their first repeat; `false` for a kind that keeps no repeats.
    #[cfg(all(feature = "declaration-repeats-once", feature = "codec-declare"))]
    fn alias_rows_taken(&mut self, keys: &P::Keys, kind: DeclKind) -> bool {
        let (Some(at), Some(slot)) = (kind.tabled(), kind.repeats()) else {
            return false;
        };
        // SAFETY: as `declared_ref`'s.
        unsafe { self.aliases.of_mut(at).take_rows_lent(keys, slot) }
    }

    /// Record that `id` of `kind` repeats an entity the application was told of under `told`;
    /// nothing for a kind that keeps no repeats.
    #[cfg(all(feature = "declaration-repeats-once", feature = "codec-declare"))]
    fn alias_insert(&mut self, keys: &P::Keys, kind: DeclKind, id: u64, told: u64) {
        let (Some(at), Some(slot)) = (kind.tabled(), kind.repeats()) else {
            return;
        };
        // SAFETY: as `declared_ref`'s.
        unsafe { self.aliases.of_mut(at).insert_lent(keys, slot, id, told) }
    }

    /// Forget the repeat `id` of `kind`, the id it stood for if it was one.
    #[cfg(all(feature = "declaration-repeats-once", feature = "codec-declare"))]
    fn alias_remove(&mut self, keys: &P::Keys, kind: DeclKind, id: u64) -> Option<u64> {
        let (at, slot) = (kind.tabled()?, kind.repeats()?);
        // SAFETY: as `declared_ref`'s.
        unsafe { self.aliases.of_mut(at).remove_lent(keys, slot, id) }
    }

    /// Bind `id` in the rows of `kind` to `resolved`, of completeness `complete`: a declaration of
    /// an id already held replaces it, as zenoh's session does
    /// (`zenoh/src/api/session.rs` @ `state.remote_subscribers.insert(m.id, expr.clone());`), but a
    /// token's: the first declaration
    /// of a token's id wins, as zenoh's session keeps it
    /// (`zenoh/src/api/session.rs` @ `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id)`),
    /// so its retraction, which carries the id alone, names the key it was declared on; a token's
    /// id is the token rule's (`RemoteTokens::bound_as`), read by its caller. Refused past the
    /// kind's room or quota and for a key the rows' key space has no room for, as zenoh-pico drops
    /// one its heap cannot hold, and for a keyexpr longer than a row's text, each counted with the
    /// rows' refusals: what the rows then miss, which the caller marks ([`Self::miss`]). Answers
    /// the row bound and whether the id was held ([`crate::id_map::Bound`]), the change marked as
    /// [`Self::changed`] marks it, or `None` when refused. The row keeps `said` beside its key. The
    /// one bind of every kind's rows.
    #[cfg(feature = "codec-declare")]
    #[inline(never)]
    pub(super) fn bind<'a>(
        &'a mut self,
        keys: &'a P::Keys,
        kind: DeclKind,
        id: u64,
        resolved: &str,
        said: RowSaid,
    ) -> Option<crate::id_map::Bound<'a, PeerDeclaration<P>>> {
        let quota = *self.quota.of(kind);
        let key_quota = *self.key_quota.of(kind);
        let mut text = key_text_within::<P>(keys, resolved, key_quota);
        // A token's key is its peer's, told to the session's own subscribers as it is: kept at its own
        // length, as a key the peer declared under an id is.
        if matches!(kind, DeclKind::Token)
            && matches!(text, Err(crate::bounded::KeyUnkept::TooLong))
        {
            core::hint::cold_path();
            text = crate::id_map::peer_key_text_within::<P>(keys, resolved, key_quota);
        }
        let Ok(text) = text else {
            return self.bind_unkept(keys, kind, id);
        };
        // SAFETY: as `declared_ref`'s.
        let bound = unsafe {
            PeerIds::bind_lent_row(
                self.declared.of_mut(kind),
                keys,
                PeerSlot::Declarations,
                id,
                PeerDeclaration {
                    keyexpr: text,
                    said,
                },
                matches!(kind, DeclKind::Token),
                |count| quota.admits_in::<P>(count),
            )
        }
        .ok()?;
        #[cfg(wz_token_lists)]
        if let Some(row) = bound.row.filter(|_| !bound.held) {
            list_token(self.place, kind, row);
        }
        // `Self::changed`, read off the epochs alone while the row is borrowed: a token, whose
        // kept repeat changes nothing, has none.
        if let Some(at) = kind.tabled() {
            self.epoch.of(at).moved();
        }
        Some(bound)
    }

    /// What [`Self::bind`] answers of an `id` whose key the rows cannot keep.
    #[cfg(feature = "codec-declare")]
    #[cold]
    #[inline(never)]
    fn bind_unkept<'a>(
        &'a mut self,
        keys: &'a P::Keys,
        kind: DeclKind,
        id: u64,
    ) -> Option<crate::id_map::Bound<'a, PeerDeclaration<P>>> {
        // A token's id held is kept whatever its repeat carries, as zenoh asks only whether the id
        // is vacant.
        if matches!(kind, DeclKind::Token)
            && Self::declared_ref(&self.declared, keys, kind)
                .find(id)
                .is_some()
        {
            return Some(crate::id_map::Bound {
                row: None,
                held: true,
            });
        }
        // Too long for a row's text, or no room in the rows' key space: refused before the rows are
        // asked, and counted with what they refuse.
        self.count_refused(keys, kind);
        None
    }

    /// Give every lent row of `kind` back through the keys that name its space; rows a table
    /// keeps itself are kept.
    pub(crate) fn release(&mut self, keys: &P::Keys, kind: DeclKind) {
        // SAFETY: as `declared_ref`'s.
        unsafe {
            PeerIds::release(self.declared.of_mut(kind), keys, PeerSlot::Declarations);
        }
        #[cfg(feature = "declaration-repeats-once")]
        if let (Some(at), Some(slot)) = (kind.tabled(), kind.repeats()) {
            // SAFETY: as `declared_ref`'s.
            unsafe {
                self.aliases.of_mut(at).release(keys, slot);
            }
        }
    }

    /// [`Self::release`] of every kind: what the owner of the peer side does before it drops it
    /// or changes the keys.
    pub(crate) fn release_all(&mut self, keys: &P::Keys) {
        for kind in [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token] {
            self.release(keys, kind);
        }
    }
}

/// The kinds a peer declares, as types: what names the view of a peer side a kind is lent
/// ([`KindDecls`]).
pub mod kinds {
    /// The subscribers a peer declared.
    pub enum Subscriber {}
    /// The queryables a peer declared.
    pub enum Queryable {}
    /// The liveliness tokens a peer declared.
    pub enum Token {}
}

/// A kind of a peer's declarations named as a type ([`kinds`]).
pub trait OfKind {
    /// The kind, as the bodies of the peer side are passed it.
    const KIND: DeclKind;
}

impl OfKind for kinds::Subscriber {
    const KIND: DeclKind = DeclKind::Subscriber;
}

impl OfKind for kinds::Queryable {
    const KIND: DeclKind = DeclKind::Queryable;
}

impl OfKind for kinds::Token {
    const KIND: DeclKind = DeclKind::Token;
}

/// One peer's declarations of the kind `K` names: a view of the one peer side
/// ([`RemoteDeclPeer`]), reached by reference from it ([`RemoteDeclPeer::kind`]) and lent like
/// any table of the set ([`TableView`](crate::table_view::TableView)). Its methods pass the kind
/// to the peer side's bodies; what it reads and writes is the kind's alone.
#[repr(transparent)]
pub struct KindDecls<K, P: Storage = Profile>(
    pub(super) RemoteDeclPeer<P>,
    core::marker::PhantomData<K>,
);

impl<K, P: Storage> crate::table_view::KeyedTable for KindDecls<K, P> {
    type Keys = P::Keys;
}

/// The subscribers a peer declared: the subscriber view of its declarations.
pub type RemoteSubscribers<P = Profile> = KindDecls<kinds::Subscriber, P>;
/// The queryables a peer declared: the queryable view of its declarations.
pub type RemoteQueryables<P = Profile> = KindDecls<kinds::Queryable, P>;
/// The liveliness tokens a peer declared: the token view of its declarations.
pub type RemoteTokens<P = Profile> = KindDecls<kinds::Token, P>;

/// What its set lends of the peer's declarations, to read: each kind's view, lent the same.
impl<'v, P: Storage> crate::table_view::TableView<'v, RemoteDeclPeer<P>> {
    /// The view of the kind `K` names.
    pub fn of<K: OfKind>(self) -> crate::table_view::TableView<'v, KindDecls<K, P>> {
        let lent = self.lent();
        crate::table_view::TableView::from_set(self.table().kind::<K>(), lent)
    }

    /// The subscribers the peer declared.
    pub fn subscribers(self) -> crate::table_view::TableView<'v, RemoteSubscribers<P>> {
        self.of()
    }

    /// The queryables the peer declared.
    pub fn queryables(self) -> crate::table_view::TableView<'v, RemoteQueryables<P>> {
        self.of()
    }

    /// The liveliness tokens the peer declared.
    pub fn tokens(self) -> crate::table_view::TableView<'v, RemoteTokens<P>> {
        self.of()
    }

    /// The key of what the peer declared of `kind` under `id`, a token told gone among them.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub fn key_of(self, kind: DeclKind, id: u64) -> Option<&'v str> {
        let (peer, keys) = self.parts();
        let row = peer.rows(keys, kind).find(id)?;
        Some(row.keyexpr.as_ref())
    }

    /// The id what the member of a group tagged `sender` declared of `kind` on `key` by that key alone
    /// ([`said_by_key`]) is held under, or what stands of it on that key under no name of its own
    /// ([`NAMELESS`]).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub fn held_by_key(self, kind: DeclKind, sender: u64, key: &str) -> Option<u64> {
        let (peer, keys) = self.parts();
        let from = crate::wire_id::sender_entity_id(sender, 0);
        peer.sourced_id(keys, kind, from, key).ok()
    }
}

/// What its set lends of the peer's declarations, to write: one kind's view at a time, lent the
/// same.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, RemoteDeclPeer<P>> {
    /// The view of the kind `K` names, for the whole of this lend.
    pub fn into_kind<K: OfKind>(self) -> crate::table_view::TableViewMut<'v, KindDecls<K, P>> {
        let (peer, lent) = self.into_lent();
        crate::table_view::TableViewMut::from_set(peer.kind_mut::<K>(), lent)
    }

    /// Mark what the peer declared that `asks` names, by its kind and its key, unheard, as it is asked
    /// for all it declares of it: each declaration of it from here on clears its own mark, and what
    /// its answer leaves marked it declares no more. `asks` is asked of a kind with no key whether
    /// any of it is. The marks of the rest are taken back, as all are where the ask came to no
    /// answer. What the peer is read as declaring moves with neither.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    #[inline(never)]
    pub fn mark_unheard(&mut self, asks: AsksKey<'_>) {
        let (peer, keys) = self.parts();
        peer.mark_unheard(keys, asks);
    }

    /// As above, of a build that reads no declaration: the peer is held as declaring nothing.
    #[cfg(all(not(feature = "codec-declare"), feature = "storage-profile"))]
    #[inline(always)]
    pub fn mark_unheard(&mut self, _asks: AsksKey<'_>) {}

    /// Mark what the members of a group declared unheard, as the group is asked for it, where `asks`
    /// answers with `true` of its kind and its key: of the others nothing is said by an answer that leaves
    /// them out, but, of a token, one to an ask for each member's own. `asks` is asked of a kind with no
    /// key whether the group was asked for any of it: what it was not asked for stays as it is marked.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[cold]
    #[inline(never)]
    pub fn mark_asked(&mut self, asks: AsksKey<'_>) {
        let (peer, keys) = self.parts();
        peer.mark_asked(keys, asks);
    }

    /// Whether what the peer declared of `kind` under `id` is held as said unasked: what it says in
    /// answer to an Interest under the same id is that declaration again.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn holds_unasked(&mut self, kind: DeclKind, id: u64) -> bool {
        let (peer, keys) = self.parts();
        peer.holds_unasked(keys, kind, id)
    }

    /// Mark what the peer declared of `kind` under `id` as said in answer to an Interest alone, where
    /// that Interest `asks` for its key: it goes as the last Interest that asks for it ends
    /// (`SlotObserverOf::let_go_answers_among`). A declaration of the peer's own under the id takes
    /// the mark back.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn mark_answer(&mut self, kind: DeclKind, id: u64, asks: Consult<'_, str>) {
        let (peer, keys) = self.parts();
        peer.mark_answer(keys, kind, id, asks);
    }

    /// Hold what the member tagged `sender` of a group declared under no name of its own
    /// ([`NAMELESS`]), as it began again and says anew, by numbers of its own, what it declares.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[cold]
    pub fn mark_member_unheard(&mut self, sender: u64) {
        let (peer, keys) = self.parts();
        peer.mark_member_unheard(keys, sender);
    }

    /// Hold what a group's member declared of `kind` under `id` under `now`, the name its node gives it
    /// now, which no row is held under; where that is its key ([`said_by_key`]), by which it is found
    /// ([`Self::held_by_key`]), under an id of none among those of the member `now` is of.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub fn rename(&mut self, kind: DeclKind, id: u64, now: u64) {
        let (peer, keys) = self.parts();
        let now = if said_by_key(kind, now) {
            peer.free_id(keys, kind, crate::wire_id::entity_sender(now))
        } else {
            Some(now)
        };
        if let Some(now) = now {
            peer.rename(keys, kind, id, now, false);
        }
    }

    /// The node of a group's member took back the token held under `id` by a word that may be of a life
    /// before and come late ([`RowSaid::doubted`]).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[cold]
    pub fn doubt_token(&mut self, id: u64) {
        let (peer, keys) = self.parts();
        peer.marks(keys, DeclKind::Token, id, RowSaid::doubted);
    }

    /// Hold what a group's member tagged `from` declared as the one tagged `to` did from here on, as
    /// a node that stood at the address of each stands at the second alone, and is asked
    /// for what went over; its tokens too where `tokens`, which else stay `from`'s and end with it.
    /// Whether anything did.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[cold]
    pub fn hand_over(&mut self, from: u64, to: u64, tokens: bool) -> bool {
        let (peer, keys) = self.parts();
        peer.hand_over(keys, from, to, tokens)
    }

    /// The view of the kind `K` names, for a shorter lend.
    pub fn kind_mut<K: OfKind>(&mut self) -> crate::table_view::TableViewMut<'_, KindDecls<K, P>> {
        self.reborrow().into_kind()
    }

    /// The subscribers the peer declared, to read.
    pub fn subscribers(&self) -> crate::table_view::TableView<'_, RemoteSubscribers<P>> {
        self.shared().of()
    }

    /// The subscribers the peer declared, to write.
    pub fn subscribers_mut(&mut self) -> crate::table_view::TableViewMut<'_, RemoteSubscribers<P>> {
        self.kind_mut()
    }

    /// The subscribers the peer declared, to write, for the whole of this lend.
    pub fn into_subscribers(self) -> crate::table_view::TableViewMut<'v, RemoteSubscribers<P>> {
        self.into_kind()
    }

    /// The queryables the peer declared, to read.
    pub fn queryables(&self) -> crate::table_view::TableView<'_, RemoteQueryables<P>> {
        self.shared().of()
    }

    /// The queryables the peer declared, to write.
    pub fn queryables_mut(&mut self) -> crate::table_view::TableViewMut<'_, RemoteQueryables<P>> {
        self.kind_mut()
    }

    /// The queryables the peer declared, to write, for the whole of this lend.
    pub fn into_queryables(self) -> crate::table_view::TableViewMut<'v, RemoteQueryables<P>> {
        self.into_kind()
    }

    /// The liveliness tokens the peer declared, to read.
    pub fn tokens(&self) -> crate::table_view::TableView<'_, RemoteTokens<P>> {
        self.shared().of()
    }

    /// The liveliness tokens the peer declared, to write.
    pub fn tokens_mut(&mut self) -> crate::table_view::TableViewMut<'_, RemoteTokens<P>> {
        self.kind_mut()
    }

    /// The liveliness tokens the peer declared, to write, for the whole of this lend.
    pub fn into_tokens(self) -> crate::table_view::TableViewMut<'v, RemoteTokens<P>> {
        self.into_kind()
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
    /// The observer of the table's holder, told ahead of the installed ones.
    own: D::Own,
    /// The matching listeners (pico `Z_FEATURE_MATCHING`): re-evaluated against the peer's rows on
    /// every change, each watch's sink fired on a verdict flip.
    /// A watch is judged by the peer re-evaluated last.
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
            own: D::Own::default(),
            #[cfg(all(feature = "session-matching", feature = "alloc"))]
            matching_watches: MatchingWatchList::new(),
            #[cfg(not(all(feature = "session-matching", feature = "alloc")))]
            matching_watches: core::marker::PhantomData,
        }
    }
}

/// The lines a description holds for one [`RemoteDeclTable`] of the lent policy: its
/// watchers'.
pub const REMOTE_DECL_TABLE_LINES: usize = crate::decl_sink::DECL_OBSERVER_LINES;

// SAFETY: of a policy whose sequences are empty at all zero bytes (`ZeroSeqs`): the watchers are a
// `DeclObserverPair` of it (`ZeroEmpty`); the holder's own observer is `ZeroEmpty`
// (`OwnDeclSink`); the matching watches a `MatchingWatchList` of none (`ZeroEmpty`) or no field
// at all. Nothing drops a value, every list holding none.
unsafe impl<D: DeclSink, U: UndeclSink, P: crate::bounded::ZeroSeqs, M: MatchingReport>
    crate::bounded::ZeroEmpty for RemoteDeclTable<D, U, P, M>
{
}

impl<D: DeclSink, U: UndeclSink, P: crate::bounded::Described, M: MatchingReport>
    RemoteDeclTable<D, U, P, M>
{
    /// The description of a table at `at`: its watcher pair's lines
    /// ([`DeclObserverPair::places`](crate::decl_sink::DeclObserverPair::places)).
    pub const fn places(at: usize) -> crate::bounded::RegionLines<REMOTE_DECL_TABLE_LINES> {
        crate::bounded::RegionLines::EMPTY.with(
            &DeclObserverPair::<D, U, P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, observers)),
            ),
            0,
        )
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage, M: MatchingReport> RemoteDeclTable<D, U, P, M> {
    /// Hold each observer list to the `MAX_DECL_OBSERVERS` its creator resolved
    /// ([`crate::decl_sink::DeclObserverPair::limit_to`]).
    pub fn limit_observers_to(&mut self, quota: crate::limits::MaxDeclObserversHeld) {
        self.observers.limit_to(quota);
    }

    /// The holder's own observer ([`DeclSink::Own`]), to set what it does.
    pub fn own_observer_mut(&mut self) -> &mut D::Own {
        &mut self.own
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
    pub(crate) fn declare_matching_listener_seeded<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        criterion: Criterion,
        local_matching: bool,
        sink: M,
    ) -> u64 {
        let held = RemoteDeclPeer::<Q>::declared_ref(&peer.declared, keys, kind);
        let initial = declared_reach(&held, peer.misses(kind), &criterion) || local_matching;
        self.matching_watches.register(criterion, initial, sink)
    }

    /// Re-evaluate every matching watch after a change this table cannot see: an entity declared
    /// or undeclared on THIS session. The remote half is read from the peer's rows of `kind`,
    /// `local_matching` gives the local half. Returns the number of watches that flipped.
    #[cfg(all(feature = "session-matching", feature = "alloc"))]
    pub(crate) fn reevaluate_matching<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        local_matching: LocalMatch<'_>,
    ) -> usize {
        self.reread_reach(kind, peer, keys, local_matching)
    }

    /// Flip-fire the matching watches whose remote half the peer's rows of `kind` answer: what
    /// follows every change to the rows, or to what they miss. The one consult of the rows each
    /// re-evaluation reads them by.
    #[cfg(feature = "session-matching")]
    fn reread_reach<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        local_matching: LocalMatch<'_>,
    ) -> usize {
        // The rows are lent to each watch's consult, so a change nothing watches lends none.
        self.matching_watches.reevaluate(
            |c| {
                let held = RemoteDeclPeer::<Q>::declared_ref(&peer.declared, keys, kind);
                declared_reach(&held, peer.misses(kind), c)
            },
            |c| local_matching.call(c),
        )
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
    pub(crate) fn flush_declarations_on_link_loss<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        local_matching: LocalMatch<'_>,
    ) -> usize {
        let _ = &local_matching;
        let dropped = peer.forget(keys, kind);
        #[cfg(feature = "session-matching")]
        self.reread_reach(kind, peer, keys, local_matching);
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

    /// Hand the holder's own observer, then each installed `on_decl` observer, the borrowed
    /// [`DeclView`]; the count of the installed ones fired.
    pub fn dispatch_declared_borrowed(&mut self, view: &dyn DeclView) -> usize {
        self.own.on_declared(view);
        self.observers.fire_declared(view)
    }

    /// Hand each installed `on_undecl` observer the bare `id`; the count fired.
    pub fn dispatch_undeclared(&mut self, id: u64) -> usize {
        self.observers.fire_undeclared(id)
    }

    /// Hand each installed `on_undecl` observer the declaration retracted, as its row held it;
    /// the count fired.
    pub fn dispatch_undeclared_of(&mut self, view: &dyn DeclView) -> usize {
        self.observers.fire_undeclared_of(view)
    }

    /// Route an inbound `Declare` body through the table of `kind`: its declaration and its
    /// undeclaration are applied, every other variant is another table's. A keyexpr that does not
    /// resolve yet drops the declaration; one longer than a composed key is refused and counted.
    /// `local_matching` is the session's own half of every matching verdict, so a watch held by a
    /// local entity is not flipped by an unrelated remote undeclaration.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub(crate) fn dispatch_declare_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: LocalMatch<'_>,
    ) {
        let peer_keyexpr_table: MappingSpaces<'a, PS, OS> = peer_keyexpr_table.into();
        // The id an undeclaration takes, the key it names read where its own id names nothing.
        let taken = |peer: &RemoteDeclPeer<Q>, id: u64, extensions: Option<&[_]>| {
            if id != 0 {
                return id;
            }
            peer.sourced_undeclared(
                keys,
                kind,
                ExtKeyexpr::of_chain(extensions),
                peer_keyexpr_table,
                (&mut KeyexprBuf::new()).into(),
            )
            .unwrap_or(id)
        };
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
                crate::queryable_info::read_queryable_info(crate::held_list::HeldList::entries(
                    &decl.extensions,
                ))
                .complete,
            ),
            (DeclKind::Subscriber, DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl)) => {
                let extensions = crate::held_list::HeldList::entries(&undecl.extensions);
                let id = taken(peer, undecl.id, extensions);
                self.apply_undeclared(kind, peer, keys, id, Reads::every(local_matching));
                return;
            }
            (DeclKind::Queryable, DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl)) => {
                let extensions = crate::held_list::HeldList::entries(&undecl.extensions);
                let id = taken(peer, undecl.id, extensions);
                self.apply_undeclared(kind, peer, keys, id, Reads::every(local_matching));
                return;
            }
            _ => return,
        };
        let id = peer_keyexpr_table.sourced(id);
        let mut composed = KeyexprBuf::new();
        let resolution = resolve_wireexpr_into(wire, peer_keyexpr_table, (&mut composed).into());
        let declared = peer_keyexpr_table.declared_keys();
        let resolved = match peer.resolved(keys, kind, resolution, declared) {
            Ok(resolved) => resolved,
            Err(NotHeld::Missed(came)) => {
                self.missed(kind, peer, keys, local_matching, None, came);
                return;
            }
            Err(NotHeld::OutsideSet) => {
                self.outside_set(kind, peer, keys, id, Reads::every(local_matching));
                return;
            }
        };
        self.apply_declared(
            kind,
            crate::table_view::TableViewMut::new(peer, keys),
            id,
            resolved,
            complete,
            Reads::every(local_matching),
        );
    }

    /// `Self::dispatch_declare_with_local` for a `Declare` the in-place receive path lends
    /// ([`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)): the same arms, refusals and fan-out over the declaration as
    /// it is decoded where its frame lies. Only the reading differs: a key that has to be composed
    /// is composed in `out`. Whether it moved a row whose key `reads` says the session watches: one
    /// refused or not resolved is read as moving it ([`Self::missed`]), and a declaration of
    /// another kind, a token's among them, moves no row of this table. Beside it whether the rows
    /// refused the declaration. A Final is the subscribers' kind's to take, `interest_id` the
    /// Interest its Declare names: whether it ended the peer's first declarations, which what the
    /// session reads of them moves with.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_declare_view_with_local<'a, 'f, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        body: &DeclareVariant<'f>,
        interest_id: Option<u64>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        reads: Reads<'_>,
        out: KeyexprOut<'_>,
    ) -> DeclareCame {
        let (id, wire, complete) = match (kind, body) {
            (DeclKind::Subscriber, DeclareVariant::CodecZenohDeclSubscriber(decl)) => {
                (decl.id, &decl.keyexpr.body, false)
            }
            (DeclKind::Queryable, DeclareVariant::CodecZenohDeclQueryable(decl)) => (
                decl.id,
                &decl.keyexpr.body,
                decl.extensions.as_option().is_some() && states_complete(decl),
            ),
            (DeclKind::Subscriber, DeclareVariant::CodecZenohUndeclSubscriber(undecl)) => {
                let mut id = undecl.id;
                if id == 0 {
                    let named = undecl.wire_expr.as_option().map(ExtKeyexpr::kept);
                    let spaces = peer_keyexpr_table.into();
                    id = peer
                        .sourced_undeclared(keys, kind, named, spaces, out)
                        .unwrap_or(id);
                }
                let met = self.apply_undeclared(kind, peer, keys, id, reads);
                return DeclareCame::moving(met);
            }
            (DeclKind::Queryable, DeclareVariant::CodecZenohUndeclQueryable(undecl)) => {
                let mut id = undecl.id;
                if id == 0 {
                    let named = undecl.wire_expr.as_option().map(ExtKeyexpr::kept);
                    let spaces = peer_keyexpr_table.into();
                    id = peer
                        .sourced_undeclared(keys, kind, named, spaces, out)
                        .unwrap_or(id);
                }
                let met = self.apply_undeclared(kind, peer, keys, id, reads);
                return DeclareCame::moving(met);
            }
            (DeclKind::Subscriber, DeclareVariant::CodecZenohDeclFinal(_)) => {
                let ended = peer.final_arrived(ends_first_declarations(true, interest_id));
                return DeclareCame::moving(ended);
            }
            _ => return DeclareCame::NOTHING,
        };
        let peer_keyexpr_table: MappingSpaces<'a, PS, OS> = peer_keyexpr_table.into();
        let id = peer_keyexpr_table.sourced(id);
        let resolution = resolve_wireexpr_viewed(wire, peer_keyexpr_table, out);
        let declared = peer_keyexpr_table.declared_keys();
        let resolved = match peer.resolved(keys, kind, resolution, declared) {
            Ok(resolved) => resolved,
            Err(NotHeld::Missed(came)) => {
                peer.heard(keys, kind, id);
                return self.missed(kind, peer, keys, reads.local, None, came);
            }
            Err(NotHeld::OutsideSet) => return self.outside_set(kind, peer, keys, id, reads),
        };
        self.apply_declared(
            kind,
            crate::table_view::TableViewMut::new(peer, keys),
            id,
            resolved,
            complete,
            reads,
        )
    }

    /// A declaration of `kind` the peer's rows do not hold, refused and counted, or of a key that
    /// did not resolve: the rows miss it ([`RemoteDeclPeer::miss`]) and are read as reaching every
    /// entity, so it flips the matching watches and moves what the session watches whatever its
    /// key, beside `came`, whether the rows refused it. Every miss answers so, the first and a
    /// repeat alike, as no first is kept apart. One the rows refused is told to the observers of what
    /// the peer declares, with its key where it was read (`resolved`), as they are told no
    /// declaration of it ([`DeclSink::on_refused`]).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    fn missed<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        local_matching: LocalMatch<'_>,
        resolved: Option<&str>,
        came: DeclareCame,
    ) -> DeclareCame {
        peer.miss(kind);
        if came.refused() {
            self.observers.fire_refused(resolved);
        }
        #[cfg(feature = "session-matching")]
        self.reread_reach(kind, peer, keys, local_matching);
        #[cfg(not(feature = "session-matching"))]
        let _ = (keys, local_matching);
        came | DeclareCame::MOVED
    }

    /// The peer declared `id` on a key outside the session's closed key set: the rows take none of it
    /// and miss nothing, as it reaches no entity of the session's. An id they hold on another key is
    /// let go of, as the declaration of any other key would replace it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    fn outside_set<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        id: u64,
        reads: Reads<'_>,
    ) -> DeclareCame {
        if peer.rows(keys, kind).find(id).is_none() {
            return DeclareCame::NOTHING;
        }
        DeclareCame::moving(self.apply_undeclared(kind, peer, keys, id, reads))
    }

    /// Read the peer's rows of `kind` as missing a declaration nothing was read of, as one the
    /// link lost is: no row refused it, so none is counted. A kind that misses one already is read
    /// so, and told of nothing.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub(super) fn missed_unread<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        local_matching: LocalMatch<'_>,
    ) {
        if peer.misses(kind) {
            // Missed anew: the answer of an ask under way does not make up for it.
            *peer.missing.of_mut(kind) = Missing::Some;
        } else {
            self.missed(kind, peer, keys, local_matching, None, DeclareCame::NOTHING);
        }
    }

    /// The peer answered an ask for all it declares whole: each of its rows of `kind` marked unheard
    /// still is taken as undeclared, the retraction the link lost, and the rows miss nothing again
    /// ([`RemoteDeclPeer::answered`]).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    #[inline(never)]
    pub(super) fn let_go_unheard<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        local_matching: LocalMatch<'_>,
    ) {
        // What moved is the caller's to mark, whatever the filters read of it.
        let reads = Reads {
            local: local_matching,
            watches: Watches::every(),
        };
        let mut from = Some(0);
        while let Some(id) =
            from.and_then(|from| peer.least_unheard(keys, kind, from..=u64::MAX, true))
        {
            self.apply_undeclared(kind, peer, keys, id, reads);
            from = id.checked_add(1);
        }
        if peer.answered(kind) {
            #[cfg(feature = "session-matching")]
            self.reread_reach(kind, peer, keys, local_matching);
        }
    }

    /// An Interest of the session's ended: each of the peer's rows of `kind` said in answer to an
    /// Interest alone ([`RowSaid::answers`]) that none left `asks` for is taken as undeclared, as the
    /// peer retracts it no more. Whether any was.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cold]
    pub(super) fn let_go_answers<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        local_matching: LocalMatch<'_>,
        asks: Consult<'_, str>,
    ) -> bool {
        let mut went = false;
        let mut from = Some(0);
        while let Some(id) =
            from.and_then(|from| peer.least_unasked_answer(keys, kind, from..=u64::MAX, asks))
        {
            from = id.checked_add(1);
            // As `Self::let_go_unheard` reads them.
            let reads = Reads {
                local: local_matching,
                watches: Watches::every(),
            };
            self.apply_undeclared(kind, peer, keys, id, reads);
            went = true;
        }
        went
    }

    /// What a declaration does once its keyexpr and completeness are read, whichever form carried
    /// it: bind it in the peer's rows (refusing and counting past the room, the quota or a row's
    /// text, which the rows then miss), tell the observers once per entity, and flip-fire the
    /// matching watches.
    // Out of line where a peer's rows are inline (no `peer-row-pools`), whose case read smaller
    // with it; inline where they are pooled, whose case read larger by the body it made.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[cfg_attr(not(feature = "peer-row-pools"), inline(never))]
    fn apply_declared<Q: Storage>(
        &mut self,
        kind: DeclKind,
        peer: crate::table_view::TableViewMut<'_, RemoteDeclPeer<Q>>,
        id: u64,
        resolved: &str,
        complete: bool,
        reads: Reads<'_>,
    ) -> DeclareCame {
        let Reads {
            local: local_matching,
            watches,
        } = reads;
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        // Consumed only by the `session-matching` re-evaluation below.
        let _ = &local_matching;
        // An entity declared under `0` is one for each key, held under an id of the rows' own. With
        // no id left past the ones held it is refused as past the room.
        let id = if names_none(id) {
            match peer.sourced_id(keys, kind, id, resolved) {
                Ok(held) => held,
                Err(Some(next)) => next,
                Err(None) => {
                    peer.count_refused(keys, kind);
                    let refused = DeclareCame::REFUSED;
                    return self.missed(kind, peer, keys, local_matching, Some(resolved), refused);
                }
            }
        } else {
            id
        };
        #[cfg(feature = "declaration-repeats-once")]
        let told_as = peer.told_as(keys, kind, resolved, complete);
        // A repeat is kept as an alias, whose rows may be taken at their first alias: one they
        // find no memory for is refused before anything of it is kept, as a declaration the
        // table has no room for, so no id stands that the application was not told of.
        #[cfg(feature = "declaration-repeats-once")]
        if told_as.is_some_and(|told| told != id) && !peer.alias_rows_taken(keys, kind) {
            peer.count_refused(keys, kind);
            let refused = DeclareCame::REFUSED;
            return self.missed(kind, peer, keys, local_matching, Some(resolved), refused);
        }
        // A declaration of an id already held replaces it (`RemoteDeclPeer::bind`). Past the room
        // or the quota it is refused and counted by the table, and announced to the observers as
        // refused and not as declared, so what they are told is what the table holds; the rows then
        // miss it.
        let met = watches.meets(resolved);
        let said = RowSaid::entity(complete, watches.kept(met));
        let Some(bound) = peer.bind(keys, kind, id, resolved, said) else {
            if met.met() {
                watches.unread();
            }
            peer.heard(keys, kind, id);
            let refused = DeclareCame::REFUSED;
            return self.missed(kind, peer, keys, local_matching, Some(resolved), refused);
        };
        // An id held already let go of the key it named before, whose filters counted it.
        if bound.held & met.met() {
            watches.unread();
        }
        let moved = met.met() | bound.held;
        // An entity the peer already declared with this completeness is not news: the row is
        // kept for a withdrawal by either id and the application hears of it once.
        #[cfg(feature = "declaration-repeats-once")]
        if let Some(told) = told_as {
            if told != id {
                peer.alias_insert(keys, kind, id, told);
            }
            return DeclareCame::moving(moved);
        }
        // The key as the row just bound keeps it, so a holder that reads it past the call holds
        // its block rather than copy it.
        if <D::Own as OwnDeclSink>::TOLD || self.on_decl_len() != 0 {
            let view = BorrowedDecl {
                id,
                keyexpr: resolved,
                held: bound
                    .row
                    .and_then(|row| crate::bounded::KeyBacking::held(&row.keyexpr)),
            };
            self.dispatch_declared_borrowed(&view);
        }
        // An id that repeated an entity and now names another is no repeat: forgotten once the
        // observers are told, who reach none of the peer's tables.
        #[cfg(feature = "declaration-repeats-once")]
        peer.alias_remove(keys, kind, id);
        // The rows changed: flip-fire the matching watches.
        #[cfg(feature = "session-matching")]
        self.reread_reach(kind, peer, keys, local_matching);
        DeclareCame::moving(moved)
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
        keys: &Q::Keys,
        id: u64,
        reads: Reads<'_>,
    ) -> bool {
        let Reads {
            local: local_matching,
            watches,
        } = reads;
        let _ = &local_matching;
        // An id the table does not hold changes nothing, so neither the observers nor the
        // matching watches hear of it and the counter stands. The row is kept to the end of the
        // call: the observers are told the key the id was declared on, which a holder that reads
        // it past the call holds the block of, as it does a declaration's.
        let Some(row) = peer.unbind(keys, kind, id) else {
            #[cfg(feature = "unknown-retraction-count")]
            if let Some(at) = kind.tabled() {
                let unknown = peer.unknown_undeclares.of_mut(at);
                *unknown = unknown.saturating_add(1);
            }
            return false;
        };
        peer.changed(kind);
        // As its declaration read it, where no filter was declared or undeclared since.
        let met = watches.of_row(row.said.met(), row.keyexpr.as_ref());
        // Told gone when the entity's last declaration goes, under the id it was told by: while
        // one of the rows left still names it, it is not.
        #[cfg(feature = "declaration-repeats-once")]
        let report = {
            let told = peer.alias_remove(keys, kind, id);
            if peer
                .held_as(keys, kind, row.keyexpr.as_ref(), row.said.complete())
                .is_some()
            {
                return met;
            }
            told.unwrap_or(id)
        };
        #[cfg(not(feature = "declaration-repeats-once"))]
        let report = id;
        self.dispatch_undeclared_of(&BorrowedDecl {
            id: report,
            keyexpr: row.keyexpr.as_ref(),
            held: crate::bounded::KeyBacking::held(&row.keyexpr),
        });
        // See `apply_declared`.
        #[cfg(feature = "session-matching")]
        self.reread_reach(kind, peer, keys, local_matching);
        met
    }

    /// Drain a batch of owned records through [`Self::dispatch_declare_with_local`]. Answers
    /// whether the batch carried the final of the initial interest, which ends the peer's first
    /// declarations for the kind that waits on it (`ends_first_declarations`).
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub(crate) fn dispatch_messages_with_local<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        local_matching: LocalMatch<'_>,
    ) -> bool {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        let mut ended = false;
        for message in messages {
            if let NetworkMessage::Declare(decl) = message {
                ended |= ends_first_declarations(
                    matches!(decl.body, DeclareOwnedVariant::CodecZenohDeclFinal(_)),
                    decl.interest_id.as_option().copied(),
                );
                self.dispatch_declare_with_local(
                    kind,
                    peer,
                    keys,
                    &decl.body,
                    peer_keyexpr_table,
                    local_matching,
                );
            }
        }
        ended
    }

    /// One Declare lent where its frame lies, through the table of `kind`, read as
    /// [`Self::dispatch_declare_view_with_local`] reads it. Whether it moved what the session reads
    /// the peer's declarations for: a row `reads` answers for, or what the record says of the peer
    /// beside it, that its first declarations ended; and whether the rows refused the declaration. The subscribers' kind is the one whose reader takes the records
    /// that declare nothing, so the final of the initial interest is taken with it.
    // Written into its caller: a dispatch that tells the record's kind hands it to the one table
    // of that kind from one place (`SlotObserverOf::declarations_of_record`).
    #[inline]
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_record_of_kind<'a, Q: Storage, PS: Storage, OS: Storage>(
        &mut self,
        kind: DeclKind,
        peer: &mut RemoteDeclPeer<Q>,
        keys: &Q::Keys,
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        reads: Reads<'_>,
        out: KeyexprOut<'_>,
    ) -> DeclareCame {
        let sender = declare.sender();
        let declare = declare.view();
        let interest_id = declare.interest_id.as_option().copied();
        self.dispatch_declare_view_with_local(
            kind,
            peer,
            keys,
            &declare.body,
            interest_id,
            MappingSpaces::from_sender(peer_keyexpr_table.into(), sender),
            reads,
            out,
        )
    }
}

/// Whether `decl`, a queryable's declaration that carries a chain, says it answers the whole of its
/// key: `false` where the chain states nothing of it, as where there is no chain.
// Out of line: the walk of the chain ends before the declaration is bound, whose calls its place
// would stand under for every kind.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
#[inline(never)]
fn states_complete(decl: &wz_codecs::decl_queryable::DeclQueryableView<'_>) -> bool {
    crate::queryable_info::read_queryable_info_of(crate::ext_view::walked(
        decl.extensions.as_option(),
    ))
    .complete
}

/// What the session reads of a peer's declarations, which a dispatch reads each row it moves
/// against: its own half of every matching verdict (`local`), and its write filters (`watches`, what
/// a dispatch answers by).
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
#[derive(Clone, Copy)]
pub(crate) struct Reads<'r> {
    pub(crate) local: LocalMatch<'r>,
    pub(crate) watches: Watches<'r>,
}

/// The session's write filters as a dispatch reads the rows it moves against them: whether a key
/// meets one, and how many moves of them that is read after. A row keeps the answer its
/// declaration got ([`Met`]), so its undeclaration reads no key while the filters stand.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
#[derive(Clone, Copy)]
pub struct Watches<'r> {
    meets: KeyMeets<'r>,
    at: FilterMoves,
}

#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
impl<'r> Watches<'r> {
    /// The filters `meets` reads, after `at` moves of them.
    pub fn new(meets: KeyMeets<'r>, at: FilterMoves) -> Self {
        Self { meets, at }
    }

    /// Every key read as met: a caller that reads no answer of what moved.
    pub(crate) fn every() -> Self {
        Self::new(KeyMeets::new(&met_by_every_key), FilterMoves::UNCOUNTED)
    }

    /// Which filters `key`, which a peer declares now, meets.
    fn meets(&self, key: &str) -> Meeting {
        self.meets.call(key, RowMove::Declared)
    }

    /// What a row declared now keeps of `met`, its key's answer.
    fn kept(&self, met: Meeting) -> Met {
        Met::read(self.at, met)
    }

    /// Whether the key `key` of a row that went, which kept `met`, meets a filter.
    fn of_row(&self, met: Met, key: &str) -> bool {
        let row = match met.under(self.at) {
            Some(Meeting::NONE) => return false,
            Some(met) => RowMove::GoneAsRead(met),
            None => RowMove::Gone,
        };
        self.meets.call(key, row).met()
    }

    /// The peer's rows miss a declaration the filters were told of: each asks the peers again.
    fn unread(&self) {
        self.meets.call("", RowMove::Unread);
    }
}

/// What became of the row a dispatch asks the session's write filters about ([`KeyMeets`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowMove {
    /// The peer declares it now, which opens each filter it meets.
    Declared,
    /// It went, and kept no answer of the filters that stand now: its key is read.
    Gone,
    /// It went, and met the filters that stand now as told: its key is read against none.
    GoneAsRead(Meeting),
    /// No row's: what the filters keep of the peers' answers is let go of.
    Unread,
}

#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
crate::thin_fn! {
    /// Which of the session's write filters a key meets, as a dispatch reads each row it moves, and
    /// what became of that row (`row`), by which the filters keep their answers: a thin callback, so
    /// the closure a caller hands is one body in the image and not a second copy behind a vtable's
    /// `call_once`.
    pub struct KeyMeets: Fn(key: &str, row: RowMove) -> Meeting;
}

/// Every key read as met (`Reads::every`).
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
fn met_by_every_key(_: &str, _: RowMove) -> Meeting {
    Meeting::SOME
}

#[cfg(all(feature = "codec-declare", feature = "alloc"))]
impl<'r> Reads<'r> {
    /// `local` with every key read as met: a caller that reads no answer of what moved.
    pub(crate) fn every(local: LocalMatch<'r>) -> Self {
        Self {
            local,
            watches: Watches::every(),
        }
    }
}

/// How many times the session's write filters were declared or undeclared: what a row's answer
/// against them is kept under ([`Met`]). The count stops at its ceiling, under which no answer is
/// kept, so one count never stands for two sets of filters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilterMoves(u16);

impl FilterMoves {
    /// Filters whose moves are not counted, or no longer: every key is read against them.
    pub const UNCOUNTED: Self = Self(u16::MAX >> 1);

    /// One filter more or less.
    pub fn moved(&mut self) {
        if *self != Self::UNCOUNTED {
            self.0 = self.0.saturating_add(1);
        }
    }
}

/// Which of the session's write filters the key of a peer's declaration met: none, one alone, told
/// by how many filters stand before it in their table's order, or some that are not told apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meeting(u16);

impl Meeting {
    /// It met no filter.
    pub const NONE: Self = Self(0);
    /// It met a filter, and which one is not told.
    pub const SOME: Self = Self(1);

    /// It met the filter that `nth` others stand before, and no other: [`Self::SOME`] past the room
    /// a row keeps it in, whose last value is left out, so no entity's row, whatever its marks, reads
    /// as a token taken back ([`RowSaid::TAKEN_BACK`]).
    pub fn alone(nth: usize) -> Self {
        match u16::try_from(nth) {
            Ok(nth) if nth < (u16::MAX >> 2) - 2 => Self(nth.saturating_add(2)),
            _ => Self::SOME,
        }
    }

    /// Whether it met a filter.
    pub const fn met(self) -> bool {
        self.0 != 0
    }

    /// How many filters stand before the one it met alone.
    pub fn nth(self) -> Option<usize> {
        self.0.checked_sub(2).map(usize::from)
    }
}

/// Which of the session's write filters the key of a peer's declaration met, as its declaration read
/// it ([`Meeting`], between a low and a top bit left to the row), with the moves of the filters it was read after
/// ([`FilterMoves`]), from one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Met([u16; 2]);

impl Met {
    /// No answer kept: the row's key was read against no filter, or after uncounted moves.
    pub const UNREAD: Self = Self([0, 0]);

    /// `met`, read after `at` moves.
    pub fn read(at: FilterMoves, met: Meeting) -> Self {
        if at == FilterMoves::UNCOUNTED {
            return Self::UNREAD;
        }
        Self([met.0 << 1, at.0.saturating_add(1)])
    }

    /// The answer kept, where it was read after `at` moves and is still the one.
    pub fn under(self, at: FilterMoves) -> Option<Meeting> {
        let [met, read_at] = self.0;
        (read_at == at.0.saturating_add(1)).then_some(Meeting(met >> 1))
    }
}

/// What the row of a peer's declaration states beside its key, by its kind, in one room: of a
/// subscriber or a queryable whether the peer declared it `complete`, which only a queryable
/// states, and how its key met the session's write filters ([`Met`]); of a token, which states
/// neither, the last entity id the session had handed out as the token was bound. In the top bit,
/// which none of them reaches, whether the peer was asked for all it declares since it last said
/// this one ([`Self::unheard`]); of a token, in the bit under it, whether its node took it back by a
/// word that may be late ([`Self::in_doubt`]), and in the next whether that ask was on no key of it
/// ([`Self::apart`]); and of a subscriber or a queryable, in the top bit of
/// the first half, whether the peer said it in answer to an Interest alone ([`Self::answers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowSaid([u16; 2]);

/// The mark of a row unheard, in the second half of its room: past every count of the filters' moves
/// an entity's row keeps ([`FilterMoves::UNCOUNTED`], under which none is kept), and past every id a
/// token's does ([`LAST_GIVEN`]).
const UNHEARD: u16 = 1 << 15;

/// The mark of a token's row in doubt ([`RowSaid::in_doubt`]), in the second half of its room: past every
/// id it keeps ([`LAST_GIVEN`]). An entity's row reaches the bit and carries no such mark.
const IN_DOUBT: u16 = 1 << 14;

/// The mark of a token's row whose key no ask was on ([`RowSaid::apart`]), in the second half of its room:
/// past every id it keeps ([`LAST_GIVEN`]). An entity's row reaches the bit and carries no such mark.
const APART: u16 = 1 << 13;

/// The mark of an entity's row said in answer to an Interest alone, in the first half of its room: past
/// every filter its key is told to have met ([`Meeting::alone`]). A token's row reaches the bit and
/// carries no such mark.
const ANSWERS: u16 = 1 << 15;

/// The greatest entity id a token's row keeps: under any of its marks it is neither [`RowSaid::TAKEN_BACK`] nor
/// [`RowSaid::LET_GO`] yet.
const LAST_GIVEN: crate::wire_id::EntityId = (1 << 29) - 2;

/// A session that starts to count at the last place it may, counts as far again before a row keeps less
/// than its id.
const _: () = assert!(
    LAST_GIVEN / 2 >= crate::wire_id::RequestNames::LAST_START,
    "a token's row keeps the ids a session hands out"
);

impl RowSaid {
    /// Of a subscriber or a queryable.
    pub fn entity(complete: bool, met: Met) -> Self {
        let Met([which, read_at]) = met;
        Self([which | u16::from(complete), read_at])
    }

    /// Of a token bound after `given`, the last entity id handed out: a liveliness subscriber of a
    /// later id finds the token standing, and one of that id or an earlier one is told it as news.
    /// An id past the room is kept as the last one in it.
    pub fn token(given: crate::wire_id::EntityId) -> Self {
        let [a, b, c, d] = given.min(LAST_GIVEN).to_le_bytes();
        Self([u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])])
    }

    /// Of a token its node took back by its word over another link of it, which every row it reaches
    /// was told then: this link's row says nothing more, and stands only until the same word, or the
    /// link's end, lets go of it. Kept as a token bound after the last entity id there is, which
    /// none is.
    pub const TAKEN_BACK: Self = Self([u16::MAX; 2]);

    /// Whether the token's node took it back over another link of it ([`Self::TAKEN_BACK`]).
    pub fn taken_back(self) -> bool {
        self == Self::TAKEN_BACK
    }

    /// Of a token told gone as a group's member that never took it back was let go of: its row stands
    /// for the member to be met again in the life it said it in, and says nothing till then. Kept as
    /// [`Self::TAKEN_BACK`] is, with no mark, past `LAST_GIVEN` too.
    pub const LET_GO: Self = Self([u16::MAX, !UNHEARD]);

    /// Whether the token was told gone, whichever way: its row stands for no token that is alive.
    pub fn is_gone(self) -> bool {
        self.taken_back() || self == Self::LET_GO
    }

    /// The same, marked unheard as the peer is asked for all it declares, or not. A token told gone
    /// carries no mark: its row stands for its own word alone.
    pub fn marked(self, unheard: bool) -> Self {
        if self.is_gone() {
            return self;
        }
        let [which, read_at] = self.0;
        let mark = if unheard { UNHEARD } else { 0 };
        Self([which, (read_at & !UNHEARD) | mark])
    }

    /// The same token, taken back by a word of its node that may be of a life before and come late: it
    /// stands until the node shows which. One told gone carries no mark.
    pub fn doubted(self) -> Self {
        if self.is_gone() {
            return self;
        }
        Self([self.0[0], self.0[1] | IN_DOUBT])
    }

    /// Whether the token was taken back so and not said since ([`Self::doubted`]).
    pub fn in_doubt(self) -> bool {
        self.0[1] & IN_DOUBT != 0 && !self.is_gone()
    }

    /// The same token, marked unheard as a group was asked for its members' tokens on keys of which one
    /// meets its own (`asked`) or none does. One told gone carries no mark.
    #[cfg(any(
        all(test, feature = "alloc", feature = "codec-declare"),
        all(
            feature = "session-multicast",
            feature = "alloc",
            feature = "codec-declare",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        )
    ))]
    fn asked_for(self, asked: bool) -> Self {
        if self.is_gone() {
            return self;
        }
        let mark = if asked { 0 } else { APART };
        Self([self.0[0], (self.0[1] & !APART) | UNHEARD | mark])
    }

    /// Whether the token is unheard, and no ask made since it was said was on a key that meets its own
    /// ([`Self::asked_for`]): that an answer leaves it out says nothing of it.
    #[cfg(all(
        feature = "codec-declare",
        any(feature = "storage-profile", all(test, feature = "alloc"))
    ))]
    fn apart(self) -> bool {
        self.0[1] & APART != 0 && self.unheard()
    }

    /// The same of `kind`, said again or held by another name: a token no more in doubt.
    #[cfg(all(
        feature = "codec-declare",
        any(feature = "storage-profile", all(test, feature = "alloc"))
    ))]
    fn sure(self, kind: DeclKind) -> Self {
        if kind != DeclKind::Token || !self.in_doubt() {
            return self;
        }
        Self([self.0[0], self.0[1] & !IN_DOUBT])
    }

    /// Whether the peer was asked for all it declares since it last said this one.
    pub fn unheard(self) -> bool {
        self.0[1] & UNHEARD != 0 && !self.taken_back()
    }

    /// Whether the peer declared the subscriber or the queryable `complete`.
    pub fn complete(self) -> bool {
        self.0[0] & 1 != 0
    }

    /// How the key of the subscriber or the queryable met the session's write filters.
    pub fn met(self) -> Met {
        Met([self.0[0] & !(ANSWERS | 1), self.0[1] & !UNHEARD])
    }

    /// The same subscriber or queryable, said in answer to an Interest alone.
    pub fn in_answer(self) -> Self {
        Self([self.0[0] | ANSWERS, self.0[1]])
    }

    /// Whether the peer said the subscriber or the queryable in answer to an Interest of the
    /// session's and not unasked: it retracts it no more once that Interest ended, as zenoh's peer
    /// lets go of what it answered one with
    /// (`zenoh/src/net/routing/dispatcher/local_resources.rs` @
    /// `pub(crate) fn remove_simple_resource_interest(&mut self, simple_interest: InterestId) {`).
    pub fn answers(self) -> bool {
        self.0[0] & ANSWERS != 0
    }

    /// The last entity id handed out as the token was bound.
    pub fn given(self) -> crate::wire_id::EntityId {
        let ([a, b], [c, d]) = (
            self.0[0].to_le_bytes(),
            (self.0[1] & !(UNHEARD | IN_DOUBT | APART)).to_le_bytes(),
        );
        crate::wire_id::EntityId::from_le_bytes([a, b, c, d])
    }
}

/// Whether a record ends the peer's first declarations: a `DeclareFinal` (`is_final`) of the
/// initial interest ([`crate::extbound::INITIAL_INTEREST_ID`]). Another interest's final answers
/// some other question, and an unsolicited one ends nothing.
#[cfg(all(
    feature = "codec-declare",
    any(feature = "alloc", feature = "storage-profile")
))]
#[inline(always)]
fn ends_first_declarations(is_final: bool, interest_id: Option<u64>) -> bool {
    is_final && interest_id == Some(crate::extbound::INITIAL_INTEREST_ID)
}

/// The Interest the answer to which `declare` ends: the interest id of a `DeclareFinal` that names one,
/// `None` for any other declaration.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
pub fn ended_interest(declare: &wz_codecs::declare::DeclareView<'_>) -> Option<u64> {
    match (declare.interest_id.as_option().copied(), &declare.body) {
        (Some(interest_id), wz_codecs::declare::DeclareViewVariant::CodecZenohDeclFinal(_)) => {
            Some(interest_id)
        }
        _ => None,
    }
}

/// The id the peer declares the entity of `declare` under, `None` for one that declares no entity.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
pub fn declared_id(declare: &wz_codecs::declare::DeclareView<'_>) -> Option<u64> {
    use wz_codecs::declare::DeclareViewVariant as Body;
    match &declare.body {
        Body::CodecZenohDeclSubscriber(decl) => Some(decl.id),
        Body::CodecZenohDeclQueryable(decl) => Some(decl.id),
        Body::CodecZenohDeclToken(decl) => Some(decl.id),
        _ => None,
    }
}

/// The entity `declare` declares or takes back: its kind, the id its peer names it by, and whether it
/// is taken back. `None` for one that names none.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
pub fn named_entity(
    declare: &wz_codecs::declare::DeclareView<'_>,
) -> Option<(DeclKind, u64, bool)> {
    let (id, taken_back) = match &declare.body {
        DeclareVariant::CodecZenohUndeclSubscriber(undecl) => (undecl.id, true),
        DeclareVariant::CodecZenohUndeclQueryable(undecl) => (undecl.id, true),
        DeclareVariant::CodecZenohUndeclToken(undecl) => (undecl.id, true),
        _ => (declared_id(declare)?, false),
    };
    Some((DeclKind::named_by(&declare.body)?, id, taken_back))
}

/// The key of the entity `declare` names, read in `spaces` and composed in `out`; `None` for one that
/// names none, or no key `spaces` hold.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
pub fn named_key<'k, 'f: 'k, P: Storage, O: Storage>(
    declare: &'k wz_codecs::declare::DeclareView<'f>,
    spaces: crate::wireexpr_resolve::MappingSpaces<'k, P, O>,
    out: crate::wireexpr_resolve::KeyexprOut<'k>,
) -> Option<&'k str> {
    use crate::declare_ext_keyexpr::{resolve_ext_keyexpr_in, ExtKeyexpr};
    let taken_back = match &declare.body {
        DeclareVariant::CodecZenohUndeclSubscriber(undecl) => Some(&undecl.wire_expr),
        DeclareVariant::CodecZenohUndeclQueryable(undecl) => Some(&undecl.wire_expr),
        DeclareVariant::CodecZenohUndeclToken(undecl) => Some(&undecl.wire_expr),
        _ => None,
    };
    if let Some(named) = taken_back {
        let named = named.as_option().map(ExtKeyexpr::kept);
        return resolve_ext_keyexpr_in(named, spaces.without_own(), out)
            .ok()
            .flatten();
    }
    let declared = match &declare.body {
        DeclareVariant::CodecZenohDeclSubscriber(decl) => &decl.keyexpr,
        DeclareVariant::CodecZenohDeclQueryable(decl) => &decl.keyexpr,
        DeclareVariant::CodecZenohDeclToken(decl) => &decl.keyexpr,
        _ => return None,
    };
    crate::wireexpr_resolve::resolve_wireexpr_viewed(&declared.body, spaces, out)
        .ok()
        .flatten()
}

/// The least number of the ids an entity of a group's member is held under where no name its node
/// gave it stands, one it declared under `0` among them: a member counts its own from the least, and
/// reaches none of these.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
pub const NAMELESS: u64 = 1 << 31;

/// The least of the last ids past [`NAMELESS`], each of no number a member reaches: where a row goes
/// whose own ([`nameless`]) is held.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
const SPARE: u64 = u32::MAX as u64 - u16::MAX as u64;

/// The id past [`NAMELESS`] an entity said by `id` is held under where that name stands no more. One
/// held under the last (`SPARE`), taken where another is held under this one, is of no id a member reaches.
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
pub const fn nameless(id: u64) -> u64 {
    NAMELESS | id
}

#[cfg(all(test, feature = "alloc", feature = "codec-declare"))]
mod tests {
    use super::*;
    use crate::decl_sink::{BoxedDeclSink, BoxedUndeclSink};
    use crate::transport_profile::owned::DeclareOwnedVariant;
    use alloc::format;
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

    /// A declaration reaches a key it meets and one it lies beneath, chunk by chunk, and none it only
    /// begins or shares letters with. Turned red by a cut inside a chunk, or a declaration read whole
    /// alone (`reaches_from`).
    #[test]
    fn a_declaration_reaches_the_keys_it_meets_and_those_it_lies_beneath() {
        for (declared, key, reaches) in [
            ("demo/a", "demo/a", true),
            ("demo/a/b", "demo", true),
            ("demo/@v/b", "demo", true),
            ("demo", "demo/a", false),
            ("demos/a", "demo", false),
            ("other/demo", "demo", false),
        ] {
            assert_eq!(reaches_from(declared, key), reaches, "{declared} on {key}");
        }
        #[cfg(all(
            feature = "keyexpr-wildcard-single",
            feature = "keyexpr-wildcard-double"
        ))]
        for (declared, key, reaches) in [
            ("*/a", "demo", true),
            ("**/a", "demo/b", true),
            ("demo/**", "demo/a/b", true),
            ("other/**", "demo", false),
        ] {
            assert_eq!(reaches_from(declared, key), reaches, "{declared} on {key}");
        }
    }

    /// The holder's own observer is told each declaration the rows hold ahead of the installed
    /// observers, and takes no row of theirs: a list of its whole bound installs beside it and
    /// counts itself alone. One installed in no list tells it as well, and a declaration of
    /// another kind tells neither. Turned red by a table that tells its own observer only where
    /// one is installed (`RemoteDeclTable::apply_declared`), or after them.
    #[test]
    fn the_holders_own_observer_is_told_first_and_takes_no_installed_row() {
        std::thread_local! {
            static TOLD: core::cell::RefCell<Vec<(&'static str, String)>> =
                const { core::cell::RefCell::new(Vec::new()) };
        }
        fn note(who: &'static str, decl: &dyn DeclView) {
            TOLD.with_borrow_mut(|told| told.push((who, decl.keyexpr().to_string())));
        }

        #[derive(Default)]
        struct Holder {
            told: u32,
        }
        crate::zero_empty!(Holder { told });
        impl OwnDeclSink for Holder {
            const TOLD: bool = true;

            fn on_declared(&mut self, decl: &dyn DeclView) {
                self.told += 1;
                note("own", decl);
            }
        }

        struct Installed;
        impl DeclSink for Installed {
            type Own = Holder;

            fn on_declared(&mut self, decl: &dyn DeclView) {
                note("installed", decl);
            }
        }

        let mut table = RemoteDeclTable::<Installed, BoxedUndeclSink>::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let keys = &<Profile as Storage>::Keys::default();
        let mut declare = |table: &mut RemoteDeclTable<Installed, BoxedUndeclSink>, id, key| {
            table.dispatch_declare_with_local(
                DeclKind::Subscriber,
                &mut peer,
                keys,
                &DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(id, 0, Some(key))),
                &HashMap::new(),
                LocalMatch::new(&|_| false),
            );
        };
        declare(&mut table, 1, "home/a");
        assert_eq!(table.own_observer_mut().told, 1, "told with none installed");
        for _ in 0..crate::caps::MAX_DECL_OBSERVERS {
            table
                .on_declared_sink(Installed)
                .expect("the whole list is the installed observers'");
        }
        assert_eq!(table.on_decl_len(), crate::caps::MAX_DECL_OBSERVERS);
        TOLD.take();
        declare(&mut table, 2, "home/b");
        let told = TOLD.take();
        assert_eq!(told.len(), 1 + crate::caps::MAX_DECL_OBSERVERS);
        assert!(told.iter().all(|(_, key)| key == "home/b"));
        assert_eq!(
            told.iter().position(|(who, _)| *who == "own"),
            Some(0),
            "the holder's own first"
        );
        table.dispatch_declare_with_local(
            DeclKind::Subscriber,
            &mut RemoteDeclPeer::<Profile>::default(),
            keys,
            &DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(3, 0, Some("home/c"))),
            &HashMap::new(),
            LocalMatch::new(&|_| false),
        );
        assert_eq!(TOLD.take(), [], "a queryable is nothing to this table");
    }

    /// A declaration the rows refuse is told to the installed observers as refused, with its key, and
    /// not as declared; one the rows hold is told as declared alone. One whose id and suffix compose a
    /// key longer than any the table holds is told with none where the build has no room to compose it
    /// (`KEYEXPR_BUF_IS_FIXED`), and one of an id nobody declared is told of not at all, as the peer
    /// is asked for it again. Turned red by a refusal no observer is told of
    /// (`RemoteDeclTable::missed`), or one told as declared.
    #[test]
    fn an_observer_is_told_the_key_of_a_refused_declaration() {
        use crate::limit_binding::Quota;
        use crate::limits::SessionLimits;
        use crate::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED;
        type Told = Arc<Mutex<Vec<(bool, Option<String>)>>>;

        struct Installed(Told);
        impl DeclSink for Installed {
            type Own = ();

            fn on_declared(&mut self, decl: &dyn DeclView) {
                let key = decl.keyexpr().to_string();
                self.0.lock().unwrap().push((true, Some(key)));
            }

            fn on_refused(&mut self, keyexpr: Option<&str>) {
                let key = keyexpr.map(str::to_string);
                self.0.lock().unwrap().push((false, key));
            }
        }

        let mut limits = SessionLimits::defaults();
        if limits.select_max_remote_decls(Quota::at_most(1)).is_err() {
            // A build whose domain is one value states no lower quota.
            return;
        }
        let told = Told::default();
        let mut table = RemoteDeclTable::<Installed, BoxedUndeclSink>::default();
        if table.on_declared_sink(Installed(told.clone())).is_err() {
            return;
        }
        let mut peer = RemoteDeclPeer::<Profile>::default();
        peer.limit_to(DeclKind::Subscriber, limits.max_remote_decls_held());
        let keys = &<Profile as Storage>::Keys::default();
        let long = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES);
        let mut ids: HashMap<u64, String> = HashMap::new();
        ids.insert(1, "home/".to_string());
        for (id, by_id, key) in [
            (1, 0, "home/a"),
            (2, 0, "home/b"),
            (3, 7, ""),
            (4, 1, long.as_str()),
        ] {
            let key = (!key.is_empty()).then_some(key);
            table.dispatch_declare_with_local(
                DeclKind::Subscriber,
                &mut peer,
                keys,
                &DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(id, by_id, key)),
                &ids,
                LocalMatch::new(&|_| false),
            );
        }
        let told = told.lock().unwrap();
        assert_eq!(
            *told,
            [
                (true, Some("home/a".to_string())),
                (false, Some("home/b".to_string())),
                (
                    false,
                    (!KEYEXPR_BUF_IS_FIXED).then(|| format!("home/{long}"))
                ),
            ]
        );
    }

    /// One table body serves both kinds, and the kind passed is what decides which declarations
    /// it takes: a subscriber's declaration is nothing to a queryable table and the other way
    /// round, and each lands in the table of its own kind.
    #[test]
    fn one_table_reads_only_its_kinds_declarations() {
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let keys = <Profile as Storage>::Keys::default();
        let subscriber =
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(7, 0, Some("home/sub")));
        let queryable =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(8, 0, Some("home/q")));

        table.dispatch_declare_with_local(
            DeclKind::Queryable,
            &mut peer,
            &keys,
            &subscriber,
            &HashMap::new(),
            LocalMatch::new(&|_| false),
        );
        assert_eq!(
            peer.declared_count(&keys, DeclKind::Queryable),
            0,
            "not a queryable"
        );
        table.dispatch_declare_with_local(
            DeclKind::Subscriber,
            &mut peer,
            &keys,
            &queryable,
            &HashMap::new(),
            LocalMatch::new(&|_| false),
        );
        assert_eq!(
            peer.declared_count(&keys, DeclKind::Subscriber),
            0,
            "not a subscriber"
        );

        table.dispatch_declare_with_local(
            DeclKind::Subscriber,
            &mut peer,
            &keys,
            &subscriber,
            &HashMap::new(),
            LocalMatch::new(&|_| false),
        );
        assert_eq!(
            peer.iter_declared_info(&keys, DeclKind::Subscriber)
                .collect::<alloc::vec::Vec<_>>(),
            alloc::vec![(7, "home/sub", false)],
            "a subscriber's row, never complete"
        );
    }

    /// Entities a peer declares under the id `0`, as one that answers a CURRENT Interest it keeps no
    /// row of does, are one for each key: each is held beside the others and beside an entity of an
    /// id, one declared again is the row it was, of the completeness it states last, and an
    /// undeclaration of `0` takes the row of the key it names, and the one there is where it names
    /// none. The CONTROLs are an undeclaration that names a key none is held on, and one that names
    /// none while two are, which take nothing. Turned red by a row bound under the id it came by
    /// (`RemoteDeclTable::apply_declared`), which the next key replaces, and by an undeclaration
    /// that reads no key (`RemoteDeclPeer::undeclared_as`).
    #[test]
    fn entities_declared_under_id_zero_are_one_for_each_key() {
        for kind in [DeclKind::Subscriber, DeclKind::Queryable] {
            let mut table = Table::default();
            let mut peer = RemoteDeclPeer::<Profile>::default();
            let keys = <Profile as Storage>::Keys::default();
            let queryable = kind == DeclKind::Queryable;
            let declare = |id: u64, key: &str, complete: bool| {
                if queryable {
                    DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable_with_info(
                        id,
                        0,
                        Some(key),
                        complete,
                        0,
                    ))
                } else {
                    DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(id, 0, Some(key)))
                }
            };
            let undeclare = |key: Option<&str>| match (queryable, key) {
                (true, Some(key)) => DeclareOwnedVariant::CodecZenohUndeclQueryable(
                    undecl_queryable_naming(0, 0, key),
                ),
                (true, None) => DeclareOwnedVariant::CodecZenohUndeclQueryable(undecl_queryable(0)),
                (false, Some(key)) => DeclareOwnedVariant::CodecZenohUndeclSubscriber(
                    undecl_subscriber_naming(0, 0, key),
                ),
                (false, None) => {
                    DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(0))
                }
            };
            let mut held_after = |body: DeclareOwnedVariant| {
                table.dispatch_declare_with_local(
                    kind,
                    &mut peer,
                    &keys,
                    &body,
                    &HashMap::new(),
                    LocalMatch::new(&|_| false),
                );
                let mut held: Vec<(String, bool)> = peer
                    .iter_declared_info(&keys, kind)
                    .map(|(_, key, complete)| (key.to_string(), complete))
                    .collect();
                held.sort();
                held
            };
            let rows = |keys: &[(&str, bool)]| -> Vec<(String, bool)> {
                keys.iter()
                    .map(|(key, complete)| (key.to_string(), *complete))
                    .collect()
            };
            assert_eq!(
                held_after(declare(7, "demo/7", false)),
                rows(&[("demo/7", false)])
            );
            let _ = held_after(declare(7, "demo/moved", false));
            assert_eq!(
                held_after(declare(7, "demo/7", false)),
                rows(&[("demo/7", false)]),
                "{kind:?}: CONTROL: an id of the peer's moves to the key it names last"
            );
            let _ = held_after(declare(0, "demo/a", false));
            let three = rows(&[("demo/7", false), ("demo/a", false), ("demo/b", false)]);
            assert_eq!(held_after(declare(0, "demo/b", false)), three, "{kind:?}");
            assert_eq!(
                held_after(declare(0, "demo/b", true)),
                rows(&[("demo/7", false), ("demo/a", false), ("demo/b", queryable)]),
                "{kind:?}: declared again"
            );
            let _ = held_after(declare(0, "demo/b", false));
            for (named, why) in [
                (Some("demo/c"), "CONTROL: a key none is held on"),
                (None, "CONTROL: no key, of two"),
            ] {
                assert_eq!(held_after(undeclare(named)), three, "{kind:?}: {why}");
            }
            assert_eq!(
                held_after(undeclare(Some("demo/a"))),
                rows(&[("demo/7", false), ("demo/b", false)]),
                "{kind:?}: the row of the key named"
            );
            assert_eq!(
                held_after(undeclare(None)),
                rows(&[("demo/7", false)]),
                "{kind:?}: the one there is"
            );
        }
    }

    /// An entity declared under the id `0` with no id left to hold it under is refused, and the rows
    /// miss it, so every filter is read as open; it is not held under an id another entity has. The
    /// CONTROL is the rows before it, which miss nothing. Turned red by an id past the last one that
    /// wraps, or by a refusal that leaves the rows read as whole (`RemoteDeclTable::apply_declared`).
    #[test]
    fn an_entity_of_id_zero_past_the_last_id_is_refused_and_missed() {
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let keys = <Profile as Storage>::Keys::default();
        for (id, key) in [(u64::MAX, "demo/last"), (0, "demo/new")] {
            assert!(!peer.misses(DeclKind::Subscriber), "CONTROL: before {key}");
            table.dispatch_declare_with_local(
                DeclKind::Subscriber,
                &mut peer,
                &keys,
                &DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(id, 0, Some(key))),
                &HashMap::new(),
                LocalMatch::new(&|_| false),
            );
        }
        assert!(peer.misses(DeclKind::Subscriber), "the one refused");
        let held: Vec<(u64, String)> = peer
            .iter_declared(&keys, DeclKind::Subscriber)
            .map(|(id, key)| (id, key.to_string()))
            .collect();
        assert_eq!(held, [(u64::MAX, "demo/last".to_string())]);
    }

    /// The one reach reads the criterion's kind: a publisher is reached by an intersecting row
    /// whatever its completeness, and a querier that asks for complete answers is not answered by
    /// an incomplete one, while an ordinary querier is.
    // The queryable's key is a pattern.
    #[cfg(all(feature = "session-matching", feature = "keyexpr-wildcard-double"))]
    #[test]
    fn a_querier_is_answered_by_completeness_and_a_publisher_by_intersection() {
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let keys = <Profile as Storage>::Keys::default();
        let incomplete =
            DeclareOwnedVariant::CodecZenohDeclQueryable(decl_queryable(3, 0, Some("home/**")));
        table.dispatch_declare_with_local(
            DeclKind::Queryable,
            &mut peer,
            &keys,
            &incomplete,
            &HashMap::new(),
            LocalMatch::new(&|_| false),
        );
        let held =
            RemoteDeclPeer::<Profile>::declared_ref(&peer.declared, &keys, DeclKind::Queryable);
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
            declared_reach(&held, false, &publisher),
            "intersection reaches a publisher"
        );
        assert!(
            !declared_reach(&held, false, &complete_querier),
            "an incomplete row does not answer a complete querier"
        );
        assert!(
            declared_reach(&held, false, &ordinary_querier),
            "but answers an ordinary one"
        );
    }

    /// A lent declaration of the table's kind on `M=0` id 7 (`ours/7`), or its undeclaration, read
    /// through a table and a peer side against `meets`.
    fn told_of(
        table: &mut Table,
        peer: &mut RemoteDeclPeer<Profile>,
        kind: DeclKind,
        body: &DeclareVariant<'_>,
        meets: &dyn Fn(&str) -> bool,
        at: FilterMoves,
    ) -> bool {
        let mut theirs = HashMap::new();
        theirs.insert(7u64, "theirs/7".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/7".to_string());
        let keys = <Profile as Storage>::Keys::default();
        table
            .dispatch_declare_view_with_local(
                kind,
                peer,
                &keys,
                body,
                None,
                MappingSpaces::with_own(&theirs, &own),
                Reads {
                    local: LocalMatch::new(&|_| false),
                    watches: Watches::new(
                        KeyMeets::new(&|key: &str, row| match row {
                            RowMove::Declared | RowMove::Gone if meets(key) => Meeting::alone(0),
                            RowMove::Declared | RowMove::Gone | RowMove::Unread => Meeting::NONE,
                            RowMove::GoneAsRead(met) => met,
                        }),
                        at,
                    ),
                },
                (&mut KeyexprBuf::new()).into(),
            )
            .moved()
    }

    /// Whether a lent declaration moved a row whose key the session watches: a declaration and an
    /// undeclaration of a row whose key `meets` answers yes for did, and one it answers no for, an
    /// undeclaration of an id the table does not hold, and one of another table's kind did not, nor
    /// did a token to either table whatever its key. The CONTROL is the table's rows, both gone at
    /// the end. Turned red by a dispatch that answers yes whatever `meets` says, that reads `meets`
    /// off another key than the row's, or that takes a declaration of no kind of its table as moving
    /// it.
    #[test]
    fn a_lent_declaration_tells_whether_it_met_a_watched_key() {
        use wz_codecs::undecl_subscriber::UndeclSubscriberView;
        let declare = |id| {
            DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
                id,
                keyexpr: WireexprView {
                    body: WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView {
                        id: 7,
                        suffix_len: Default::default(),
                        suffix: Default::default(),
                    }),
                },
                ..Default::default()
            })
        };
        let undeclare = |id| {
            DeclareVariant::CodecZenohUndeclSubscriber(UndeclSubscriberView {
                id,
                ..Default::default()
            })
        };
        let watched = |key: &str| key == "ours/7";
        let unwatched = |_: &str| false;
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let sub = DeclKind::Subscriber;
        let mut told = |kind, body: &DeclareVariant<'_>, meets: &dyn Fn(&str) -> bool| {
            told_of(
                &mut table,
                &mut peer,
                kind,
                body,
                meets,
                FilterMoves::UNCOUNTED,
            )
        };
        assert!(!told(sub, &declare(1), &unwatched));
        assert!(
            told(sub, &declare(2), &watched),
            "the watched key, read as the row holds it"
        );
        assert!(
            !told(DeclKind::Queryable, &declare(3), &watched),
            "a subscriber is nothing to the queryables' table"
        );
        assert!(
            !told(sub, &undeclare(9), &watched),
            "an id the table does not hold"
        );
        let token = DeclareVariant::CodecZenohDeclToken(wz_codecs::decl_token::DeclTokenView {
            id: 4,
            keyexpr: WireexprView {
                body: WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView {
                    id: 7,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Default::default()
        });
        let untoken =
            DeclareVariant::CodecZenohUndeclToken(wz_codecs::undecl_token::UndeclTokenView {
                id: 4,
                ..Default::default()
            });
        for kind in [sub, DeclKind::Queryable] {
            for body in [&token, &untoken] {
                assert!(
                    !told(kind, body, &watched),
                    "a token on the watched key, to {kind:?}"
                );
            }
        }
        assert!(!told(sub, &undeclare(1), &unwatched));
        assert!(told(sub, &undeclare(2), &watched));
        let keys = <Profile as Storage>::Keys::default();
        assert_eq!(
            peer.declared_count(&keys, sub),
            0,
            "CONTROL: both rows went"
        );
    }

    /// An undeclaration reads its key against the session's filters only where they moved since
    /// its declaration: the row answers for them while they stand, whichever answer it kept, and is
    /// read again after a filter more or less and under a count that stopped. The CONTROL is each
    /// declaration, which always reads its key. Turned red by `Watches::of_row` answering what the
    /// row kept under another count, or reading the key where the count stands.
    #[test]
    fn an_undeclaration_reads_its_key_again_only_where_the_filters_moved() {
        use core::cell::Cell;
        use wz_codecs::undecl_subscriber::UndeclSubscriberView;
        let declare = DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
            id: 1,
            keyexpr: WireexprView {
                body: WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView {
                    id: 7,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Default::default()
        });
        let undeclare = DeclareVariant::CodecZenohUndeclSubscriber(UndeclSubscriberView {
            id: 1,
            ..Default::default()
        });
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let reads = Cell::new(0);
        let mut after = |body: &DeclareVariant<'_>, met: bool, at: FilterMoves| {
            reads.set(0);
            let meets = |_: &str| {
                reads.set(reads.get() + 1);
                met
            };
            let told = told_of(
                &mut table,
                &mut peer,
                DeclKind::Subscriber,
                body,
                &meets,
                at,
            );
            (told, reads.get())
        };
        let none = FilterMoves::default();
        let mut one = none;
        one.moved();
        for met in [true, false] {
            assert_eq!(after(&declare, met, none), (met, 1), "CONTROL");
            assert_eq!(after(&undeclare, !met, none), (met, 0), "as declared");
            assert_eq!(after(&declare, !met, none).1, 1, "CONTROL");
            assert_eq!(after(&undeclare, met, one), (met, 1), "the filters moved");
            let stopped = FilterMoves::UNCOUNTED;
            assert_eq!(after(&declare, !met, stopped).1, 1, "CONTROL");
            assert_eq!(after(&undeclare, met, stopped), (met, 1), "not counted");
        }
    }

    /// A token's row keeps the last id its session handed out, wherever the session counts from and
    /// for a long count after: one kept short is of a token a subscriber declared before it is told
    /// twice, as news and as history. Turned red by a mark in a bit those ids reach (`IN_DOUBT`), or by
    /// a start that leaves the count no room (`RequestNames::entities_from`).
    #[test]
    fn a_tokens_row_keeps_each_id_a_session_counts_to() {
        use crate::wire_id::RequestNames;
        for drawn in (0..64).map(|part| part << 26) {
            let from = RequestNames::entities_from(&[1; 4], drawn);
            for given in [from, from + 1, from + (1 << 28)] {
                assert_eq!(RowSaid::token(given).given(), given, "from {from:#x}");
            }
        }
    }

    /// What a row states beside its key is read back as its kind wrote it, in the room an entity's
    /// two facts take: a token's id across both halves, a queryable's completeness and answer each
    /// from its own. Turned red by a half read for the other, or a room as wide as an id beside the
    /// two facts.
    #[test]
    fn a_row_states_what_its_kind_does_in_one_room() {
        for given in [0, 1, 0xffff, 0x0001_0000, LAST_GIVEN] {
            assert_eq!(RowSaid::token(given).given(), given);
        }
        for past in [LAST_GIVEN + 1, 0x8001_0002, u32::MAX] {
            assert_eq!(RowSaid::token(past).given(), LAST_GIVEN);
        }
        let mets = [Meeting::SOME, Meeting::alone(0), Meeting::alone(usize::MAX)]
            .map(|met| Met::read(FilterMoves::default(), met));
        assert_ne!(mets[0], Met::UNREAD, "CONTROL: an answer to keep");
        for complete in [true, false] {
            for met in mets.into_iter().chain([Met::UNREAD]) {
                let said = RowSaid::entity(complete, met);
                assert_eq!((said.complete(), said.met()), (complete, met));
            }
        }
        assert_eq!(size_of::<RowSaid>(), size_of::<crate::wire_id::EntityId>());
    }

    /// What one sender declared goes on as another's by no name the node gave it there, of each kind,
    /// beside what the other declared by the same number; a token its
    /// node took back stays, the rows of a third are none of it, and with nothing left to go over
    /// nothing does. Turned red by a row that replaces another, by one taken from any sender, or by one
    /// that keeps the name of the address that ended (`RemoteDeclPeer::hand_over`).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn what_a_sender_declared_goes_on_as_anothers_but_what_that_one_declared() {
        use crate::wire_id::sender_entity_id;
        let keys = <Profile as Storage>::Keys::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let said = RowSaid::entity(true, Met::UNREAD);
        let (sub, token) = (DeclKind::Subscriber, DeclKind::Token);
        for (kind, sender, id, key, said) in [
            (sub, 1, 4, "one/4", said),
            (sub, 1, 5, "one/5", said),
            (sub, 2, 5, "two/5", said),
            (sub, 3, 4, "three/4", said),
            (token, 1, 4, "one/token", RowSaid::token(7)),
            (token, 1, 6, "one/back", RowSaid::TAKEN_BACK),
        ] {
            let id = sender_entity_id(sender, id);
            assert!(peer.bind(&keys, kind, id, key, said).is_some(), "{key}");
        }
        assert!(peer.hand_over(&keys, 1, 2, false));
        let held = |peer: &RemoteDeclPeer<Profile>, kind| {
            let mut held: Vec<_> = peer
                .iter_declared(&keys, kind)
                .map(|(id, key)| (id >> 32, id & u64::from(u32::MAX), String::from(key)))
                .collect();
            held.sort();
            held
        };
        let of = |sender, id, key: &str| (sender, id, String::from(key));
        assert_eq!(
            held(&peer, sub),
            [
                of(2, 5, "two/5"),
                of(2, nameless(4), "one/4"),
                of(2, nameless(5), "one/5"),
                of(3, 4, "three/4")
            ]
        );
        assert_eq!(
            held(&peer, token),
            [of(1, 4, "one/token"), of(1, 6, "one/back")],
            "a token stays, not asked for"
        );
        assert!(peer.hand_over(&keys, 1, 2, true), "and goes where it is");
        assert_eq!(
            held(&peer, token),
            [of(1, 6, "one/back"), of(2, nameless(4), "one/token")]
        );
        assert!(
            !peer.hand_over(&keys, 1, 2, true),
            "CONTROL: nothing goes twice"
        );
    }

    /// A token held under no name says by which id its node said it, and gives way to none held so: the
    /// second of one id goes under the greatest left. Turned red by a row that replaces another, or by
    /// one that keeps its name (`RemoteDeclPeer::set_aside`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_token_under_no_name_says_the_id_it_had() {
        use crate::wire_id::sender_entity_id;
        let keys = &<Profile as Storage>::Keys::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let kind = DeclKind::Token;
        for key in ["first", "second"] {
            let id = sender_entity_id(1, 4);
            let said = RowSaid::token(7);
            assert!(peer.bind(keys, kind, id, key, said).is_some(), "{key}");
            peer.set_aside(keys, kind, id, 1);
        }
        let mut held: Vec<_> = peer.iter_declared(keys, kind).collect();
        held.sort();
        let of = |id| sender_entity_id(1, id);
        assert_eq!(held, [(of(nameless(4)), "first"), (of(u64::MAX), "second")]);
    }

    /// A member that begins again a second time before it said all it declares has what it said between
    /// the two held beside what it said before them, each row read a few times however many it said. A
    /// table whose rows are laid out in itself is read whole for each and only what it holds is held
    /// here. Turned red by a look for a free id that reads the rows held under those taken
    /// (`RemoteDeclPeer::free_id`).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_member_that_began_again_twice_has_each_row_read_a_few_times() {
        use crate::wire_id::sender_entity_id;
        const MANY: u64 = 200;
        const FEW: usize = 200;
        let keys = &<Profile as Storage>::Keys::default();
        for kind in [DeclKind::Subscriber, DeclKind::Token] {
            let said = match kind {
                DeclKind::Token => RowSaid::token(7),
                _ => RowSaid::entity(true, Met::UNREAD),
            };
            let mut peer = RemoteDeclPeer::<Profile>::default();
            let says = |peer: &mut RemoteDeclPeer<Profile>, key: &str| {
                (1..=MANY)
                    .take_while(|&id| {
                        let id = sender_entity_id(1, id);
                        peer.bind(keys, kind, id, key, said).is_some()
                    })
                    .count()
            };
            let first = says(&mut peer, "first");
            peer.mark_member_unheard(keys, 1);
            let second = says(&mut peer, "second");
            let (reads, ()) = crate::slot_map::finds::of(|| peer.mark_member_unheard(keys, 1));
            let held: Vec<_> = peer.iter_declared(keys, kind).collect();
            assert_eq!(held.len(), first + second, "none is lost");
            assert!(
                held.iter()
                    .all(|(id, _)| id & u64::from(u32::MAX) >= NAMELESS),
                "none keeps its number"
            );
            let last = held.iter().filter(|(_, key)| *key == "second").count();
            assert_eq!(last, second);
            if first + second == 2 * MANY as usize {
                assert!(reads < second * FEW, "{kind:?}: {reads} for {second} rows");
            }
        }
    }

    /// A token a group's member declares by its key is found by it among that member's rows alone: one it
    /// said by an id in a life that is over is the same token, but the one it says now is found ahead of
    /// it; one on a key it holds none on goes under the greatest id left it, and what a link's peer
    /// declares so goes past every member's. A member that starts again says none of them till it says
    /// it again. Turned red by the first row on the key found whatever it says
    /// (`RemoteDeclPeer::sourced_id`), by one left heard as its member starts again
    /// (`RemoteDeclPeer::mark_member_unheard`), or by none given once the least of its ids is held
    /// (`RemoteDeclPeer::free_id`).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_members_token_by_its_key_is_found_among_its_own() {
        use crate::wire_id::sender_entity_id;
        let keys = &<Profile as Storage>::Keys::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let kind = DeclKind::Token;
        let of = |id| sender_entity_id(1, id);
        let by_key = |peer: &RemoteDeclPeer<Profile>, member, key| {
            peer.sourced_id(keys, kind, sender_entity_id(member, 0), key)
        };
        let said = RowSaid::token(7);
        assert!(peer.bind(keys, kind, of(4), "one", said).is_some());
        peer.set_aside(keys, kind, of(4), 1);
        assert_eq!(by_key(&peer, 1, "one"), Ok(of(nameless(4))));
        assert!(peer.bind(keys, kind, of(u64::MAX), "one", said).is_some());
        assert_eq!(
            by_key(&peer, 1, "one"),
            Ok(of(u64::MAX)),
            "as it says it now"
        );
        assert_eq!(by_key(&peer, 1, "two"), Err(Some(of(u64::MAX - 1))));
        assert_eq!(
            by_key(&peer, 2, "one"),
            Err(Some(sender_entity_id(2, u64::MAX))),
            "CONTROL: another member's"
        );
        assert_eq!(by_key(&peer, 0, "one"), Err(Some(SOURCED_ID_BASE)));
        let spare = of(SPARE);
        assert!(peer.bind(keys, kind, spare, "least", said).is_some());
        assert_eq!(
            by_key(&peer, 1, "two"),
            Err(Some(of(u64::MAX - 1))),
            "the least of its ids is held, and the greatest that is free is given"
        );
        peer.mark_member_unheard(keys, 1);
        let unheard = peer.least_unheard(keys, kind, of(u64::MAX)..=of(u64::MAX), true);
        assert_eq!(unheard, Some(of(u64::MAX)));
    }

    /// The mark of a row unheard changes nothing the row states, of either kind at the ends of its
    /// room, and a token told gone, whichever way, carries none. Turned red by a mark that lies in a bit one
    /// of them reaches (`UNHEARD`), or by the last token marked read as one taken back.
    #[test]
    fn a_mark_unheard_changes_nothing_a_row_states() {
        let last = FilterMoves(FilterMoves::UNCOUNTED.0 - 1);
        let (nth, past) = (usize::from(u16::MAX >> 2) - 3, Meeting::SOME);
        assert_eq!(Meeting::alone(nth).nth(), Some(nth), "CONTROL: the last");
        assert_eq!(Meeting::alone(nth + 1), past, "no row keeps a later one");
        let met = Met::read(last, Meeting::alone(nth));
        for said in [
            RowSaid::token(0),
            RowSaid::token(LAST_GIVEN),
            RowSaid::entity(true, met),
            RowSaid::entity(true, met).in_answer(),
            RowSaid::entity(false, Met::UNREAD),
        ] {
            assert!(!said.unheard(), "{said:?}");
            let marked = said.marked(true);
            assert!(marked.unheard() && !marked.taken_back(), "{said:?}");
            assert_eq!(
                (marked.given(), marked.complete(), marked.met()),
                (said.given(), said.complete(), said.met())
            );
            assert_eq!(marked.marked(false), said);
        }
        for gone in [RowSaid::TAKEN_BACK, RowSaid::LET_GO] {
            for unheard in [true, false] {
                assert_eq!(gone.marked(unheard), gone);
            }
            assert!(gone.is_gone() && !gone.unheard(), "{gone:?}");
        }
        assert!(!RowSaid::LET_GO.taken_back(), "each its own");
        assert!(!RowSaid::token(LAST_GIVEN).is_gone(), "CONTROL: the last");
    }

    /// A token in doubt states what it did, at the ends of its room and marked unheard or not, until it is
    /// said again; one told gone is none, and an entity said again keeps what it states. Turned red by a
    /// mark in a bit an id reaches (`IN_DOUBT`), or by one its node's word leaves (`RowSaid::sure`).
    #[test]
    fn a_token_in_doubt_states_what_it_did_until_it_is_said_again() {
        for given in [0, 0xffff, LAST_GIVEN] {
            let said = RowSaid::token(given);
            assert!(!said.in_doubt(), "CONTROL: {given}");
            for unheard in [true, false] {
                let doubted = said.marked(unheard).doubted();
                assert!(doubted.in_doubt() && !doubted.is_gone(), "{given}");
                assert_eq!((doubted.given(), doubted.unheard()), (given, unheard));
                assert!(doubted.marked(!unheard).in_doubt(), "asked for: {given}");
                assert_eq!(doubted.marked(false).sure(DeclKind::Token), said);
            }
        }
        for gone in [RowSaid::TAKEN_BACK, RowSaid::LET_GO] {
            assert_eq!(gone.doubted(), gone);
            assert_eq!(gone.sure(DeclKind::Token), gone);
            assert!(!gone.in_doubt(), "{gone:?}");
        }
        let last = FilterMoves(FilterMoves::UNCOUNTED.0 - 1);
        let entity = RowSaid::entity(true, Met::read(last, Meeting::SOME));
        for kind in [DeclKind::Subscriber, DeclKind::Queryable] {
            assert_eq!(entity.sure(kind), entity, "{kind:?}");
        }
    }

    /// A token's row marked as its group is asked states what it did, at the ends of its room and in doubt
    /// or not, and whether the ask was for it until it is said again, or asked for by the next; one told
    /// gone carries no mark. Turned red by a mark in a bit an id reaches (`APART`), or one the next ask
    /// leaves (`RowSaid::asked_for`).
    #[test]
    fn a_token_that_was_not_asked_for_states_so_until_it_is_said_again() {
        for given in [0, 0xffff, LAST_GIVEN] {
            for said in [RowSaid::token(given), RowSaid::token(given).doubted()] {
                assert!(!said.apart(), "CONTROL: {said:?}");
                for asked in [true, false] {
                    let marked = said.asked_for(asked);
                    assert!(marked.unheard() && !marked.is_gone(), "{said:?}");
                    assert_eq!(marked.apart(), !asked, "{said:?}");
                    let states = |said: RowSaid| (said.given(), said.in_doubt());
                    assert_eq!(states(marked), states(said));
                    assert_eq!(
                        marked.asked_for(!asked).apart(),
                        asked,
                        "the next: {said:?}"
                    );
                    assert!(!marked.marked(false).apart(), "said again: {said:?}");
                }
            }
        }
        for gone in [RowSaid::TAKEN_BACK, RowSaid::LET_GO] {
            assert_eq!(gone.asked_for(false), gone);
            assert!(!gone.apart(), "{gone:?}");
        }
    }

    /// The mark of an entity's row said in answer changes nothing the row states, at the ends of its
    /// room, and none is marked before. Turned red by a mark in a bit a meeting or the completeness
    /// reaches (`ANSWERS`).
    #[test]
    fn a_mark_of_an_answer_changes_nothing_a_row_states() {
        let last = FilterMoves(FilterMoves::UNCOUNTED.0 - 1);
        let nth = usize::from(u16::MAX >> 2) - 3;
        for met in [
            Met::UNREAD,
            Met::read(last, Meeting::SOME),
            Met::read(last, Meeting::alone(nth)),
        ] {
            for complete in [true, false] {
                let said = RowSaid::entity(complete, met);
                assert!(!said.answers(), "{said:?}");
                let marked = said.in_answer();
                assert!(marked.answers() && !marked.unheard(), "{said:?}");
                assert_eq!((marked.complete(), marked.met()), (complete, met));
            }
        }
    }

    /// The end of an Interest takes what the peer said in answer alone on a key none asks for, told as
    /// an undeclaration is; what one still asks for, what the peer said unasked, and an answer it said
    /// unasked since stand. An answer on a key its Interest does not ask for is marked none. Turned red
    /// by a declaration that leaves the mark (`RemoteDeclTable::apply_declared`), or by an end that
    /// reads no key.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn the_end_of_an_interest_takes_the_answers_none_asks_for() {
        let sub = DeclKind::Subscriber;
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        for id in 1..=5 {
            own.insert(id, alloc::format!("held/{id}"));
        }
        let keys = &<Profile as Storage>::Keys::default();
        let gone: Arc<Mutex<Vec<u64>>> = Arc::default();
        let into = Arc::clone(&gone);
        let mut table = Table::default();
        table
            .on_undeclared_sink(BoxedUndeclSink::new(move |id| {
                into.lock().unwrap().push(id)
            }))
            .expect("the first observer");
        let mut peer = RemoteDeclPeer::<Profile>::default();
        for id in 1..=5 {
            let _ = declare_on_ours(&mut table, &mut peer, id, id as _, &own);
        }
        assert!(peer.holds_unasked(keys, sub, 1) && !peer.holds_unasked(keys, sub, 6));
        for id in 2..=5 {
            peer.mark_answer(keys, sub, id, Consult::new(&|key: &str| key != "held/5"));
        }
        assert!(!peer.holds_unasked(keys, sub, 2) && peer.holds_unasked(keys, sub, 5));
        let _ = declare_on_ours(&mut table, &mut peer, 4, 4, &own);
        let none = |_: &Criterion| false;
        let local = LocalMatch::new(&none);
        let held = |key: &str| key == "held/3";
        let asks = Consult::new(&held);
        assert!(table.let_go_answers(sub, &mut peer, keys, local, asks));
        assert_eq!(*gone.lock().unwrap(), [2]);
        assert!(!table.let_go_answers(sub, &mut peer, keys, local, asks));
        assert!(table.let_go_answers(sub, &mut peer, keys, local, Consult::new(&|_: &str| false)));
        assert_eq!(*gone.lock().unwrap(), [2, 3]);
        let mut held: Vec<u64> = peer.iter_declared(keys, sub).map(|(id, _)| id).collect();
        held.sort_unstable();
        assert_eq!(held, [1, 4, 5]);
    }

    /// An ask marks the rows it names by their key alone, and takes back the marks of the others; one
    /// that names nothing of a kind marks none of it. The CONTROL is the ask for all. Turned red by a
    /// mark that reads no key, or that leaves the last ask's (`RemoteDeclPeer::mark_unheard`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn an_ask_marks_the_rows_of_the_keys_it_names_alone() {
        let sub = DeclKind::Subscriber;
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        for id in 1..=2 {
            own.insert(id, alloc::format!("held/{id}"));
        }
        let keys = <Profile as Storage>::Keys::default();
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        for id in [1, 2] {
            let _ = declare_on_ours(&mut table, &mut peer, id, id as _, &own);
        }
        let marked = |peer: &RemoteDeclPeer<Profile>| {
            [1, 2].map(|id| peer.least_unheard(&keys, sub, id..=id, true).is_some())
        };
        peer.mark_unheard(&keys, AsksKey::new(&mut |_, _| true));
        assert_eq!(marked(&peer), [true, true], "CONTROL");
        peer.mark_unheard(
            &keys,
            AsksKey::new(&mut |_, key| key.is_none_or(|key| key == "held/2")),
        );
        assert_eq!(marked(&peer), [false, true]);
        peer.mark_unheard(&keys, AsksKey::new(&mut |_, key| key.is_some()));
        assert_eq!(marked(&peer), [false, false], "nothing of the kind");
    }

    /// The end of a peer's answer takes what it did not say again as undeclared, told as an
    /// undeclaration is, keeps what it said and what it declared since the ask, and leaves the rows
    /// missing nothing where the answer held every one. An answer that is given up on, one with a
    /// loss of its own, and one with a declaration of no key known leave them missing one, and no
    /// row of theirs goes. CONTROL: nothing goes by the ask itself, and the queryables' rows miss
    /// nothing throughout. Turned red by a declaration that leaves its row marked
    /// (`RemoteDeclPeer::heard`), or by an end that settles a miss made since the ask.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn the_end_of_an_answer_lets_go_of_what_was_not_said_again() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Ends {
            Whole,
            GivenUp,
            LostAnother,
            UnknownKey,
        }
        let sub = DeclKind::Subscriber;
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        for id in 1..=3 {
            own.insert(id, alloc::format!("held/{id}"));
        }
        let keys = <Profile as Storage>::Keys::default();
        let local = LocalMatch::new(&|_| false);
        for ends in [
            Ends::Whole,
            Ends::GivenUp,
            Ends::LostAnother,
            Ends::UnknownKey,
        ] {
            let gone: Arc<Mutex<Vec<u64>>> = Arc::default();
            let mut table = Table::default();
            let into = Arc::clone(&gone);
            table
                .on_undeclared_sink(BoxedUndeclSink::new(move |id| {
                    into.lock().unwrap().push(id)
                }))
                .expect("the first observer");
            let mut peer = RemoteDeclPeer::<Profile>::default();
            for id in [1, 2] {
                let _ = declare_on_ours(&mut table, &mut peer, id, id as _, &own);
            }
            table.missed_unread(sub, &mut peer, &keys, local);
            peer.mark_unheard(&keys, AsksKey::new(&mut |_, _| true));
            assert!(peer.misses(sub), "CONTROL: {ends:?}");
            assert_eq!(peer.declared_count(&keys, sub), 2, "CONTROL: {ends:?}");
            let _ = declare_on_ours(&mut table, &mut peer, 1, 1, &own);
            let _ = declare_on_ours(&mut table, &mut peer, 3, 3, &own);
            match ends {
                Ends::Whole => {}
                Ends::GivenUp => peer.mark_unheard(&keys, AsksKey::new(&mut |_, _| false)),
                Ends::LostAnother => {
                    table.missed_unread(sub, &mut peer, &keys, local);
                    peer.mark_unheard(&keys, AsksKey::new(&mut |_, _| false));
                }
                Ends::UnknownKey => {
                    let _ = declare_on_ours(&mut table, &mut peer, 2, 9, &own);
                }
            }
            table.let_go_unheard(sub, &mut peer, &keys, local);
            let whole = ends == Ends::Whole;
            let mut held: Vec<u64> = peer
                .rows(&keys, sub)
                .into_entries()
                .map(|(id, _)| id)
                .collect();
            held.sort_unstable();
            let (left, went): (&[u64], &[u64]) = match whole {
                true => (&[1, 3], &[2]),
                false => (&[1, 2, 3], &[]),
            };
            assert_eq!(held, left, "{ends:?}");
            assert_eq!(*gone.lock().unwrap(), went, "{ends:?}");
            assert_eq!(peer.misses(sub), !whole, "{ends:?}");
            assert!(!peer.misses(DeclKind::Queryable), "{ends:?}");
        }
    }

    /// A row keeps which filter its key met alone by how many stand before it, up to the last its
    /// room tells, past which it keeps that one was met. Turned red by a count read back one off, or
    /// by one past the room kept as another's.
    #[test]
    fn a_row_keeps_which_filter_its_key_met_alone() {
        let at = FilterMoves::default();
        let kept = |met| Met::read(at, met).under(at).expect("read under this count");
        let last = usize::from(u16::MAX >> 2) - 3;
        for nth in [0, 1, 2, last] {
            let met = kept(Meeting::alone(nth));
            assert_eq!((met.met(), met.nth()), (true, Some(nth)));
        }
        for met in [Meeting::SOME, Meeting::alone(last + 1)] {
            assert_eq!((kept(met).met(), kept(met).nth()), (true, None));
        }
        let none = kept(Meeting::NONE);
        assert_eq!((none.met(), none.nth()), (false, None), "CONTROL");
    }

    /// The count of the filters' moves stops at its ceiling, where no answer is kept, and an
    /// answer is kept under the count it was read after alone. Turned red by a count that goes
    /// round, or by a `Met` read under another count.
    #[test]
    fn the_filters_moves_stop_where_no_answer_is_kept() {
        let mut at = FilterMoves::default();
        let one = Meeting::alone(0);
        assert_eq!(Met::read(at, Meeting::NONE).under(at), Some(Meeting::NONE));
        assert_eq!(Met::UNREAD.under(at), None, "no row of zero bytes answers");
        for _ in 0..u16::MAX {
            let before = at;
            at.moved();
            assert_eq!(Met::read(before, one).under(at), None);
            if before == FilterMoves::UNCOUNTED {
                assert_eq!(at, before, "stopped");
                assert_eq!(Met::read(at, one), Met::UNREAD);
            }
        }
        assert_eq!(
            at,
            FilterMoves::UNCOUNTED,
            "CONTROL: the ceiling was reached"
        );
    }

    /// A subscriber of the peer's on the `M=0` id `mapping`, an id of OUR space `own` names,
    /// lent and read through a table and a peer side with no key watched.
    fn declare_on_ours(
        table: &mut Table,
        peer: &mut RemoteDeclPeer<Profile>,
        id: u64,
        mapping: crate::wire_id::ExprId,
        own: &HashMap<crate::wire_id::ExprId, String>,
    ) -> DeclareCame {
        let theirs: HashMap<u64, String> = HashMap::new();
        dispatch_on_ours(
            table,
            peer,
            (DeclKind::Subscriber, id, mapping),
            MappingSpaces::with_own(&theirs, own),
            Watches::new(KeyMeets::new(&|_, _| Meeting::NONE), FilterMoves::UNCOUNTED),
            true,
        )
    }

    /// The peer's declaration of an entity, its kind and id, on the `M=0` id given beside them, read
    /// over `spaces`: as the in-place receive lends it, or as an owned record, whose dispatch
    /// answers nothing.
    fn dispatch_on_ours(
        table: &mut Table,
        peer: &mut RemoteDeclPeer<Profile>,
        (kind, id, mapping): (DeclKind, u64, crate::wire_id::ExprId),
        spaces: MappingSpaces<'_, crate::bounded::Heap>,
        watches: Watches<'_>,
        lent: bool,
    ) -> DeclareCame {
        let keys = &<Profile as Storage>::Keys::default();
        let local = LocalMatch::new(&|_| false);
        if lent {
            let keyexpr = WireexprView {
                body: WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView {
                    id: mapping,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            };
            let body = match kind {
                DeclKind::Subscriber => {
                    DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
                        id,
                        keyexpr,
                        ..Default::default()
                    })
                }
                DeclKind::Queryable => DeclareVariant::CodecZenohDeclQueryable(DeclQueryableView {
                    id,
                    keyexpr,
                    ..Default::default()
                }),
                DeclKind::Token => unreachable!("a token is declared to another table"),
            };
            return table.dispatch_declare_view_with_local(
                kind,
                peer,
                keys,
                &body,
                None,
                spaces,
                Reads { local, watches },
                (&mut KeyexprBuf::new()).into(),
            );
        }
        let body = match kind {
            DeclKind::Subscriber => DeclareOwnedVariant::CodecZenohDeclSubscriber(
                decl_subscriber_nonlocal(id, mapping, None),
            ),
            DeclKind::Queryable => DeclareOwnedVariant::CodecZenohDeclQueryable(
                decl_queryable_nonlocal(id, mapping, None),
            ),
            DeclKind::Token => unreachable!("a token is declared to another table"),
        };
        table.dispatch_declare_with_local(kind, peer, keys, &body, spaces, local);
        DeclareCame::NOTHING
    }

    /// What a peer declares on a key the session's closed key set does not meet is not held, not
    /// refused and not missed, of either kind and in either form; an id held on a key of the set
    /// that is declared anew outside it is let go of; and what meets a key of the set, an advanced
    /// entity's part among them, is held. The CONTROL is the same declaration under an open gate,
    /// which is held. Turned red by a declaration taken without asking the set
    /// (`RemoteDeclPeer::resolved`), one outside it read as missed, or a row left under an id its
    /// peer moved.
    #[cfg(all(feature = "storage-profile", feature = "key-set-closed"))]
    #[test]
    fn a_declaration_outside_the_closed_set_is_neither_held_nor_missed() {
        use crate::key_gate::{DeclaredKeys, KeyGate};
        const OUTSIDE: crate::wire_id::ExprId = 1;
        const OF_THE_SET: crate::wire_id::ExprId = 2;
        const PART: crate::wire_id::ExprId = 3;
        let own: HashMap<crate::wire_id::ExprId, String> = [
            (OUTSIDE, "b/x"),
            (OF_THE_SET, "a/b"),
            (PART, "a/b/@adv/pub/2e/7/_"),
        ]
        .map(|(id, key)| (id, key.to_string()))
        .into_iter()
        .collect();
        let theirs: HashMap<u64, String> = HashMap::new();
        let keys = &<Profile as Storage>::Keys::default();
        let closed = KeyGate::closed(&crate::key_catalogue::tests::TABLE).declared_keys();
        for kind in [DeclKind::Subscriber, DeclKind::Queryable] {
            for lent in [true, false] {
                let case = (kind, lent);
                let mut table = Table::default();
                let mut peer = RemoteDeclPeer::<Profile>::default();
                let mut declare = |peer: &mut _, id, mapping, declared: DeclaredKeys<'_>| {
                    let spaces = MappingSpaces::with_own(&theirs, &own).of_declarations(declared);
                    let entity = (kind, id, mapping);
                    dispatch_on_ours(&mut table, peer, entity, spaces, Watches::every(), lent)
                };
                let held = |peer: &RemoteDeclPeer<Profile>| -> Vec<u64> {
                    peer.iter_declared_info(keys, kind)
                        .map(|(id, ..)| id)
                        .collect()
                };
                assert_eq!(
                    declare(&mut peer, 1, OUTSIDE, closed),
                    DeclareCame::NOTHING,
                    "{case:?}"
                );
                assert!(held(&peer).is_empty(), "{case:?}");
                declare(&mut peer, 2, OF_THE_SET, closed);
                declare(&mut peer, 3, PART, closed);
                assert_eq!(held(&peer), [2, 3], "{case:?}");
                let came = declare(&mut peer, 2, OUTSIDE, closed);
                assert_eq!(came.moved(), lent, "{case:?}: the row it held moved");
                assert_eq!(held(&peer), [3], "{case:?}: the id names another key");
                assert_eq!(
                    (peer.refusals(keys, kind), peer.misses(kind)),
                    (0, false),
                    "{case:?}"
                );
                declare(&mut peer, 4, OUTSIDE, DeclaredKeys::EVERY);
                assert_eq!(held(&peer), [3, 4], "CONTROL {case:?}");
            }
        }
    }

    /// A declaration the peer's rows refuse past their quota leaves them missing it: until they
    /// are forgotten they reach every entity that admits peers, the refused one's key and any
    /// other, so a write on it is sent rather than lost. Its first refusal moves what the session
    /// watches though no watched key meets it, a second one nothing more, and the queryables'
    /// rows are not touched. The CONTROL is the reach before the refusal, of a key the held row
    /// does not meet. Turned red by rows read as whole after a refusal
    /// (`RemoteDeclPeer::reaches`), by a refusal that moves nothing
    /// (`RemoteDeclTable::missed`), or by a forget that keeps the miss.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_declaration_refused_past_the_quota_reads_the_rows_as_reaching_every_key() {
        use crate::limit_binding::Quota;
        use crate::limits::SessionLimits;
        let mut limits = SessionLimits::defaults();
        if limits.select_max_remote_decls(Quota::at_most(1)).is_err() {
            // A build whose domain is one value states no lower quota.
            return;
        }
        let sub = DeclKind::Subscriber;
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(1, "held/a".to_string());
        own.insert(2, "refused/b".to_string());
        own.insert(3, "refused/c".to_string());
        let keys = <Profile as Storage>::Keys::default();
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        peer.limit_to(sub, limits.max_remote_decls_held());
        let reach =
            |peer: &RemoteDeclPeer<Profile>, kind: DeclKind, key: &str, locality: Locality| {
                peer.reaches(&keys, kind, key, locality, false, KeyRule::Meets)
            };
        assert!(
            !declare_on_ours(&mut table, &mut peer, 1, 1, &own).moved(),
            "CONTROL: a held row no watched key meets"
        );
        assert!(
            !peer.misses(sub) && !reach(&peer, sub, "elsewhere/x", Locality::Any),
            "CONTROL: whole rows reach only what they hold"
        );
        assert!(
            declare_on_ours(&mut table, &mut peer, 2, 2, &own).moved(),
            "the first refusal moves what every filter reads"
        );
        assert_eq!(
            (peer.declared_count(&keys, sub), peer.refusals(&keys, sub)),
            (1, 1),
            "the refused row is counted, not held"
        );
        assert!(peer.misses(sub));
        for key in ["refused/b", "elsewhere/x"] {
            assert!(reach(&peer, sub, key, Locality::Any), "{key}");
            assert!(reach(&peer, sub, key, Locality::Remote), "{key}");
            assert!(
                !reach(&peer, sub, key, Locality::SessionLocal),
                "{key}: an entity that admits no peer is reached by none"
            );
        }
        assert!(
            !peer.misses(DeclKind::Queryable)
                && !reach(&peer, DeclKind::Queryable, "elsewhere/x", Locality::Any),
            "the queryables' rows miss nothing"
        );
        assert!(
            declare_on_ours(&mut table, &mut peer, 3, 3, &own).moved(),
            "every refusal reads as moved, a repeat as the first"
        );
        assert_eq!(
            peer.refusals(&keys, sub),
            2,
            "the miss takes nothing of the count"
        );
        assert_eq!(peer.forget(&keys, sub), 1);
        assert!(
            !peer.misses(sub) && !reach(&peer, sub, "refused/b", Locality::Any),
            "the rows forgotten with the link miss nothing"
        );
    }

    /// A dispatch says its rows refused a declaration where they counted it, and of no other: not
    /// of one they hold, of its undeclaration, nor of one whose key does not resolve, which they
    /// miss uncounted. The CONTROL is the rows' own count, read about each. Turned red by a refusal
    /// answered as a miss alone (`RemoteDeclTable::apply_declared`), or by a miss answered as a
    /// refusal (`RemoteDeclPeer::resolved`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_dispatch_says_its_rows_refused_where_they_counted_it() {
        use crate::limit_binding::Quota;
        use crate::limits::SessionLimits;
        let mut limits = SessionLimits::defaults();
        if limits.select_max_remote_decls(Quota::at_most(1)).is_err() {
            // A build whose domain is one value states no lower quota.
            return;
        }
        let sub = DeclKind::Subscriber;
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(1, "held/a".to_string());
        own.insert(2, "refused/b".to_string());
        let keys = &<Profile as Storage>::Keys::default();
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        peer.limit_to(sub, limits.max_remote_decls_held());
        let refusing = DeclareCame::REFUSED | DeclareCame::MOVED;
        for (id, mapping, came, counted) in [
            (1, 1, DeclareCame::NOTHING, 0),
            (2, 9, DeclareCame::UNKNOWN_NUMBER | DeclareCame::MOVED, 0),
            (3, 2, refusing, 1),
            (4, 2, refusing, 2),
        ] {
            assert_eq!(
                declare_on_ours(&mut table, &mut peer, id, mapping, &own),
                came,
                "declaration {id}"
            );
            assert_eq!(peer.refusals(keys, sub), counted, "CONTROL: {id}");
        }
        assert!(refusing.refused() && refusing.moved());
        assert!(!DeclareCame::MOVED.refused() && !DeclareCame::REFUSED.moved());
    }

    /// A wire expression's resolution reads as its key; one of no key yet known as unknown,
    /// uncounted; and one past a composed key's bound as refused, counted with the rows' refusals of
    /// the kind alone. Neither is marked missed here: its caller marks it. Turned red
    /// by an arm of `RemoteDeclPeer::resolved` that counts the other's refusal.
    #[cfg(all(feature = "storage-profile", feature = "codec-declare"))]
    #[test]
    fn a_resolution_reads_as_its_key_or_as_none_counting_one_too_long() {
        let keys = <Profile as Storage>::Keys::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        let sub = DeclKind::Subscriber;
        let every = crate::key_gate::DeclaredKeys::EVERY;
        assert_eq!(
            peer.resolved(&keys, sub, Ok::<_, ()>(Some("a/b")), every),
            Ok("a/b")
        );
        assert_eq!(
            peer.resolved(&keys, sub, Ok::<_, ()>(None), every),
            Err(NotHeld::Missed(DeclareCame::UNKNOWN_NUMBER))
        );
        assert_eq!(
            peer.refusals(&keys, sub),
            0,
            "CONTROL: a key and a key not yet known refuse nothing"
        );
        assert_eq!(
            peer.resolved(&keys, sub, Err::<Option<&str>, _>(()), every),
            Err(NotHeld::Missed(DeclareCame::REFUSED))
        );
        assert_eq!(
            (
                peer.refusals(&keys, sub),
                peer.refusals(&keys, DeclKind::Queryable)
            ),
            (1, 0),
            "a key past the bound is counted with its kind's refusals"
        );
        assert!(!peer.misses(sub), "the caller marks the miss");
    }

    /// A declaration whose key does not resolve is not held either: the rows miss it as they miss
    /// one refused past their quota, and reach every key. Turned red by an unresolved declaration
    /// that leaves the rows read as whole (`RemoteDeclTable::dispatch_declare_view_with_local`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_declaration_whose_key_does_not_resolve_leaves_the_rows_missing_it() {
        let own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        let keys = <Profile as Storage>::Keys::default();
        let mut table = Table::default();
        let mut peer = RemoteDeclPeer::<Profile>::default();
        assert_eq!(
            declare_on_ours(&mut table, &mut peer, 1, 9, &own),
            DeclareCame::MOVED | DeclareCame::UNKNOWN_NUMBER,
            "missed, and no row refused it"
        );
        assert_eq!(peer.declared_count(&keys, DeclKind::Subscriber), 0);
        assert!(peer.reaches(
            &keys,
            DeclKind::Subscriber,
            "any/key",
            Locality::Any,
            false,
            KeyRule::Meets
        ));
    }

    /// The matching watches read rows that miss a declaration as the reach does: every criterion
    /// whose locality admits peers, a publisher's and a querier's that requires a complete
    /// answer, and none that admits none. Turned red by `declared_reach` reading the rows alone.
    #[cfg(feature = "session-matching")]
    #[test]
    fn rows_that_miss_a_declaration_reach_every_criterion_that_admits_peers() {
        let peer = RemoteDeclPeer::<Profile>::default();
        let keys = <Profile as Storage>::Keys::default();
        let held =
            RemoteDeclPeer::<Profile>::declared_ref(&peer.declared, &keys, DeclKind::Subscriber);
        let publisher = |locality| {
            Criterion::Publisher(PublisherCriterion::new("home/temp", locality).expect("short"))
        };
        let complete_querier = Criterion::Querier(
            QuerierCriterion::new("home/temp", Locality::Any, true).expect("a short key"),
        );
        assert!(
            !declared_reach(&held, false, &publisher(Locality::Any)),
            "CONTROL: empty rows that miss nothing reach nothing"
        );
        assert!(declared_reach(&held, true, &publisher(Locality::Any)));
        assert!(declared_reach(&held, true, &complete_querier));
        assert!(!declared_reach(
            &held,
            true,
            &publisher(Locality::SessionLocal)
        ));
    }

    /// What a peer's declaration leaves in the table and the peer side it is dispatched into: the
    /// rows as `RemoteDeclPeer::iter_declared_info` reads them, every key the observers were told,
    /// and the count of declarations refused.
    #[derive(Debug, PartialEq)]
    struct Left {
        rows: Vec<(u64, String)>,
        told: Vec<(u64, String)>,
        refusals: u32,
    }

    /// A peer's declaration of `kind` (id 1) on the `M=0` id 7, an id of OUR space the peer read
    /// off a declaration of ours, dispatched through `spaces` into a fresh table and a fresh peer
    /// side: as an owned record, or as the in-place receive lends it.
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
        let keys = <Profile as Storage>::Keys::default();
        let entity = (kind, 1, 7);
        dispatch_on_ours(
            &mut table,
            &mut peer,
            entity,
            spaces,
            Watches::every(),
            lent,
        );
        let rows = peer
            .iter_declared_info(&keys, kind)
            .map(|(id, key, _)| (id, key.to_string()))
            .collect();
        let told = told.lock().unwrap().clone();
        Left {
            rows,
            told,
            refusals: peer.refusals(&keys, kind),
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
                        refusals: 0,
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
                        refusals: 0,
                    },
                    "{kind:?}, lent {lent}: with no own space an M=0 alias resolves to nothing"
                );
            }
        }
    }
}
