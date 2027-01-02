// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Application-layer subscriber registry — routes decoded
//! `NetworkMessage::Push` records to user-registered callbacks
//! filtered by keyexpr literal.
//!
//! ## Scope (R98 + R99 + R100 — AP MVP critical path)
//!
//! - Push messages only. R90 landed Push decoding; R98 wires the
//!   FramePayload → subscriber → callback path so an application can
//!   actually observe pub/sub data over a session; a host's observer hands
//!   the registry each record its loop lends (`dispatch_record`).
//! - Keyexpr matching follows zenoh-spec chunk wildcards (R100,
//!   R220): chunks are split on `/`, `*` matches exactly one chunk,
//!   `**` matches zero or more chunks (including the empty
//!   sequence), and `$*` is the intra-chunk substring wildcard
//!   (R220) — a pattern chunk like `prefix$*suffix` matches any
//!   target chunk that starts with `prefix` and ends with `suffix`
//!   (with arbitrary intra-chunk content between). Multiple `$*` in
//!   a chunk anchor non-overlapping sub-parts in order, mirroring
//!   zenoh-pico's `_z_chunk_right_contains_all_stardsl_subchunks_of_left`.
//!   `$*` never crosses chunk boundaries — target chunks are split on
//!   `/` first, so intra-chunk DSL is bounded by the same `/`
//!   separators as the pattern. Literal chunks (no DSL token)
//!   continue to compare byte-for-byte.
//!   Pushes whose `keyexpr.id == 0` and `keyexpr.suffix == Some(s)`
//!   match against the pattern's wildcard expansion. R121d
//!   landed the DECLARE-table resolver, so pushes whose
//!   `keyexpr.id != 0` are resolved against the peer's locally-
//!   declared mapping table (populated by inbound
//!   `Declare(DeclKexpr)` records, removed by `Declare(UndeclKexpr)`).
//!   The resolved keyexpr is `table[id] + push.suffix.unwrap_or("")`
//!   per Zenoh's mapping-id + optional inline suffix composition.
//! - Reply / Err / Interest / OAM dispatch are NOT routed through
//!   the registry. They land in a future round once a use case
//!   surfaces — pub/sub demo is sufficient for the AP MVP.
//! - R227 — self-publish loopback. An in-process publisher can hand
//!   a `Sample` to `SubscriberRegistry::local_publish`; the
//!   registry walks the same locality + pattern-match dispatch that
//!   wire-arrived Pushes go through, just with `is_remote = false`
//!   so the locality predicate selects `allows_local()`. Subscribers
//!   pinned to [`crate::locality::Locality::SessionLocal`] now fire
//!   (they were dormant before R227), while subscribers pinned to
//!   [`crate::locality::Locality::Remote`] are suppressed; the
//!   [`crate::locality::Locality::Any`] default fires on both
//!   origins. Mirrors zenoh-pico's `_z_session_deliver_push_locally`
//!   (`vendor/zenoh-pico/src/session/loopback.c` 70-100) routed
//!   from `_z_write` (`vendor/zenoh-pico/src/net/primitives.c`
//!   198-202) when the publisher's
//!   `allowed_destination.allows_local()` holds.
//!
//! ## Threading
//!
//! Registry is `!Sync` by design. Callers that need shared mutation
//! across tasks wrap the registry in `Arc<Mutex<SubscriberRegistry>>`
//! (or `tokio::sync::Mutex` for await-safe locking). Keeping the
//! registry single-owner avoids paying mutex overhead on the hot
//! dispatch path when no sharing is needed.
//!
//! ## Sample-delivery seam (R311gb-2b — model B)
//!
//! The registry is generic over `C: SampleSink` (the [`crate::sink`]
//! Dependency-Inversion seam) rather than storing a hard-coded
//! `Box<dyn FnMut>`, so one registry implementation backs both
//! profiles (ARCHITECTURE.md §2.4 static-first, dynamic-opt-in):
//!
//! - **AP / `alloc` on** — `C = BoxedSink` (the default type param):
//!   `register` wraps an arbitrary
//!   capturing closure in a heap `Box`, type-erasing differently-
//!   captured closures behind a homogeneous sink list (the dynamic-
//!   opt-in side). The closure receives `&SampleRef<'_>` — the
//!   accessor contract, a borrowed fat pointer with no heap and no
//!   copy — so it inspects the resolved keyexpr / kind / payload /
//!   reliability without taking ownership.
//! - **MCU / `alloc` off** — the consumer supplies a closed `enum`
//!   that impls [`SampleSink`] with no heap, registered through the
//!   generic [`register_sink`](SubscriberTable::register_sink).
//!
//! Dispatch passes the projected owned `Sample`'s record
//! (`Sample::record`) as `&SampleRef<'_>`, a borrow of its parts, so no
//! copy is made. `BoxedSink` is `Send`; callers that
//! need cross-task sharing wrap the registry in `Arc<Mutex<…>>` as
//! before.

#[cfg(feature = "alloc")]
use alloc::string::String;
// R311y308 — `Vec` is NOT imported at module scope. Its production uses in
// `dispatch_push` are fully qualified (`alloc::vec::Vec`, the form already
// used by `own_zid` / `set_own_zid` below), because a module-scope import
// would have to be gated on *which cfg arm happens to NAME the type* — the
// `not(pubsub-attachment)` annotations name it, while the ON arm's
// `.map(<[u8]>::to_vec)` does not, and only the `pubsub-delete` arm names
// `Vec::new()`. The pre-y308 gate `any(pubsub-put, pubsub-delete)` encoded
// that coupling WRONG (its comment claimed the opposite of the truth) and
// broke `alloc + pubsub-put + pubsub-attachment` with an unused import —
// a subset no lane built until Layer C1bj. Fully qualifying removes the
// coupling rather than restating it in a longer cfg.

use crate::bounded::{BoundedString, BoundedVec, KeyMaker, KeyUnkept, Profile, SeqsGrow, Storage};
// Not every build reads a held chain here: the arms that do are gated on the body codecs.
use crate::caps;
#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
use crate::declare_form::DeclaredKind;
#[cfg(any(
    feature = "alloc",
    all(feature = "storage-profile", wz_lent_records),
    all(feature = "declare-subscriber", feature = "interest-answer")
))]
use crate::declare_reply_sink::DeclareReplySink;
use crate::entity_ids::{EntityIdSource, OwnEntityIds};
#[cfg(feature = "storage-profile")]
#[allow(unused_imports)]
use crate::held_list::HeldList;
#[cfg(feature = "storage-profile")]
use crate::id_map::{IdRead, PeerAliasRow, PeerAliases, PeerIds};
use crate::key_gate::{Admitted, ClassId, EntityKind, KeptEntity, KeyGate, KeyId, PeerOp, Refused};
#[cfg(feature = "key-set-closed")]
use crate::keyexpr_match::keyexpr_intersects_text;
use crate::keyexpr_match::{keyexpr_intersects_asked, AskedKey, KeyFacts, MAX_KEYEXPR_CHUNKS};
use crate::link_restriction::{FaceLink, RowLinks};
use crate::registry_error::RegisterError;
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
use crate::row_pool::{PeerSeq, RowList, RowRead};

// R311gb (Track 2) — `resolve_wireexpr` lives in the `alloc`-gated
// `wireexpr_resolve` module and is reached only from the `alloc`
// wire-dispatch paths, so the import carries `alloc` in addition to the codec
// markers (else `codec-declare` without `alloc` pulls an absent module).
//
// S9a — the owned Push dispatch is the one consumer left that wants a `String`
// (it builds an owned `Sample` around it). The interest path and the alias
// absorb resolve into a bounded buffer instead (`resolve_wireexpr_into`,
// `resolve_declared_keyexpr_into`), which is what lets them run on the fixed
// backing without the heap.
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
use crate::wireexpr_resolve::resolve_wireexpr_in;
#[cfg(all(
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-answer"
))]
use crate::wireexpr_resolve::resolve_wireexpr_into_over;
// R311y739 — the two-space PAIR is `alloc`-gated only: the `own_mapping_space`
// field and the `mapping_spaces()` accessor exist in every `alloc` profile,
// including one with no wire-dispatch consumer compiled in, whereas the
// resolver call above is reached only from those consumers.
#[cfg(feature = "storage-profile")]
// R311y740 — `OwnMappingSpace` itself is no longer NAMED by this module: the
// field and its setter go through the per-profile `SharedOwnMappingSpace`
// alias, which spells the `dyn` type per target. It survives only in doc links
// here, and those are fully qualified (an import kept alive by doc links alone
// is an `unused_imports` error under this workspace's `-D warnings`, and the
// subset lanes are where that surfaces).
use crate::wireexpr_resolve::MappingSpaces;
// The handle on the session's own id space is a reference-counted pointer, the heap
// profile's. A session in a slot installs none (its own space is read through the
// slot's handle, which the registry does not take yet), and reads `M=0` aliases as
// the relay face does.
#[cfg(feature = "alloc")]
use crate::wireexpr_resolve::SharedOwnMappingSpace;
// R311gb (Track 2) — these wire-dispatch-supporting imports feed the
// `alloc`-gated `dispatch_push` (owned `PushOwned` / `Sample` building),
// and `crate::sample` / the owned codec types are `alloc`-gated, so each
// carries `alloc` in addition to its pub/sub feature gate. Without it a
// `codec-push`-without-`alloc` profile pulls an absent module / leaves an
// unused import (mirror of the sibling codecs, which compose no-alloc).
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
use crate::wire::{PushOwned, PushOwnedVariant};

#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete"),
    feature = "pubsub-attachment"
))]
use crate::attachment::{decode_attachment_ext_shared, ATTACHMENT_EXT_ID_PUSH};
#[cfg(feature = "alloc")]
use crate::network_message::NetworkMessage;
// R311y530 — the inbound SUBSCRIBER-Interest parse (`declare-subscriber`), the
// session-local half of zenoh's `remote-interests` table.
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete"),
    feature = "pubsub-qos"
))]
use crate::sample::extract_qos;
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete"),
    feature = "pubsub-source-info"
))]
use crate::sample::extract_source_info;
#[cfg(all(feature = "pubsub-put", feature = "alloc"))]
use crate::sample::EncodingHint;
#[cfg(feature = "alloc")]
use crate::sample::Reliability;
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
use crate::sample::{Sample, SampleKind, TimestampHint};
use crate::sink::{FanOut, RowAccess, SampleDelivery, SampleRef, SampleSink};
#[cfg(all(
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-answer"
))]
use crate::transport_profile::owned::InterestOwned;
// R311gb-2b — `BoxedSink` is the default sink type (the AP closure
// adapter); only needed by the `alloc`-gated `register` /
// `register_with_locality` convenience wrappers. The whole `pubsub`
// module is `alloc`-gated, but the import is scoped to the `alloc`
// feature for symmetry with `sink::BoxedSink`'s own gate.
#[cfg(feature = "alloc")]
use crate::sink::BoxedSink;

/// Stable handle returned by `register` so the caller can later
/// unregister the subscriber without holding a string-typed key
/// (subscriber tables with duplicate keyexpr filters are explicitly
/// allowed — e.g. a metrics callback AND a domain callback on the
/// same topic).
///
/// The id is also the `DeclSubscriber.id` the session announces the
/// subscription under, so it is a `u32`, the width of upstream's
/// `EntityId` (`commons/zenoh-protocol/src/network/declare.rs` @
/// `pub type SubscriberId = EntityId;`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubscriptionId(u32);

impl SubscriptionId {
    /// The declaration id the subscription is announced under on the wire.
    /// The registry assigns ids in order from one session-local counter, so
    /// the value is not stable across runs.
    pub fn entity_id(self) -> u32 {
        self.0
    }

    /// [`entity_id`](Self::entity_id), widened for the callers that carry a
    /// declaration id as the wire's z64.
    pub fn as_u64(self) -> u64 {
        u64::from(self.0)
    }
}

struct Subscriber<C, P: Storage = Profile> {
    id: SubscriptionId,
    /// R311gb (Track 2) — the canonical keyexpr pattern, kept as the policy keeps a row's key
    /// ([`Storage::Key`]): a buffer inline in the row on the static policy, a block of the
    /// session's key arena on the lent one. Matching reads it as text at dispatch time rather
    /// than keeping a pre-split owned `Vec<String>`. A pattern with an empty chunk (like
    /// `a//b`) is stored as written and matches nothing; `*` / `**` are single-char chunks;
    /// matching is performed by [`keyexpr_intersects`].
    pattern: P::Key,
    /// What [`KeyFacts`] reads of `pattern`, read once at registration so that a message
    /// matched against it does not scan the pattern again.
    pattern_facts: KeyFacts,
    /// R223 — locality filter applied before the sink fires.
    /// See [`crate::locality`] for the semantics and the wz
    /// dispatch invariant (every inbound Push is treated as remote
    /// until self-publish loopback lands in a future round).
    allowed_origin: crate::locality::Locality,
    /// The links the subscriber hears, read beside its locality where the faces share the table.
    links: RowLinks,
    /// The subscriber entity the image declares on this pattern, when the table has a closed key
    /// set: a message is then delivered by the selection of its key and this number, with no
    /// text compared. `None` for an open table, and for a row made before the table was given
    /// its key set that the set does not declare; such a row is matched by its pattern as
    /// before (`fire_by_selection`).
    entity: KeptEntity,
    /// R311gb-2b — the delivery sink (DIP seam). `C = BoxedSink` on AP
    /// (heap closure), a consumer-supplied closed `enum` on MCU.
    sink: C,
}

/// The keyexpr glob and intersection matchers live in
/// [`crate::keyexpr_match`]; re-exported here because callers in other
/// crates reach them as `wz_session_core::pubsub::keyexpr_matches` /
/// `wz_session_core::pubsub::keyexpr_intersects`.
pub use crate::keyexpr_match::{keyexpr_intersects, keyexpr_matches};

/// The application-written half of the subscriber registry: the local
/// subscriptions, the counter that numbers them, and what only the application
/// configures. What a PEER writes (its keyexpr aliases, its interests) is
/// [`SubscriberPeer`], which this never holds.
///
/// Fixed-memory step S9a split the registry along that line. A registry that the
/// application fills once and every session reads is ONE per process, while the
/// peer's side is per SESSION: a keyexpr alias id, an interest id are scoped by
/// the transport session they came in on, so two peers' ids collide in a shared
/// table, and one peer filling it starves the other. The AP keeps exactly the
/// registry it had, [`SubscriberRegistry`], which is this plus ONE peer side;
/// `session-slot` has the process hold this alone and each session slot hold its
/// own [`SubscriberPeer`] (the `peer_tables` module).
///
/// See module-level docs for scope (Push + DECLARE resolver, R121d).
/// `!Sync` by construction (no shared mutable state); callers that
/// need cross-task sharing wrap in `Arc<Mutex<…>>`.
pub struct SubscriberTable<C, P: Storage = Profile, I = OwnEntityIds> {
    subscribers: BoundedVec<Subscriber<C, P>, { caps::MAX_SUBSCRIPTIONS }, P>,
    /// The most subscriptions the table admits (`MAX_SUBSCRIPTIONS`): what the creator of the
    /// table resolved ([`Self::limit_to`]), the build's value until it does. A growable table
    /// refuses nothing by its storage, so this is what bounds it; where the build fixes the
    /// bound to the storage's capacity it is held in no byte and the storage refuses alone.
    quota: crate::limits::MaxSubscriptionsHeld,
    /// The longest key the table stores (`MAX_KEYEXPR_BYTES`), a subscription's pattern or the
    /// keyexpr of a peer's interest: what the creator of the table resolved
    /// ([`Self::limit_keys_to`]), the build's value until it does. Where the build fixes the
    /// bound to the rows' capacity it is held in no byte and the rows refuse alone.
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// Where a subscription and an aggregate reply take the id they are declared under
    /// ([`EntityIdSource`]): the table's own count, from 1 as upstream's is (0 is the routing
    /// core's), or a count the table shares with the other tables of its session or its node, so
    /// that none of them declares under an id another holds.
    ids: I,
    /// How many times a subscription was registered or retired since this was
    /// built. A session that writes announcements from the subscription table
    /// (`SubscriberPeer::reconcile`) compares it with the epoch it last saw, so
    /// it learns that the table moved without the table having to know the
    /// session: that is what lets one table serve many peers. It only rises, so a reader that sums
    /// it with other such counts reads an equal sum as equal counts.
    epoch: crate::rising_count::RisingCount,
    /// How many subscribers a publish from this process can reach (those whose locality
    /// allows a local origin), readable without the lock that guards this table. A publisher
    /// asks whether anything in its own process wants a message once per message, and the
    /// answer is almost always "no subscriber at all"; this lets it be given by a load
    /// ([`Self::local_live`]) instead of a lock. Moved only where the list moves
    /// (`register_sink`, `unregister`), under the table's own lock. Absent on a target without
    /// pointer-width atomics, which has no second thread to read it.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    local_live: alloc::sync::Arc<core::sync::atomic::AtomicUsize>,
    /// Which subscribers the keys that arrived lately matched, so that a key that comes
    /// again is delivered without matching it against every subscription's pattern.
    /// Valid for one `epoch`: a subscription registered or retired moves it,
    /// and an entry from an earlier one is not read. See `MatchMemo`.
    memo: MatchMemo<P>,
    /// Which keys a message from a peer may be on: open takes every key, closed takes the keys of
    /// the image's key set and drops the rest, counted by reason. Starts as the build's
    /// `key-set` policy ([`KeyGate::of_build`]); see [`Self::set_key_gate`].
    key_gate: KeyGate<'static>,
    /// Whether a peer's subscriber Interest is answered by subscription and nothing of it kept,
    /// as the session's creator said ([`Self::keep_interests`]): `false`, keeping them, for a
    /// table told nothing.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    drops_interests: bool,
    /// Where the subscriptions keep their patterns ([`Storage::Keys`]): the session's key arena
    /// on the lent policy ([`Self::lent`]). A pattern with no room there is refused as a full
    /// table refuses the subscription ([`RegisterError::TableFull`]).
    keys: P::Keys,
}

/// What a PEER writes into the subscriber registry: one session's side of it.
///
/// Every field is scoped by the transport session it belongs to, which is why it
/// is not part of [`SubscriberTable`]: the alias ids and interest ids a peer names
/// mean nothing in another session, and what is answered is owed to THIS peer only.
/// The fixed backing bounds each table ([`caps::MAX_PEER_KEYEXPR_ALIASES`],
/// [`caps::MAX_INBOUND_SUB_INTERESTS`]). The
/// [`SubscriberTable`] that answers the side holds its interests
/// to the quota its creator stated, on every backing, and the alias table is held
/// on both backings to the `MAX_PEER_KEYEXPR_ALIASES` the creator of the session's
/// tables states (`limit_aliases_to`); a peer that fills one is refused and
/// counted, and no other session's side changes.
///
/// Two halves that are borrowed apart: `PeerNaming`, what the peer's ids name
/// (read by every plane that resolves a keyexpr), and `InterestSide`, what it
/// asked to be told (written by the interest plane while it holds a keyexpr
/// resolved out of the first).
pub struct SubscriberPeer<P: Storage = Profile> {
    #[cfg(feature = "storage-profile")]
    naming: PeerNaming<P>,
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    interests: InterestSide<P>,
    /// transport-shm — the receive side of shared memory for a push from this peer: the
    /// capability negotiated with it, the resolver, the means of acknowledging its slices and
    /// the drop counters, in one [`ShmReceiveState`](crate::extshm::ShmReceiveState) that the
    /// reply registry holds a twin of. The peer's, since what is negotiated and the counters
    /// acknowledged are the peer's, whichever table of subscriptions the push is delivered to.
    #[cfg(feature = "transport-shm")]
    shm: crate::extshm::ShmReceiveState,
    /// The Puts from this peer the in-place receive path could not deliver lent and delivered
    /// through the owned projection instead, by why; see [`InPlaceFallbacks`].
    #[cfg(all(
        feature = "storage-profile",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    in_place_fallbacks: InPlaceFallbacks,
    /// Which peer the image declares this session's peer to be, once the session knows its zid
    /// (`PeerAllowance::class_of`): the row of the
    /// allowance a message from it is asked against. `None` is a peer not declared, which a closed
    /// image that declares its peers allows nothing.
    class: Option<ClassId>,
    /// The link of the face this side is, which the rows of a table several faces share admit a
    /// message from or not (`RowLinks::admits`). Zero-sized without `link-sets`.
    face: FaceLink,
    /// Names the policy where no field above does (a build without the session
    /// machinery). Zero-sized.
    _policy: core::marker::PhantomData<P>,
}

/// What a session's peer has named, and what names OUR side: its keyexpr aliases,
/// the id space of our own bundle, and our zid. See [`SubscriberPeer`].
#[cfg(feature = "storage-profile")]
struct PeerNaming<P: Storage = Profile> {
    /// R121d — peer-side keyexpr alias table. Populated from
    /// inbound `Declare(DeclKexpr)` records; cleared per-id by
    /// `Declare(UndeclKexpr)`. Each entry maps a peer-declared
    /// mapping id (the `DeclKexpr.id` u64) to the literal keyexpr
    /// string the peer aliased it to.
    ///
    /// For now only the simple "DeclKexpr.keyexpr is a literal
    /// (id=0, suffix=Some)" case is recorded. Composite
    /// declarations (`DeclKexpr.keyexpr.id != 0`) — where one
    /// alias references another — are recorded as their resolved
    /// form when the table already contains the inner reference;
    /// unresolved composites stay out of the table so a
    /// downstream Push referencing them is filtered as "no
    /// resolution" rather than firing on a partial keyexpr.
    ///
    /// R311gb (Track 2) — wire-side state (populated by `absorb_declare`
    /// consuming owned `Declare` records, consumed by `dispatch_push`);
    /// `alloc`-gated per the borrow boundary. The no-alloc control plane
    /// (subscription table + matching) does not depend on it.
    ///
    /// S9a — a [`PeerAliases`]: the `HashMap` it always was on the growable
    /// backing, and on the fixed one a table of
    /// [`caps::MAX_PEER_KEYEXPR_ALIASES`] rows whose full state refuses a NEW id
    /// and counts it.
    #[cfg(feature = "storage-profile")]
    aliases: PeerAliases<P>,
    /// The most aliases `aliases` holds (`MAX_PEER_KEYEXPR_ALIASES`): what the creator of
    /// the session's tables resolved ([`SubscriberPeer::limit_aliases_to`]), the build's value
    /// until it does. A growable table refuses nothing by its room, so this is what bounds it;
    /// where the build fixes the bound to the table's capacity it is held in no byte and the
    /// table refuses alone.
    alias_quota: crate::limits::MaxPeerKeyexprAliasesHeld,
    /// The rows the table's owner reserved for the aliases of a group's members
    /// ([`SubscriberPeer::hold_aliases_at_least`]), which it holds whatever one peer's bound;
    /// `0` for the table of one peer, held to that bound.
    #[cfg(feature = "carries-multicast-declarations")]
    members_aliases: u16,
    /// The longest keyexpr an alias row holds (`MAX_KEYEXPR_BYTES`): what the creator of the
    /// session's tables resolved ([`SubscriberPeer::limit_keys_to`]), the build's value until it
    /// does. A `DeclKexpr` whose keyexpr is longer is dropped, as one a fixed row cannot hold is.
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// R311y739 — OUR id space, the other half of the pair the `M` bit picks
    /// between. Installed (not owned) so there is exactly ONE copy of the fact:
    /// the table itself is the session's own declarations (`crate::declared_keyexprs`),
    /// kept by the link that sends them or by the session for all its links, and this
    /// handle reads it through
    /// [`OwnMappingSpace::resolve_own_mapping`](crate::wireexpr_resolve::OwnMappingSpace::resolve_own_mapping). A
    /// mirrored `HashMap` here would go stale on the first undeclare.
    ///
    /// `None` is the honest state for a face that declares no aliases of its own
    /// — a relay, or a session before bring-up — and it keeps the pre-R311y739
    /// answer: an `M=0` ALIAS refuses rather than being read out of the peer's
    /// table. `M=0` LITERALS (`id == 0`) never consulted a space and are
    /// unaffected either way.
    ///
    /// Why it matters that this is usually `Some`: zenoh PREFERS the id the peer
    /// declared when rendering a keyexpr back at it (`get_best_key`,
    /// `dispatcher/resource.rs:625`), so a zenoh peer starts naming OUR ids with
    /// `M=0` the moment we declare one. Absent the install, every such Push was
    /// dropped.
    ///
    /// R311y740 — held through the per-profile
    /// [`SharedOwnMappingSpace`]
    /// alias (AP `Arc`, ARMv6-M `Rc`) rather than a hard-coded
    /// `alloc::sync::Arc`, which is absent from `alloc` on Cortex-M0+ and
    /// walled the whole crate off that target.
    ///
    /// Per SESSION for the reason the table above is: our id space is the one of
    /// the session's own bundle, and two sessions have two.
    #[cfg(feature = "alloc")]
    own_mapping_space: <P::OwnHandle as crate::session_tables::Presence>::Table<
        crate::bounded::ZeroOption<SharedOwnMappingSpace>,
    >,
    /// The key ids every node of the deployment shares, when the session holds them
    /// (`shared-key-ids`): an id neither declared space holds is read in it. Installed, as the
    /// own space is, by a host whose session owns this side, and in no byte of a face of one
    /// session's tables, which is lent that session's own with its space at each read.
    #[cfg(feature = "shared-key-ids")]
    shared_key_ids: <P::OwnHandle as crate::session_tables::Presence>::Table<
        crate::bounded::ZeroOption<crate::shared_key_ids::KeyIds>,
    >,
    /// Which lists of key ids an id neither declared space holds is read in: as the receive of
    /// the link this side reads last told it (`crate::driver_loop::KeyTableReading::follow`),
    /// none until it does.
    #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
    key_table: crate::driver_loop::KeyTableReading,
    /// R231 — this session's own zid prefix (1..=16 bytes),
    /// negotiated during the session-FSM open handshake. When set,
    /// [`dispatch_push`](SubscriberTable::dispatch_push) suppresses wire-arrived
    /// Push records whose `source_info.zid` prefix-matches this
    /// value (with equal effective length), preventing
    /// `Locality::Any` self-publishes from double-firing local
    /// subscribers in mesh / router-echo topologies. `None` disables
    /// the dedup (safe default — never silently swallows samples,
    /// only suppresses confirmed self-echoes).
    ///
    /// Mirrors the zenoh-cpp / zenoh-rust self-origin guard rather
    /// than the zenoh-pico client-mode dispatch path (pico's
    /// `peer == NULL` distinguishes local-vs-wire by call site, not
    /// by source identity, because the pico client has no router
    /// that could echo a publish back). When wz operates in
    /// single-peer unicast mode the dedup is a no-op; the
    /// production correctness payoff is the mesh / router topology.
    ///
    /// R311gb (Track 2) — wire-side self-echo dedup state, consumed by
    /// `dispatch_push`; `alloc`-gated per the borrow boundary.
    ///
    /// Per SESSION: two sessions of one process may carry two zids, and an echo
    /// is a sample that names the zid of the session it came back on.
    // Inline whatever the policy: sixteen bytes no table lends.
    own_zid: OwnZid,
    /// How many times the aliases changed: what the side's memory of the subscribers each key
    /// reached ([`SubscriberPeer::matches`]) was read under, and forgotten past.
    #[cfg(any(feature = "pubsub-put", feature = "pubsub-delete"))]
    names: u64,
}

/// This session's own zid as the self-echo check compares it: 1 to 16 bytes inline and their
/// count, in no more than the bytes themselves and one.
#[cfg(feature = "storage-profile")]
#[derive(Clone, Copy)]
struct OwnZid {
    bytes: [u8; 16],
    len: u8,
}

#[cfg(feature = "storage-profile")]
impl OwnZid {
    /// No zid: a length of none, which no zid has, so naming of all zero bytes holds none.
    const NONE: Self = Self {
        bytes: [0; 16],
        len: 0,
    };

    /// The zid's bytes, `None` where none is held.
    fn held(&self) -> Option<&[u8]> {
        if self.len == 0 {
            None
        } else {
            Some(self.as_slice())
        }
    }

    /// The zid `zid` spells, or `None` for one not 1 to 16 bytes long.
    fn of(zid: &[u8]) -> Option<Self> {
        if !(1..=16).contains(&zid.len()) {
            return None;
        }
        let mut bytes = [0u8; 16];
        bytes.get_mut(..zid.len())?.copy_from_slice(zid);
        Some(Self {
            bytes,
            len: u8::try_from(zid.len()).ok()?,
        })
    }

    /// The zid's bytes.
    fn as_slice(&self) -> &[u8] {
        self.bytes.get(..usize::from(self.len)).unwrap_or(&[])
    }
}

/// Which of the session's subscribers a link's peer is told of beside those its Interests ask for.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Unasked {
    /// None. The byte zero, which a side of zero bytes holds.
    None = 0,
    /// Every one that comes and goes since a FUTURE Interest of its found no row and was answered
    /// by no declaration of its own ([`AggregateBy::Open`]), so nothing says which ones it is to be
    /// told of.
    Since,
    /// Every one, those that stood as its link came up among them.
    Every,
    /// The end of each, its declaration ahead of it: a plain Interest of its it ended may have told it
    /// any ([`Itself::Ended`]).
    #[cfg(wz_owes_interest)]
    Ended,
}

/// Whether a link's peer that is told of the subscribers as it asks is told one itself, beside what
/// answers its AGGREGATE Interests (`SubscriberPeer::itself`).
#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Itself {
    /// It is not.
    No,
    /// An Interest of its asks for it.
    Asked,
    /// It stood before an Interest that may have told it: one that found no row, or one whose
    /// answer stopped short of it. Its end is told with its declaration ahead of it.
    InPart,
    /// No Interest of its does: it is told every one, as the end of the initial declarations says it
    /// was.
    Unasked,
    /// None that stands does, but one it ended may have told it: the end of it is told as of one told
    /// in part, and no more of it is.
    Ended,
}

/// A subscriber or a queryable of the session's that came or went
/// (`SubscriberPeer::settle_aggregates`).
#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[derive(Clone, Copy, Debug)]
pub struct Moved<'a> {
    /// Which of the two.
    pub kind: DeclaredKind,
    /// The key it is declared on.
    pub key: &'a str,
    /// Whether it is complete where it stands, a subscriber never; `None` where it went.
    pub stands: Option<bool>,
}

#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare",
    feature = "declare-queryable"
))]
impl Moved<'_> {
    /// Whether a peer told `told` of the queryables on a key may be owed another word for this one:
    /// not where it stands as what was told, which it leaves true, nor where it went and nothing was.
    /// One that is not complete may be the one whose completeness was told (`entity-change`).
    fn may_change(&self, told: Option<bool>) -> bool {
        match (self.stands, told) {
            (Some(complete), Some(told)) => complete != told,
            (Some(_), None) => true,
            (None, told) => told.is_some(),
        }
    }
}

/// What tells a peer a declaration that answers an AGGREGATE Interest of its, by its kind, its id
/// and its key: that it stands and whether it is complete, or its end at `None`; whether it was told
/// (`SubscriberPeer::settle_aggregates`).
#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
pub type TellAggregate<'t> = dyn FnMut(DeclaredKind, u32, &str, Option<bool>) -> bool + 't;

/// What a session's peer asked to be told about our subscriptions. See [`SubscriberPeer`].
#[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
struct InterestSide<P: Storage = Profile> {
    /// R311y530 — inbound SUBSCRIBER `Interest`s this session has been told
    /// about, zenoh's per-face `remote-interests` table restricted to the
    /// session-local half. Retired on that interest's `Interest(Final)`.
    ///
    /// The keyexpr a row holds is what an AGGREGATE declaration is made under, and what a
    /// subscription declared later is matched against for the interest's FUTURE half.
    ///
    /// At most `MAX_INBOUND_SUB_INTERESTS` rows, in the policy's sequence of a peer's interests
    /// (`Storage::Interests`): on the lent policy each row lies in a pool every face of the session
    /// shares (`INTEREST_SHAPE`), so a face holds the interests its peer asked and not the most it
    /// could.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    rows: InterestTable<P>,
    /// What the answers could not do, counted rather than dropped in silence; see
    /// [`SubInterestRefusals`].
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    refusals: SubInterestRefusals,
    /// The [`SubscriberTable`] epoch this side last wrote announcements for; see
    /// [`Self::reconcile`].
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    reconciled_epoch: u64,
    /// The most interests the side remembers (`MAX_INBOUND_SUB_INTERESTS`): what the session's
    /// creator resolved ([`SubscriberPeer::limit_interests_to`]), the build's value until it does.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    quota: crate::limits::MaxInboundSubInterestsHeld,
    /// The longest key an interest is remembered under (`MAX_KEYEXPR_BYTES`): what the session's
    /// creator resolved ([`SubscriberPeer::limit_keys_to`]), the build's value until it does.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// Which subscribers the peer is told of beside those its Interests ask for, until its link is
    /// lost.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    unasked: Unasked,
    /// Whether a FUTURE Interest of the peer's found no row since its link came up, which the
    /// session's log says once.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    past_rows: bool,
    /// The link of the face this side answers: a subscription restricted to some links is told
    /// to it only where they admit it (`RowLinks::admits`). Zero-sized without `link-sets`.
    face: FaceLink,
    /// The storage policy, which only the future half's rows are made of: a side that answers
    /// the current half alone keeps no row, and is still the side of its session's policy.
    #[cfg(not(feature = "interest-future"))]
    _policy: core::marker::PhantomData<P>,
}

/// The rows of a side's interests, in the policy's sequence of them.
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
type InterestTable<P> = <P as Storage>::Interests<InboundSubInterest<P>>;

/// A side's interest rows lent its keys, to write ([`PeerSeq::lend`]).
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
type InterestsMut<'a, P> =
    <InterestTable<P> as PeerSeq<InboundSubInterest<P>, <P as Storage>::Keys>>::Mut<'a>;

/// A side's interest rows lent its keys, to read ([`PeerSeq::lend_ref`]).
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
type InterestsRef<'a, P> =
    <InterestTable<P> as PeerSeq<InboundSubInterest<P>, <P as Storage>::Keys>>::Ref<'a>;

/// The Push records the in-place receive path (`drive::dispatch_datagram`, the
/// MCU profile's `rx-in-place`) handed this registry lent, and that it then
/// delivered through the owned projection (`SubscriberRegistry::dispatch`'s
/// path) because a lent delivery could not represent them. Each is still
/// delivered, exactly as the copying path delivers it; what it costs is the heap
/// the owned projection takes. Counted so a profile can see how much of its
/// traffic pays that.
#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct InPlaceFallbacks {
    /// A Put whose payload is a list of slices (the shared-memory layout): the
    /// slices are joined or resolved into a buffer of their own, which is the
    /// owned path's (`put_payload::collect_wire_payload`).
    pub sliced: u32,
    /// A Put whose resolved keyexpr is longer than the buffer it is composed in holds
    /// ([`MAX_KEYEXPR_BYTES`](crate::caps::MAX_KEYEXPR_BYTES)): a fixed
    /// [`crate::wireexpr_resolve::KeyexprBuf`], or the row the bounded policies compose in
    /// ([`crate::wireexpr_resolve::ComposeRoom`]); the growable backing refuses none. The owned
    /// path resolves it into a `String`; a build that lends only (`rx-lent-only`) holds it in the
    /// session's key arena where it does ([`crate::wireexpr_resolve::COMPOSES_LONG_KEYS`]), and drops
    /// one that has no room for.
    pub keyexpr_past_bound: u32,
    /// A message that carries a timestamp stack (extension `0x7`): the nodes that deliver it add
    /// to the stack, which is an owned value the lent form has none of, so the owned path takes it.
    #[cfg(feature = "pubsub-ts-stack")]
    pub instrumented: u32,
}

#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
impl InPlaceFallbacks {
    /// Nothing fell back, as `Default` makes it; `const`, so a peer's side of the static
    /// policy that counts them can be a `static`.
    pub const NONE: Self = Self {
        sliced: 0,
        keyexpr_past_bound: 0,
        #[cfg(feature = "pubsub-ts-stack")]
        instrumented: 0,
    };

    /// The counts of `self` and `other` together, each held at its largest: what the peers of a
    /// session of many faces cost.
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        Self {
            sliced: self.sliced.saturating_add(other.sliced),
            keyexpr_past_bound: self
                .keyexpr_past_bound
                .saturating_add(other.keyexpr_past_bound),
            #[cfg(feature = "pubsub-ts-stack")]
            instrumented: self.instrumented.saturating_add(other.instrumented),
        }
    }
}

/// Whether this build answers a peer's Interest (`interest-answer`): the fact `build.rs` states
/// to an engine's build script as `interest_answer`, a constant here so an engine that compiles
/// its half of the answer on that statement can be held to this crate's.
pub const ANSWERS_INTERESTS: bool = cfg!(feature = "interest-answer");

/// The counted refusals of the answers to a peer's subscriber interests, by what was refused.
///
/// Reachable where the interest table is held to a count: on the fixed backing
/// ([`crate::bounded::ENFORCES_CAPACITY`]) by its storage, and on every backing by the quota the
/// creator of the session states (`SubscriberPeer::limit_interests_to`): the table then holds at
/// most [`caps::MAX_INBOUND_SUB_INTERESTS`] rows. The answers themselves are written as they are
/// read and refuse nothing. A refusal is the peer's to see as an unanswered or un-pushed interest;
/// this is where the session says how many there were.
#[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SubInterestRefusals {
    /// CURRENT AGGREGATE interests answered NOT AT ALL, because no row could hold the interest
    /// whose id its declaration is made by, while a subscription matched: a `Final` alone would
    /// tell the peer that the subscriptions it lacks do not exist.
    pub chains: u32,
    /// FUTURE interests not remembered, because the interest table was full. A
    /// subscription declared later is not pushed to that publisher; a link's peer that is told only
    /// what it asks for has its aggregated one answered as if one stood ([`AggregateBy::Open`]), and
    /// for any other is told every one from then on. A build that keeps no
    /// interest (`interest-future` off) remembers none and counts none here.
    pub future_interests: u32,
    /// CURRENT interests read while the answer to another of the same peer was under way, of
    /// which no row could keep what is owed with its key: answered by their `Final` alone. The read of
    /// a face that owes an answer stops before an Interest whose row or key may find no room, so it
    /// counts only one whose room another holder of the session's keys took in between, and one
    /// whose key is longer than a peer's is kept. One whose answer stopped on the way and found no
    /// row for such a key, which ends there, is counted too. A build that keeps no Interest owed (`carries-interest-answer` off) counts none here.
    pub owed_answers: u32,
}

/// What became of an Interest of a group's member that is to be kept owed
/// (`TableViewMut::owe_member_interest`).
#[cfg(wz_owes_interest)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwedAsk {
    /// It is kept, or owed nothing.
    Kept,
    /// One that asks the same under its id is kept already, for both.
    Stood,
    /// No row keeps it.
    NoRoom,
}

/// What an Interest of a group's member is kept owed beside
/// (`TableViewMut::owe_member_interest`).
#[cfg(wz_owes_interest)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwedBeside {
    /// Those that ask otherwise: one that asks the same under its id stands for both.
    Others,
    /// Each, one that asks the same too: its member asked both, and each is answered.
    Each,
    /// Those of other ids and members: one of its own that asks otherwise gives way to it.
    OfOthers,
}

/// An Interest of a group's member kept owed, as its answer goes on
/// (`TableViewMut::answer_members`).
#[cfg(wz_owes_interest)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwedMember<'k> {
    /// What it asks. One whose answer another of its round tells asks for no kind: its end alone is
    /// told.
    pub asked: LinkInterest<'k>,
    /// Whether it asks for the key expressions.
    pub keyexprs: bool,
    /// The entity id from which a declaration was made after the round began, which the declaration tells
    /// by itself: `None` where the session had none left.
    pub made_from: Option<crate::wire_id::EntityId>,
    /// The place its answer goes on from, 0 for one not begun.
    pub place: u32,
}

/// How far a round of answers went (`TableViewMut::answer_members`).
#[cfg(wz_owes_interest)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MembersTold {
    /// How many of its Interests were answered whole, the first ones.
    pub whole: usize,
    /// The place the answer to the one after them stopped at, where there is one.
    pub place: u32,
}

/// A linked peer's CURRENT Interest as an answer written from the session's own tables reads it
/// (`SubscriberPeer::take_link_interest`): its id, the kinds of declaration it asks for, whether
/// it asks them aggregated, its key and what its aggregated declarations are told by.
#[cfg(all(
    feature = "storage-profile",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkInterest<'k> {
    /// The Interest's id, which every declaration of the answer and its `DeclareFinal` carry.
    pub id: u64,
    /// Whether it asks for the subscribers.
    pub subscribers: bool,
    /// Whether it asks for the queryables.
    pub queryables: bool,
    /// Whether it asks for the liveliness tokens.
    pub tokens: bool,
    /// Whether each kind it asks for is answered by one declaration under its own key.
    pub aggregate: bool,
    /// The key it restricts the declarations to.
    pub key: LinkKey<&'k str>,
    /// What its aggregated declarations are told by, and whether they wait for one to stand.
    pub by: AggregateBy,
}

/// The id the declarations that answer an AGGREGATE Interest take ([`LinkInterest::by`]), and
/// whether each is told only where an entity stands for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AggregateBy {
    /// The id `0`, for those that stand as it is answered: nothing is to follow it.
    Current,
    /// The id of the row that keeps it: what comes and goes later is told by it.
    Kept(u32),
    /// An id of its own, whatever stands, and its end is never told: no row keeps its FUTURE half,
    /// so nothing could tell it of an entity that comes later on another key, to which its asker,
    /// told of none on its own, would send nothing.
    Open(u32),
    /// The id of the row that kept it, whose asker ended it: what it was told by that id, the kinds
    /// the Interest then names, is taken back, and nothing else is told.
    Ended(u32),
}

impl AggregateBy {
    /// The id the wire carries.
    pub fn id(self) -> u32 {
        match self {
            Self::Current => 0,
            Self::Kept(id) | Self::Open(id) | Self::Ended(id) => id,
        }
    }

    /// Whether a row keeps the Interest, and holds what was told by its id.
    pub fn is_kept(self) -> bool {
        matches!(self, Self::Kept(_))
    }

    /// Whether the declarations are told whatever stands.
    pub fn is_open(self) -> bool {
        matches!(self, Self::Open(_))
    }

    /// Whether its asker ended the Interest, and what it was told is to be taken back.
    pub fn is_ended(self) -> bool {
        matches!(self, Self::Ended(_))
    }
}

/// The key an Interest restricts what it asks for to ([`LinkInterest::key`]), its text in `K`: `()`
/// where what keeps it has the text apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKey<K> {
    /// It names no key: every key.
    Every,
    /// This key, resolved.
    Key(K),
    /// A key past the bound the session composes keys in: no declaration's key is longer, so none
    /// meets it.
    PastBound,
}

// The one place a peer's key declaration is taken in: built where a form of it is, the owned one or
// the one lent where its frame lies, so nothing that only they call is left without them.
#[cfg(all(
    feature = "codec-declare",
    feature = "storage-profile",
    any(feature = "alloc", wz_lent_records)
))]
mod alias_absorb;

// ARCHITECTURE section 9.2 -- the delivery of a Push the in-place receive path
// lends ([`IterationEvent::InPlace`]).
#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
mod in_place;
#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
pub use in_place::LentPush;
#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
mod repeated_push;
#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
pub use repeated_push::{FrameRepeat, RepeatedPush, KEPT_BYTES};
#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
mod kept_names;
#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
pub use kept_names::KeptNames;
#[cfg(all(
    any(feature = "shared-key-ids", feature = "static-key-ids"),
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
mod placed_names;
#[cfg(all(
    any(feature = "shared-key-ids", feature = "static-key-ids"),
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
pub use placed_names::{KeyLists, PlacedName, PlacedNames, PLACED_NAMES_BYTES};

/// R3040 (transport-shm) -- the priority band a received Push was sent at: the
/// shared [`priority_band`](crate::put_payload::priority_band) over the push's own
/// extension chain.
///
/// Gated with the Put arm that calls it, which is also what brings `PushOwned`
/// into scope.
#[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
fn push_priority_band(push: &PushOwned) -> usize {
    crate::put_payload::priority_band(push.extensions.entries().unwrap_or(&[]))
}

/// R311y530 — whether a session-local subscription `pattern` intersects an
/// inbound subscriber-interest `interest` (`None` = the keyexpr-less match-all
/// form). BOTH sides can carry wildcards — the subscription is `demo/**` and
/// the interest is a publisher's concrete `demo/a` in the case that motivated
/// this — so the test is INTERSECTION, not one-sided glob matching.
///
/// Matched as text (no heap). On the fixed backing a keyexpr deeper than
/// [`MAX_KEYEXPR_CHUNKS`] is treated as non-matching rather than matched
/// truncated, mirroring the sibling registries' conservative rule; the
/// matcher applies that bound itself.
#[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
fn subscription_matches_interest(pattern: &str, interest: Option<&str>) -> bool {
    match interest {
        Some(interest) => keyexpr_intersects(pattern, interest),
        None => true,
    }
}

/// Whether any subscription of `subs` a peer through `face` may be told of intersects the interest
/// `pattern` (`None` = match-all).
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
fn any_matches<L: LocalSubscribers + ?Sized>(
    subs: &L,
    pattern: Option<&str>,
    face: FaceLink,
) -> bool {
    subs.any_subscription(face, &mut |_, sub_pattern, origin| {
        origin.allows_remote() && subscription_matches_interest(sub_pattern, pattern)
    })
}

/// Why an interest side keeps no row of an interest (`InterestSide::keep`).
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
enum Unkept {
    /// Its key is past the bound the side keeps keys to, or finds no room where it keeps them.
    Key,
    /// The side holds as many rows as its quota or its storage admits, or the session has no
    /// entity id left to declare it by.
    Full,
}

#[cfg(all(
    test,
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
std::thread_local! {
    /// How many times this thread held a subscriber's key against a kept Interest's.
    pub(crate) static MATCHED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// R311y530 — one remembered inbound SUBSCRIBER `Interest`.
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
struct InboundSubInterest<P: Storage = Profile> {
    /// The peer's interest id, echoed on every reply and on the terminating
    /// `DeclFinal` so the peer routes them to this interest.
    interest_id: u64,
    /// The interest's RESOLVED keyexpr — the reply keyexpr when
    /// [`aggregate`](Self::aggregate) is set — kept as the policy keeps a row's key.
    keyexpr: P::Key,
    /// The `AGGREGATE` flag off the interest body. Load-bearing, not
    /// informational: an aggregate interest's replies are associated by
    /// `_z_keyexpr_equals` against THIS keyexpr (`session/interest.c:274-276`),
    /// so a reply carrying a concrete subscription keyexpr matches nothing.
    aggregate: bool,
    /// The kinds its FUTURE half asks for, and what the peer holds of its aggregated queryables.
    asks: RowAsks,
    /// The `DeclSubscriber.id` this session answers this interest with when the
    /// reply is aggregate. Non-zero and STABLE per registered interest: pico
    /// dedups a filter target by `(peer, decl_id)` (`net/filtering.c`
    /// `_z_filter_target_eq`), so a re-answered interest must reuse its id
    /// rather than stack a second target. R2292 draws it from the registry's
    /// ONE id counter — see the allocation site for why a second counter was
    /// a defect rather than a detail.
    aggregate_decl_id: u32,
    /// Whether the Interest named a key. One that names none asks every key and is kept under
    /// `**`, but upstream keeps no resource of it
    /// (`zenoh/src/net/routing/dispatcher/face.rs` @ `pub(crate) fn with_mapped_optional_expr`
    /// hands its body `None`), so it is listed as no publisher of the peer's and handed over
    /// with no key.
    keyed: bool,
    /// The subscription id from which a registration is a FUTURE one for this
    /// interest: the id counter AFTER the row took its own declaration id. A
    /// subscription at or after it came after the interest, and is the one a peer
    /// that only reads the subscription table's epoch still owes an announcement
    /// (`SubscriberPeer::reconcile`); one before it was already part of the
    /// CURRENT dump.
    ///
    /// Of a row that keeps a group member's Interest owed, which keeps no FUTURE half: the place its
    /// answer goes on from and its asker's tag ([`InboundSubInterest::place_of_member`]).
    watermark: u64,
    /// R2292 (open-debt item 627) — whether a `DeclSubscriber` carrying
    /// [`aggregate_decl_id`](Self::aggregate_decl_id) has actually reached the
    /// wire and has not been retracted since.
    ///
    /// It is what makes the retraction retract only what was ANNOUNCED. The
    /// declare-rollback path unregisters a subscription whose declaration was
    /// never sent (R2291), so a purely structural "the last match went
    /// away" rule would emit an `UndeclSubscriber` for an id no peer was ever
    /// told about. Upstream needs no such flag because its declare and its
    /// table insert are one transaction; wz writes an answer apart from the
    /// table insert, so the fact has to be recorded.
    ///
    /// Only meaningful when [`aggregate`](Self::aggregate) is set: a
    /// non-aggregate interest is answered per subscription, and each of those
    /// replies is retracted by its own subscription's teardown.
    ///
    /// GATED AS THE UNION OF ITS CONSUMERS — every one of them is behind
    /// `declare-undeclare`, because without that feature this session emits no
    /// `UndeclSubscriber` at all and there is nothing for the flag to arm. A
    /// `declare-subscriber`-without-`declare-undeclare` build was measured
    /// dying at `-D dead-code` on Layer C1c, which is the same shape R2290's
    /// probe fixture died in one round earlier.
    #[cfg(feature = "declare-undeclare")]
    announced: bool,
    /// What the row keeps of the CURRENT half of its Interest while the answer to another
    /// Interest of the same peer is under way ([`OwedCurrent`]).
    #[cfg(wz_owes_interest)]
    owed: OwedCurrent,
}

/// What the FUTURE half of a kept Interest asks for ([`InboundSubInterest::asks`]), and, of one that
/// asks for the queryables aggregated, whether the peer holds their declaration and as complete.
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
#[derive(Clone, Copy)]
struct RowAsks(u8);

#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
impl RowAsks {
    /// The subscribers.
    const SUBSCRIBERS: Self = Self(1);
    /// The queryables, aggregated.
    #[cfg(feature = "declare-undeclare")]
    const QUERYABLES: Self = Self(2);
    #[cfg(feature = "declare-undeclare")]
    const TOLD: Self = Self(4);
    #[cfg(feature = "declare-undeclare")]
    const COMPLETE: Self = Self(8);
    /// The ones held as it was read too, asked for by its CURRENT half.
    #[cfg(feature = "declare-undeclare")]
    const HELD: Self = Self(16);
    /// Told of every one of those ([`KeptTold::whole`]).
    #[cfg(feature = "declare-undeclare")]
    const HELD_TOLD: Self = Self(32);
    /// Its asker ended the Interest: the row stands for the declarations the peer holds by its id.
    /// A build that keeps an Interest owed says it beside what the row owes ([`OwedCurrent::ENDED`]).
    #[cfg(all(feature = "declare-undeclare", not(wz_owes_interest)))]
    const ENDED: Self = Self(64);

    fn has(self, asked: Self) -> bool {
        self.0 & asked.0 != 0
    }

    /// The kinds alone.
    #[cfg(feature = "declare-undeclare")]
    const fn kinds(self) -> u8 {
        self.0 & Self::SUBSCRIBERS.and(Self::QUERYABLES).0
    }

    /// The kinds a linked peer's Interest is kept for: `None` where nothing is to follow it, as every
    /// queryable is told a link's peer as itself, whatever it asks.
    /// `held` says whether the ones held as it is read are asked for too.
    #[cfg(all(feature = "declare-undeclare", feature = "storage-profile"))]
    fn of(subscribers: bool, aggregated_queryables: bool, held: bool) -> Option<Self> {
        let held = if held { Self::HELD } else { Self(0) };
        match (subscribers, aggregated_queryables) {
            (false, false) => None,
            (true, false) => Some(Self::SUBSCRIBERS.and(held)),
            (false, true) => Some(Self::QUERYABLES.and(held)),
            (true, true) => Some(Self::SUBSCRIBERS.and(Self::QUERYABLES).and(held)),
        }
    }

    #[cfg(feature = "declare-undeclare")]
    const fn and(self, more: Self) -> Self {
        Self(self.0 | more.0)
    }

    /// Whether the peer holds the declaration of the aggregated queryables, and as complete.
    #[cfg(feature = "declare-undeclare")]
    fn told(self) -> Option<bool> {
        self.has(Self::TOLD).then(|| self.has(Self::COMPLETE))
    }

    /// Hold the declaration of the aggregated queryables as `told` ([`Self::told`]).
    #[cfg(feature = "declare-undeclare")]
    fn tell(&mut self, told: Option<bool>) {
        let bit = |set: bool, bit: Self| if set { bit.0 } else { 0 };
        self.0 = self.0 & !(Self::TOLD.0 | Self::COMPLETE.0)
            | bit(told.is_some(), Self::TOLD)
            | bit(told == Some(true), Self::COMPLETE);
    }
}

/// What an answer to a kept Interest told its peer, which the row then holds as told: of an
/// AGGREGATE one, which declarations by the row's id.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeptTold {
    /// The aggregated subscribers.
    pub subscribers: bool,
    /// The aggregated queryables, and whether as complete.
    pub queryables: Option<bool>,
    /// The answer was written to its end, so the peer was told every declaration it asked for.
    pub whole: bool,
    /// The answer stopped on the way, and who goes on with it has no place for its Interest's key:
    /// a row keeps it until the answer ends (`TableViewMut::under_way_key`).
    pub keeps_key: bool,
}

#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
impl<P: Storage> InboundSubInterest<P> {
    /// Whether the row keeps a FUTURE half: every row but one that keeps the CURRENT half alone of
    /// an Interest whose answer waits behind another's (`InterestSide::owe`), which took no
    /// declaration id, as no id is 0, and which no walk of the FUTURE half reads; and one whose
    /// Interest ended ([`Self::ended`]).
    fn keeps_future(&self) -> bool {
        #[cfg(feature = "declare-undeclare")]
        {
            self.numbered() && !self.ended()
        }
        #[cfg(not(feature = "declare-undeclare"))]
        {
            true
        }
    }

    /// Whether the row took a declaration id: it keeps a FUTURE half, or did until its Interest ended.
    #[cfg(feature = "declare-undeclare")]
    fn numbered(&self) -> bool {
        #[cfg(wz_owes_interest)]
        {
            self.aggregate_decl_id != 0
        }
        #[cfg(not(wz_owes_interest))]
        {
            true
        }
    }

    /// Whether the row outlived the Interest its asker ended, for what the peer holds by its id.
    #[cfg(feature = "declare-undeclare")]
    fn ended(&self) -> bool {
        #[cfg(wz_owes_interest)]
        {
            self.owed.asks(OwedCurrent::ENDED)
        }
        #[cfg(not(wz_owes_interest))]
        {
            self.asks.has(RowAsks::ENDED)
        }
    }

    /// Hold the row's Interest as ended by its asker ([`Self::ended`]).
    #[cfg(feature = "declare-undeclare")]
    fn end(&mut self) {
        #[cfg(wz_owes_interest)]
        {
            self.owed = OwedCurrent::HELD_ON;
        }
        #[cfg(not(wz_owes_interest))]
        {
            self.asks = self.asks.and(RowAsks::ENDED);
        }
    }

    /// Whether the peer holds a declaration by the row's id: told it and not told its end.
    #[cfg(feature = "declare-undeclare")]
    fn holds_told(&self) -> bool {
        self.aggregate && (self.announced || self.asks.told().is_some())
    }

    /// Whether the row stands for the declarations an aggregated Interest on `pattern` for the kinds of
    /// `asks` is answered by, though the Interest it was kept for ended.
    #[cfg(feature = "declare-undeclare")]
    fn stands_for(&self, pattern: Option<&str>, asks: RowAsks) -> bool {
        self.ended()
            && self.asks.kinds() == asks.kinds()
            && &*self.keyexpr == pattern.unwrap_or("**")
    }

    /// Whether the row's FUTURE half asks for a subscriber on `key`, by itself or aggregated.
    #[cfg(feature = "declare-undeclare")]
    fn asks_for(&self, key: &str) -> bool {
        #[cfg(test)]
        MATCHED.set(MATCHED.get().saturating_add(1));
        self.numbered()
            && self.asks.has(RowAsks::SUBSCRIBERS)
            && subscription_matches_interest(key, Some(&*self.keyexpr))
    }

    /// Whether the row's peer is told subscriber `id` on `key` itself. One numbered before the
    /// Interest is told by its CURRENT half alone
    /// (`zenoh/src/net/routing/hat/broker/interests.rs` @
    /// `} else if !msg.options.aggregate() && msg.mode.is_current() {`), and told in part until
    /// that is answered; or by a change that made it the peers' since, which no number says.
    #[cfg(feature = "declare-undeclare")]
    fn itself(&self, id: crate::wire_id::EntityId, key: &str) -> Itself {
        if self.aggregate || !self.asks_for(key) {
            Itself::No
        } else if id > self.aggregate_decl_id || self.asks.has(RowAsks::HELD_TOLD) {
            Itself::Asked
        } else if self.asks.has(RowAsks::HELD) || cfg!(feature = "entity-change") {
            Itself::InPart
        } else {
            Itself::No
        }
    }

    /// Hold what an answer to the row's Interest told as told to the peer, so the retirement of
    /// the last entity an AGGREGATE declaration stood for retracts it.
    #[cfg(feature = "declare-undeclare")]
    fn hold(&mut self, told: KeptTold) {
        if told.whole {
            self.asks = self.asks.and(RowAsks::HELD_TOLD);
        }
        if self.aggregate {
            self.announced |= told.subscribers;
            if told.queryables.is_some() {
                self.asks.tell(told.queryables);
            }
        }
    }

    /// Whether the row's FUTURE half asks for a queryable on `key`, aggregated.
    #[cfg(all(feature = "declare-undeclare", feature = "declare-queryable"))]
    fn asks_for_queryable(&self, key: &str) -> bool {
        self.numbered()
            && self.asks.has(RowAsks::QUERYABLES)
            && subscription_matches_interest(key, Some(&*self.keyexpr))
    }

    /// The word a row keeps of an Interest of the member tagged `sender` whose answer goes on from
    /// `place`.
    #[cfg(wz_owes_interest)]
    fn member_word(sender: u64, place: u32) -> u64 {
        (crate::wire_id::sender_tag(sender) << u32::BITS) | u64::from(place)
    }

    /// The place the answer to the member's Interest the row keeps owed goes on from.
    #[cfg(wz_owes_interest)]
    fn place_of_member(&self) -> u32 {
        (self.watermark & u64::from(u32::MAX)) as u32
    }

    /// Whether the row keeps owed the Interest `id` of the member tagged `sender`, its answer not begun.
    #[cfg(wz_owes_interest)]
    fn owes_member(&self, sender: u64, id: u64) -> bool {
        self.interest_id == id
            && self.owed.asks(OwedCurrent::OWES)
            && self.watermark == Self::member_word(sender, 0)
    }

    /// Whether the row keeps its Interest under `key`: a key past the bound is kept as every key.
    #[cfg(wz_owes_interest)]
    fn keyed_as(&self, key: LinkKey<&str>) -> bool {
        match key {
            LinkKey::Every | LinkKey::PastBound => !self.keyed,
            LinkKey::Key(key) => self.keyed && &*self.keyexpr == key,
        }
    }
}

#[cfg(all(
    feature = "storage-profile",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
crate::thin_fn_mut! {
    /// What a linked peer's CURRENT Interest is handed to where it is read
    /// (`SubscriberPeer::take_link_interest`), with the tables it is answered from: which
    /// aggregated declarations the peer was told by the kept row's id.
    pub struct OnLinkInterest<L>: FnMut(subs: &L, asked: &LinkInterest<'_>) -> KeptTold where [L: ?Sized];
}

/// How a linked peer's CURRENT Interest is answered (`SubscriberPeer::read_link_interest`).
#[cfg(all(
    feature = "storage-profile",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
enum LinkAnswer<'a, L: ?Sized> {
    /// Now, by the body, which says what it told the peer by the kept row's id.
    Now(OnLinkInterest<'a, L>),
    /// Later, while the answer to an earlier Interest of the peer is under way: kept owed from
    /// this entity id on.
    #[cfg(wz_owes_interest)]
    Owed(Option<crate::wire_id::EntityId>),
}

/// How a read of a linked peer's Interest answers its CURRENT half
/// (`SubscriberPeer::read_link_interest_as`), at the steps where one way differs from another:
/// what the read comes to where it ends before that half (`Self::ENDED`), and the half itself.
#[cfg(all(
    feature = "storage-profile",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
trait CurrentAnswer<P: Storage, L: ?Sized> {
    /// What the read comes to.
    type Out;
    /// What a read that ends before its CURRENT half comes to.
    const ENDED: Self::Out;

    /// Whether what an earlier Interest of its id left owed is forgotten before its key is read.
    #[cfg(wz_owes_interest)]
    fn forgets_first(&self) -> bool {
        false
    }

    /// Its key names nothing the peer declared, and the read ends.
    fn unresolved(&mut self, _interests: &mut InterestSide<P>, _keys: &P::Keys, _id: u64) {}

    /// Its CURRENT half as `asked`, before its FUTURE half is kept; `current` says whether it
    /// asks one.
    fn settle(
        &mut self,
        _interests: &mut InterestSide<P>,
        _keys: &P::Keys,
        _asked: &LinkInterest<'_>,
        _current: bool,
    ) {
    }

    /// Its CURRENT half, `read`, its FUTURE half kept.
    fn answer(
        self,
        interests: &mut InterestSide<P>,
        keys: &P::Keys,
        subs: &L,
        read: &LinkInterest<'_>,
    ) -> Self::Out;
}

#[cfg(all(
    feature = "storage-profile",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
impl<P: Storage, L: ?Sized> CurrentAnswer<P, L> for LinkAnswer<'_, L> {
    type Out = ();
    const ENDED: () = ();

    #[cfg(wz_owes_interest)]
    #[inline(always)]
    fn forgets_first(&self) -> bool {
        matches!(self, LinkAnswer::Owed(_))
    }

    #[inline(always)]
    fn answer(
        self,
        interests: &mut InterestSide<P>,
        keys: &P::Keys,
        subs: &L,
        read: &LinkInterest<'_>,
    ) {
        match self {
            LinkAnswer::Now(mut answer) => {
                let told = answer.call(subs, read);
                interests.mark_told(keys, read.id, told);
                #[cfg(wz_owes_interest)]
                if told.keeps_key {
                    interests.keep_under_way(keys, read);
                }
            }
            #[cfg(wz_owes_interest)]
            LinkAnswer::Owed(made_from) => {
                if !interests.owe(keys, read, made_from) {
                    interests.owe_keyless(keys, read, made_from);
                }
            }
        }
    }
}

/// A linked peer's CURRENT Interest read by a session that answers an id once while its answer
/// is owed (`SubscriberPeer::read_link_interest_once`): kept owed from `made_from` on for the end
/// of its frame, unless `under_way`, the Interest of the answer under way, or one of its id kept
/// owed asks what it asks; any other takes the place of what was kept owed of its id.
#[cfg(wz_owes_interest)]
struct OnceAnswer<'u> {
    made_from: Option<crate::wire_id::EntityId>,
    under_way: Option<LinkInterest<'u>>,
    /// What it came to where that is known before its FUTURE half is kept
    /// ([`CurrentAnswer::settle`]), as the row that half is kept on may be the one compared with.
    settled: Option<OnceRead>,
}

#[cfg(wz_owes_interest)]
impl<P: Storage, L: ?Sized> CurrentAnswer<P, L> for OnceAnswer<'_> {
    type Out = OnceRead;
    const ENDED: OnceRead = OnceRead::Taken;

    fn unresolved(&mut self, interests: &mut InterestSide<P>, keys: &P::Keys, id: u64) {
        interests.forget_owed(keys, id);
    }

    fn settle(
        &mut self,
        interests: &mut InterestSide<P>,
        keys: &P::Keys,
        asked: &LinkInterest<'_>,
        current: bool,
    ) {
        self.settled = if !current {
            None
        } else if self.under_way.is_some_and(|under_way| {
            LinkInterest {
                by: AggregateBy::Current,
                ..under_way
            } == *asked
        }) {
            Some(OnceRead::AsUnderWay)
        } else {
            interests.kept_as(keys, asked)
        };
        if self.settled.is_none() {
            interests.forget_owed(keys, asked.id);
        }
    }

    fn answer(
        self,
        interests: &mut InterestSide<P>,
        keys: &P::Keys,
        _subs: &L,
        read: &LinkInterest<'_>,
    ) -> OnceRead {
        match self.settled {
            Some(settled) => settled,
            None if interests.owe(keys, read, self.made_from) => OnceRead::Taken,
            None => OnceRead::NoRoom,
        }
    }
}

/// What a linked peer's Interest read once its frame is read came to
/// (`TableViewMut::owe_link_interest_once`): what the caller does with the answer under way of the
/// same id.
#[cfg(all(
    feature = "storage-profile",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare",
    feature = "interest-answer"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnceRead {
    /// Its CURRENT half asks what the answer under way to its id asks: nothing is kept owed of
    /// it, and that answer goes on.
    AsUnderWay,
    /// It was taken: its end, its FUTURE half, and its CURRENT half kept owed, or left to the one
    /// of its id kept owed that asks what it asks. An answer under way to its id is let go of.
    Taken,
    /// No row of the peer's side could keep its CURRENT half owed: its end and its FUTURE half
    /// were taken, and what was kept owed of its id let go of, and its CURRENT half is the caller's
    /// to answer as it reads one, which takes the rest of it again as it took it.
    NoRoom,
}

#[cfg(wz_owes_interest)]
crate::thin_fn_mut! {
    /// How the caller of `TableViewMut::answer_owed_link_interest` answers an Interest kept owed:
    /// handed the Interest, the entity id from which a declaration was made after it was read, and
    /// whether its kept row holds the aggregated subscribers as told already; what it told by the
    /// kept row's id.
    pub struct OnOwedInterest: FnMut(
        asked: &LinkInterest<'_>,
        made_from: Option<crate::wire_id::EntityId>,
        told: bool,
    ) -> KeptTold;
}

/// The CURRENT half of a peer's Interest a row keeps while the answer to another Interest of the
/// same peer is under way: the kinds it asks, whether aggregated, whether its key is past the
/// bound, and the entity id from which a declaration was made after it was read, as
/// [`LinkInterest`] and its answer's start read them. A row that owes nothing asks nothing.
#[cfg(wz_owes_interest)]
#[derive(Clone, Copy)]
struct OwedCurrent {
    asks: u16,
    made_from: Option<core::num::NonZeroU32>,
}

#[cfg(wz_owes_interest)]
impl OwedCurrent {
    const NONE: Self = Self {
        asks: 0,
        made_from: None,
    };
    const OWES: u16 = 1;
    const SUBSCRIBERS: u16 = 2;
    const QUERYABLES: u16 = 4;
    const TOKENS: u16 = 8;
    const AGGREGATE: u16 = 16;
    const PAST_BOUND: u16 = 32;
    /// In place of [`Self::OWES`]: its answer is under way, and the row keeps the key for it.
    const UNDER_WAY: u16 = 64;
    /// It is a group member's Interest, which asks for the key expressions as well
    /// (`TableViewMut::owe_member_interest`).
    const KEYEXPRS: u16 = 128;
    /// Its asker ended the Interest: the row stands for the declarations the peer holds by its id
    /// (`InterestSide::end`). With [`Self::OWES`], it is owed their end, which gives the row back.
    const ENDED: u16 = 256;
    /// It is a member's that is answered whole whatever its round told before it
    /// ([`OwedBeside::Each`]).
    const APART: u16 = 512;
    /// The kinds it asks for.
    const KINDS: u16 = Self::SUBSCRIBERS | Self::QUERYABLES | Self::TOKENS | Self::KEYEXPRS;
    /// One [`Self::ENDED`].
    const HELD_ON: Self = Self {
        asks: Self::ENDED,
        made_from: None,
    };

    /// `read`'s CURRENT half, owed from `made_from` on.
    fn of(read: &LinkInterest<'_>, made_from: Option<crate::wire_id::EntityId>) -> Self {
        let bit = |asked: bool, bit: u16| if asked { bit } else { 0 };
        Self {
            asks: Self::OWES
                | bit(read.subscribers, Self::SUBSCRIBERS)
                | bit(read.queryables, Self::QUERYABLES)
                | bit(read.tokens, Self::TOKENS)
                | bit(read.aggregate, Self::AGGREGATE)
                | bit(matches!(read.key, LinkKey::PastBound), Self::PAST_BOUND),
            // No entity id is 0, so none is lost.
            made_from: made_from.and_then(core::num::NonZeroU32::new),
        }
    }

    /// What `row`, which keeps it, asks, its aggregated declarations told as `by` says.
    fn read<'r, P: Storage>(
        self,
        row: &'r InboundSubInterest<P>,
        by: AggregateBy,
    ) -> LinkInterest<'r> {
        LinkInterest {
            id: row.interest_id,
            subscribers: self.asks(Self::SUBSCRIBERS),
            queryables: self.asks(Self::QUERYABLES),
            tokens: self.asks(Self::TOKENS),
            aggregate: self.asks(Self::AGGREGATE),
            key: if self.asks(Self::PAST_BOUND) {
                LinkKey::PastBound
            } else if row.keyed {
                LinkKey::Key(&row.keyexpr)
            } else {
                LinkKey::Every
            },
            by,
        }
    }

    /// Whether it asks `bit`, [`Self::OWES`] for whether anything is owed.
    fn asks(self, bit: u16) -> bool {
        self.asks & bit != 0
    }

    /// The same once its answer is under way.
    fn under_way(self) -> Self {
        Self {
            asks: (self.asks & !Self::OWES) | Self::UNDER_WAY,
            ..self
        }
    }
}

/// What a peer's subscriber Interest asks, as its answer reads it: the Interest's id, which each
/// declaration of the answer and its `Final` carry; the key it names (`None` for every key);
/// whether it asks the subscribers aggregated under that key; and its CURRENT and FUTURE halves.
/// Neither half set is the Interest's cancellation.
#[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubInterestAsk<'p> {
    /// The Interest's id.
    pub interest_id: u64,
    /// The key the Interest names, resolved; `None` for every key.
    pub pattern: Option<&'p str>,
    /// Whether the subscribers are asked for aggregated, one declaration under `pattern`.
    pub aggregate: bool,
    /// The CURRENT half: the subscriptions of the moment are told.
    pub current: bool,
    /// The FUTURE half: a subscription declared later is told.
    pub future: bool,
}

/// The subscriber registry a single peer's session holds: the application's
/// [`SubscriberTable`] and that one peer's [`SubscriberPeer`] side together. The
/// registry every AP session has always had, and the API it has always had: the
/// application-facing methods are the table's (this derefs to it), and the ones
/// that need the peer's side are this type's own and pass its own.
///
/// What the fixed-memory profile does with the two halves apart is
/// `session-slot`'s ([`SubscriberTable`] once per process, a [`SubscriberPeer`] in
/// each session slot); it uses this type for nothing but the single-session case
/// and for tests.
pub struct SubscriberRegistry<C, P: Storage = Profile, I = OwnEntityIds> {
    table: SubscriberTable<C, P, I>,
    peer: SubscriberPeer<P>,
    /// Where the peer's side keeps its keys ([`Storage::Keys`]): the registry's one handle, lent
    /// to the side on every call that reaches its rows.
    keys: P::Keys,
}

impl<C, P: Storage, I> core::ops::Deref for SubscriberRegistry<C, P, I> {
    type Target = SubscriberTable<C, P, I>;

    fn deref(&self) -> &SubscriberTable<C, P, I> {
        &self.table
    }
}

impl<C, P: Storage, I> core::ops::DerefMut for SubscriberRegistry<C, P, I> {
    fn deref_mut(&mut self) -> &mut SubscriberTable<C, P, I> {
        &mut self.table
    }
}

impl<C, P: Storage, I: Default> Default for SubscriberRegistry<C, P, I> {
    fn default() -> Self {
        Self::numbered_by(I::default())
    }
}

impl<C, P: Storage, I> SubscriberRegistry<C, P, I> {
    /// New empty registry whose table numbers what it declares from `ids`
    /// ([`SubscriberTable::numbered_by`]).
    pub fn numbered_by(ids: I) -> Self {
        Self {
            table: SubscriberTable::numbered_by(ids),
            peer: SubscriberPeer::default(),
            keys: Default::default(),
        }
    }
}

/// The side's rows lent through the registry's keys go back through them.
#[cfg(feature = "storage-profile")]
impl<C, P: Storage, I> Drop for SubscriberRegistry<C, P, I> {
    fn drop(&mut self) {
        self.peer.release(&self.keys);
    }
}

impl<C> SubscriberTable<C, Profile> {
    /// New empty table over an explicit sink backing `C`, of this build's storage
    /// profile. Subscriber ids start at 1 so 0 stays available as a sentinel "no
    /// subscription" value for any caller-side wrapper that needs one. Defined for
    /// the profile alone, so it names its storage policy by itself; code generic
    /// over a policy builds a table with `Default`.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

impl<C, P: Storage, I: Default> Default for SubscriberTable<C, P, I> {
    fn default() -> Self {
        Self::numbered_by(I::default())
    }
}

impl<C, P: Storage, I> SubscriberTable<C, P, I> {
    /// New empty table that declares its subscriptions and its aggregate replies under the ids
    /// `ids` hands out ([`EntityIdSource`]): a count the table shares with the other tables of
    /// its session or its node, so that none of them declares under an id another holds.
    pub fn numbered_by(ids: I) -> Self {
        Self {
            subscribers: BoundedVec::default(),
            quota: Default::default(),
            key_quota: Default::default(),
            ids,
            epoch: crate::rising_count::RisingCount::default(),
            #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
            local_live: alloc::sync::Arc::new(core::sync::atomic::AtomicUsize::new(0)),
            memo: MatchMemo::new(
                <crate::limits::MatchMemoSlots as crate::limit_binding::LimitSpec>::DEFAULT,
            ),
            key_gate: KeyGate::of_build(),
            #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
            drops_interests: false,
            keys: Default::default(),
        }
    }
}

impl<C, P: Storage, I: EntityIdSource> SubscriberTable<C, P, I> {
    /// Keep a row of each subscriber Interest a peer asks, for its FUTURE half and its AGGREGATE
    /// form, or answer it by subscription and keep nothing of it, as zenoh-pico's multicast answer
    /// does, as `keeps` says: whether the session answers its peers' Interests or its
    /// `interest-future` policy is on, told by the session's creator before a peer asks one, as
    /// the cooperative engine's tables are told.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    pub fn keep_interests(&mut self, keeps: bool) {
        self.drops_interests = !keeps;
    }

    /// Hold the table to the `MAX_SUBSCRIPTIONS` its creator resolved: a registration that would
    /// leave more subscriptions than `quota` admits is refused ([`RegisterError::TableFull`]),
    /// and the subscriptions already in are kept, as a lowered soft limit keeps what it holds.
    pub fn limit_to(&mut self, quota: crate::limits::MaxSubscriptionsHeld) {
        self.quota = quota;
    }

    /// Hold the table to the `MAX_KEYEXPR_BYTES` its creator resolved: a subscription whose
    /// pattern is longer than `quota` admits is refused ([`RegisterError::KeyexprTooLong`]), and
    /// a peer's interest whose keyexpr is longer is answered by its `Final` alone, as a fixed row
    /// that cannot hold the key refuses them. What the table holds is kept.
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.key_quota = quota;
    }

    /// Size the receive match cache to the `MATCH_MEMO_SLOTS` its creator resolved: how many
    /// distinct keys it remembers at once, `0` leaving it out. The keys it remembered are
    /// forgotten, which changes no delivery: a key not remembered is matched afresh. A table of
    /// the fixed storage policy keeps the `MATCH_MEMO_FIXED_SLOTS` its build holds in RAM.
    pub fn limit_memo_to(&mut self, slots: usize) {
        if !P::ENFORCES_CAPACITY {
            self.memo = MatchMemo::new(slots);
        }
    }

    /// How many distinct keys the receive match cache remembers at once
    /// ([`Self::limit_memo_to`]).
    pub fn memo_slot_count(&self) -> usize {
        self.memo.slot_count()
    }

    /// Replace the gate that decides which keys a message from a peer may be on, which starts as
    /// what the build's `key-set` policy states. A closed image hands it the gate over its
    /// generated table. The counts of the gate it replaces are not carried over.
    ///
    /// A subscription made before the gate was set is numbered by it now when the image declares
    /// its pattern as a subscriber, and is otherwise kept and matched by its pattern, so that a
    /// subscription the application declared is never silently left without its messages. An
    /// image that gives its table first has none of the second kind.
    pub fn set_key_gate(&mut self, gate: KeyGate<'static>) {
        self.key_gate = gate;
        for subscriber in self.subscribers.iter_mut() {
            subscriber.entity =
                KeptEntity::of(gate.entity_of(&subscriber.pattern, EntityKind::Subscriber));
        }
    }

    /// How many messages from a peer the key gate dropped, by reason: all zero for an open gate.
    pub const fn key_gate_refused(&self) -> Refused {
        self.key_gate.refused()
    }

    /// What the key gate says of a message, by the key it arrived on and the peer it came from
    /// (`class`, the row the session found for the peer's zid). A message that is not from a peer
    /// (a local publish) is the application's own and is not gated.
    #[inline]
    fn admission(&mut self, keyexpr: &str, is_remote: bool, class: Option<ClassId>) -> Admission {
        if !is_remote {
            return Admission::Matched;
        }
        admit_from_peer(&mut self.key_gate, keyexpr, class)
    }

    /// R311gb-2b — register an explicit [`SampleSink`] for a keyexpr
    /// pattern. The seam-native registration entry point: works on
    /// every profile (`C = BoxedSink` heap closure on AP, a consumer-
    /// supplied closed `enum` on MCU). The `alloc`-only
    /// `register` /
    /// `register_with_locality`
    /// convenience wrappers funnel through here after wrapping a
    /// closure in a `BoxedSink`.
    ///
    /// Pattern syntax matches zenoh chunk wildcards: `/`-separated
    /// chunks where each chunk is a literal, `*` (single chunk), `**`
    /// (zero or more chunks), or contains the `$*` intra-chunk
    /// substring wildcard (R220). The returned `SubscriptionId` is
    /// stable until [`unregister`](Self::unregister) is called.
    /// Duplicate patterns are allowed and produce distinct
    /// subscriptions — `dispatch` fires every matching sink in
    /// registration order.
    ///
    /// R221 — the pattern is canonicalized via
    /// [`canonize_keyexpr`](crate::keyexpr_canon::canonize_keyexpr)
    /// before being split into chunks, so the stored form agrees
    /// byte-for-byte with what a peer's `Declare(DeclKexpr)` would
    /// carry on the wire (lone `$*` chunk → `*`, `**/*` → `**`,
    /// etc.). If the pattern is structurally invalid the raw form
    /// is stored unchanged and a warning is emitted (`diag_warn!`) — this is
    /// non-breaking with prior callers; promotion to a Result-
    /// returning signature is deferred to the cluster API rewrite.
    ///
    /// Once the table has handed out every `u32` declaration id it refuses
    /// with [`RegisterError::IdsExhausted`], on every backing.
    #[inline]
    pub fn register_sink(
        &mut self,
        keyexpr_pattern: &str,
        allowed_origin: crate::locality::Locality,
        sink: C,
    ) -> Result<SubscriptionId, RegisterError>
    where
        P: SeqsGrow,
    {
        self.register_sink_linked(keyexpr_pattern, allowed_origin, RowLinks::ANY, sink)
    }

    /// [`Self::register_sink`] of a subscriber that hears only the faces whose links `links`
    /// admits ([`RowLinks::admits`]): what a table that several faces share registers a restricted
    /// entity with. It refuses as `register_sink` does.
    pub fn register_sink_linked(
        &mut self,
        keyexpr_pattern: &str,
        allowed_origin: crate::locality::Locality,
        links: RowLinks,
        sink: C,
    ) -> Result<SubscriptionId, RegisterError>
    where
        P: SeqsGrow,
    {
        // R221/R311gb — canonicalize into the bounded pattern buffer. A
        // grammar-invalid pattern falls back to the raw form (non-
        // breaking; the matcher still operates). An over-capacity
        // canonical form is a hard no-alloc failure (fail-fast, no
        // silent truncation). On the `alloc` backing neither capacity
        // branch is ever taken.
        let pattern: BoundedString<{ caps::MAX_KEYEXPR_BYTES }, P> =
            match crate::keyexpr_canon::canonize_keyexpr_as::<P>(
                keyexpr_pattern,
                crate::keyexpr_canon::KeyexprDialect::Pico,
            ) {
                Ok(canon) => canon,
                Err(crate::keyexpr_canon::KeyexprCanonError::ExceedsCapacity) => {
                    return Err(RegisterError::KeyexprTooLong);
                }
                Err(err) => {
                    crate::diag_warn!(
                        "a subscriber's key `{keyexpr_pattern}` is not canonical ({err}): it is \
                         kept as it is written, which may differ from the form a peer sends"
                    );
                    let mut raw = BoundedString::default();
                    raw.push_str(keyexpr_pattern)
                        .map_err(|_| RegisterError::KeyexprTooLong)?;
                    raw
                }
            };
        // A pattern past the session's key bound is refused as one the row cannot hold.
        if !self.key_quota.admits_in::<P>(pattern.len()) {
            return Err(RegisterError::KeyexprTooLong);
        }
        // The quota first, before the key gate numbers an entity or an id is taken: a refused
        // registration changes nothing.
        if !self
            .quota
            .admits_in::<P>(self.subscribers.len().saturating_add(1))
        {
            return Err(RegisterError::TableFull);
        }
        // The row's key, also before an entity or an id is taken: a pattern with no room where
        // the table keeps its keys is refused as a full table refuses it, and a refusal after this
        // gives the key back as it drops.
        let key = self.keys.key(&pattern).map_err(|unkept| match unkept {
            KeyUnkept::TooLong => RegisterError::KeyexprTooLong,
            KeyUnkept::NoRoom => RegisterError::TableFull,
        })?;
        // A closed key set admits a subscription only on a pattern the image declares as one, and
        // numbers it: the entity it is delivered by. An open table has none.
        let entity = self
            .key_gate
            .admit_entity(&pattern, EntityKind::Subscriber)
            .map_err(|_| RegisterError::KeyNotInSet)?;
        // Upstream's count wraps (`zenoh/src/net/runtime/mod.rs` @
        // `self.next_id.fetch_add(1, Ordering::SeqCst)`) onto an id a live declaration may
        // hold; a spent source refuses instead.
        let id = SubscriptionId(self.ids.take().ok_or(RegisterError::IdsExhausted)?);
        let pattern_facts = KeyFacts::of(&pattern);
        // A row the table has no room for gives its id back, so a refused registration spends
        // none.
        let stored = self.subscribers.push(Subscriber {
            id,
            pattern: key,
            pattern_facts,
            allowed_origin,
            links,
            entity: KeptEntity::of(entity),
            sink,
        });
        if stored.is_err() {
            self.ids.give_back(id.0);
            return Err(RegisterError::TableFull);
        }
        self.epoch.wrote();
        #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
        if allowed_origin.allows_local() {
            self.local_live
                .fetch_add(1, core::sync::atomic::Ordering::Release);
        }
        Ok(id)
    }

    /// The count of subscribers a local publish can reach, as a handle a reader keeps and
    /// loads without taking the lock that guards this table: `0` means no subscriber of this
    /// process wants a message from it ([`Self::has_local_matching`] would answer `false`),
    /// any other value means the question is open and is answered by it.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    pub fn local_live(&self) -> alloc::sync::Arc<core::sync::atomic::AtomicUsize> {
        self.local_live.clone()
    }

    /// Remove a previously-registered subscriber. Returns `true` if
    /// the id was found and removed. Idempotent — calling on an id
    /// that was never registered or already removed returns `false`
    /// without panicking.
    ///
    /// R311y530 / R2292 — what the registry's two reasons to tell a PEER about a
    /// change in the subscription table (a subscription declared after the peer's
    /// interest, an aggregate declaration the last match of which went away) are
    /// written from is the change, and the change is recorded here once, in the
    /// table's epoch, which each peer's side reads when it is next asked what it
    /// owes its peer (`SubscriberPeer::reconcile`).
    pub fn unregister(&mut self, id: SubscriptionId) -> bool {
        let Some(at) = self.subscribers.iter().position(|s| s.id == id) else {
            return false;
        };
        self.take_at(at).is_some()
    }

    /// Remove the subscription at `at`, in the table's order, and hand its sink back for the
    /// caller to let go of where it chooses: `None` past the table's end. The subscriptions after
    /// it move down, so a walk by position (a replay of the session's declarations) keeps its
    /// order; the epoch moves as [`Self::unregister`]'s does.
    pub fn take_at(&mut self, at: usize) -> Option<C> {
        let removed = self.subscribers.take(at)?;
        self.epoch.wrote();
        #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
        if removed.allowed_origin.allows_local() {
            self.local_live
                .fetch_sub(1, core::sync::atomic::Ordering::Release);
        }
        Some(removed.sink)
    }

    /// The pattern and the sink of the subscription at `at`, in the table's order: the order the
    /// subscriptions were registered in, a removal closing its gap.
    pub fn row_at(&self, at: usize) -> Option<(&str, &C)> {
        self.subscribers
            .get(at)
            .map(|subscriber| (&*subscriber.pattern, &subscriber.sink))
    }

    /// [`Self::row_at`], the sink to write: what its registration could not say yet.
    pub fn row_at_mut(&mut self, at: usize) -> Option<(&str, &mut C)> {
        self.subscribers
            .get_mut(at)
            .map(|subscriber| (&*subscriber.pattern, &mut subscriber.sink))
    }

    /// The place, in the table's order, of the first subscription whose sink `found` picks.
    pub fn position_of(&self, found: impl Fn(&C) -> bool) -> Option<usize> {
        self.subscribers
            .iter()
            .position(|subscriber| found(&subscriber.sink))
    }

    /// Whether one more subscription would be refused for want of a row: the table holds as
    /// many as its limit admits, or its storage has no row left. Asked before anything is taken
    /// for a declaration, so a full table refuses it with nothing spent.
    pub fn is_full(&self) -> bool {
        !self
            .quota
            .admits_in::<P>(self.subscribers.len().saturating_add(1))
            || self.subscribers.free_slots() == 0
    }

    /// Number of currently-registered subscribers across all keyexpr
    /// literals.
    pub fn len(&self) -> usize {
        self.subscribers.len()
    }

    /// Whether the registry holds any subscriber.
    pub fn is_empty(&self) -> bool {
        self.subscribers.is_empty()
    }

    /// `SubscriberPeer::dispatch_record` over this table, from `peer`, the side of the registry
    /// the sending peer owns.
    #[cfg(all(feature = "storage-profile", wz_lent_records))]
    pub fn dispatch_record<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, SubscriberPeer<Q>>,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        answers: &dyn DeclareReplySink,
    ) where
        C: SampleSink,
    {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        let mut composed = crate::wireexpr_resolve::KeyexprBuf::new();
        peer.dispatch_record(keys, self, &mut (), record, answers, (&mut composed).into());
    }

    /// `SubscriberPeer::dispatch` over this table, from `peer`, the side of the registry the
    /// sending peer owns.
    #[cfg(feature = "alloc")]
    pub fn dispatch<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, SubscriberPeer<Q>>,
        message: &NetworkMessage,
        reliability: Reliability,
        answers: &dyn DeclareReplySink,
    ) where
        C: SampleSink,
    {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        let mut composed = crate::wireexpr_resolve::KeyexprBuf::new();
        peer.dispatch(
            keys,
            self,
            &mut (),
            message,
            reliability,
            answers,
            (&mut composed).into(),
        );
    }

    /// R311y530 — the answer to an inbound SUBSCRIBER `Interest`, written into `answers` as it
    /// is read, and the reason a zenoh-pico DECLARED publisher can reach this session at all.
    ///
    /// pico arms a write filter per `z_declare_publisher` and drops every put
    /// LOCALLY until it observes a matching `DeclSubscriber`
    /// (`net/filtering.c`). Two consequences shape this method:
    ///
    /// - **CURRENT** dumps the subscriptions this session already holds. An
    ///   AGGREGATE interest gets ONE reply carrying the INTEREST's keyexpr iff
    ///   any local subscription matches, because the peer associates an
    ///   aggregate interest's replies by `_z_keyexpr_equals`
    ///   (`session/interest.c:274-276`) — answering `demo/**` to an interest on
    ///   `demo/a` decodes fine and matches NOTHING. Non-aggregate gets one
    ///   reply per matching subscription, with the subscription's own keyexpr.
    /// - **FUTURE** keeps the interest so a subscription declared LATER is
    ///   told to that publisher (`SubscriberPeer::reconcile`).
    ///
    /// Both the AGGREGATE reply and the FUTURE half go through a row kept for the
    /// interest, which only a build with `interest-future` keeps. Without it the CURRENT dump
    /// is one reply per matching subscription whatever the AGGREGATE flag says, and nothing of
    /// the interest is kept, as zenoh-pico's multicast answer is.
    ///
    /// The terminating `Final` is written even with zero replies: a peer whose
    /// CURRENT interest is never terminated keeps the solicitation open, and
    /// "no matching subscriber" is a legitimate answer (its filter correctly
    /// stays ACTIVE and it does not put).
    ///
    /// Returns the number of declarations written (the `Final` is not counted).
    ///
    /// S9a — `peer` is the asking peer's side, whose interest rows are read and
    /// written; the subscription table this answers from is `self`'s, and one table serves
    /// every peer.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    pub fn respond_to_subscriber_interest_borrowed<Q: Storage>(
        &mut self,
        peer: crate::table_view::TableViewMut<'_, SubscriberPeer<Q>>,
        ask: SubInterestAsk<'_>,
        answers: &dyn DeclareReplySink,
    ) -> usize {
        let (peer, lent) = peer.into_lent();
        let keys = lent.keys();
        peer.interests.answer(keys, self, ask, answers)
    }

    /// Apply the locality filter + keyexpr pattern match against every
    /// registered subscriber and fire the callbacks that pass. Returns
    /// the count of callbacks that fired so loopback callers can
    /// verify delivery (the wire-path caller discards the count).
    ///
    /// R227 — the single source of truth for subscriber filtering.
    /// Both `dispatch_push` (wire path) and
    /// [`local_publish`](LocalSubscribers::local_publish) (self-publish loopback)
    /// converge here so the locality + pattern-match invariants are
    /// enforced exactly once. Mirrors zenoh-pico's
    /// `_z_trigger_subscriptions_impl`
    /// (`vendor/zenoh-pico/src/session/subscription.c`), which is the
    /// single trigger both wire-arrived
    /// (`_z_handle_network_message → _z_trigger_local_subscriptions`)
    /// and loopback
    /// (`_z_session_deliver_push_locally → _z_handle_network_message`)
    /// paths converge on.
    ///
    /// `is_remote` selects the locality predicate:
    /// `true`  → [`Locality::allows_remote`](crate::locality::Locality)
    /// `false` → [`Locality::allows_local`](crate::locality::Locality).
    /// Subscribers pinned to
    /// [`Locality::Any`](crate::locality::Locality) (the
    /// `register` default) pass either predicate
    /// and so fire on both origins.
    /// R311gb (Track 2) — no-heap fire entry: match `view`'s keyexpr
    /// against every subscription and deliver the borrowed
    /// [`SampleRef`] to each matching sink, applying the locality
    /// filter. Borrow-driven (no owned `Sample` materialization), so it
    /// is the MCU no-heap delivery path; the AP wire path
    /// (`dispatch_push`) funnels its owned
    /// `Sample` through the same matcher as its record
    /// (one matching SSOT). Returns the count of sinks fired.
    pub fn dispatch_borrowed(&mut self, view: &SampleRef<'_>, is_remote: bool) -> usize
    where
        C: SampleSink,
    {
        self.fire_to_subscribers(view, is_remote, None)
    }

    /// [`Self::dispatch_borrowed`] for a message from a peer whose declared class is `class`: what a
    /// closed image that declares its peers must call, since without a class a message from a peer is
    /// allowed nothing.
    pub fn dispatch_borrowed_from(&mut self, view: &SampleRef<'_>, class: Option<ClassId>) -> usize
    where
        C: SampleSink,
    {
        self.fire_to_subscribers(view, true, class)
    }

    fn fire_to_subscribers(
        &mut self,
        view: &SampleRef<'_>,
        is_remote: bool,
        class: Option<ClassId>,
    ) -> usize
    where
        C: SampleSink,
    {
        // The rows the message reaches are handed it in one fan-out, each told its turn.
        let mut turn = FanOut::begin();
        if is_remote {
            return self.deliver_from_peer(
                view.keyexpr,
                class,
                PeerDelivery::default(),
                |id, row| {
                    SampleDelivery::<C, _>::deliver(&mut (), id, row, view, turn);
                    turn = FanOut::later();
                },
            );
        }
        // The application's own message: no key gate, matched as it is.
        fire_into_memoized(
            &mut self.subscribers,
            &mut self.memo,
            self.epoch.get(),
            view.keyexpr,
            HeardFrom::Session,
            false,
            |id, row| {
                SampleDelivery::<C, _>::deliver(&mut (), id, row, view, turn);
                turn = FanOut::later();
            },
        )
    }

    /// Deliver a message on a numbered key of the closed key set to the subscribers its
    /// selection names, or `None` when this gate holds no table to select from (a gate set open
    /// after it numbered the key). A build without the `key-set-closed` feature has no number to
    /// read and always answers `None`, and the call is not compiled.
    #[inline]
    fn deliver_by_selection(
        &mut self,
        key: KeyId,
        text: &str,
        face: FaceLink,
        deliver: impl FnMut(SubscriptionId, RowAccess<'_, C>),
    ) -> Option<usize> {
        #[cfg(feature = "key-set-closed")]
        {
            let catalogue = self.key_gate.catalogue()?;
            Some(fire_by_selection(
                &mut self.subscribers,
                catalogue,
                key,
                text,
                face,
                deliver,
            ))
        }
        #[cfg(not(feature = "key-set-closed"))]
        {
            let _ = (key, text, face, deliver);
            None
        }
    }
}

impl<Q: Storage> SubscriberPeer<Q> {
    /// Project a wire-decoded `Push` into a [`Sample`] and route it
    /// to the subscriptions of `subs` ([`LocalSubscribers::deliver_from_peer`]).
    /// Every Push this side is handed arrived from its peer
    /// ([`Locality::allows_remote`](crate::locality::Locality)); the session's own publication
    /// reaches its subscribers by the local fire, never through a peer's side.
    ///
    /// One when no subscription took the Push (none matched, the key gate refused it, or the
    /// projection dropped it), else none.
    #[cfg(any(feature = "pubsub-put", feature = "pubsub-delete"))]
    #[cfg(feature = "alloc")]
    fn dispatch_push<L: LocalSubscribers, X: SampleDelivery<L::Sink, L::RowId>>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        cx: &mut X,
        push: &PushOwned,
        reliability: Reliability,
        sender: u64,
    ) -> usize {
        let Some(sample) = self.project_push(keys, &*subs, push, reliability, true, sender) else {
            return 1;
        };
        let sample = sample.record();
        // The rows this sample reaches are handed it in one fan-out, each told its turn.
        let mut turn = FanOut::begin();
        let reached = subs.deliver_from_peer(
            sample.keyexpr,
            self.class,
            PeerDelivery {
                face: self.face,
                ..PeerDelivery::default()
            },
            |id, row| {
                cx.deliver(id, row, &sample, turn);
                turn = FanOut::later();
            },
        );
        usize::from(reached == 0)
    }

    /// The projection of `push` into the [`Sample`] its subscribers are handed, by
    /// [`Self::dispatch_push`]'s rules: its key resolved against both id spaces, its body's
    /// fields, the outer QoS and the reliability; `None` for a Push nobody is handed (a key that
    /// does not resolve, a body this build does not deliver, the session's own sample echoed
    /// back from a peer). The sample is owned, so whoever hands it out holds nothing of this side.
    #[cfg(any(feature = "pubsub-put", feature = "pubsub-delete"))]
    #[cfg(feature = "alloc")]
    fn project_push<L: LocalSubscribers>(
        &mut self,
        keys: &Q::Keys,
        subs: &L,
        push: &PushOwned,
        reliability: Reliability,
        is_remote: bool,
        sender: u64,
    ) -> Option<Sample> {
        // R121d / R311gl CLEANUP-2 — resolve the Push's keyexpr against
        // the peer mapping table via the shared `resolve_wireexpr` SSOT
        // (the same resolver the four remote-declare registries + the
        // switchboard consume). Composition rule: id==0 → suffix
        // verbatim; id!=0 → table[id] + optional suffix. `None` means
        // either the empty (id=0, suffix=None) form or an id the peer
        // never declared — drop silently rather than fire on a partial
        // keyexpr (R125c2: the tagged-union arms are folded inside the
        // resolver; both carry the same id + Option<suffix> fields).
        // R311y739 — resolved against BOTH id spaces: an `M=0` alias names an id
        // WE declared and is answered out of the installed own space, never out
        // of the peer's (both sides number from 1, so the wrong space would very
        // likely FIND an entry and fire the wrong subscriber).
        let resolved: String = match resolve_wireexpr_in(
            &push.keyexpr.body,
            self.mapping_spaces_over(keys, subs.own_space())
                .from_sender(sender),
        ) {
            Some(r) => r,
            None => {
                // R3041 -- a Put that cannot be routed has still ARRIVED, and
                // the shared-memory slices it carries are owed their release
                // and their acknowledgement: upstream un-swaps a message in
                // `trigger_callback` BEFORE it hands the message to the
                // routing callback (`io/zenoh-transport/src/unicast/universal/rx.rs`
                // @ `map_zmsg_to_shmbuf`), so a message routing then refuses has
                // already been read and is dropped with its buffers released.
                // Returning here without that would leave the sender holding
                // every such buffer, confirmed, until the transport ends.
                #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
                self.settle_unrouted_shm(push);
                return None;
            }
        };

        // R222 / R225 — project the decoded Push into a Sample once
        // per dispatch_push. R222 handled the three load-bearing
        // fields (keyexpr / kind / payload); R225 extends the
        // projection to surface body-level timestamp + encoding
        // (already decoded inline by MsgPut / MsgDel), outer-level
        // QoS (Push.extensions, ext_id=0x01 ZInt), and body-level
        // attachment + source_info (MsgPut/MsgDel.extensions,
        // ext_id=0x03 ZBuf and ext_id=0x01 ZBuf respectively). The
        // canonical zenoh-pico subscriber path
        // (`_z_trigger_subscriptions_impl`) consumes a complete
        // `_z_sample_t`; this projection brings parity so wz
        // subscribers no longer need to dig into Push.extensions or
        // MsgPut.extensions to inspect Sample metadata.
        //
        // Encoding is Put-only on the wire: zenoh-pico's _Z_FLAG_Z_P_E
        // lives in `_z_msg_put_t` but not `_z_msg_del_t`, so the Del
        // arm fills None for encoding. The Sample's reliability is the
        // `reliability` argument: the channel of the Frame, or of the
        // Fragments of a rejoined message, that carried the Push (its
        // `R` flag), as upstream hands a subscriber the reliability of
        // the transport message its sample came in.
        //
        // PushVariant::Default { .. } is the catalog's fallback arm
        // for unknown body tags (RFC variant-default-uniformity).
        // We drop the dispatch silently — surfacing such a body
        // through a Sample callback with arbitrary `tag` would
        // semantically lie about the kind (it is neither a
        // confirmed Put nor a confirmed Del).
        // R311cc — pubsub-put / pubsub-delete arm cfg gates the wire
        // Put / Del body branches. cfg-off routes the corresponding
        // variant to the silent-drop `_ =>` fall-through, matching the
        // PushVariant::Default behavior (subscriber callback not fired).
        // pubsub-attachment / pubsub-timestamp / pubsub-source-info gate
        // the per-arm projection helpers — fields stay declared on Sample
        // for signature stability (R311g1); cfg-off populator returns None.
        // With pubsub-source-info off the subscriber never decodes the
        // source_info ext, so self-echo dedup (R231) cannot engage and the
        // dispatch falls back to the cautious-fire default — the same
        // behaviour as a wire sample that simply carries no source_info.
        let (kind, payload, body_timestamp, body_encoding, body_attachment, body_source_info) =
            match &push.body {
                #[cfg(feature = "pubsub-put")]
                PushOwnedVariant::CodecZenohMsgPut(put) => {
                    let body_exts: &[crate::wire::parts::ExtEntryOwned] =
                        crate::put_payload::chain(put);
                    #[cfg(feature = "pubsub-timestamp")]
                    let body_timestamp = put.timestamp.as_option().map(TimestampHint::from_codec);
                    #[cfg(not(feature = "pubsub-timestamp"))]
                    let body_timestamp: Option<TimestampHint> = None;
                    #[cfg(feature = "pubsub-attachment")]
                    let body_attachment =
                        decode_attachment_ext_shared(body_exts, ATTACHMENT_EXT_ID_PUSH);
                    #[cfg(not(feature = "pubsub-attachment"))]
                    let body_attachment: Option<crate::link::RxBytes> = {
                        let _ = body_exts;
                        None
                    };
                    #[cfg(feature = "pubsub-source-info")]
                    let body_source_info = extract_source_info(body_exts);
                    #[cfg(not(feature = "pubsub-source-info"))]
                    let body_source_info: Option<crate::sample::SourceInfo> = {
                        let _ = body_exts;
                        None
                    };
                    // pubsub-encoding gate: with the feature off the subscriber
                    // never projects the inline encoding field, so Sample.encoding
                    // stays None — mirroring a wire Put that simply carries no
                    // encoding. Symmetric to the send-side `gated_encoding_field`.
                    #[cfg(feature = "pubsub-encoding")]
                    let body_encoding = put.encoding.as_option().map(EncodingHint::from_codec);
                    #[cfg(not(feature = "pubsub-encoding"))]
                    let body_encoding: Option<EncodingHint> = None;
                    // transport-shm — the RX un-swap: if the body carries the 0x2
                    // ext_shm marker, the payload field is a DESCRIPTOR (not data);
                    // decode it + resolve the segment off /dev/shm via the
                    // AP-injected resolver. A stale / foreign descriptor, or no
                    // resolver installed, drops the Sample (the scoped lifecycle:
                    // the owner backs the segment until the round-trip completes).
                    // Absent the marker, the inline-bytes path is byte-identical.
                    //
                    // The marker in the chain is what makes the payload sliced
                    // (`put_payload`): the codec reads the slice list instead
                    // of a length and bytes, so "carries the marker" and "has
                    // slices" are one fact, and a slice of kind SHM_PTR is the
                    // descriptor this branch resolves.
                    #[cfg(feature = "transport-shm")]
                    let put_payload = if crate::put_payload::is_sliced(put) {
                        self.unswap_shm_payload(push, put)?
                    } else {
                        // The inline layout never fails: no slice, no descriptor.
                        crate::put_payload::collect_wire_payload(put, |_| None)
                            .unwrap_or_else(|_| crate::link::RxBytes::from(alloc::vec::Vec::new()))
                    };
                    // Without the shared-memory transport there is no resolver to
                    // ask, so a sliced Put can only be delivered when every slice
                    // is plain bytes; one that names a segment is dropped rather
                    // than delivered as the descriptor it carries.
                    #[cfg(not(feature = "transport-shm"))]
                    let put_payload = match crate::put_payload::collect_wire_payload(put, |_| None)
                    {
                        Ok(bytes) => bytes,
                        Err(_) => return None,
                    };
                    (
                        SampleKind::Put,
                        put_payload,
                        body_timestamp,
                        body_encoding,
                        body_attachment,
                        body_source_info,
                    )
                }
                #[cfg(feature = "pubsub-delete")]
                PushOwnedVariant::CodecZenohMsgDel(del) => {
                    let body_exts: &[crate::wire::parts::ExtEntryOwned] =
                        del.extensions.entries().unwrap_or(&[]);
                    #[cfg(feature = "pubsub-timestamp")]
                    let body_timestamp = del.timestamp.as_option().map(TimestampHint::from_codec);
                    #[cfg(not(feature = "pubsub-timestamp"))]
                    let body_timestamp: Option<TimestampHint> = None;
                    // R2370 — the DEL id (0x02) on a Del body, not the Put's
                    // 0x03. Emit and decode were BOTH the Put id, which is
                    // exactly why the round-trip test passed over a wrong wire
                    // byte: the two ids encode identically, so only a test that
                    // NAMES the id can tell them apart, and none did.
                    #[cfg(feature = "pubsub-attachment")]
                    let body_attachment = decode_attachment_ext_shared(
                        body_exts,
                        crate::attachment::ATTACHMENT_EXT_ID_DEL,
                    );
                    #[cfg(not(feature = "pubsub-attachment"))]
                    let body_attachment: Option<crate::link::RxBytes> = {
                        let _ = body_exts;
                        None
                    };
                    #[cfg(feature = "pubsub-source-info")]
                    let body_source_info = extract_source_info(body_exts);
                    #[cfg(not(feature = "pubsub-source-info"))]
                    let body_source_info: Option<crate::sample::SourceInfo> = {
                        let _ = body_exts;
                        None
                    };
                    (
                        SampleKind::Del,
                        crate::link::RxBytes::from(alloc::vec::Vec::new()),
                        body_timestamp,
                        None,
                        body_attachment,
                        body_source_info,
                    )
                }
                _ => return None,
            };
        let outer_exts: &[crate::wire::parts::ExtEntryOwned] =
            push.extensions.entries().unwrap_or(&[]);
        // R311em / R311y307 — the outer QoS extension is a single packed
        // byte (priority / congestion-control / express are bit views of
        // the same _z_qos_t._val), so the subscriber-side projection gates
        // on the one `pubsub-qos` compile unit that owns the ext. Off, the
        // build never decodes the QoS ext and Sample.qos stays None (field
        // declared for signature stability, R311g1).
        //
        // The projection is all-or-nothing BY DESIGN: a decoded byte is
        // recorded exactly as the peer sent it, never per-field masked. The
        // bits already arrived; rewriting one to a local default would make
        // wz report a QoS the peer never sent — a divergence from zenoh and
        // zenoh-pico that the all-features-on cross-impl proofs could never
        // observe. Absence (`None`) is honest; a fabricated value is not.
        // This is why the three sub-fields cannot be separately gated here.
        #[cfg(feature = "pubsub-qos")]
        let qos = extract_qos(outer_exts);
        #[cfg(not(feature = "pubsub-qos"))]
        let qos: Option<crate::sample::QosLevel> = {
            let _ = outer_exts;
            None
        };
        // R311di-4 — Sample lives in wz-session-core (non_exhaustive)
        // so wz-runtime-tokio composes via the constructor + with_*
        // chain. The build order mirrors the prior struct-literal
        // shape (kind-dispatched constructor + every applicable
        // optional setter); semantics are byte-identical.
        let mut sample = match kind {
            SampleKind::Put => Sample::new_put_shared(resolved, payload),
            SampleKind::Del => Sample::new_del(resolved),
        };
        if let Some(ts) = body_timestamp {
            sample = sample.with_timestamp(ts);
        }
        if let Some(enc) = body_encoding {
            sample = sample.with_encoding(enc);
        }
        if let Some(q) = qos {
            sample = sample.with_qos(q);
        }
        // The timestamp stack of an instrumented message: the nodes it crossed recorded on it.
        #[cfg(feature = "pubsub-ts-stack")]
        if let Some(stack) = crate::ts_stack::read_ts_stack(outer_exts.iter()) {
            sample = sample.with_ts_stack(stack);
        }
        if let Some(att) = body_attachment {
            sample = sample.with_attachment_shared(att);
        }
        if let Some(si) = body_source_info {
            sample = sample.with_source_info(si);
        }
        sample = sample.with_reliability(reliability);
        #[cfg(feature = "pubsub-ts-stack")]
        {
            sample = sample.with_routed(is_remote);
        }

        // R231 — self-echo dedup. When this dispatch is on the
        // wire-arrival path (is_remote=true) AND the decoded sample
        // carries a source_info naming this session's own zid, the sample is a
        // mesh / router echo of a publish we just issued; firing it
        // here would double-invoke any Locality::Any subscriber that
        // already fired on the loopback path. Suppress all callbacks
        // for this dispatch.
        //
        // Cautious defaults: dedup is skipped when own_zid is unset,
        // when source_info is absent, or when is_remote is
        // false (loopback is the authoritative source — no dedup
        // needed and applying it here would silently suppress
        // legitimate fires). The two are compared as zids: a longer
        // peer zid that shares own_zid's first bytes is another node, and
        // trailing zero bytes are no part of either.
        if is_remote {
            if let (Some(own), Some(info)) = (self.own_zid(), sample.source_info.as_ref()) {
                if crate::peer_target::names_node(own, info.zid()) {
                    return None;
                }
            }
        }

        Some(sample)
    }
}

impl<Q: Storage> SubscriberPeer<Q> {
    /// One record of the sending peer lent where its frame lies, taken by its kind alone, as
    /// zenoh-pico's dispatch switches on the record's tag once
    /// (`vendor/zenoh-pico/src/session/rx.c` @ `switch (msg->_tag) {`): a Push delivered to `subs`
    /// through `cx`, a key's Declare or an Interest taken as `Self::take_key_declare` and
    /// [`Self::take_interest_of_record`] take each, and a record of any other kind left to its own
    /// plane. Returns one when the record is a Push
    /// no subscription took (one that matched none, one the key gate refused, or one dropped
    /// before any match: a key that does not resolve, a body this build does not deliver, the
    /// session's own sample echoed back), else none; nothing else says that a peer's put reached
    /// no one. `out` is where a key of the record that has to be composed is.
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    #[cfg(all(feature = "storage-profile", wz_lent_records))]
    pub(crate) fn dispatch_record<L: LocalSubscribers, X: SampleDelivery<L::Sink, L::RowId>>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        cx: &mut X,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        answers: &dyn DeclareReplySink,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) -> usize {
        // A build that delivers no sample reads no context.
        let _ = &cx;
        match record.kind() {
            #[cfg(any(feature = "pubsub-put", feature = "pubsub-delete"))]
            crate::driver_loop::RecordKind::Push => {
                self.dispatch_in_place(keys, subs, cx, record, out)
            }
            // A publication's Request is handed to the subscribers as the Push of its body; its
            // Final is the queryables' side's. It counts as no Push left untaken, taken or not:
            // the count says what of the peer's Pushes reached no one, and zenoh-pico counts no
            // Request there either.
            #[cfg(all(
                feature = "codec-request",
                feature = "request-put-del",
                feature = "codec-push",
                any(feature = "pubsub-put", feature = "pubsub-delete")
            ))]
            crate::driver_loop::RecordKind::Request => {
                record.lend_publication(|push| self.dispatch_in_place(keys, subs, cx, push, out));
                0
            }
            crate::driver_loop::RecordKind::Declare => {
                #[cfg(feature = "codec-declare")]
                if let Some(declare) = record.lent_declare().filter(|declare| declare.of_key()) {
                    self.take_key_declare(keys, subs, declare, out);
                }
                0
            }
            crate::driver_loop::RecordKind::Interest => {
                self.take_interest_of_record(keys, subs, record, answers, out);
                0
            }
            _ => 0,
        }
    }

    /// A key's Declare of the sending peer lent where its frame lies (`LentDeclare::of_key`), as
    /// this registry takes it: its `DeclKexpr` / `UndeclKexpr` binds or unbinds the peer's keyexpr
    /// alias, the owned form's rule over the borrowed view
    /// (`SubscriberPeer::absorb_declare_view`), which the planes of the records after it resolve
    /// through. Any other declaration binds nothing. The session's own key space is lent for a key
    /// declared under an id alone, and `out` is where a key that has to be composed is. Whether the
    /// table refused the alias, which the session's log is told of.
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        wz_lent_records
    ))]
    #[inline(always)]
    pub(crate) fn take_key_declare<L: LocalSubscribers>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) -> bool {
        self.absorb_declare_view(
            keys,
            &declare.view().body,
            || subs.own_space(),
            declare.sender(),
            out,
        )
    }

    /// An Interest of the sending peer lent where its frame lies, as this registry takes it: a
    /// subscriber `Interest` answered from this session's own subscriptions, the owned form's rule
    /// over the borrowed view (`SubscriberPeer::respond_to_subscriber_interest_view`). A record of
    /// another kind is answered nothing.
    #[cfg(all(feature = "storage-profile", wz_lent_records))]
    pub(crate) fn take_interest_of_record<L: LocalSubscribers>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        answers: &dyn DeclareReplySink,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) {
        // A build that answers no Interest composes no key of one.
        let _ = &out;
        #[cfg(feature = "declare-subscriber")]
        if let Some(interest) = record.interest() {
            #[cfg(feature = "interest-answer")]
            self.respond_to_subscriber_interest_view(
                keys,
                subs,
                interest,
                record.sender(),
                answers,
                out,
            );
            #[cfg(not(feature = "interest-answer"))]
            Self::ignore_subscriber_interest(interest.interest_id);
        }
        // A build without its own subscribers answers none.
        let _ = (&self, keys, &subs, &record, answers);
    }

    /// Route a decoded `NetworkMessage` to matching subscriber
    /// callbacks. R98 routes Push; R121d also processes
    /// `Declare(DeclKexpr / UndeclKexpr)` to maintain the peer
    /// mapping table so a downstream mapping-id Push can be
    /// resolved against it. Other `Declare` sub-variants
    /// (DeclSubscriber, DeclQueryable, DeclToken, etc.) and other
    /// `NetworkMessage` variants are no-ops in this registry's
    /// scope — the AP MVP path only needs Push round-trip.
    ///
    /// `reliability` is the link-layer classification of the frame
    /// that carried this message; it is threaded into Push dispatch so
    /// the resulting `Sample.reliability` reflects the actual delivery
    /// guarantee (R226). Declare-arm dispatch ignores
    /// `reliability` because the peer-mapping absorb is reliability-
    /// agnostic (declarations always travel on the reliable channel).
    ///
    /// `subs` are the subscriptions delivered to; it returns one for a Push no subscription took,
    /// else none, as [`Self::dispatch_record`] does.
    #[cfg(feature = "alloc")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch<L: LocalSubscribers, X: SampleDelivery<L::Sink, L::RowId>>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        cx: &mut X,
        message: &NetworkMessage,
        _reliability: Reliability,
        answers: &dyn DeclareReplySink,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) -> usize {
        #[cfg(any(feature = "pubsub-put", feature = "pubsub-delete"))]
        let reliability = _reliability;
        // R227 — wire-arrived Push carries `is_remote = true` so
        // the locality filter selects `allows_remote()`. The
        // self-publish loopback path (see
        // [`local_publish`](LocalSubscribers::local_publish)) enters
        // `fire_to_subscribers`
        // directly with `is_remote = false`.
        //
        // R311h — the `NetworkMessage::Push` variant is elided when
        // `codec-push` is off. R311dx-pre — the dispatch arm here is
        // gated one level finer, on `any(pubsub-put, pubsub-delete)`:
        // projecting a Push into a Sample needs at least one body op
        // (Put/Del), so a `codec-push`-only build can parse a Push
        // frame but has no body op to interpret it. The arm is then
        // absent and the Push falls through to the control side, which
        // drops it, mirroring the `PushOwnedVariant::Default` silent-drop. The
        // loopback path ([`local_publish`](LocalSubscribers::local_publish)) stays
        // unguarded — it does not depend on the wire codec gate.
        #[cfg(any(feature = "pubsub-put", feature = "pubsub-delete"))]
        if let NetworkMessage::Push(push) = message {
            return self.dispatch_push(keys, subs, cx, push, reliability, 0);
        }
        // A publication's Request is handed to the subscribers as the Push of its body, and
        // counts as no Push left untaken, as `Self::dispatch_record` says.
        #[cfg(all(
            feature = "codec-request",
            feature = "request-put-del",
            feature = "codec-push",
            any(feature = "pubsub-put", feature = "pubsub-delete")
        ))]
        if let Some(push) = publication_of_message(message) {
            self.dispatch_push(keys, subs, cx, &push, reliability, 0);
            return 0;
        }
        self.take_control_record(keys, subs, message, answers, out);
        // `cx` is read by the Push's arm alone, which a build with no body op lacks.
        let _ = &cx;
        0
    }

    /// The subscribers' side of `message`, an owned record that is no Push, as [`Self::dispatch`]
    /// takes it: a `Declare`'s alias is bound or unbound, and a subscriber `Interest` is answered
    /// from this session's own subscriptions. A record of any other kind is another plane's. No
    /// sample is handed out, so no delivery context is read.
    #[cfg(feature = "alloc")]
    pub(crate) fn take_control_record<L: LocalSubscribers>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        message: &NetworkMessage,
        answers: &dyn DeclareReplySink,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) {
        // A build that reads no record with a key here composes none.
        let _ = &out;
        match message {
            #[cfg(feature = "codec-declare")]
            NetworkMessage::Declare(decl) => {
                self.absorb_declare(keys, &decl.body, subs.own_space().as_ref(), out)
            }
            // R311y530 — a remote publisher's SUBSCRIBER Interest. Answered
            // from this session's OWN subscriptions; see
            // [`Self::respond_to_subscriber_interest`].
            #[cfg(feature = "declare-subscriber")]
            NetworkMessage::Interest(interest) => {
                #[cfg(feature = "interest-answer")]
                self.respond_to_subscriber_interest(keys, subs, interest, answers, out);
                #[cfg(not(feature = "interest-answer"))]
                Self::ignore_subscriber_interest(interest.interest_id);
            }
            _ => {}
        }
        // `subs` is read by the arms that exist; with none compiled in it is not, and the
        // signature is the same in every subset.
        let _ = (keys, &subs, answers);
    }

    /// A peer's subscriber Interest, in a build that answers none (`interest-answer` off): no row
    /// is kept for it, nothing is answered and no `Final` is owed. This is zenoh-pico's answer on a
    /// unicast transport: the session hands every Interest that is not a `Final` to the interest
    /// plane (`vendor/zenoh-pico/src/session/rx.c` @ `case _Z_N_INTEREST: {`), which returns
    /// before reading it on a unicast one (`vendor/zenoh-pico/src/session/interest.c` @
    /// `// Nothing to do on unicast`). A node that takes sessions or joins a group answers.
    /// Called by the two record entries, `take_interest_of_record` (a build that lends its
    /// records) and `take_control_record` (`alloc`), so a build with neither has no caller.
    #[cfg(all(
        feature = "declare-subscriber",
        not(feature = "interest-answer"),
        any(all(feature = "storage-profile", wz_lent_records), feature = "alloc")
    ))]
    fn ignore_subscriber_interest(_interest_id: u64) {}

    /// R311y530 — `alloc` inbound-parse entry: consume an inbound
    /// `Interest`, resolve its keyexpr through the peer mapping table, and
    /// funnel into the no-heap
    /// [`SubscriberTable::respond_to_subscriber_interest_borrowed`].
    ///
    /// No-op unless the interest targets SUBSCRIBERS. A subscriber interest
    /// with no keyexpr is match-all; one naming an undeclared peer mapping id
    /// drops silently (the same policy every sibling registry applies to an
    /// unresolvable wireexpr — firing on a partial keyexpr is worse than not
    /// firing).
    ///
    /// S9a — the keyexpr is resolved into `out`
    /// ([`resolve_wireexpr_into_over`]), not a `String`, so on the fixed backing the
    /// whole absorb of an interest allocates nothing; one longer than
    /// `out` holds cannot be remembered and is answered with its
    /// terminating `Final` alone, as an over-long one always was.
    #[cfg(all(
        feature = "alloc",
        feature = "declare-subscriber",
        feature = "interest-answer"
    ))]
    fn respond_to_subscriber_interest<L: LocalSubscribers>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        interest: &InterestOwned,
        answers: &dyn DeclareReplySink,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) {
        let SubscriberPeer {
            naming, interests, ..
        } = self;
        let interest_id = interest.interest_id;
        let (current, future) = (interest.c(), interest.f());
        let Some(body) = crate::interest_build::interest_body(&interest.header_c_or_f) else {
            // No body and neither bit set is zenoh's interest FINAL: the peer
            // is CANCELLING `interest_id` (pico emits exactly this when a
            // declared publisher drops, `net/primitives.c`). Retire the row so
            // a recycled id cannot inherit a dead publisher's keyexpr.
            #[cfg(feature = "interest-future")]
            if !current && !future {
                interests.end(keys, interest_id);
            }
            return;
        };
        if !body.su() {
            // A queryable / token interest — the query and liveliness planes
            // answer those; this registry holds neither.
            return;
        }
        let pattern: Option<&str> = match body.keyexpr.as_option() {
            Some(w) => match resolve_wireexpr_into_over(
                &w.body,
                naming.spaces(keys).in_declarations(),
                subs.own_space().as_ref(),
                out,
            ) {
                Ok(Some(p)) => Some(p),
                Ok(None) => return,
                Err(crate::wireexpr_resolve::KeyexprPastBound) => {
                    let _ = answers.send_declare_final_reply(interest_id);
                    return;
                }
            },
            None => None,
        };
        let ask = SubInterestAsk {
            interest_id,
            pattern,
            aggregate: body.ag(),
            current,
            future,
        };
        interests.answer(keys, subs, ask, answers);
    }

    /// [`Self::respond_to_subscriber_interest`] for an `Interest` the in-place
    /// receive path lends: the same reading of the interest (a FINAL retires its
    /// row, only a subscriber interest is answered, a keyexpr past the buffer is
    /// answered with the terminating `Final` alone) over the interest as it is
    /// decoded where its frame lies, then the one answer both forms funnel
    /// into. The keyexpr is resolved by the rule both forms share
    /// ([`crate::wireexpr_resolve::resolve_wireexpr_viewed_over`]).
    #[cfg(all(
        feature = "storage-profile",
        wz_lent_records,
        feature = "declare-subscriber",
        feature = "interest-answer"
    ))]
    fn respond_to_subscriber_interest_view<L: LocalSubscribers>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        answers: &dyn DeclareReplySink,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) {
        let SubscriberPeer {
            naming, interests, ..
        } = self;
        let interest_id = interest.interest_id;
        let (current, future) = (interest.c(), interest.f());
        let Some(body) = crate::interest_build::interest_body(&interest.header_c_or_f) else {
            #[cfg(feature = "interest-future")]
            if !current && !future {
                interests.end(keys, interest_id);
            }
            return;
        };
        if !body.su() {
            return;
        }
        let pattern: Option<&str> = match body.keyexpr.as_option() {
            Some(w) => match crate::wireexpr_resolve::resolve_wireexpr_viewed_over(
                &w.body,
                naming.spaces(keys).in_declarations().from_sender(sender),
                subs.own_space().as_ref(),
                out,
            ) {
                Ok(Some(p)) => Some(p),
                Ok(None) => return,
                Err(crate::wireexpr_resolve::KeyexprPastBound) => {
                    let _ = answers.send_declare_final_reply(interest_id);
                    return;
                }
            },
            None => None,
        };
        let ask = SubInterestAsk {
            interest_id,
            pattern,
            aggregate: body.ag(),
            current,
            future,
        };
        interests.answer(keys, subs, ask, answers);
    }
}

/// What the key gate said of a message.
pub(crate) enum Admission {
    /// Dropped: the key is outside the closed key set.
    Refused,
    /// Of no number: an open table, a message of the application's own, or a key the library derives
    /// of an advanced entity's, admitted as that one is. Delivered by matching.
    Matched,
    /// A key of the closed key set, by number. Delivered by the selection of that key.
    Numbered(KeyId),
}

/// What `gate` says of a message a peer sent on `keyexpr`, the peer being the row `class` of the
/// image's allowance: the one rule every delivery of a peer's message to the session's subscribers
/// keeps, whichever table holds them, so that no table hands a subscriber what another drops. A
/// refusal is counted on `gate`.
#[inline]
pub(crate) fn admit_from_peer(
    gate: &mut KeyGate<'_>,
    keyexpr: &str,
    class: Option<ClassId>,
) -> Admission {
    peer_admission(gate, keyexpr, class).unwrap_or(Admission::Refused)
}

/// [`admit_from_peer`], with why a refused key was refused: what an answer that keeps the
/// refusal keeps, to count each later message on the key by.
#[inline]
pub(crate) fn peer_admission(
    gate: &mut KeyGate<'_>,
    keyexpr: &str,
    class: Option<ClassId>,
) -> Result<Admission, crate::key_gate::Refusal> {
    gate.admit_key_from(class, PeerOp::Publish, keyexpr)
        .map(|admitted| match admitted {
            Admitted::Key(key) => Admission::Numbered(key),
            Admitted::Unchecked | Admitted::DerivedOf(_) => Admission::Matched,
        })
}

/// Deliver a peer's message on a key of the closed key set to the subscribers its selection
/// names: for each row in registration order, whether the row's entity is in the selection, an
/// integer search, and no pattern is matched. Registration order is what every delivery
/// promises, which is why the rows are walked and the selection is asked, and not the other way.
///
/// A row that has no entity (made before the table was given, and not declared by it) is matched
/// by its pattern, as `scan_subscribers` matches it, so no subscription is left without messages.
#[cfg(feature = "key-set-closed")]
fn fire_by_selection<C, P: Storage>(
    subscribers: &mut BoundedVec<Subscriber<C, P>, { caps::MAX_SUBSCRIPTIONS }, P>,
    catalogue: &crate::key_catalogue::KeyCatalogue<'_>,
    key: KeyId,
    text: &str,
    face: FaceLink,
    mut deliver: impl FnMut(SubscriptionId, RowAccess<'_, C>),
) -> usize {
    let selection = catalogue.selection(key, EntityKind::Subscriber);
    let mut fired = 0usize;
    for subscriber in subscribers.iter_mut() {
        if !subscriber.allowed_origin.allows_remote() || !subscriber.links.hears(face) {
            continue;
        }
        let reached = match subscriber.entity.get() {
            Some(entity) => selection.contains(entity),
            None => keyexpr_intersects_text(&subscriber.pattern, text),
        };
        if reached {
            deliver(subscriber.id, RowAccess::Held(&mut subscriber.sink));
            fired = fired.saturating_add(1);
        }
    }
    fired
}

/// How many distinct keys a `MatchMemo` of policy `P` remembers at once, where its creator
/// states `stated` (`MATCH_MEMO_SLOTS`). A table that grows with the allocator holds the stated
/// count, its slots filling as keys arrive; a table of fixed size holds every slot in RAM from the
/// start and so holds its own count, `MATCH_MEMO_FIXED_SLOTS`, which the build sizes and which is
/// `0` unless the image asks for the memory. Zero leaves the memory out, and every message is
/// matched afresh.
const fn memo_slots<P: Storage>(stated: usize) -> usize {
    // A table whose rows are lent at open holds none: each slot is rows of its own (its key and
    // its hits), which only the arena that lends the table could give it.
    if P::LENT_AT_OPEN {
        0
    } else if P::ENFORCES_CAPACITY {
        caps::MATCH_MEMO_FIXED_SLOTS
    } else {
        stated
    }
}

/// One remembered key: which subscribers it matched, under which table state.
struct MemoSlot<P: Storage> {
    /// The table epoch the answer was worked out at.
    epoch: u64,
    /// The origin the answer was worked out for: wire-arrived and local-origin deliveries filter
    /// on different sides of a subscriber's `allowed_origin`, and a peer's message is heard only
    /// by the rows whose links admit the face it came in on.
    heard: HeardFrom,
    /// The key. Where the policy fixes capacity it holds `MATCH_MEMO_KEY_BYTES`, and a longer key
    /// is not remembered (it is matched each time it arrives).
    key: BoundedString<{ caps::MATCH_MEMO_KEY_BYTES }, P>,
    /// The positions in the subscriber table, ascending, of the subscribers that matched.
    hits: BoundedVec<u16, { caps::MAX_SUBSCRIPTIONS }, P>,
}

impl<P: Storage> MemoSlot<P> {
    /// Whether the slot's answer holds for a delivery at `epoch` from the origin `heard`.
    fn answers(&self, epoch: u64, heard: HeardFrom) -> bool {
        self.epoch == epoch && self.heard == heard
    }
}

// A slot keeps a position in 16 bits. A table of a build that enforces capacity holds at most
// `MAX_SUBSCRIPTIONS` rows, so where it has slots every position it can hold fits one, and no key
// it matches is left out of the cache for the position of a match (`fire_into_memoized`).
const _: () = assert!(
    !crate::bounded::ENFORCES_CAPACITY
        || caps::MATCH_MEMO_FIXED_SLOTS == 0
        || caps::MAX_SUBSCRIPTIONS <= u16::MAX as usize + 1,
    "MAX_SUBSCRIPTIONS is at most 65536 on a fixed-capacity build with MATCH_MEMO_FIXED_SLOTS: \
     the receive match cache keeps a subscriber's position in a u16"
);

/// A small direct-mapped memory of which subscribers a key matched, so that the key arriving
/// again (a stream's every message carries the same one) is delivered without splitting it and
/// every subscription's pattern on `/` and intersecting them, which was the larger part of what
/// delivering a sample cost once it was decoded.
///
/// Zenoh keeps the same answer in the resource a key resolves to (its `Resource::matches`),
/// invalidated by the routing tables' version; here the table's `epoch` is
/// that version, and it moves on every registration and every retirement, the only two
/// writers of the subscriber list. An entry carries the epoch it was made at and is read only
/// at that one, so a subscription added or retired between two messages is seen by the second.
///
/// Written once for both storage policies: the slots are a [`BoundedVec`], so a heap table fills
/// `MATCH_MEMO_SLOTS` of them and a fixed table holds `MATCH_MEMO_FIXED_SLOTS` inline, and a
/// fixed table with none holds nothing at all.
pub(crate) struct MatchMemo<P: Storage> {
    slots: BoundedVec<Option<MemoSlot<P>>, { caps::MATCH_MEMO_FIXED_SLOTS }, P>,
    /// The slot the last delivery was answered from or written to, counted from 1, and 0 when it
    /// was neither (a key too deep to match, or too long to keep): a count rather than an
    /// `Option`, so a memory of all zero bytes remembers no delivery. Only a delivery writes a
    /// slot, and it names that slot here, so the slot named still holds what the last delivery was
    /// answered with.
    last_at: usize,
}

// SAFETY: its slots are a sequence of a policy whose sequences are empty at all zero bytes
// (`ZeroSeqs`), and a memory of no last answer is a zero count.
unsafe impl<P: crate::bounded::ZeroSeqs> crate::bounded::ZeroEmpty for MatchMemo<P> {}

impl<P: Storage> MatchMemo<P> {
    /// A memory of `memo_slots::<P>(stated)` empty slots.
    pub(crate) fn new(stated: usize) -> Self {
        let mut memo = Self {
            slots: BoundedVec::default(),
            last_at: 0,
        };
        memo.make_slots(stated);
        memo
    }

    /// Give a memory of no slots its `memo_slots::<P>(stated)` empty ones, as [`Self::new`] makes
    /// it: what a memory of all zero bytes is made by where it lies.
    pub(crate) fn make_slots(&mut self, stated: usize) {
        // A policy whose tables hold no values keeps no slot, as `memo_slots` answers for it.
        let _ = P::when_grows(MakeSlots { memo: self, stated });
    }

    /// The slot the last delivery was answered from or written to.
    fn last_answer(&self) -> Option<usize> {
        self.last_at.checked_sub(1)
    }

    /// Remember that the slot `at` answered the delivery now.
    fn answered_by(&mut self, at: usize) {
        self.last_at = at.saturating_add(1);
    }

    /// How many slots the memory holds: the count it was made with. A fixed table's is the
    /// build's, decided when the build is compiled.
    pub(crate) fn slot_count(&self) -> usize {
        memo_slots::<P>(self.slots.len())
    }

    /// The slot `key` maps to: a hash of its bytes (FNV-1a, which is a handful of
    /// instructions per byte and has no setup), folded to the table's size.
    fn slot_of(&self, key: &str) -> usize {
        #[cfg(test)]
        MEMO_HASHES.with(|hashes| hashes.set(hashes.get() + 1));
        let mut hash: u32 = 0x811c_9dc5;
        for byte in key.as_bytes() {
            hash ^= u32::from(*byte);
            hash = hash.wrapping_mul(0x0100_0193);
        }
        // No slots has no remainder, and the first is answered: nothing reaches this function
        // then (see `fire_into_memoized`).
        ((hash ^ (hash >> 15)) as usize)
            .checked_rem(self.slot_count())
            .unwrap_or(0)
    }
}

/// A memory given its empty slots ([`MatchMemo::make_slots`]), run where its policy's tables hold
/// values ([`Storage::when_grows`]).
struct MakeSlots<'a, P: Storage> {
    memo: &'a mut MatchMemo<P>,
    stated: usize,
}

impl<P: Storage> crate::bounded::GrowsWith<P> for MakeSlots<'_, P> {
    type Out = ();

    fn run(self)
    where
        P: SeqsGrow,
    {
        for _ in self.memo.slots.len()..memo_slots::<P>(self.stated) {
            // A fixed table's capacity is its slot count; a heap with no room for a slot leaves a
            // smaller memory, which matches afresh the keys it cannot remember.
            if self.memo.slots.push(None).is_err() {
                break;
            }
        }
    }
}

/// A subscriber's row as the matcher reads it: its pattern, what [`KeyFacts`] read of the pattern
/// when it was registered, and the origins it hears.
pub(crate) struct RowRef<'a> {
    pub(crate) pattern: &'a str,
    pub(crate) facts: KeyFacts,
    pub(crate) origin: crate::locality::Locality,
    /// The faces a peer's message reaches the row through.
    pub(crate) links: RowLinks,
}

/// Where a message the subscribers are matched against comes from: the session itself, or a peer
/// through the face whose link [`FaceLink`] names, which a row hears only when its links admit it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeardFrom {
    /// The session's own publish.
    Session,
    /// A peer's message, through the face of this link.
    Peer(FaceLink),
}

impl HeardFrom {
    /// From a peer through `face` when `remote`, else from the session.
    pub const fn remote_through(remote: bool, face: FaceLink) -> Self {
        if remote {
            Self::Peer(face)
        } else {
            Self::Session
        }
    }
}

/// The rows of a table of the session's subscribers, by position, as the receive path reads them:
/// the matcher (`scan_subscribers`), the match cache (`fire_into_memoized`), whose slots keep
/// positions, and the session-local half of a matching verdict (`any_local_match`). The
/// subscriber table's list and the table set's slot map both implement it, so both deliver
/// through the same functions, each compiled for its own rows (`docs/c-abi-l3-tables.md`).
pub(crate) trait SubscriberRows: SubscriberRowsView {
    /// What a matched row is delivered through, with a context ([`SampleDelivery`]).
    type Sink;
    /// The id the table gives a row, which a delivery names it by.
    type RowId: Copy;

    /// Hand `f` each row with its position, its id and its sink, in the table's order: one pass
    /// over the rows, with no lookup of a position. A row read in place is handed shared.
    fn each_row_mut<F: FnMut(usize, RowRef<'_>, Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        f: F,
    );

    /// The id and the sink of the row at `position`, `None` where no row is: what a remembered
    /// match, which keeps positions, is delivered through.
    fn sink_at(&mut self, position: usize) -> Option<(Self::RowId, RowAccess<'_, Self::Sink>)>;
}

/// The rows of a table of the session's subscribers, to read: what the session-local half of a
/// matching verdict asks (`any_local_match`), which a reader that holds the table shared reaches
/// as one that holds it to deliver does ([`SubscriberRows`]).
pub(crate) trait SubscriberRowsView {
    /// Whether `f` holds for any row, asked in the table's order until it does.
    fn any_row<F: FnMut(RowRef<'_>) -> bool>(&self, f: F) -> bool;
}

impl<C, P: Storage> Subscriber<C, P> {
    /// The row as the matcher reads it.
    fn row_ref(&self) -> RowRef<'_> {
        RowRef {
            pattern: &self.pattern,
            facts: self.pattern_facts,
            origin: self.allowed_origin,
            links: self.links,
        }
    }
}

impl<C, P: Storage> SubscriberRowsView
    for BoundedVec<Subscriber<C, P>, { caps::MAX_SUBSCRIPTIONS }, P>
{
    fn any_row<F: FnMut(RowRef<'_>) -> bool>(&self, mut f: F) -> bool {
        self.iter().any(|subscriber| f(subscriber.row_ref()))
    }
}

impl<C, P: Storage> SubscriberRows
    for BoundedVec<Subscriber<C, P>, { caps::MAX_SUBSCRIPTIONS }, P>
{
    type Sink = C;
    type RowId = SubscriptionId;

    fn each_row_mut<F: FnMut(usize, RowRef<'_>, SubscriptionId, RowAccess<'_, C>)>(
        &mut self,
        mut f: F,
    ) {
        for (position, subscriber) in self.iter_mut().enumerate() {
            let row = RowRef {
                pattern: &subscriber.pattern,
                facts: subscriber.pattern_facts,
                origin: subscriber.allowed_origin,
                links: subscriber.links,
            };
            f(
                position,
                row,
                subscriber.id,
                RowAccess::Held(&mut subscriber.sink),
            );
        }
    }

    fn sink_at(&mut self, position: usize) -> Option<(SubscriptionId, RowAccess<'_, C>)> {
        self.get_mut(position)
            .map(|subscriber| (subscriber.id, RowAccess::Held(&mut subscriber.sink)))
    }
}

/// Whether a row of `rows` that hears what the session itself publishes intersects `key`: the
/// session-local half of a publisher's matching verdict. The key is read only once a row that
/// hears the session is found, so a publisher with no subscriber in its own process, which asks
/// this once per message, is answered without taking the key apart.
pub(crate) fn any_local_match<R: SubscriberRowsView>(rows: &R, key: &str) -> bool {
    let mut key = AskedKey::new(key);
    // On the fixed backing a keyexpr or a pattern deeper than the chunk bound matches nothing; the
    // facts say so and the matcher applies the bound.
    rows.any_row(|row| {
        row.origin.allows_local() && keyexpr_intersects_asked(row.pattern, row.facts, &mut key)
    })
}

/// Deliver a key to the subscribers it matches, over a table's rows alone so that a caller
/// holding other fields of the registry borrowed (the in-place delivery, whose keyexpr may be the
/// peer table's own literal) can fire with them still borrowed. A key remembered at this epoch
/// is delivered to the subscribers it matched without being matched again; any other key is
/// matched by `scan_subscribers`, and what it matched is remembered where a slot can hold it.
///
/// The subscribers fired and the order they fire in are the scan's: the matched positions
/// are kept ascending, which is the table's order.
///
/// The slot the delivery before this one was answered from is tried first, so a stream of one key
/// is answered without hashing the key: there the key is compared with the slot's, which a slot
/// holds only when the key hashes to it. `repeats_previous` is the caller's word that `key` is
/// the key of the delivery just before this one (the next record of a frame naming the same key);
/// then the key is not compared either. Anything else is looked up by its hash.
pub(crate) fn fire_into_memoized<R: SubscriberRows, P: Storage>(
    rows: &mut R,
    memo: &mut MatchMemo<P>,
    epoch: u64,
    key: &str,
    heard: HeardFrom,
    repeats_previous: bool,
    mut deliver: impl FnMut(R::RowId, RowAccess<'_, R::Sink>),
) -> usize {
    // No slots: the memory is out, and the message is matched by the scan alone.
    if memo.slot_count() == 0 {
        return scan_subscribers(rows, key, heard, deliver, |_| {}).unwrap_or(0);
    }
    let last = memo.last_answer().filter(|&at| {
        memo.slots
            .get(at)
            .and_then(Option::as_ref)
            .is_some_and(|slot| slot.answers(epoch, heard) && (repeats_previous || slot.key == key))
    });
    let at = last.unwrap_or_else(|| memo.slot_of(key));
    if let Some(Some(slot)) = memo.slots.get(at) {
        if last.is_some() || (slot.answers(epoch, heard) && slot.key == key) {
            // The field, as `answered_by` writes it: `slot` still borrows the slots.
            memo.last_at = at.saturating_add(1);
            for position in slot.hits.iter() {
                if let Some((id, sink)) = rows.sink_at(usize::from(*position)) {
                    deliver(id, sink);
                }
            }
            return slot.hits.len();
        }
    }
    memo.last_at = 0;
    // Not remembered at this epoch: match it with the scan, noting each hit where the policy's
    // tables hold values (one whose tables hold none has no slot, and returned above).
    let unremembered = match P::when_grows(Remember {
        rows,
        memo,
        at,
        epoch,
        key,
        heard,
        deliver,
    }) {
        Ok(fired) => return fired,
        Err(unremembered) => unremembered,
    };
    scan_subscribers(unremembered.rows, key, heard, unremembered.deliver, |_| {}).unwrap_or(0)
}

/// A key matched afresh by the scan, its hits noted and kept in the memory's slot `at`: the half
/// of [`fire_into_memoized`] that puts values in the memory, run where its policy's tables hold
/// values ([`Storage::when_grows`]).
struct Remember<'a, 'k, R, P: Storage, D> {
    rows: &'a mut R,
    memo: &'a mut MatchMemo<P>,
    at: usize,
    epoch: u64,
    key: &'k str,
    heard: HeardFrom,
    deliver: D,
}

impl<R, P, D> crate::bounded::GrowsWith<P> for Remember<'_, '_, R, P, D>
where
    R: SubscriberRows,
    P: Storage,
    D: FnMut(R::RowId, RowAccess<'_, R::Sink>),
{
    type Out = usize;

    fn run(self) -> usize
    where
        P: SeqsGrow,
    {
        let Self {
            rows,
            memo,
            at,
            epoch,
            key,
            heard,
            deliver,
        } = self;
        // A key that cannot be matched at all (deeper than the bound) delivers to nobody and is
        // not remembered.
        let mut hits: BoundedVec<u16, { caps::MAX_SUBSCRIPTIONS }, P> = BoundedVec::default();
        let mut every_hit_noted = true;
        let Some(fired) = scan_subscribers(rows, key, heard, deliver, |position| {
            // A slot keeps a position in 16 bits. A heap table can grow past that, and a position
            // cut to fit would name another subscriber, so a key that matched one there is
            // delivered by this scan and not remembered (a table of a fixed-capacity build never
            // holds one; see the assertion beside `MatchMemo`).
            match u16::try_from(position) {
                Ok(position) => {
                    // At most one position per subscriber, and the table holds `MAX_SUBSCRIPTIONS`.
                    let _ = hits.push(position);
                }
                Err(_) => every_hit_noted = false,
            }
        }) else {
            return 0;
        };
        if !every_hit_noted {
            return fired;
        }
        // A key longer than a fixed slot holds is delivered as matched and not remembered; the
        // slot it would have taken keeps what it had.
        let mut text: BoundedString<{ caps::MATCH_MEMO_KEY_BYTES }, P> = BoundedString::default();
        if text.push_str(key).is_err() {
            return fired;
        }
        // `slot_of` answers a slot of the table, which is not empty here.
        let Some(entry) = memo.slots.get_mut(at) else {
            return fired;
        };
        *entry = Some(MemoSlot {
            epoch,
            heard,
            key: text,
            hits,
        });
        memo.answered_by(at);
        fired
    }
}

/// Deliver a peer's message to the rows at `places`, the places a key's delivery plan names
/// ([`crate::session_tables::PlannedRows`]), over a table's rows alone: in the table's order,
/// with nothing matched and the key gate not asked.
pub(crate) fn fire_into_planned<R: SubscriberRows, const W: usize>(
    rows: &mut R,
    places: &crate::match_set::PlaceSet<W>,
    mut deliver: impl FnMut(R::RowId, RowAccess<'_, R::Sink>),
) -> usize {
    let mut fired = 0usize;
    for place in places.places() {
        // A plan names only rows that stand: it is compiled again at the first read after any row
        // was written or went.
        if let Some((id, sink)) = rows.sink_at(place) {
            deliver(id, sink);
            fired = fired.saturating_add(1);
        }
    }
    fired
}

/// Whether `keyexpr`, read as `facts`, is deeper than the matcher's bound on the fixed backing: a
/// message on it is delivered to nobody. The depth is counted only for a key the facts do not
/// already place within the bound.
pub(crate) fn past_matcher_depth(keyexpr: &str, facts: KeyFacts) -> bool {
    crate::bounded::ENFORCES_CAPACITY
        && !facts.is_key()
        && keyexpr.split('/').count() > MAX_KEYEXPR_CHUNKS
}

/// Whether a message on `key`, its facts read only where a row's answer needs them
/// ([`AskedKey`]), from `heard` reaches the subscriber `row`: its locality admits the origin,
/// its links admit the face a peer's message came in on, and its pattern intersects the key. The
/// rule of every walk of the subscribers ([`scan_subscribers`]); a plan of the key holds the
/// part the key decides and a pin reads the rest off each row it names ([`row_hears`]).
pub(crate) fn row_reaches_asked(
    row: &RowRef<'_>,
    key: &mut AskedKey<'_>,
    heard: HeardFrom,
) -> bool {
    // R2662 — the subscriber's pattern is the CANDIDATE; the matcher
    // applies the fixed backing's depth bound to it, the same defensive
    // over-depth skip every scan inherits from the one seam.
    row_hears(row.origin, row.links, heard) && keyexpr_intersects_asked(row.pattern, row.facts, key)
}

/// The part of [`row_reaches_asked`] a row decides alone, whatever the key: its locality admits the
/// origin, and its links admit the face a peer's message came in on. What a delivery plan, which
/// holds only what the key decides, asks of each row it names.
pub(crate) fn row_hears(
    origin: crate::locality::Locality,
    links: RowLinks,
    heard: HeardFrom,
) -> bool {
    match heard {
        HeardFrom::Peer(face) => origin.allows_remote() && links.hears(face),
        HeardFrom::Session => origin.allows_local(),
    }
}

/// The one matcher: every subscriber whose locality admits the origin and whose pattern
/// intersects `keyexpr` is handed to `deliver`, in the table's order, and its position in the
/// table to `hit`. Returns how many matched, or `None` for a key deeper than the matcher's bound,
/// which is delivered to nobody (a caller that remembers answers does not remember this one).
///
/// Every route to a subscriber reaches it: the borrowed delivery, the plain one and the
/// receive match cache's refill, so what a message reaches does not depend on which.
pub(crate) fn scan_subscribers<R: SubscriberRows>(
    rows: &mut R,
    keyexpr: &str,
    heard: HeardFrom,
    mut deliver: impl FnMut(R::RowId, RowAccess<'_, R::Sink>),
    mut hit: impl FnMut(usize),
) -> Option<usize> {
    #[cfg(test)]
    MATCH_SCANS.with(|scans| scans.set(scans.get() + 1));
    let mut fired: usize = 0;
    // R2662 (open-debt item 763) — THE ARRIVING KEYEXPR MAY ITSELF BE A
    // PATTERN, so each subscriber is INTERSECTED against it. A one-sided
    // match that compares a subscriber pattern against the arriving key as a
    // LITERAL lets a `demo/*` Put match the subscriber `demo/*` character-for-
    // character and miss `demo/a` — upstream's subscriber rule is
    // intersection, and a real zenoh-pico client does send such keys
    // (`wz_storage_wildcard_update_pico_interop` fires `demo/**` and the
    // storage plane applies it, so they ARRIVE and must be delivered).
    //
    // ⛔ FOR A CONCRETE ARRIVING KEY INTERSECTION IS THE ONE-SIDED MATCH —
    // the argument `query.rs` @ `fn matches` records for the QUERY plane.
    // So this widens delivery to the wildcard case and changes nothing about
    // the concrete one.
    //
    // The arriving key is read at most once for the whole table, and only when a row's answer
    // needs it; each pattern was read when it registered: a pattern and a key that hold no
    // wildcard are compared as text, and only a wildcard on either side walks them, which
    // zenoh-pico's matcher does too
    // (`vendor/zenoh-pico/src/session/keyexpr.c` @ `fast path for identical key expressions`).
    let mut key = AskedKey::new(keyexpr);
    rows.each_row_mut(|position, row, id, sink| {
        if row_reaches_asked(&row, &mut key, heard) {
            // R311gb-2b — deliver via the DIP seam (borrowed view,
            // no projection step). On MCU the sink is a closed `enum`
            // whose `deliver` injects; on AP a `BoxedSink` closure.
            deliver(id, sink);
            hit(position);
            fired = fired.saturating_add(1);
        }
    });
    // Over-depth arriving key on the fixed backing: delivered to nobody and
    // answered `None`, so a caller that remembers answers does not remember
    // it. The matcher refuses it for every subscriber, so it is asked only of a
    // key that reached none, after the walk; the depth is counted only for a key
    // the facts do not already place within the bound.
    if fired == 0 && past_matcher_depth(keyexpr, key.facts()) {
        return None;
    }
    Some(fired)
}

/// The sample a Put or a Del the wire carried inline is, with everything the message says
/// of it beside its payload: the timestamp and the encoding of the body, its attachment and
/// source, the QoS of the push, and the timestamp stack the nodes it crossed recorded on it.
///
/// What `SubscriberTable::dispatch_push` projects, for a reader that holds no table of
/// subscribers and resolves no key: the key is the one the reader names, and the payload is
/// copied out of the message. A Put whose payload names a segment of shared memory is `None`,
/// since there is no reader to resolve it. `routed` says whether the message came from a face.
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
pub fn sample_of_inline_push(
    push: &PushOwned,
    keyexpr: &str,
    reliability: Reliability,
    routed: bool,
) -> Option<Sample> {
    sample_of_push(push, keyexpr, reliability, routed, &mut |put| {
        Some(crate::link::RxBytes::from(
            crate::put_payload::inline_bytes(put)?.to_vec(),
        ))
    })
}

/// [`sample_of_inline_push`] for a reader that knows how to read the payload of a Put: a Put
/// whose payload names a segment of shared memory is the sample `payload_of` makes of it, and
/// `None` when it makes none.
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
pub fn sample_of_push(
    push: &PushOwned,
    keyexpr: &str,
    reliability: Reliability,
    routed: bool,
    payload_of: &mut dyn FnMut(
        &wz_codecs::msg_put::MsgPutOwned<crate::wire::WireStorage>,
    ) -> Option<crate::link::RxBytes>,
) -> Option<Sample> {
    // Only a Put has a payload to read; a build with the delete alone never calls it.
    #[cfg(not(feature = "pubsub-put"))]
    let _ = payload_of;
    let (mut sample, timestamp, encoding, attachment, source_info) = match &push.body {
        #[cfg(feature = "pubsub-put")]
        PushOwnedVariant::CodecZenohMsgPut(put) => {
            let exts: &[crate::wire::parts::ExtEntryOwned] = crate::put_payload::chain(put);
            let payload = payload_of(put)?;
            #[cfg(feature = "pubsub-timestamp")]
            let timestamp = put.timestamp.as_option().map(TimestampHint::from_codec);
            #[cfg(not(feature = "pubsub-timestamp"))]
            let timestamp: Option<TimestampHint> = None;
            #[cfg(feature = "pubsub-encoding")]
            let encoding = put.encoding.as_option().map(EncodingHint::from_codec);
            #[cfg(not(feature = "pubsub-encoding"))]
            let encoding: Option<EncodingHint> = None;
            #[cfg(feature = "pubsub-attachment")]
            let attachment = decode_attachment_ext_shared(exts, ATTACHMENT_EXT_ID_PUSH);
            #[cfg(not(feature = "pubsub-attachment"))]
            let attachment: Option<crate::link::RxBytes> = None;
            #[cfg(feature = "pubsub-source-info")]
            let source_info = extract_source_info(exts);
            #[cfg(not(feature = "pubsub-source-info"))]
            let source_info: Option<crate::sample::SourceInfo> = None;
            #[cfg(not(any(feature = "pubsub-attachment", feature = "pubsub-source-info")))]
            let _ = exts;
            (
                Sample::new_put_shared(keyexpr, payload),
                timestamp,
                encoding,
                attachment,
                source_info,
            )
        }
        #[cfg(feature = "pubsub-delete")]
        PushOwnedVariant::CodecZenohMsgDel(del) => {
            let exts: &[crate::wire::parts::ExtEntryOwned] =
                del.extensions.entries().unwrap_or(&[]);
            #[cfg(feature = "pubsub-timestamp")]
            let timestamp = del.timestamp.as_option().map(TimestampHint::from_codec);
            #[cfg(not(feature = "pubsub-timestamp"))]
            let timestamp: Option<TimestampHint> = None;
            #[cfg(feature = "pubsub-attachment")]
            let attachment =
                decode_attachment_ext_shared(exts, crate::attachment::ATTACHMENT_EXT_ID_DEL);
            #[cfg(not(feature = "pubsub-attachment"))]
            let attachment: Option<crate::link::RxBytes> = None;
            #[cfg(feature = "pubsub-source-info")]
            let source_info = extract_source_info(exts);
            #[cfg(not(feature = "pubsub-source-info"))]
            let source_info: Option<crate::sample::SourceInfo> = None;
            #[cfg(not(any(feature = "pubsub-attachment", feature = "pubsub-source-info")))]
            let _ = exts;
            (
                Sample::new_del(keyexpr),
                timestamp,
                None,
                attachment,
                source_info,
            )
        }
        _ => return None,
    };
    let outer: &[crate::wire::parts::ExtEntryOwned] = push.extensions.entries().unwrap_or(&[]);
    if let Some(timestamp) = timestamp {
        sample = sample.with_timestamp(timestamp);
    }
    if let Some(encoding) = encoding {
        sample = sample.with_encoding(encoding);
    }
    #[cfg(feature = "pubsub-qos")]
    if let Some(qos) = extract_qos(outer) {
        sample = sample.with_qos(qos);
    }
    #[cfg(feature = "pubsub-ts-stack")]
    if let Some(stack) = crate::ts_stack::read_ts_stack(outer.iter()) {
        sample = sample.with_ts_stack(stack);
    }
    #[cfg(not(any(feature = "pubsub-qos", feature = "pubsub-ts-stack")))]
    let _ = outer;
    if let Some(attachment) = attachment {
        sample = sample.with_attachment_shared(attachment);
    }
    if let Some(source_info) = source_info {
        sample = sample.with_source_info(source_info);
    }
    sample = sample.with_reliability(reliability);
    #[cfg(feature = "pubsub-ts-stack")]
    {
        sample = sample.with_routed(routed);
    }
    #[cfg(not(feature = "pubsub-ts-stack"))]
    let _ = routed;
    Some(sample)
}

/// The owned Push of the publication `message` carries, when it is a Request whose body is a Put
/// or a Del (`crate::network_message::request_publication`).
#[cfg(all(
    feature = "alloc",
    feature = "codec-request",
    feature = "request-put-del",
    feature = "codec-push",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
fn publication_of_message(message: &NetworkMessage) -> Option<crate::wire::PushOwned> {
    match message {
        NetworkMessage::Request(request) => {
            crate::network_message::request_publication::publication_of(request)
        }
        _ => None,
    }
}

// How many times `scan_subscribers` ran on this thread: a message answered from the receive
// match cache is not scanned, one that is not answered from it is. A test reads the difference.
#[cfg(test)]
std::thread_local! {
    pub(crate) static MATCH_SCANS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

// How many times the receive match cache hashed a key on this thread (`MatchMemo::slot_of`): a
// key answered from the slot the delivery before was answered from is not hashed.
#[cfg(test)]
std::thread_local! {
    pub(crate) static MEMO_HASHES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

impl<C, P: Storage, I: EntityIdSource> SubscriberTable<C, P, I> {
    /// R311y788 — the SESSION-LOCAL half of a publisher's matching
    /// status: `true` iff at least one subscriber registered on THIS
    /// session would receive a local publish on `publish_keyexpr`.
    ///
    /// Two filters, both of them the ones
    /// [`local_publish`](LocalSubscribers::local_publish) already applies, so a
    /// `true` here means a real delivery rather than a mere table entry:
    /// the subscriber's own `allowed_origin` must permit a local origin
    /// (a `Locality::Remote` subscriber is not a matching target for its
    /// own session's publisher), and the two keyexprs must INTERSECT as
    /// patterns — both sides may be wildcards, which is why this is
    /// [`keyexpr_intersects`] and not the one-sided
    /// [`keyexpr_matches`], which reads its target as a literal key.
    ///
    /// This is zenoh-pico's local-target count rather than zenoh's:
    /// pico gates on the subscriber's `_allowed_origin` before counting
    /// (`vendor/zenoh-pico/src/net/filtering.c:386-397`), while zenoh
    /// reads only the keyexpr (`zenoh/src/api/session.rs:1876-1897`) and
    /// so can report a match no local publish would reach. `P=` for the
    /// matching atom is pico, and the stricter answer is also the one
    /// that agrees with this registry's own delivery rule.
    ///
    /// The PUBLISHER-side locality gate is the caller's, exactly as it
    /// is for [`local_publish`](LocalSubscribers::local_publish) — pico's
    /// `ctx->allow_local` (`filtering.c:66`, `:127`).
    #[cfg(feature = "storage-profile")]
    pub fn has_local_matching(&self, publish_keyexpr: &str) -> bool {
        any_local_match(&self.subscribers, publish_keyexpr)
    }
}

/// The peer's side of the registry: the operations that read and write only what
/// ONE peer owns, which is all of them that do not also need the subscription
/// table.
impl<P: Storage> Default for SubscriberPeer<P> {
    fn default() -> Self {
        Self {
            #[cfg(feature = "storage-profile")]
            naming: PeerNaming {
                aliases: PeerAliases::<P>::default(),
                alias_quota: crate::limits::MaxPeerKeyexprAliasesHeld::build_default(),
                #[cfg(feature = "carries-multicast-declarations")]
                members_aliases: 0,
                key_quota: crate::limits::MaxKeyexprBytesHeld::build_default(),
                #[cfg(feature = "alloc")]
                own_mapping_space: <P::OwnHandle as crate::session_tables::Presence>::empty(),
                #[cfg(feature = "shared-key-ids")]
                shared_key_ids: <P::OwnHandle as crate::session_tables::Presence>::empty(),
                #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
                key_table: crate::driver_loop::KeyTableReading::UNAGREED,
                own_zid: OwnZid::NONE,
                #[cfg(any(feature = "pubsub-put", feature = "pubsub-delete"))]
                names: 0,
            },
            #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
            interests: InterestSide::default(),
            #[cfg(feature = "transport-shm")]
            shm: crate::extshm::ShmReceiveState::new(),
            #[cfg(all(
                feature = "storage-profile",
                any(feature = "pubsub-put", feature = "pubsub-delete")
            ))]
            in_place_fallbacks: InPlaceFallbacks::NONE,
            class: None,
            face: FaceLink::UNNAMED,
            _policy: core::marker::PhantomData,
        }
    }
}

// A face of a session's tables is handed that session's own space and keeps no handle on it, so a
// face's end links no drop of one.
#[cfg(all(feature = "alloc", feature = "storage-profile", not(test)))]
const _: () = assert!(!core::mem::needs_drop::<
    <<crate::bounded::Lent as Storage>::OwnHandle as crate::session_tables::Presence>::Table<
        SharedOwnMappingSpace,
    >,
>());

// Nor a hold of the key ids every node shares: a face is given back with no drop, so a hold it kept
// would never be let go of.
#[cfg(all(feature = "shared-key-ids", feature = "storage-profile", not(test)))]
const _: () = assert!(!core::mem::needs_drop::<
    <<crate::bounded::Lent as Storage>::OwnHandle as crate::session_tables::Presence>::Table<
        crate::bounded::ZeroOption<crate::shared_key_ids::KeyIds>,
    >,
>());

impl SubscriberPeer<crate::bounded::Static> {
    /// An empty side of the static policy, for a session that has heard nothing yet.
    /// `const`, so a session slot that holds one can be a `static`.
    pub const fn new_static() -> Self {
        Self {
            #[cfg(feature = "storage-profile")]
            naming: PeerNaming {
                aliases: crate::bounded::Static::ids(),
                alias_quota: crate::limits::MaxPeerKeyexprAliasesHeld::build_default(),
                #[cfg(feature = "carries-multicast-declarations")]
                members_aliases: 0,
                key_quota: crate::limits::MaxKeyexprBytesHeld::build_default(),
                #[cfg(feature = "alloc")]
                own_mapping_space: crate::bounded::ZeroOption::NONE,
                #[cfg(feature = "shared-key-ids")]
                shared_key_ids: crate::bounded::ZeroOption::NONE,
                #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
                key_table: crate::driver_loop::KeyTableReading::UNAGREED,
                own_zid: OwnZid::NONE,
                #[cfg(any(feature = "pubsub-put", feature = "pubsub-delete"))]
                names: 0,
            },
            #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
            interests: InterestSide::new_static(),
            #[cfg(feature = "transport-shm")]
            shm: crate::extshm::ShmReceiveState::new(),
            #[cfg(all(
                feature = "storage-profile",
                any(feature = "pubsub-put", feature = "pubsub-delete")
            ))]
            in_place_fallbacks: InPlaceFallbacks::NONE,
            class: None,
            face: FaceLink::UNNAMED,
            _policy: core::marker::PhantomData,
        }
    }
}

// SAFETY: of a policy whose peer's tables are empty at zero bytes (`ZeroTables`), at all zero bytes:
// the aliases are its ids table and the interests its pooled sequence (`ZeroEmpty`), each key arena handle its key handle of none; the bounds are `Limited` (`ZeroEmpty`), bounds of nothing until the session
// states them; the own id space and the shared key ids are `ZeroOption`s of none, the own zid is
// one of no bytes (`OwnZid::NONE`), the class is `None` (`ClassId` is a transparent `NonZeroU16`),
// the face's link is unnamed (`FaceLink`'s zero byte), and it is told of nothing unasked (`Unasked::None`);
// the shared-memory state is `ZeroEmpty`; every count and epoch is zero. Nothing drops a
// value, every sequence holding none.
unsafe impl<P: crate::bounded::ZeroTables> crate::bounded::ZeroEmpty for SubscriberPeer<P> {}

impl SubscriberPeer<Profile> {
    /// An empty side of this build's storage profile, for a session that has heard
    /// nothing yet. `const` where the profile is the static policy, so a session slot
    /// that holds one can be a `static`.
    #[cfg(any(not(feature = "alloc"), feature = "bounded-heapless"))]
    pub const fn new() -> Self {
        Self::new_static()
    }

    /// An empty side of this build's storage profile, for a session that has heard
    /// nothing yet.
    #[cfg(all(feature = "alloc", not(feature = "bounded-heapless")))]
    pub fn new() -> Self {
        Self::default()
    }
}

impl<P: Storage> crate::table_view::KeyedTable for SubscriberPeer<P> {
    type Keys = P::Keys;
}

/// What its set lends of the peer's aliases and interests, to read: each operation lent the
/// set's key handle.
impl<'v, P: Storage> crate::table_view::TableView<'v, SubscriberPeer<P>> {
    /// Whether the peer, told a subscriber only as its Interests ask, was told subscriber `id` on
    /// `key` itself: a plain FUTURE Interest of its asks for it, and came before it or was answered
    /// for the ones held. What it holds of the others is [`Self::each_aggregate_told`]'s.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    pub fn tells_itself(self, id: crate::wire_id::EntityId, key: &str) -> bool {
        let (table, keys) = self.parts();
        table.tells_itself(keys, id, key)
    }

    /// Hand `each` the id and the key of every declaration the peer holds in answer to an
    /// AGGREGATE Interest of its.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    pub fn each_aggregate_told(self, each: &mut dyn FnMut(u32, &str)) {
        let (table, keys) = self.parts();
        table.each_aggregate_told(keys, each);
    }

    /// Hand `each` the id, the key and the completeness of every declaration of aggregated queryables
    /// the peer holds.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    pub fn each_queryables_told(self, each: &mut dyn FnMut(u32, &str, bool)) {
        let (table, keys) = self.parts();
        table.each_queryables_told(keys, each);
    }

    /// R311y739 — BOTH id spaces, for this registry and for every consumer the
    /// observer fans the table into.
    ///
    /// R311y750 (carry N38) — this is the ONLY way out of this registry to
    /// either id space. There used to be a second, weaker one beside it
    /// (`peer_keyexpr_table`, which lent the bare peer map), and handing a
    /// consumer that map hands it a resolver silently refusing every `M=0`
    /// alias — the defect R311y739 exists to remove. It survived that round on
    /// a justification that was not merely unused but IMPOSSIBLE: it was kept
    /// "for the caller that binds INTO the peer's space", and it lends a `&`,
    /// so no caller could ever have bound through it. `absorb_declare` reaches
    /// the field, as it always did. A consumer that must READ the raw peer half
    /// now goes through [`MappingSpaces::peer`], which cannot be reached
    /// without first holding the pair.
    #[cfg(feature = "storage-profile")]
    pub fn mapping_spaces(self) -> MappingSpaces<'v, P> {
        let (table, keys) = self.parts();
        table.mapping_spaces(keys)
    }

    /// [`Self::mapping_spaces`] with `own`, when given, as our own space where none is installed
    /// here: the session's table set of the subscriptions the peer's messages are delivered to
    /// ([`LocalSubscribers::own_space`]). A space a host installs is read first.
    #[cfg(feature = "storage-profile")]
    pub fn mapping_spaces_over<O: Storage>(
        self,
        own: Option<crate::wireexpr_resolve::OwnSpace<'v, O>>,
    ) -> MappingSpaces<'v, P, O> {
        let (table, keys) = self.parts();
        table.mapping_spaces_over(keys, own)
    }

    /// The pair a Declare of the peer names its key over: its aliases, beside the rows of our own
    /// space in `subs` for a key named by one of them alone, and the dictionary the session holds
    /// for an id of either space.
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        wz_lent_records
    ))]
    #[inline(always)]
    pub fn mapping_spaces_of<L: LocalSubscribers>(
        self,
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        subs: &'v L,
    ) -> MappingSpaces<'v, P, L::OwnPolicy> {
        let (table, keys) = self.parts();
        table.mapping_spaces_of(keys, declare, subs)
    }

    /// R237 — single-id resolver mirroring R234
    /// `SessionLinkActions::resolve_outbound_mapping` (wz-runtime-tokio).
    /// Returns the literal keyexpr the peer declared for `id`, or
    /// `None` if no `DeclKexpr` for `id` has arrived (or an
    /// `UndeclKexpr` retracted it).
    ///
    /// The cross-registry zero-clone path is [`Self::mapping_spaces`] (R311y739
    /// widened it to the PAIR, and R311y750 made it the only door); this
    /// single-id form is the ergonomic application-facing surface for
    /// callers that only need one resolution per call site and
    /// prefer an owned `String` over keeping the registry borrow
    /// live. It reads the PEER half by name and by contract — an inbound
    /// `M=0` alias is not its question and is not silently answered here.
    /// Mirrors zenoh-pico's `_z_get_resource_by_id_inner` lookup on
    /// the inbound side (`vendor/zenoh-pico/src/session/resource.c`
    /// @ `_z_resource_t *_z_get_resource_by_id_inner(`).
    ///
    /// The returned `String` is a clone of the table entry so the
    /// caller can drop the registry borrow before further use — the
    /// alternative (returning `&str`) would tie the registry lock
    /// (or the registry borrow lifetime) to every downstream
    /// operation, which is the same trade-off the outbound mirror
    /// makes intentionally.
    #[cfg(feature = "alloc")]
    pub fn resolve_inbound_mapping(self, id: crate::wire_id::ExprId) -> Option<String> {
        let (table, keys) = self.parts();
        table.resolve_inbound_mapping(keys, id)
    }

    /// How many keyexpr aliases the peer has declared and not retracted.
    #[cfg(feature = "storage-profile")]
    pub fn alias_count(self) -> usize {
        let (table, keys) = self.parts();
        table.alias_count(keys)
    }

    /// How many `DeclKexpr` for a NEW id this side refused because its alias
    /// table was full ([`caps::MAX_PEER_KEYEXPR_ALIASES`]) or held the quota its
    /// creator stated (`limit_aliases_to`). Zero on the growable backing
    /// while no quota is stated, as its room refuses nothing.
    #[cfg(feature = "storage-profile")]
    pub fn alias_refusals(self) -> u32 {
        let (table, keys) = self.parts();
        table.alias_refusals(keys)
    }

    /// How many interests this peer has registered and not cancelled.
    #[cfg(feature = "interest-future")]
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    pub fn interest_count(self) -> usize {
        let (table, keys) = self.parts();
        table.interest_count(keys)
    }

    /// The keys of the subscriber interests this peer asked that the side keeps a row of, one per
    /// interest, in no stated order, until the interest's `Final`. One asked with no key is kept
    /// under `**` and not listed, as upstream lists only an Interest that holds a resource
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `i.res.as_ref()`). A linked peer's is kept
    /// only where it asks the FUTURE subscribers
    /// (`SubscriberPeer::take_link_interest`), which makes these keys what upstream's admin space
    /// lists as the peer's publishers (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
    /// `fn sourced_publishers`); a registry's answer keeps a CURRENT-only one's row too, for the
    /// id its aggregate is declared by.
    #[cfg(feature = "interest-future")]
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    pub fn interest_keys(self) -> impl Iterator<Item = &'v str> + 'v {
        let (table, keys) = self.parts();
        table
            .interests
            .rows_ref(keys)
            .into_rows()
            .filter(|row| row.keyed && row.keeps_future() && row.asks.has(RowAsks::SUBSCRIBERS))
            .map(|row| &*row.keyexpr)
    }
}

/// What its set lends of the peer's aliases and interests, to write: each operation lent the
/// set's key handle.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, SubscriberPeer<P>> {
    /// Forget this peer's interests, because its
    /// session ended; see `forget_peer`. Named for the interest plane's
    /// own callers.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    pub fn forget_interests(&mut self) {
        let (table, keys) = self.parts();
        table.forget_interests(keys)
    }

    /// A linked peer's Interest `interest`, sent as `sender`, read for an answer its caller
    /// writes from its own tables where the Interest is read, with nothing staged: its end retires
    /// the row this side keeps of it, but for what stands for the declarations its peer holds
    /// (`InterestSide::end`); a FUTURE one that asks for subscribers is kept where `keeps`
    /// says its peer is told a subscriber only as the Interests it keeps ask (counted as not kept
    /// where no row holds it); a CURRENT one is handed to `answer` with `subs`, its key
    /// resolved through this peer's names and the session's own, and the id its kept row took. An
    /// Interest whose key names a declaration the peer never made is answered with nothing, as
    /// every sibling plane drops one. `answer` says whether it told the peer the declaration of
    /// the aggregated subscribers by the kept row's id, which the row then holds as told, so the
    /// last subscriber it stood for retracts it (`settle_aggregates`). `out` is where the
    /// Interest's key is composed where it has to be, the session's one room of its own
    /// (`SlotObserverOf::room`).
    #[cfg(all(
        feature = "storage-profile",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    pub fn take_link_interest<L: LocalSubscribers + ?Sized>(
        &mut self,
        subs: &mut L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        keeps: bool,
        answer: OnLinkInterest<'_, L>,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) {
        let (table, keys) = self.parts();
        table.take_link_interest(keys, subs, interest, sender, keeps, answer, out)
    }

    /// [`Self::take_link_interest`] while the answer to an earlier Interest of the peer is under
    /// way: its end and its FUTURE half are taken as there, and its CURRENT half is kept owed from
    /// `made_from` on, the entity id from which a declaration is made after it was read, for
    /// [`Self::answer_owed_link_interest`] to hand once that answer is written. Nothing is
    /// answered. One asked again under the id of one owed takes its place.
    #[cfg(wz_owes_interest)]
    pub fn owe_link_interest<L: LocalSubscribers + ?Sized>(
        &mut self,
        subs: &mut L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        keeps: bool,
        made_from: Option<crate::wire_id::EntityId>,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) {
        let (table, keys) = self.parts();
        table.read_link_interest(
            keys,
            subs,
            interest,
            sender,
            keeps,
            LinkAnswer::Owed(made_from),
            out,
        );
    }

    /// A linked peer's Interest `interest`, sent as `sender`, read by a session that answers an
    /// id once while its answer is owed, its CURRENT half answered once the frame it came in is
    /// read: its end and its FUTURE half are taken as [`Self::take_link_interest`] takes them, and
    /// its CURRENT half is kept owed from `made_from` on, for
    /// [`Self::answer_owed_link_interest`] to hand. One that asks what one of its id kept owed
    /// asks, under its key, leaves that one standing; one that asks otherwise takes its place.
    /// `under_way` is the Interest the answer under way answers, `None` where a row keeps its key
    /// ([`Self::under_way_key`]): one whose CURRENT half asks what it asks is kept owed nowhere. One no row could keep owed is left to the caller
    /// ([`OnceRead::NoRoom`]).
    #[cfg(wz_owes_interest)]
    #[allow(clippy::too_many_arguments)]
    pub fn owe_link_interest_once<L: LocalSubscribers + ?Sized>(
        &mut self,
        subs: &mut L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        keeps: bool,
        made_from: Option<crate::wire_id::EntityId>,
        under_way: Option<LinkInterest<'_>>,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) -> OnceRead {
        let (table, keys) = self.parts();
        table.read_link_interest_once(
            keys, subs, interest, sender, keeps, made_from, under_way, out,
        )
    }

    /// Hand `answer` the first Interest of the peer whose CURRENT half is kept owed
    /// ([`Self::owe_link_interest`]), as [`Self::take_link_interest`] hands one it reads, with
    /// the entity id from which a declaration was made after it was read and whether its kept row
    /// holds the aggregated subscribers as told already, and let go of what was kept of it.
    /// `answer` says what it told the peer by the kept row's id, which the row then holds as told.
    /// Whether one was owed.
    #[cfg(wz_owes_interest)]
    pub fn answer_owed_link_interest(&mut self, answer: OnOwedInterest<'_>) -> bool {
        let (table, keys) = self.parts();
        table.interests.answer_owed(keys, answer)
    }

    /// Keep the CURRENT half of a group member's Interest, sent as `sender`, owed in a row of the
    /// group's side for the next round of answers ([`Self::begin_members_round`]), nothing kept of its
    /// FUTURE half. One that asks what one kept of its id asks, whichever member asked it, is kept as
    /// that one, as the group is answered by the id alone, unless `beside` says otherwise; one that
    /// asks otherwise is kept beside it. One whose answer is under way stands for none asked since: its
    /// member may have lost what that answer told by then. An Interest that asks for nothing that stands
    /// (`crate::interest_build::asks_what_stands`), or whose key names nothing declared, is owed
    /// nothing.
    #[cfg(wz_owes_interest)]
    pub fn owe_member_interest<L: LocalSubscribers + ?Sized>(
        &mut self,
        subs: &L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        beside: OwedBeside,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) -> OwedAsk {
        let (table, keys) = self.parts();
        let SubscriberPeer {
            naming, interests, ..
        } = table;
        let body = crate::interest_build::interest_body(&interest.header_c_or_f);
        let asks = crate::interest_build::asks_what_stands(interest);
        let Some(body) = body.filter(|_| asks) else {
            return OwedAsk::Kept;
        };
        let key = match body.keyexpr.as_option() {
            Some(wire) => match crate::wireexpr_resolve::resolve_wireexpr_viewed_over(
                &wire.body,
                naming.spaces(keys).in_declarations().from_sender(sender),
                subs.own_space().as_ref(),
                out,
            ) {
                Ok(Some(key)) => LinkKey::Key(key),
                Ok(None) => return OwedAsk::Kept,
                Err(crate::wireexpr_resolve::KeyexprPastBound) => LinkKey::PastBound,
            },
            None => LinkKey::Every,
        };
        let asked = LinkInterest {
            id: interest.interest_id,
            subscribers: body.su(),
            queryables: body.qu(),
            tokens: body.to(),
            aggregate: false,
            key,
            by: AggregateBy::Current,
        };
        interests.owe_member(keys, &asked, body.ke(), sender, beside)
    }

    /// Begin a round of answers to every Interest of a member kept owed
    /// ([`Self::owe_member_interest`]), of what stands now, the next entity to be numbered
    /// `made_from`. What stands is told once, whichever of them it answers: a member hears an answer to
    /// another's as one to its own, and each ends by its own id. One kept owed from here on is
    /// of the next round, so its answer tells it all that stands, whatever this one told before it was
    /// asked.
    #[cfg(wz_owes_interest)]
    pub fn begin_members_round(&mut self, made_from: Option<crate::wire_id::EntityId>) {
        let (table, keys) = self.parts();
        table.interests.begin_members_round(keys, made_from);
    }

    /// Hand `each` the Interests of the round under way, the first kept first, until it says where its
    /// answer to one stopped: how far they went, for [`Self::members_told`] once that is said.
    #[cfg(wz_owes_interest)]
    pub fn answer_members(
        &mut self,
        each: &mut dyn FnMut(&OwedMember<'_>) -> Option<usize>,
    ) -> MembersTold {
        let (table, keys) = self.parts();
        table.interests.answer_members(keys, each)
    }

    /// The round under way went as far as `told` says, which [`Self::answer_members`] answered since
    /// the last: whether any of it is left. Each Interest answered whole is let go of.
    #[cfg(wz_owes_interest)]
    pub fn members_told(&mut self, told: MembersTold) -> bool {
        let (table, keys) = self.parts();
        table.interests.members_told(keys, told)
    }

    /// Let go of the Interest `id` of the member `sender` kept owed, whose answer is not begun.
    #[cfg(wz_owes_interest)]
    pub fn let_go_owed_member(&mut self, sender: u64, id: u64) {
        let (table, keys) = self.parts();
        table.interests.let_go_owed_member(keys, sender, id);
    }

    /// The key of the peer's Interest `id`, whose answer is under way, where a row keeps it for that
    /// answer ([`KeptTold::keeps_key`]): `None` where none does.
    #[cfg(wz_owes_interest)]
    pub fn under_way_key(&mut self, id: u64) -> Option<&str> {
        let (table, keys) = self.parts();
        table
            .interests
            .rows_ref(keys)
            .into_rows()
            .find(|row| row.interest_id == id && row.owed.asks(OwedCurrent::UNDER_WAY))
            .map(|row| &*row.keyexpr)
    }

    /// Let go of the key a row keeps for the answer under way to the peer's Interest `id`
    /// ([`Self::under_way_key`]), which ended.
    #[cfg(wz_owes_interest)]
    pub fn end_under_way(&mut self, id: u64) {
        let (table, keys) = self.parts();
        table.interests.forget_owed(keys, id);
    }

    /// Whether the peer's Interest `interest`, sent as `sender`, finds a row only as one it ended is
    /// given up, whose declarations are then owed their end, handed with the Interests kept owed
    /// ([`Self::answer_owed_link_interest`]): what its reader hands before it reads the Interest.
    /// `out` is where the Interest's key is composed where it has to be.
    #[cfg(wz_owes_interest)]
    pub fn end_one_for<L: LocalSubscribers + ?Sized>(
        &mut self,
        subs: &L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) -> bool {
        let (table, keys) = self.parts();
        let SubscriberPeer {
            naming, interests, ..
        } = table;
        if !interests.full(keys) {
            return false;
        }
        let Some(body) = crate::interest_build::interest_body(&interest.header_c_or_f) else {
            return false;
        };
        let asks = RowAsks::of(body.su(), body.qu() && body.ag(), interest.c());
        let Some(asks) = asks.filter(|_| interest.f()) else {
            return false;
        };
        let pattern = match body.keyexpr.as_option() {
            Some(wire) => match crate::wireexpr_resolve::resolve_wireexpr_viewed_over(
                &wire.body,
                naming.spaces(keys).in_declarations().from_sender(sender),
                subs.own_space().as_ref(),
                out,
            ) {
                Ok(Some(key)) => Some(key),
                Ok(None) | Err(crate::wireexpr_resolve::KeyexprPastBound) => return false,
            },
            None => None,
        };
        interests.end_for(keys, pattern, body.ag(), asks)
    }

    /// Whether the peer's side holds as many Interests as its quota admits, or the key of one more may
    /// find no room, so that one read now could keep nothing of what it is owed: where the read of a
    /// face that owes an answer stops.
    #[cfg(wz_owes_interest)]
    pub fn link_interests_full(&mut self) -> bool {
        let (table, keys) = self.parts();
        table.interests.full(keys)
    }

    /// Hold `told`, declared by the id of the row that keeps the Interest `id`, as told to the peer:
    /// what an answer that stopped for room and went on after [`Self::take_link_interest`] says
    /// once it declared them, so the last entity they stood for retracts them, as a whole answer
    /// leaves it.
    #[cfg(all(
        feature = "storage-profile",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    pub fn hold_link_interest_told(&mut self, id: u64, told: KeptTold) {
        let (table, keys) = self.parts();
        table.interests.mark_told(keys, id, told);
    }

    /// Whether an answer to the AGGREGATE Interest `id` that stopped for room and goes on is to
    /// tell the peer the declaration of its aggregated subscribers: `None` where no row of this
    /// side keeps the Interest as an aggregate of them; otherwise whether the row holds that declaration
    /// as untold and a subscription of `subs` the peer may be told of meets its key now. A
    /// declaration of a subscriber made meanwhile told it by the row's id already
    /// ([`Self::settle_aggregates`]), so the answer tells it no second time; and one of a subscriber
    /// gone meanwhile left none for it to stand for.
    #[cfg(all(
        feature = "storage-profile",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    pub fn link_interest_untold<L: LocalSubscribers + ?Sized>(
        &mut self,
        subs: &L,
        id: u64,
    ) -> Option<bool> {
        let (table, keys) = self.parts();
        table.interests.aggregate_untold(keys, subs, id)
    }

    /// Hold the peer's alias table to the `MAX_PEER_KEYEXPR_ALIASES` the creator of the
    /// session's tables resolved: a `DeclKexpr` for a NEW id that would leave more aliases than
    /// `quota` admits is refused and counted as a full table refuses it
    /// (`alias_refusals`), and the aliases already held are kept, as a lowered soft
    /// limit keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub fn limit_aliases_to(&mut self, quota: crate::limits::MaxPeerKeyexprAliasesHeld) {
        self.parts().0.limit_aliases_to(quota);
    }
}

/// More of what its set lends of the peer's aliases and interests, to write.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, SubscriberPeer<P>> {
    /// Forget everything the peer said: the aliases it declared and the interests
    /// it registered. What the session itself installed (its own id space and zid) stays, because it is the session's and not the
    /// peer's. Done in place, because a session slot's side is large and a fresh
    /// value built on the stack to be moved in would cost the stack its size.
    ///
    /// The counted refusals are kept: they say what the peer asked for and was
    /// told no to over the life of the table, not what it holds now.
    pub fn forget_peer(&mut self) {
        let (table, keys) = self.parts();
        table.forget_peer(keys)
    }

    /// Give the alias and interest rows lent through the set's handle back through it: what the owner of
    /// the keys does before they change or the side goes, as the side cannot reach its rows
    /// without them. A table that keeps its own rows keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub fn release(&mut self) {
        let (table, keys) = self.parts();
        table.release(keys)
    }
}

/// What its set lends of the peer's aliases and interests to change that reaches no row.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, SubscriberPeer<P>> {
    /// transport-shm — install the AP SHM resolver (the `std` mmap-open impl). The
    /// single mutation entry point for the gated `shm_resolver` field, called once
    /// at AP bring-up (the wz-runtime-tokio `Session::set_shm_resolver` forwarder),
    /// so the ~110 registry construction sites keep their unchanged signatures.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver(
        &mut self,
        resolver: alloc::boxed::Box<dyn crate::extshm::ShmResolver + Send + Sync>,
    ) {
        self.parts().0.set_shm_resolver(resolver)
    }

    /// R3042 (transport-shm) -- [`set_shm_resolver`](Self::set_shm_resolver) for a
    /// resolver that more than one registry of a session shares: the session turns
    /// the one it was given into a shared handle and installs it here and on the
    /// reply registry, so a reply is read by the same resolver a push is.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver_shared(
        &mut self,
        resolver: alloc::sync::Arc<dyn crate::extshm::ShmResolver + Send + Sync>,
    ) {
        self.parts().0.set_shm_resolver_shared(resolver)
    }

    /// R311y516 (transport-shm) — restamp the LIVE negotiated SHM capability of
    /// the session feeding this registry. Called once per dispatch iteration
    /// from the unicast dispatch SSOT
    /// (`wz-runtime-tokio::Session::dispatch_iteration_event_with`), which is
    /// wz's counterpart of the zenoh boundary that carries the same guard
    /// (`TransportUnicastUniversal::trigger_callback`).
    ///
    /// Restamped, not snapshotted — see [`crate::extshm::ShmReceiveState`] for why a snapshot fails OPEN
    /// across a reconnect.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_negotiated(&mut self, negotiated: bool) {
        self.parts().0.set_shm_negotiated(negotiated)
    }

    /// [`SubscriberPeer::set_shm_peer_protocols`] through the view.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_peer_protocols(&mut self, protocols: Option<alloc::sync::Arc<[u32]>>) {
        self.parts().0.set_shm_peer_protocols(protocols)
    }

    /// R3040 (transport-shm) -- install or withdraw the means of acknowledging the
    /// peer's shared-memory slices. `None` withdraws, which a new establishment
    /// does first, so a registry never writes the counters of a peer the session
    /// has moved on from.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_handoff(
        &mut self,
        handoff: Option<alloc::boxed::Box<dyn crate::extshm::ShmHandoff>>,
    ) {
        self.parts().0.set_shm_handoff(handoff)
    }

    /// R3042 (transport-shm) -- [`set_shm_handoff`](Self::set_shm_handoff) for a
    /// handoff that more than one registry of a session shares: the counters the
    /// peer named are the peer's, and a reply's slice is acknowledged through the
    /// same ones a push's is.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_handoff_shared(
        &mut self,
        handoff: Option<alloc::sync::Arc<dyn crate::extshm::ShmHandoff>>,
    ) {
        self.parts().0.set_shm_handoff_shared(handoff)
    }

    /// transport-shm -- [`SubscriberPeer::let_go_shm`] through the set's view.
    #[cfg(feature = "transport-shm")]
    pub fn let_go_shm(&mut self) {
        self.parts().0.let_go_shm()
    }

    /// Say which declared peer this session's peer is, once its zid is known:
    /// `PeerAllowance::class_of` of the zid, or `None`
    /// for a peer the image does not declare. A closed image that declares its peers allows a message
    /// from a peer with no class nothing; an image that declares none ignores the class. Forgotten with
    /// the peer (`forget_peer`).
    pub fn set_class(&mut self, class: Option<ClassId>) {
        self.parts().0.set_class(class)
    }

    /// Say which link this side's face came in on, which the rows of a table several faces
    /// share admit its messages by. A key planned under another link walks the rows
    /// until its plan is compiled for this one.
    #[cfg(feature = "link-sets")]
    pub fn set_face_link(&mut self, face: FaceLink) {
        self.parts().0.set_face_link(face)
    }

    /// R311y739 — install OUR id space, the `M=0` half of the pair.
    ///
    /// Call once at bring-up with the session's own outbound-mapping surface
    /// (`Session::new` does it automatically from its `SessionLinkActions`); the
    /// registry then answers an `M=0` alias out of the right table instead of
    /// dropping the message. Idempotent — a second install replaces the first,
    /// which is what a session re-init wants.
    ///
    /// The sibling of `set_shm_resolver`: an AP-injected capability the no_std
    /// core cannot construct for itself. (Named rather than linked — that method
    /// is `transport-shm`-gated, so a link would dangle in every subset without
    /// the feature, and this one is only `alloc`-gated.)
    ///
    /// R311y740 — the handle type is the per-profile
    /// [`SharedOwnMappingSpace`] (AP `Arc<dyn .. + Send + Sync>`, ARMv6-M
    /// `Rc<dyn ..>`), so an MCU profile can install the very `Rc` bundle
    /// handle it already holds. (Bare label: the alias is imported into this
    /// module, so an explicit target is a `redundant_explicit_link_target`
    /// error under this workspace's deny-warnings docs policy.)
    #[cfg(feature = "alloc")]
    pub fn set_own_mapping_space(&mut self, space: SharedOwnMappingSpace)
    where
        P: Storage<OwnHandle = crate::session_tables::Present>,
    {
        self.parts().0.set_own_mapping_space(space)
    }

    /// R311y739 — release the installed own space; `M=0` aliases refuse again.
    /// Paired with [`set_own_mapping_space`](Self::set_own_mapping_space) for
    /// session teardown / re-init, exactly as `clear_own_zid` pairs its install.
    #[cfg(feature = "alloc")]
    pub fn clear_own_mapping_space(&mut self) {
        self.parts().0.clear_own_mapping_space()
    }

    /// Install the key ids every node of the deployment shares: an id that neither the peer's
    /// space nor ours holds is read in the dictionary while the link says its peer holds it too,
    /// on every plane that resolves through `mapping_spaces`. Installed by a host whose session owns its peer's tables, before
    /// its link carries anything; a second install replaces the first. A face of one session's
    /// tables is lent the ones that session holds instead
    /// ([`LocalSubscribers::own_space`]).
    #[cfg(feature = "shared-key-ids")]
    pub fn set_shared_key_ids(&mut self, ids: crate::shared_key_ids::KeyIds)
    where
        P: Storage<OwnHandle = crate::session_tables::Present>,
    {
        self.parts().0.set_shared_key_ids(ids)
    }

    /// [`SubscriberPeer::follow_link`] for this registry's peer.
    #[cfg(all(
        any(feature = "static-key-ids", feature = "shared-key-ids"),
        feature = "storage-profile"
    ))]
    pub fn follow_link(&mut self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        self.parts().0.follow_link(event)
    }

    /// Hold the peer's alias table to admit at least `rows` ids, what the session reserved for a
    /// group's members: its quota raised to `rows` where it admits fewer, a table whose
    /// rows lie in a pool admitting as many whatever one peer's bound (`IdMap::bind_reserved`). A
    /// quota that admits as many is kept.
    #[cfg(feature = "storage-profile")]
    pub fn hold_aliases_at_least(&mut self, rows: usize) {
        self.parts().0.hold_aliases_at_least(rows)
    }

    /// Hold the peer's alias table to the `MAX_KEYEXPR_BYTES` the creator of the session's
    /// tables resolved: a `DeclKexpr` whose keyexpr is longer than `quota` admits is dropped, as
    /// one longer than a fixed row holds is, and the aliases already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.parts().0.limit_keys_to(quota)
    }

    /// R231 — install this session's own zid (1..=16 bytes) so
    /// `SubscriberTable::dispatch` can recognise and
    /// suppress wire-arrived self-echoes. The wire-form `_z_id_t`
    /// range is `1..=16` bytes; this setter rejects out-of-range
    /// inputs (returns `false`) without mutating state so a buggy
    /// caller cannot silently disable dedup with an invalid value.
    /// Returns `true` on a successful install, `false` on an
    /// invalid length.
    ///
    /// Production deployment path: the session-FSM open handshake
    /// completes with both sides' zids known (zenoh-pico's
    /// `_z_session_t._local_zid` slot); the wz session-FSM should
    /// forward its own zid here once the handshake settles. The
    /// integration is currently caller-driven (see the wz-runtime-tokio
    /// `Session::set_own_zid`); an auto-wire from
    /// the session-FSM completion event is an R232+ carry.
    #[cfg(feature = "storage-profile")]
    pub fn set_own_zid_bytes(&mut self, zid: &[u8]) -> bool {
        self.parts().0.set_own_zid_bytes(zid)
    }

    /// R231 — release the previously-installed own zid (e.g. on
    /// session close or re-init). Subsequent dispatches behave as
    /// if `set_own_zid` had never been called: no self-echo dedup,
    /// every wire-arrived Push fires its matching subscribers.
    #[cfg(feature = "storage-profile")]
    pub fn clear_own_zid(&mut self) {
        self.parts().0.clear_own_zid()
    }
}

impl<P: Storage> SubscriberPeer<P> {
    /// What the in-place receive path's Puts from this peer cost in owned fallbacks; see
    /// [`InPlaceFallbacks`].
    #[cfg(all(
        feature = "storage-profile",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    pub fn in_place_fallbacks(&self) -> InPlaceFallbacks {
        self.in_place_fallbacks
    }

    /// transport-shm — install the AP SHM resolver (the `std` mmap-open impl). The
    /// single mutation entry point for the gated `shm_resolver` field, called once
    /// at AP bring-up (the wz-runtime-tokio `Session::set_shm_resolver` forwarder),
    /// so the ~110 registry construction sites keep their unchanged signatures.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver(
        &mut self,
        resolver: alloc::boxed::Box<dyn crate::extshm::ShmResolver + Send + Sync>,
    ) {
        self.shm.set_resolver(alloc::sync::Arc::from(resolver));
    }

    /// R3042 (transport-shm) -- [`set_shm_resolver`](Self::set_shm_resolver) for a
    /// resolver that more than one registry of a session shares: the session turns
    /// the one it was given into a shared handle and installs it here and on the
    /// reply registry, so a reply is read by the same resolver a push is.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver_shared(
        &mut self,
        resolver: alloc::sync::Arc<dyn crate::extshm::ShmResolver + Send + Sync>,
    ) {
        self.shm.set_resolver(resolver);
    }

    /// transport-shm — the number of SHM Puts dropped because their descriptor
    /// could not be resolved (no resolver installed, or a stale / foreign
    /// segment). A non-zero value at steady state usually means the AP forgot to
    /// [`set_shm_resolver`](Self::set_shm_resolver).
    #[cfg(feature = "transport-shm")]
    pub fn shm_unresolved_drops(&self) -> u64 {
        self.shm.unresolved_drops()
    }

    /// R311y516 (transport-shm) — restamp the LIVE negotiated SHM capability of
    /// the session feeding this registry. Called once per dispatch iteration
    /// from the unicast dispatch SSOT
    /// (`wz-runtime-tokio::Session::dispatch_iteration_event_with`), which is
    /// wz's counterpart of the zenoh boundary that carries the same guard
    /// (`TransportUnicastUniversal::trigger_callback`).
    ///
    /// Restamped, not snapshotted — see [`crate::extshm::ShmReceiveState`] for why a snapshot fails OPEN
    /// across a reconnect.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_negotiated(&mut self, negotiated: bool) {
        self.shm.set_negotiated(negotiated);
    }

    /// Restamp the protocols the peer's reader resolves, beside the capability
    /// ([`crate::extshm::ShmReceiveState::set_peer_protocols`]).
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_peer_protocols(&mut self, protocols: Option<alloc::sync::Arc<[u32]>>) {
        self.shm.set_peer_protocols(protocols);
    }

    /// Whether a put sends this peer a buffer of `protocol` as its descriptor, by the rule its
    /// link's leg chooses it by ([`crate::extshm::admits_protocol`]).
    #[cfg(feature = "transport-shm")]
    pub fn shm_admits(&self, protocol: u32) -> bool {
        self.shm.admits(protocol)
    }

    /// R3040 (transport-shm) -- install or withdraw the means of acknowledging the
    /// peer's shared-memory slices. `None` withdraws, which a new establishment
    /// does first, so a registry never writes the counters of a peer the session
    /// has moved on from.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_handoff(
        &mut self,
        handoff: Option<alloc::boxed::Box<dyn crate::extshm::ShmHandoff>>,
    ) {
        self.shm.set_handoff(handoff.map(alloc::sync::Arc::from));
    }

    /// R3042 (transport-shm) -- [`set_shm_handoff`](Self::set_shm_handoff) for a
    /// handoff that more than one registry of a session shares: the counters the
    /// peer named are the peer's, and a reply's slice is acknowledged through the
    /// same ones a push's is.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_handoff_shared(
        &mut self,
        handoff: Option<alloc::sync::Arc<dyn crate::extshm::ShmHandoff>>,
    ) {
        self.shm.set_handoff(handoff);
    }

    /// transport-shm -- let go of the resolver and the handoff the session installed, with the
    /// face whose tables are released where they lie (`ShmReceiveState::let_go`).
    #[cfg(feature = "transport-shm")]
    pub fn let_go_shm(&mut self) {
        self.shm.let_go();
    }

    /// R3040 (transport-shm) -- whether a handoff is installed. For tests and
    /// diagnostics: the data path reads the state directly.
    #[cfg(feature = "transport-shm")]
    pub fn has_shm_handoff(&self) -> bool {
        self.shm.has_handoff()
    }

    /// R311y516 (transport-shm) — whether the RX un-swap will currently honour
    /// an inbound 0x2 SHM marker on this registry.
    #[cfg(feature = "transport-shm")]
    pub fn shm_negotiated(&self) -> bool {
        self.shm.negotiated()
    }

    /// R311y516 (transport-shm) — the number of SHM Puts dropped because the
    /// 0x2 marker arrived on a session that never NEGOTIATED SHM. A non-zero
    /// value means a peer named a segment it had no right to name (or, on a
    /// custom drive loop, that the registry is never stamped).
    #[cfg(feature = "transport-shm")]
    pub fn shm_unnegotiated_drops(&self) -> u64 {
        self.shm.unnegotiated_drops()
    }

    /// The receive-side un-swap of a sliced Put, at the priority the push was sent
    /// at: [`ShmReceiveState::unswap_put`](crate::extshm::ShmReceiveState::unswap_put),
    /// which holds the negotiation check, the read and the acknowledgement. `None`
    /// is a counted drop; `Some` is the assembled payload.
    ///
    /// R3041 -- one entry for the two places that owe the same thing and must not
    /// drift apart: the delivery path in `dispatch_push`, and
    /// [`settle_unrouted_shm`](Self::settle_unrouted_shm) for a Put whose keyexpr
    /// routing then refuses.
    #[cfg(all(feature = "alloc", feature = "transport-shm", feature = "pubsub-put"))]
    fn unswap_shm_payload(
        &mut self,
        push: &PushOwned,
        put: &wz_codecs::msg_put::MsgPutOwned<crate::wire::WireStorage>,
    ) -> Option<crate::link::RxBytes> {
        let band = push_priority_band(push);
        self.shm.unswap_put(put, band)
    }

    /// Settle the shared-memory slices of a Put that routing cannot deliver
    /// (its keyexpr names an id the peer never declared, or is empty): read
    /// each, which releases the reference its sender took for this receiver, and
    /// acknowledge each, then let the bytes go. A Put with no slice has nothing
    /// to settle and costs nothing: the inline layout is not touched.
    #[cfg(all(feature = "alloc", feature = "transport-shm", feature = "pubsub-put"))]
    fn settle_unrouted_shm(&mut self, push: &PushOwned) {
        if let PushOwnedVariant::CodecZenohMsgPut(put) = &push.body {
            if crate::put_payload::is_sliced(put) {
                let _ = self.unswap_shm_payload(push, put);
            }
        }
    }

    /// Forget everything the peer said: the aliases it declared and the interests
    /// it registered. What the session itself installed (its own id space and zid) stays, because it is the session's and not the
    /// peer's. Done in place, because a session slot's side is large and a fresh
    /// value built on the stack to be moved in would cost the stack its size.
    ///
    /// The counted refusals are kept: they say what the peer asked for and was
    /// told no to over the life of the table, not what it holds now.
    pub(crate) fn forget_peer(&mut self, keys: &P::Keys) {
        // A build that keeps neither the aliases nor the interests reads no keys.
        #[cfg(not(any(
            feature = "storage-profile",
            all(feature = "declare-subscriber", feature = "interest-answer")
        )))]
        let _ = keys;
        #[cfg(feature = "storage-profile")]
        self.naming.reset_aliases(keys);
        #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
        self.interests.forget(keys);
        // A build that keeps neither the aliases nor the interests keeps nothing under the keys.
        #[cfg(not(any(
            feature = "storage-profile",
            all(feature = "declare-subscriber", feature = "interest-answer")
        )))]
        let _ = keys;
        // The next peer on this slot is not known to be the last one.
        self.set_class(None);
    }

    /// Say which declared peer this session's peer is, once its zid is known:
    /// `PeerAllowance::class_of` of the zid, or `None`
    /// for a peer the image does not declare. A closed image that declares its peers allows a message
    /// from a peer with no class nothing; an image that declares none ignores the class. Forgotten with
    /// the peer (`forget_peer`). A key planned under another class is planned again for this one
    /// by its next message.
    pub fn set_class(&mut self, class: Option<ClassId>) {
        self.class = class;
    }

    /// The declared peer this session's peer was said to be, `None` when none was.
    pub const fn class(&self) -> Option<ClassId> {
        self.class
    }

    /// Say which link this side's face came in on, which the rows of a table several faces
    /// share admit its messages by. A key planned under another link is planned again
    /// for this one by its next message.
    #[cfg(feature = "link-sets")]
    pub fn set_face_link(&mut self, face: FaceLink) {
        self.face = face;
        #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
        {
            self.interests.face = face;
        }
    }

    /// The link this side's face came in on, [`FaceLink::UNNAMED`] until it is said.
    pub const fn face_link(&self) -> FaceLink {
        self.face
    }

    /// R311y739 — install OUR id space, the `M=0` half of the pair.
    ///
    /// Call once at bring-up with the session's own outbound-mapping surface
    /// (`Session::new` does it automatically from its `SessionLinkActions`); the
    /// registry then answers an `M=0` alias out of the right table instead of
    /// dropping the message. Idempotent — a second install replaces the first,
    /// which is what a session re-init wants.
    ///
    /// The sibling of `set_shm_resolver`: an AP-injected capability the no_std
    /// core cannot construct for itself. (Named rather than linked — that method
    /// is `transport-shm`-gated, so a link would dangle in every subset without
    /// the feature, and this one is only `alloc`-gated.)
    ///
    /// R311y740 — the handle type is the per-profile
    /// [`SharedOwnMappingSpace`] (AP `Arc<dyn .. + Send + Sync>`, ARMv6-M
    /// `Rc<dyn ..>`), so an MCU profile can install the very `Rc` bundle
    /// handle it already holds. (Bare label: the alias is imported into this
    /// module, so an explicit target is a `redundant_explicit_link_target`
    /// error under this workspace's deny-warnings docs policy.)
    #[cfg(feature = "alloc")]
    pub fn set_own_mapping_space(&mut self, space: SharedOwnMappingSpace)
    where
        P: Storage<OwnHandle = crate::session_tables::Present>,
    {
        self.naming.own_mapping_space.set(Some(space));
    }

    /// R311y739 — release the installed own space; `M=0` aliases refuse again.
    /// Paired with [`set_own_mapping_space`](Self::set_own_mapping_space) for
    /// session teardown / re-init, exactly as `clear_own_zid` pairs its install.
    #[cfg(feature = "alloc")]
    pub fn clear_own_mapping_space(&mut self) {
        if let Some(own) = <P::OwnHandle as crate::session_tables::Presence>::get_mut(
            &mut self.naming.own_mapping_space,
        ) {
            own.set(None);
        }
    }

    /// Install the key ids every node of the deployment shares: an id that neither the peer's
    /// space nor ours holds is read in the dictionary while the link says its peer holds it too,
    /// on every plane that resolves through `mapping_spaces`. Installed by a host whose session owns its peer's tables, before
    /// its link carries anything; a second install replaces the first. A face of one session's
    /// tables is lent the ones that session holds instead
    /// ([`LocalSubscribers::own_space`]).
    #[cfg(feature = "shared-key-ids")]
    pub fn set_shared_key_ids(&mut self, ids: crate::shared_key_ids::KeyIds)
    where
        P: Storage<OwnHandle = crate::session_tables::Present>,
    {
        self.naming.shared_key_ids.set(Some(ids));
    }

    /// Whether an id the peer declared no key by is read in the dictionary in what the peer declares
    /// alone, until one shows whether it holds the dictionary
    /// (`crate::shared_key_ids::LinkKeys::hear_number`).
    #[cfg(all(feature = "shared-key-ids", feature = "storage-profile"))]
    pub(crate) fn awaits_number(&self) -> bool {
        self.naming.key_table.dictionary() == crate::driver_loop::DictionaryRead::Said
    }

    /// Read an id neither declared space holds in the lists of key ids as `event` tells, where
    /// it is the receive's report of the link this side reads (`IterationEvent::KeyTable`), on
    /// every plane that resolves through `mapping_spaces`; any other event leaves it. The report
    /// follows each handshake message, before the records after it.
    #[cfg(all(
        any(feature = "static-key-ids", feature = "shared-key-ids"),
        feature = "storage-profile"
    ))]
    pub fn follow_link(&mut self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        self.naming.key_table.follow(event);
    }

    /// R311y739 — BOTH id spaces, for this registry and for every consumer the
    /// observer fans the table into.
    ///
    /// R311y750 (carry N38) — this is the ONLY way out of this registry to
    /// either id space. There used to be a second, weaker one beside it
    /// (`peer_keyexpr_table`, which lent the bare peer map), and handing a
    /// consumer that map hands it a resolver silently refusing every `M=0`
    /// alias — the defect R311y739 exists to remove. It survived that round on
    /// a justification that was not merely unused but IMPOSSIBLE: it was kept
    /// "for the caller that binds INTO the peer's space", and it lends a `&`,
    /// so no caller could ever have bound through it. `absorb_declare` reaches
    /// the field, as it always did. A consumer that must READ the raw peer half
    /// now goes through [`MappingSpaces::peer`], which cannot be reached
    /// without first holding the pair.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn mapping_spaces<'a>(&'a self, keys: &'a P::Keys) -> MappingSpaces<'a, P> {
        self.naming.spaces(keys)
    }

    /// [`Self::mapping_spaces`] with `own`, when given, as our own space where none is installed
    /// here: the session's table set of the subscriptions the peer's messages are delivered to
    /// ([`LocalSubscribers::own_space`]). A space a host installs is read first.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn mapping_spaces_over<'a, O: Storage>(
        &'a self,
        keys: &'a P::Keys,
        own: Option<crate::wireexpr_resolve::OwnSpace<'a, O>>,
    ) -> MappingSpaces<'a, P, O> {
        self.naming.spaces_over(keys, own)
    }

    /// The pair a Declare of the peer names its key over, as the view of the set lends it
    /// (`TableView::mapping_spaces_of`), over the owner's `keys`.
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        wz_lent_records
    ))]
    #[inline(always)]
    pub(crate) fn mapping_spaces_of<'a, L: LocalSubscribers>(
        &'a self,
        keys: &'a P::Keys,
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        subs: &'a L,
    ) -> MappingSpaces<'a, P, L::OwnPolicy> {
        // Our rows are lent by a call, the dictionary by the word that holds it.
        let own = if declare.names_own_space() {
            subs.own_space()
        } else {
            None
        };
        let spaces = self
            .mapping_spaces_over(keys, own)
            .of_declarations(subs.declared_keys());
        #[cfg(feature = "shared-key-ids")]
        let spaces = spaces.or_shared(subs.key_ids_beside());
        spaces
    }

    /// R237 — single-id resolver mirroring R234
    /// `SessionLinkActions::resolve_outbound_mapping` (wz-runtime-tokio).
    /// Returns the literal keyexpr the peer declared for `id`, or
    /// `None` if no `DeclKexpr` for `id` has arrived (or an
    /// `UndeclKexpr` retracted it).
    ///
    /// The cross-registry zero-clone path is [`Self::mapping_spaces`] (R311y739
    /// widened it to the PAIR, and R311y750 made it the only door); this
    /// single-id form is the ergonomic application-facing surface for
    /// callers that only need one resolution per call site and
    /// prefer an owned `String` over keeping the registry borrow
    /// live. It reads the PEER half by name and by contract — an inbound
    /// `M=0` alias is not its question and is not silently answered here.
    /// Mirrors zenoh-pico's `_z_get_resource_by_id_inner` lookup on
    /// the inbound side (`vendor/zenoh-pico/src/session/resource.c`
    /// @ `_z_resource_t *_z_get_resource_by_id_inner(`).
    ///
    /// The returned `String` is a clone of the table entry so the
    /// caller can drop the registry borrow before further use — the
    /// alternative (returning `&str`) would tie the registry lock
    /// (or the registry borrow lifetime) to every downstream
    /// operation, which is the same trade-off the outbound mirror
    /// makes intentionally.
    #[cfg(feature = "alloc")]
    pub(crate) fn resolve_inbound_mapping(
        &self,
        keys: &P::Keys,
        id: crate::wire_id::ExprId,
    ) -> Option<String> {
        self.naming
            .aliases_ref(keys)
            .find(crate::wire_id::peer_key(id))
            .map(|row| String::from(&**row.key()))
    }

    /// [`PeerTables::key_declared`](crate::peer_tables::PeerTables::key_declared), over the keys the
    /// set lends.
    #[cfg(all(feature = "shared-key-ids", feature = "codec-declare", wz_lent_records))]
    pub(crate) fn key_declared<U>(
        &self,
        keys: &P::Keys,
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        read: impl FnOnce(crate::wire_id::ExprId, &str) -> U,
    ) -> Option<U> {
        let wz_codecs::declare::DeclareViewVariant::CodecZenohDeclKexpr(declared) =
            &declare.view().body
        else {
            return None;
        };
        let id = crate::wire_id::declared_expr_id(declared.id);
        if let Some(whole) = crate::wireexpr_resolve::spelt_out(&declared.keyexpr.body) {
            return whole.map(|key| read(id, key));
        }
        self.naming
            .aliases_ref(keys)
            .find(crate::wire_id::peer_key(id))
            .map(|row| read(id, row.key()))
    }

    /// The delivery plan of the key the peer declared under `id`, none where it declared none or
    /// the tables planned none.
    #[cfg(all(
        test,
        feature = "alloc",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    pub(crate) fn alias_plan<'a>(
        &'a self,
        keys: &'a P::Keys,
        id: crate::wire_id::ExprId,
    ) -> Option<&'a crate::session_tables::KeyPlan> {
        self.naming
            .aliases_ref(keys)
            .find(crate::wire_id::peer_key(id))
            .and_then(crate::id_map::AliasRow::plan)
    }

    /// Forget the delivery plan in the row of every alias the peer declared
    /// ([`crate::session_tables::KeyPlan::forget`]): what the session's tables ask of each face as
    /// their count of moves starts again (`SessionTables::turn_plans`).
    #[cfg(feature = "storage-profile")]
    pub(crate) fn forget_plans(&self, keys: &P::Keys) {
        for (_, row) in self.naming.aliases_ref(keys).into_entries() {
            if let Some(plan) = row.plan() {
                plan.forget();
            }
        }
    }

    /// How many keyexpr aliases the peer has declared and not retracted.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn alias_count(&self, keys: &P::Keys) -> usize {
        self.naming.aliases_ref(keys).count()
    }

    /// Hold the peer's alias table to the `MAX_PEER_KEYEXPR_ALIASES` the creator of the
    /// session's tables resolved: a `DeclKexpr` for a NEW id that would leave more aliases than
    /// `quota` admits is refused and counted as a full table refuses it
    /// (`alias_refusals`), and the aliases already held are kept, as a lowered soft
    /// limit keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub fn limit_aliases_to(&mut self, quota: crate::limits::MaxPeerKeyexprAliasesHeld) {
        self.naming.alias_quota = quota;
        #[cfg(feature = "carries-multicast-declarations")]
        {
            self.naming.members_aliases = 0;
        }
    }

    /// Hold the peer's alias table to admit at least `rows` ids, what the session reserved for a
    /// group's members: its quota raised to `rows` where it admits fewer, a table whose
    /// rows lie in a pool admitting as many whatever one peer's bound (`IdMap::bind_reserved`). A
    /// quota that admits as many is kept.
    #[cfg(feature = "storage-profile")]
    pub fn hold_aliases_at_least(&mut self, rows: usize) {
        #[cfg(feature = "carries-multicast-declarations")]
        {
            self.naming.members_aliases = u16::try_from(rows).unwrap_or(u16::MAX);
        }
        let Ok(quota) = crate::limits::MaxPeerKeyexprAliasesHeld::select(
            crate::limit_binding::Quota::at_most(rows),
        ) else {
            return;
        };
        if !self.naming.alias_quota.get().admits(rows) {
            self.naming.alias_quota = quota;
        }
    }

    /// Hold the peer's alias table to the `MAX_KEYEXPR_BYTES` the creator of the session's
    /// tables resolved: a `DeclKexpr` whose keyexpr is longer than `quota` admits is dropped, as
    /// one longer than a fixed row holds is, and the aliases already held are kept.
    #[cfg(feature = "storage-profile")]
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.naming.key_quota = quota;
        #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
        {
            self.interests.key_quota = quota;
        }
    }

    /// The quota the peer's alias keyexprs are held to (`MAX_KEYEXPR_BYTES`): what the creator
    /// of the session's tables stated ([`Self::limit_keys_to`]), the build's value until it did.
    #[cfg(feature = "storage-profile")]
    pub fn key_quota(&self) -> crate::limits::MaxKeyexprBytesHeld {
        self.naming.key_quota
    }

    /// Give the alias and interest rows lent through `keys` back through them: what the owner of
    /// the keys does before they change or the side goes, as the side cannot reach its rows
    /// without them. A table that keeps its own rows keeps what it holds.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn release(&mut self, keys: &P::Keys) {
        self.naming.release_aliases(keys);
        #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
        self.interests.release_rows(keys);
    }

    /// The quota the peer's alias table is held to (`MAX_PEER_KEYEXPR_ALIASES`): what the
    /// creator of the session's tables stated ([`Self::limit_aliases_to`]), the build's value
    /// until it did.
    #[cfg(feature = "storage-profile")]
    pub fn alias_quota(&self) -> crate::limits::MaxPeerKeyexprAliasesHeld {
        self.naming.alias_quota
    }

    /// How many `DeclKexpr` for a NEW id this side refused because its alias
    /// table was full ([`caps::MAX_PEER_KEYEXPR_ALIASES`]) or held the quota its
    /// creator stated ([`Self::limit_aliases_to`]). Zero on the growable backing
    /// while no quota is stated, as its room refuses nothing.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn alias_refusals(&self, keys: &P::Keys) -> u32 {
        self.naming.aliases_ref(keys).refusals()
    }

    /// R231 — install this session's own zid (1..=16 bytes) so
    /// `SubscriberTable::dispatch` can recognise and
    /// suppress wire-arrived self-echoes. The wire-form `_z_id_t`
    /// range is `1..=16` bytes; this setter rejects out-of-range
    /// inputs (returns `false`) without mutating state so a buggy
    /// caller cannot silently disable dedup with an invalid value.
    /// Returns `true` on a successful install, `false` on an
    /// invalid length.
    ///
    /// Production deployment path: the session-FSM open handshake
    /// completes with both sides' zids known (zenoh-pico's
    /// `_z_session_t._local_zid` slot); the wz session-FSM should
    /// forward its own zid here once the handshake settles. The
    /// integration is currently caller-driven (see the wz-runtime-tokio
    /// `Session::set_own_zid`); an auto-wire from
    /// the session-FSM completion event is an R232+ carry.
    #[cfg(feature = "storage-profile")]
    pub fn set_own_zid_bytes(&mut self, zid: &[u8]) -> bool {
        let Some(own) = OwnZid::of(zid) else {
            return false;
        };
        self.naming.own_zid = own;
        true
    }

    /// R231 — release the previously-installed own zid (e.g. on
    /// session close or re-init). Subsequent dispatches behave as
    /// if `set_own_zid` had never been called: no self-echo dedup,
    /// every wire-arrived Push fires its matching subscribers.
    #[cfg(feature = "storage-profile")]
    pub fn clear_own_zid(&mut self) {
        self.naming.own_zid = OwnZid::NONE;
    }

    /// R231 — expose the currently-installed own zid for diagnostic
    /// and test purposes. Returns the same slice that
    /// `SubscriberTable::dispatch` compares against
    /// `source_info.zid()`.
    #[cfg(feature = "storage-profile")]
    pub fn own_zid(&self) -> Option<&[u8]> {
        self.naming.own_zid.held()
    }

    /// The key of every alias the peer declared ([`crate::wire_id::sender_peer_key`]), in no
    /// stated order.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn alias_ids<'a>(&'a self, keys: &'a P::Keys) -> impl Iterator<Item = u64> + 'a {
        self.naming
            .aliases_ref(keys)
            .into_entries()
            .map(|(id, _)| id)
    }

    /// The least of `ids` that is the key of an alias the peer declared.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn least_alias(
        &self,
        keys: &P::Keys,
        ids: core::ops::RangeInclusive<u64>,
    ) -> Option<u64> {
        self.naming
            .aliases_ref(keys)
            .least(ids, |_| true)
            .map(|(id, _)| id)
    }

    /// Every alias the peer declared, by its key in the alias table
    /// ([`crate::wire_id::sender_peer_key`]), with the whole key it names, in no stated order.
    #[cfg(all(feature = "declare-relay", feature = "storage-profile"))]
    pub(crate) fn alias_entries<'a>(
        &'a self,
        keys: &'a P::Keys,
    ) -> impl Iterator<Item = (u64, &'a str)> + 'a {
        self.naming
            .aliases_ref(keys)
            .into_entries()
            .map(|(id, row)| (id, &**row.key()))
    }

    /// Forget the aliases the peer declared, and nothing else of the side: what names our side,
    /// the peer's interests and its class stay.
    #[cfg(all(feature = "declare-relay", feature = "storage-profile"))]
    pub(crate) fn forget_aliases(&mut self, keys: &P::Keys) {
        self.naming.reset_aliases(keys);
    }

    /// Every subscriber Interest of the peer's the side keeps the FUTURE half of, as
    /// `(interest id, key, aggregate)`, in no stated order: `None` for one that named no key.
    #[cfg(all(
        feature = "declare-relay",
        feature = "storage-profile",
        feature = "declare-subscriber",
        feature = "interest-future"
    ))]
    pub(crate) fn interests_held<'a>(
        &'a self,
        keys: &'a P::Keys,
    ) -> impl Iterator<Item = (u64, Option<&'a str>, bool)> + 'a {
        let rows = self.interests.rows_ref(keys).into_rows();
        let subscribers =
            rows.filter(|row| row.keeps_future() && row.asks.has(RowAsks::SUBSCRIBERS));
        subscribers.map(|row| {
            (
                row.interest_id,
                row.keyed.then_some(&*row.keyexpr),
                row.aggregate,
            )
        })
    }
}

/// The peer's alias table lent its side's keys, to bind and unbind ([`PeerIds::lend`]): what the
/// in-place receive's tests bind through.
#[cfg(all(
    test,
    feature = "storage-profile",
    feature = "alloc",
    feature = "pubsub-put",
    feature = "rx-push"
))]
type AliasesMut<'a, P> =
    <PeerAliases<P> as PeerIds<PeerAliasRow<P>, <P as Storage>::Keys>>::Mut<'a>;

/// The peer's alias table beside its side's keys, lent them at each read
/// ([`crate::id_map::PairedIds`]): the form a [`MappingSpaces`] holds, covariant in `'a`.
#[cfg(feature = "storage-profile")]
type AliasesRef<'a, P> = crate::id_map::PairedIds<'a, PeerAliases<P>, <P as Storage>::Keys>;

#[cfg(feature = "storage-profile")]
impl<P: Storage> crate::table_view::KeyedTable for PeerNaming<P> {
    type Keys = P::Keys;
}

#[cfg(feature = "storage-profile")]
impl<P: Storage> PeerNaming<P> {
    /// The peer's aliases lent the side's keys, to bind and unbind.
    #[cfg(all(test, feature = "alloc", feature = "pubsub-put", feature = "rx-push"))]
    fn aliases_mut<'a>(&'a mut self, keys: &'a P::Keys) -> AliasesMut<'a, P> {
        self.names_changed();
        // SAFETY: as `aliases_ref`'s.
        unsafe {
            <PeerAliases<P> as PeerIds<PeerAliasRow<P>, P::Keys>>::lend(
                &mut self.aliases,
                keys,
                crate::row_pool::PeerSlot::Aliases,
            )
        }
    }

    /// Unbind every alias the peer declared, the refusals kept.
    fn reset_aliases(&mut self, keys: &P::Keys) {
        self.names_changed();
        // SAFETY: as `aliases_ref`'s.
        unsafe {
            PeerIds::<PeerAliasRow<P>, P::Keys>::reset_lent(
                &mut self.aliases,
                keys,
                crate::row_pool::PeerSlot::Aliases,
            );
        }
    }

    /// Count a change of the aliases, which may name another key by an id than before: every one
    /// the side's table may change through is counted, so an answer kept for an id is read only
    /// while the id names what it named. Counted where nothing reads it as well.
    fn names_changed(&mut self) {
        #[cfg(any(feature = "pubsub-put", feature = "pubsub-delete"))]
        {
            self.names = self.names.wrapping_add(1);
        }
    }

    /// The peer's aliases beside the side's keys, to read.
    fn aliases_ref<'a>(&'a self, keys: &'a P::Keys) -> AliasesRef<'a, P> {
        // SAFETY: `keys` is the handle of the set that holds this side, which every caller reads
        // off that set; the alias table's rows lie only in the space it names for the aliases'
        // slot, and `PeerTables::keep_keys_in` gives every row back through the old handle before
        // it changes it, so the keys name the space the table's rows lie in, for as long as the
        // borrow of the side holds them both unchanged.
        unsafe {
            crate::id_map::PairedIds::new(&self.aliases, keys, crate::row_pool::PeerSlot::Aliases)
        }
    }

    /// Give the alias rows lent through the side's keys back through them, before the keys change
    /// or the side goes: nothing on a policy whose table keeps its own rows.
    fn release_aliases(&mut self, keys: &P::Keys) {
        self.names_changed();
        // SAFETY: as `aliases_ref`'s: the keys name the space the table was attached to.
        unsafe {
            <PeerAliases<P> as PeerIds<PeerAliasRow<P>, P::Keys>>::release(
                &mut self.aliases,
                keys,
                crate::row_pool::PeerSlot::Aliases,
            );
        }
    }

    /// The two id spaces this session resolves a keyexpr against: the peer's
    /// aliases and, when installed, our own.
    fn spaces<'a>(&'a self, keys: &'a P::Keys) -> MappingSpaces<'a, P> {
        self.spaces_over(keys, None)
    }

    /// [`Self::spaces`] with `tables`, the session's table of its declarations, as our own space
    /// where no space is installed here: a space a host installs is read first.
    fn spaces_over<'a, O: Storage>(
        &'a self,
        keys: &'a P::Keys,
        tables: Option<crate::wireexpr_resolve::OwnSpace<'a, O>>,
    ) -> MappingSpaces<'a, P, O> {
        #[cfg(feature = "alloc")]
        let own = <P::OwnHandle as crate::session_tables::Presence>::get(&self.own_mapping_space)
            .and_then(|own| own.as_ref())
            .map(|own| {
                crate::wireexpr_resolve::OwnSpace::of_handle(
                    &**own as &dyn crate::wireexpr_resolve::OwnMappingSpace,
                )
            })
            .or(tables);
        // A session in a slot installs no space of its own: it reads an `M=0` alias out of its
        // tables where it is handed them, and refuses it as the relay face does where it is not.
        #[cfg(not(feature = "alloc"))]
        let own = tables;
        #[cfg(feature = "shared-key-ids")]
        let shared = <P::OwnHandle as crate::session_tables::Presence>::get(&self.shared_key_ids)
            .and_then(|ids| ids.as_ref())
            .or_else(|| {
                own.as_ref()
                    .and_then(crate::wireexpr_resolve::OwnSpace::shared)
            });
        let spaces = MappingSpaces::<P, O>::of_aliases(self.aliases_ref(keys), own);
        #[cfg(feature = "shared-key-ids")]
        let spaces = match shared {
            Some(ids) => spaces.with_shared(ids),
            None => spaces,
        };
        #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
        let spaces = spaces.reading_key_table(self.key_table);
        spaces
    }
}

#[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
impl<P: Storage> Default for InterestSide<P> {
    /// No interest registered.
    fn default() -> Self {
        Self {
            #[cfg(feature = "interest-future")]
            rows: Default::default(),
            refusals: SubInterestRefusals::default(),
            #[cfg(feature = "interest-future")]
            reconciled_epoch: 0,
            #[cfg(feature = "interest-future")]
            quota: crate::limit_binding::Limited::build_default(),
            #[cfg(feature = "interest-future")]
            key_quota: crate::limit_binding::Limited::build_default(),
            #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
            unasked: Unasked::None,
            #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
            past_rows: false,
            face: FaceLink::UNNAMED,
            #[cfg(not(feature = "interest-future"))]
            _policy: core::marker::PhantomData,
        }
    }
}

/// The kind of row a peer's interests are kept in on the lent policy.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "peer-row-pools"
))]
type InterestKind = crate::row_pool::Seq<InboundSubInterest<crate::bounded::Lent>>;

/// How the rows of the pool every face of a session keeps the interests its peer asks in are laid
/// out, as the session's directory of its peers' rows lends that pool
/// (`crate::peer_tables::lend_peer_pools`): a face holds the interests its peer asked and the
/// session what its faces together asked, up to the pool's rows.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "peer-row-pools"
))]
pub(crate) const INTEREST_SHAPE: &crate::row_pool::RowShape =
    <InterestKind as crate::row_pool::RowKind>::SHAPE;

/// The bytes of an arena the rows of a pool of `rows` interests take, past its head. `None` past
/// the most rows a pool names or the address space.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "peer-row-pools"
))]
pub(crate) const fn interest_row_bytes(rows: usize) -> Option<usize> {
    crate::row_pool::RowSpace::<InterestKind>::row_bytes(rows)
}

#[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
impl InterestSide<crate::bounded::Static> {
    /// No interest registered, of the static policy. `const`.
    const fn new_static() -> Self {
        Self {
            #[cfg(feature = "interest-future")]
            rows: BoundedVec::new_static(),
            refusals: SubInterestRefusals {
                chains: 0,
                future_interests: 0,
                owed_answers: 0,
            },
            #[cfg(feature = "interest-future")]
            reconciled_epoch: 0,
            #[cfg(feature = "interest-future")]
            quota: crate::limit_binding::Limited::build_default(),
            #[cfg(feature = "interest-future")]
            key_quota: crate::limit_binding::Limited::build_default(),
            #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
            unasked: Unasked::None,
            #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
            past_rows: false,
            face: FaceLink::UNNAMED,
            #[cfg(not(feature = "interest-future"))]
            _policy: core::marker::PhantomData,
        }
    }
}

#[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
impl<P: Storage> InterestSide<P> {
    /// Keep a row of interest `interest_id` on `pattern` (`None` for every key) for the kinds
    /// `asks` says, aggregated as `aggregate` says, drawing its declaration's id from `subs`, the session's own subscribers:
    /// the id of the row held, the one already held under that id where the peer asks it again
    /// (refreshed rather than stacked, which keeps pico's `(peer, decl_id)` target dedup
    /// meaningful), or why no row holds it.
    #[cfg(feature = "interest-future")]
    fn keep<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &mut L,
        interest_id: u64,
        pattern: Option<&str>,
        aggregate: bool,
        asks: RowAsks,
    ) -> Result<u32, Unkept> {
        if let Some(row) = Self::rows_mut(&mut self.rows, keys)
            .iter_mut()
            .find(|row| row.keeps_future() && row.interest_id == interest_id)
        {
            #[cfg(feature = "declare-undeclare")]
            if asks.has(RowAsks::HELD) {
                row.asks = row.asks.and(RowAsks::HELD);
            }
            return Ok(row.aggregate_decl_id);
        }
        // What the peer holds on this key by the id of an Interest it ended answers this one: by
        // another id its end would tell the peer nothing of the first, and one taken back between the
        // two would shut a filter that matches still.
        #[cfg(feature = "declare-undeclare")]
        if let Some(row) = Self::rows_mut(&mut self.rows, keys)
            .iter_mut()
            .find(|row| aggregate && row.stands_for(pattern, asks))
        {
            row.interest_id = interest_id;
            #[cfg(wz_owes_interest)]
            {
                row.owed = OwedCurrent::NONE;
            }
            row.keyed = pattern.is_some();
            let told = row.asks.told();
            row.asks = asks;
            row.asks.tell(told);
            return Ok(row.aggregate_decl_id);
        }
        // Of the interest side's own policy: the row it is kept in is that side's, and so is
        // where the row keeps its key.
        let text = pattern.unwrap_or("**");
        let keyexpr = if self.key_quota.admits_in::<P>(text.len()) {
            keys.peer_key(text).ok()
        } else {
            None
        };
        let Some(keyexpr) = keyexpr else {
            return Err(Unkept::Key);
        };
        // R2292 (open-debt item 627) — ONE id space per session, drawn
        // from the SAME counter `register_sink` uses for a
        // `SubscriptionId`. It used to be a second counter that also
        // started at 1, so a session announced an aggregate reply and
        // a routed subscriber under the SAME `DeclSubscriber.id`; the
        // peer's registry is keyed by that id with same-id-replaces,
        // so it saw one declaration where two were sent. Harmless
        // while nothing retracted an aggregate id and NOT harmless
        // once something does — an `UndeclSubscriber(1)` would be
        // ambiguous. Upstream has no such second counter: zenoh draws
        // the simple AND the aggregated resource id from one
        // per-face `next_id`
        // (`zenoh/src/net/routing/hat/broker/interests.rs`
        // @ `local_subs.insert_aggregated_resource`, 1.10.0).
        //
        // A row that is not stored gives its id back, the rule
        // `register_sink` keeps, so a refused row spends no id. A table
        // that has handed out every id stores no row, as a full one does,
        // and so does a side at the quota the creator stated.
        //
        // A subscription registered from here on is the FUTURE half of this
        // interest: its id is at least the counter AFTER the id the row
        // took. `watermark` is that boundary, for a table that learns of
        // registrations by reading its epoch (`SubscriberPeer::reconcile`).
        // The count is read in a statement of its own: the lent view it is read through would
        // otherwise be held to the end of the one below, across the push.
        let held = self.rows_ref(keys).len();
        if !self.quota.admits_in::<P>(held.saturating_add(1)) {
            return Err(Unkept::Full);
        }
        let Some(decl_id) = subs.take_entity_id() else {
            return Err(Unkept::Full);
        };
        let stored = Self::rows_mut(&mut self.rows, keys)
            .push(InboundSubInterest {
                interest_id,
                keyexpr,
                aggregate,
                asks,
                aggregate_decl_id: decl_id,
                keyed: pattern.is_some(),
                // A u32 id one up in a u64, which holds it.
                watermark: u64::from(decl_id).saturating_add(1),
                #[cfg(feature = "declare-undeclare")]
                announced: false,
                #[cfg(wz_owes_interest)]
                owed: OwedCurrent::NONE,
            })
            .is_ok();
        if !stored {
            subs.give_back_entity_id(decl_id);
            return Err(Unkept::Full);
        }
        Ok(decl_id)
    }

    /// Count one FUTURE interest no row could hold: a subscription declared later is not told to
    /// its peer, unless the peer is a link's told every one from then on ([`Unasked::Since`]) or
    /// that a subscription stands ([`AggregateBy::Open`]).
    #[cfg(feature = "interest-future")]
    fn count_unkept_future(&mut self) {
        self.refusals.future_interests = self.refusals.future_interests.saturating_add(1);
    }

    /// Answer subscriber interest `ask` out of `subs`, the session's own subscribers, writing each
    /// declaration of the answer into `answers` as it is read: remember it for its FUTURE half and
    /// write the CURRENT dump, as [`SubscriberTable::respond_to_subscriber_interest_borrowed`]
    /// documents, where `subs` keeps its peers' Interests ([`LocalSubscribers::keeps_interests`]).
    /// How many declarations the dump wrote.
    #[cfg(feature = "interest-future")]
    fn answer_kept<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &mut L,
        ask: SubInterestAsk<'_>,
        answers: &dyn DeclareReplySink,
    ) -> usize {
        let SubInterestAsk {
            interest_id,
            pattern,
            aggregate,
            current,
            future,
        } = ask;
        if !current && !future {
            // Interest FINAL — a cancellation, not a solicitation.
            self.end(keys, interest_id);
            return 0;
        }
        // The row is kept FIRST: the CURRENT dump's aggregate declaration is made by the id the
        // row takes, so a CURRENT-only interest needs it too.
        let asks = RowAsks::SUBSCRIBERS;
        let kept = self.keep(keys, subs, interest_id, pattern, aggregate, asks);
        // What an ended Interest told keeps no place from one that is asked.
        #[cfg(feature = "declare-undeclare")]
        let kept = {
            let mut kept = kept;
            // A key no row may hold finds no more room with a row given up.
            let fits = self.key_quota.admits_in::<P>(pattern.unwrap_or("**").len());
            while kept.is_err() && fits && self.give_up_ended(keys, answers) {
                kept = self.keep(keys, subs, interest_id, pattern, aggregate, asks);
            }
            kept
        };
        let decl_id = match kept {
            Ok(decl_id) => Some(decl_id),
            Err(Unkept::Key) => {
                // A keyexpr past the bounded field, or with no room where the side keeps its
                // keys, cannot be replied with anyway: the answer is its terminating `Final`
                // alone, which ends the peer's solicitation honestly.
                let _ = answers.send_declare_final_reply(interest_id);
                return 0;
            }
            Err(Unkept::Full) => {
                if future {
                    // A full table loses the FUTURE half for this publisher: a subscription
                    // declared later is not told to it.
                    self.count_unkept_future();
                }
                None
            }
        };
        if !current {
            return 0;
        }
        if !aggregate {
            return self.write_concrete_chain(&*subs, interest_id, pattern, answers);
        }
        // The AGGREGATE dump: one declaration under the interest's own keyexpr where any
        // subscription matches, by the id the row took, then the `Final`.
        if !any_matches(&*subs, pattern, self.face) {
            let _ = answers.send_declare_final_reply(interest_id);
            return 0;
        }
        let Some(decl_id) = decl_id else {
            // No row holds the interest, so no id declares the aggregate, and a `Final` alone
            // would tell the peer that nothing matches: it is not answered, and counted.
            self.refusals.chains = self.refusals.chains.saturating_add(1);
            return 0;
        };
        let told = answers.send_declare_subscriber_reply(
            u64::from(decl_id),
            pattern.unwrap_or("**"),
            interest_id,
        );
        // The link refused it: the row stays untold and no `Final` says it was told.
        if told.is_err() {
            return 0;
        }
        #[cfg(feature = "declare-undeclare")]
        self.mark_told(
            keys,
            interest_id,
            KeptTold {
                subscribers: true,
                queryables: None,
                whole: true,
                keeps_key: false,
            },
        );
        let _ = answers.send_declare_final_reply(interest_id);
        1
    }

    /// Answer subscriber interest `ask` out of `subs`, the session's own subscribers, into
    /// `answers`: through a kept row where `subs` keeps its peers' Interests
    /// (`Self::answer_kept`); otherwise, under the `interest-future` policy off or in a build
    /// without it, as zenoh-pico answers one on its multicast transport (`vendor/zenoh-pico/src/session/interest.c` @
    /// `if (_Z_HAS_FLAG(flags, _Z_INTEREST_FLAG_CURRENT)) {`): a CURRENT interest is answered by
    /// one declaration for each subscription it reaches and its `Final`, and nothing of it is
    /// kept, so its FUTURE half and its cancellation are answered with nothing. An AGGREGATE
    /// interest is answered by subscription as well, as zenoh-pico's answer reads no AGGREGATE
    /// flag (`vendor/zenoh-pico/src/session/interest.c` @
    /// `static z_result_t _z_interest_send_decl_subscriber(`). How many declarations it wrote.
    fn answer<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &mut L,
        ask: SubInterestAsk<'_>,
        answers: &dyn DeclareReplySink,
    ) -> usize {
        #[cfg(feature = "interest-future")]
        if subs.keeps_interests() {
            return self.answer_kept(keys, subs, ask, answers);
        }
        // The AGGREGATE form and the FUTURE half are a kept row's, which this answer keeps none of.
        let _ = keys;
        if !ask.current {
            return 0;
        }
        self.write_concrete_chain(&*subs, ask.interest_id, ask.pattern, answers)
    }

    /// Write the CURRENT dump of interest `interest_id` on `pattern` out of `subs` into
    /// `answers`: one declaration for each subscription the interest reaches, under that
    /// subscription's own keyexpr and by its own id, then the `Final`, which ends the peer's
    /// solicitation even when nothing matched. An answer whose link refuses a declaration ends
    /// there with no `Final`, which would tell the peer it was told every subscription. How many
    /// declarations it wrote.
    fn write_concrete_chain<L: LocalSubscribers + ?Sized>(
        &self,
        subs: &L,
        interest_id: u64,
        pattern: Option<&str>,
        answers: &dyn DeclareReplySink,
    ) -> usize {
        let mut replies = 0usize;
        let mut refused = false;
        subs.for_each_subscription(self.face, &mut |subscription_id, sub_pattern, origin| {
            if !refused
                && origin.allows_remote()
                && subscription_matches_interest(sub_pattern, pattern)
            {
                refused = answers
                    .send_declare_subscriber_reply(subscription_id, sub_pattern, interest_id)
                    .is_err();
                replies = replies.saturating_add(usize::from(!refused));
            }
        });
        if !refused {
            let _ = answers.send_declare_final_reply(interest_id);
        }
        replies
    }

    /// R2292 (open-debt item 627) — retract, through `answers`, every ANNOUNCED aggregate
    /// declaration that no subscription of `subs` stands for any more, and hold it as untold.
    /// Read after a subscription was retired, so the `1 -> 0` transition is the whole trigger, as
    /// upstream's `Some -> None` on the aggregated resource's info is. A row never announced is
    /// retracted by nothing, which keeps the declare-rollback path silent.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    fn retract_emptied<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &L,
        answers: &dyn DeclareReplySink,
    ) {
        let face = self.face;
        let mut rows = Self::rows_mut(&mut self.rows, keys);
        for row in rows.iter_mut() {
            if row.aggregate && row.announced && !any_matches(subs, Some(&*row.keyexpr), face) {
                let _ = answers.send_undeclare_subscriber_reply(u64::from(row.aggregate_decl_id));
                row.announced = false;
            }
        }
        rows.retain(|row| !row.ended() || row.holds_told());
    }

    /// Give up the first row whose Interest its asker ended, telling the peer the end of what it
    /// holds by the row's id. Whether there was one.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    fn give_up_ended(&mut self, keys: &P::Keys, answers: &dyn DeclareReplySink) -> bool {
        let mut rows = Self::rows_mut(&mut self.rows, keys);
        let Some(id) = rows.iter_mut().find_map(|row| {
            (row.ended() && row.asks.told().is_none()).then_some(row.aggregate_decl_id)
        }) else {
            return false;
        };
        let _ = answers.send_undeclare_subscriber_reply(u64::from(id));
        rows.retain(|row| row.aggregate_decl_id != id);
        true
    }

    /// The peer ended Interest `interest_id`: its row goes, so a recycled id inherits no dead
    /// publisher's keyexpr. This build tells no declaration its end.
    #[cfg(all(feature = "interest-future", not(feature = "declare-undeclare")))]
    fn end(&mut self, keys: &P::Keys, interest_id: u64) {
        Self::rows_mut(&mut self.rows, keys).retain(|row| row.interest_id != interest_id);
    }

    /// The peer ended Interest `interest_id`: its rows go, but for an aggregated one by whose id the
    /// peer holds a declaration, which stands until the entities it was told for went
    /// (`SubscriberPeer::settle_aggregates`), as zenoh's stands past the Interest
    /// (`zenoh/src/net/routing/hat/broker/interests.rs` @ `fn unregister_interest(`), or until its
    /// place is wanted ([`Self::end_for`]). What a plain one told is told its end with the entity's
    /// (`Unasked::Ended`), in a build that tells a link's peer its subscribers as it asks.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    fn end(&mut self, keys: &P::Keys, interest_id: u64) {
        let mut rows = Self::rows_mut(&mut self.rows, keys);
        #[cfg(wz_owes_interest)]
        let mut plain = false;
        for row in rows.iter_mut() {
            if row.interest_id == interest_id && row.keeps_future() {
                row.end();
                #[cfg(wz_owes_interest)]
                {
                    plain |= !row.aggregate && row.asks.has(RowAsks::SUBSCRIBERS);
                }
            }
        }
        rows.retain(|row| row.interest_id != interest_id || row.ended() && row.holds_told());
        #[cfg(wz_owes_interest)]
        if plain && self.unasked == Unasked::None {
            self.unasked = Unasked::Ended;
        }
    }

    /// Give up the row of the first Interest the peer ended for one that asks `asks` on `pattern`,
    /// aggregated where `aggregate`, which a full side has no row for but one that stands for it: its
    /// declarations are owed their end (`Self::answer_owed`). Whether one was given up.
    #[cfg(wz_owes_interest)]
    fn end_for(
        &mut self,
        keys: &P::Keys,
        pattern: Option<&str>,
        aggregate: bool,
        asks: RowAsks,
    ) -> bool {
        let mut rows = Self::rows_mut(&mut self.rows, keys);
        if aggregate && rows.iter_mut().any(|row| row.stands_for(pattern, asks)) {
            return false;
        }
        let Some(row) = rows.iter_mut().find(|row| row.ended()) else {
            return false;
        };
        row.owed.asks |= OwedCurrent::OWES;
        true
    }

    /// Hold what `told` says of the row of `interest_id` as told to the peer
    /// ([`InboundSubInterest::hold`]).
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    fn mark_told(&mut self, keys: &P::Keys, interest_id: u64, told: KeptTold) {
        if told == KeptTold::default() {
            return;
        }
        let mut rows = Self::rows_mut(&mut self.rows, keys);
        if let Some(row) = rows
            .iter_mut()
            .find(|row| row.interest_id == interest_id && row.keeps_future())
        {
            row.hold(told);
        };
    }

    /// Whether the AGGREGATE row of `interest_id`, which asks for the subscribers, holds their
    /// declaration as untold while a subscription of `subs` its peer may be told of meets its key; `None` for no such row.
    #[cfg(all(
        feature = "storage-profile",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    fn aggregate_untold<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &L,
        interest_id: u64,
    ) -> Option<bool> {
        let face = self.face;
        let mut rows = Self::rows_mut(&mut self.rows, keys);
        let row = rows
            .iter_mut()
            .find(|row| row.interest_id == interest_id && row.aggregate)
            .filter(|row| row.asks.has(RowAsks::SUBSCRIBERS))?;
        Some(!row.announced && any_matches(subs, Some(&*row.keyexpr), face))
    }

    /// Drop the rows, in place, and what an Interest no row held left of itself.
    fn forget(&mut self, keys: &P::Keys) {
        #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
        {
            self.unasked = Unasked::None;
            self.past_rows = false;
        }
        // The rows the keys lend are kept interests', which a build without them has none of.
        #[cfg(not(feature = "interest-future"))]
        let _ = keys;
        #[cfg(feature = "interest-future")]
        Self::rows_mut(&mut self.rows, keys).clear();
        #[cfg(not(feature = "interest-future"))]
        let _ = keys;
    }

    /// The interests' rows lent the side's keys, to write: the one place the rows are paired with
    /// the space they lie in. It takes the two fields and not the side, so the other fields stay
    /// the caller's to write while the rows are lent.
    #[cfg(feature = "interest-future")]
    fn rows_mut<'a>(rows: &'a mut InterestTable<P>, keys: &'a P::Keys) -> InterestsMut<'a, P> {
        // SAFETY: `keys` is the handle of the set that holds this side, which every caller reads
        // off that set; the interest rows lie only in the space it names for the interests' slot,
        // and `PeerTables::keep_keys_in` gives every row back through the old handle before it
        // changes it, so the keys lend the rows the space they lie in.
        unsafe {
            <InterestTable<P> as PeerSeq<InboundSubInterest<P>, P::Keys>>::lend(
                rows,
                keys,
                crate::row_pool::PeerSlot::Interests,
            )
        }
    }

    /// The interests' rows lent the side's keys, to read.
    #[cfg(feature = "interest-future")]
    fn rows_ref<'a>(&'a self, keys: &'a P::Keys) -> InterestsRef<'a, P> {
        // SAFETY: as `rows_mut`'s: the keys name the space the rows were attached to.
        unsafe {
            <InterestTable<P> as PeerSeq<InboundSubInterest<P>, P::Keys>>::lend_ref(
                &self.rows,
                keys,
                crate::row_pool::PeerSlot::Interests,
            )
        }
    }

    /// Give the interest rows lent through the side's keys back through them, before the keys
    /// change or the side goes: nothing on a policy whose sequence keeps its own rows. The side's
    /// owner does it from the session tier (`release`), the one caller.
    #[cfg(all(
        feature = "storage-profile",
        feature = "declare-subscriber",
        feature = "interest-future"
    ))]
    fn release_rows(&mut self, keys: &P::Keys) {
        // SAFETY: as `rows_mut`'s: the keys name the space the rows were attached to.
        unsafe {
            <InterestTable<P> as PeerSeq<InboundSubInterest<P>, P::Keys>>::release(
                &mut self.rows,
                keys,
                crate::row_pool::PeerSlot::Interests,
            );
        }
    }
}

/// The Interests of a linked peer read while the answer to an earlier one is under way: kept owed
/// in the rows of the side, so the read of the face goes on past them, until its quota is held.
#[cfg(wz_owes_interest)]
impl<P: Storage> InterestSide<P> {
    /// Keep the CURRENT half of `read` owed from `made_from` on: on the row that keeps its
    /// FUTURE half under its key, or on a row of its own that keeps nothing else, its key kept under
    /// the bound of one the peer declared under an id ([`KeyMaker::peer_key`]), as it may name one.
    /// Whether a row keeps it: none does where its key is past that bound or finds no room, or the side
    /// holds its quota, which the read of a face that owes an answer stops before (`Self::full`).
    fn owe(
        &mut self,
        keys: &P::Keys,
        read: &LinkInterest<'_>,
        made_from: Option<crate::wire_id::EntityId>,
    ) -> bool {
        self.keep_owed(keys, read, OwedCurrent::of(read, made_from), 0)
    }

    /// Keep `read`, an Interest of the group's member `sender`, owed
    /// (`TableViewMut::owe_member_interest`), which asks for the key expressions where `keyexprs`.
    fn owe_member(
        &mut self,
        keys: &P::Keys,
        read: &LinkInterest<'_>,
        keyexprs: bool,
        sender: u64,
        beside: OwedBeside,
    ) -> OwedAsk {
        let mut owed = OwedCurrent::of(read, None);
        if keyexprs {
            owed.asks |= OwedCurrent::KEYEXPRS;
        }
        let stands = self.rows_ref(keys).into_rows().any(|row| {
            row.interest_id == read.id && row.owed.asks == owed.asks && row.keyed_as(read.key)
        });
        if stands && beside != OwedBeside::Each {
            return OwedAsk::Stood;
        }
        match beside {
            OwedBeside::Others => {}
            OwedBeside::Each => owed.asks |= OwedCurrent::APART,
            OwedBeside::OfOthers => self.let_go_owed_member(keys, sender, read.id),
        }
        if self.keep_owed(
            keys,
            read,
            owed,
            InboundSubInterest::<P>::member_word(sender, 0),
        ) {
            OwedAsk::Kept
        } else {
            OwedAsk::NoRoom
        }
    }

    /// `TableViewMut::begin_members_round`.
    fn begin_members_round(&mut self, keys: &P::Keys, made_from: Option<crate::wire_id::EntityId>) {
        let mut told = 0;
        for row in Self::rows_mut(&mut self.rows, keys).iter_mut() {
            if !row.owed.asks(OwedCurrent::OWES) {
                continue;
            }
            row.owed = OwedCurrent {
                made_from: made_from.and_then(core::num::NonZeroU32::new),
                ..row.owed.under_way()
            };
            if row.keyed || row.owed.asks(OwedCurrent::PAST_BOUND) {
                continue;
            }
            let kinds = row.owed.asks & OwedCurrent::KINDS;
            if kinds & !told == 0 && !row.owed.asks(OwedCurrent::APART) {
                row.owed.asks &= !OwedCurrent::KINDS;
            }
            told |= kinds;
        }
    }

    /// `TableViewMut::answer_members`.
    fn answer_members(
        &self,
        keys: &P::Keys,
        each: &mut dyn FnMut(&OwedMember<'_>) -> Option<usize>,
    ) -> MembersTold {
        let mut told = MembersTold::default();
        let under_way = |row: &&InboundSubInterest<P>| row.owed.asks(OwedCurrent::UNDER_WAY);
        for row in self.rows_ref(keys).into_rows().filter(under_way) {
            let stopped = each(&OwedMember {
                asked: row.owed.read(row, AggregateBy::Current),
                keyexprs: row.owed.asks(OwedCurrent::KEYEXPRS),
                made_from: row.owed.made_from.map(core::num::NonZeroU32::get),
                place: row.place_of_member(),
            });
            if let Some(place) = stopped {
                told.place = u32::try_from(place).unwrap_or(u32::MAX);
                break;
            }
            told.whole = told.whole.saturating_add(1);
        }
        told
    }

    /// `TableViewMut::members_told`.
    fn members_told(&mut self, keys: &P::Keys, told: MembersTold) -> bool {
        let mut rows = Self::rows_mut(&mut self.rows, keys);
        let mut whole = told.whole;
        rows.retain(|row| {
            let goes = whole != 0 && row.owed.asks(OwedCurrent::UNDER_WAY);
            whole = whole.saturating_sub(usize::from(goes));
            !goes
        });
        let next = (rows.iter_mut()).find(|row| row.owed.asks(OwedCurrent::UNDER_WAY));
        let Some(next) = next else {
            return false;
        };
        let asker = next.watermark & !u64::from(u32::MAX);
        next.watermark = asker | u64::from(told.place);
        true
    }

    /// `TableViewMut::let_go_owed_member`.
    fn let_go_owed_member(&mut self, keys: &P::Keys, sender: u64, id: u64) {
        Self::rows_mut(&mut self.rows, keys).retain(|row| !row.owes_member(sender, id));
    }

    /// Keep the key of `read`, whose answer is under way, until that ends, and count one no row
    /// could keep, which ends without the rest of its declarations.
    #[cold]
    fn keep_under_way(&mut self, keys: &P::Keys, read: &LinkInterest<'_>) {
        if !self.keep_owed(keys, read, OwedCurrent::of(read, None).under_way(), 0) {
            self.refusals.owed_answers = self.refusals.owed_answers.saturating_add(1);
        }
    }

    /// Keep `owed` of `read` in a row ([`Self::owe`]), with `word` of its asker where it is a member's.
    fn keep_owed(
        &mut self,
        keys: &P::Keys,
        read: &LinkInterest<'_>,
        owed: OwedCurrent,
        word: u64,
    ) -> bool {
        if let Some(row) = Self::rows_mut(&mut self.rows, keys)
            .iter_mut()
            .find(|row| row.keeps_future() && row.interest_id == read.id && row.keyed_as(read.key))
        {
            row.owed = owed;
            return true;
        }
        let held = self.rows_ref(keys).len();
        // No walk reads the text of a row that names no key, and an empty one takes no room.
        let (text, keyed) = match read.key {
            LinkKey::Key(key) => (key, true),
            LinkKey::Every | LinkKey::PastBound => ("", false),
        };
        let keyexpr = if self.quota.admits_in::<P>(held.saturating_add(1))
            && self.key_quota.admits_peer_key_in::<P>(text.len())
        {
            keys.peer_key(text).ok()
        } else {
            None
        };
        let stored = keyexpr.is_some_and(|keyexpr| {
            Self::rows_mut(&mut self.rows, keys)
                .push(InboundSubInterest {
                    interest_id: read.id,
                    keyexpr,
                    aggregate: false,
                    asks: RowAsks::SUBSCRIBERS,
                    aggregate_decl_id: 0,
                    keyed,
                    watermark: word,
                    announced: false,
                    owed,
                })
                .is_ok()
        });
        stored
    }

    /// Keep `read` owed as one whose key is past the bound, and count it, where no row keeps it with its
    /// key ([`Self::owe`]): what it asks after is lost with the key, so its answer meets no
    /// declaration, but it ends, which its asker waits for.
    #[cold]
    fn owe_keyless(
        &mut self,
        keys: &P::Keys,
        read: &LinkInterest<'_>,
        made_from: Option<crate::wire_id::EntityId>,
    ) {
        self.refusals.owed_answers = self.refusals.owed_answers.saturating_add(1);
        let keyless = LinkInterest {
            key: LinkKey::PastBound,
            ..*read
        };
        self.owe(keys, &keyless, made_from);
    }

    /// Forget what an earlier Interest `id` of the peer left owed, as one asked again under that
    /// id takes its place: a row that kept its CURRENT half alone goes, and its FUTURE row owes
    /// nothing.
    fn forget_owed(&mut self, keys: &P::Keys, id: u64) {
        let mut rows = Self::rows_mut(&mut self.rows, keys);
        rows.retain(|row| row.keeps_future() || row.interest_id != id || row.ended());
        if let Some(row) = rows
            .iter_mut()
            .find(|row| row.interest_id == id && row.keeps_future())
        {
            row.owed = OwedCurrent::NONE;
        };
    }

    /// What `read` comes to where a row keeps the CURRENT half of an Interest of its id that asks
    /// what it asks, under its key: owed, or for the answer under way. `None` where none does.
    fn kept_as(&self, keys: &P::Keys, read: &LinkInterest<'_>) -> Option<OnceRead> {
        let owed = OwedCurrent::of(read, None);
        self.rows_ref(keys)
            .into_rows()
            .filter(|row| row.interest_id == read.id && row.keyed_as(read.key))
            .find_map(|row| {
                if row.owed.asks == owed.asks {
                    Some(OnceRead::Taken)
                } else if row.owed.asks == owed.under_way().asks {
                    Some(OnceRead::AsUnderWay)
                } else {
                    None
                }
            })
    }

    /// Whether the side holds as many rows as its quota admits, or finds none more where its peers'
    /// rows lie, or its key may find no room: an Interest read now could keep nothing of what it is
    /// owed.
    fn full(&self, keys: &P::Keys) -> bool {
        let rows = self.rows_ref(keys);
        !self.quota.admits_in::<P>(rows.len().saturating_add(1))
            || !rows.has_room()
            || !keys.holds_any()
    }

    /// Hand `answer` the first Interest a row keeps owed (`Self::owe`), with the entity id from
    /// which a declaration was made after it was read and whether the row holds the aggregated
    /// subscribers as told already, and let go of what the row kept of it: the row itself where it
    /// kept nothing else, unless the answer stopped and leaves the key to it
    /// ([`KeptTold::keeps_key`]). `answer` says what it told the peer by the row's id, which the row
    /// then holds as told. Whether one was owed.
    fn answer_owed(&mut self, keys: &P::Keys, mut answer: OnOwedInterest<'_>) -> bool {
        let mut rows = Self::rows_mut(&mut self.rows, keys);
        let Some(row) = rows.iter_mut().find(|row| row.owed.asks(OwedCurrent::OWES)) else {
            return false;
        };
        let owed = core::mem::replace(&mut row.owed, OwedCurrent::NONE);
        let ended = owed.asks(OwedCurrent::ENDED);
        let (id, future) = (row.interest_id, row.numbered() && !ended);
        // A subscriber declared after the Interest was read told the aggregate by the row's id
        // already: the answer, which meets the ones held as it was read, does not tell it again.
        let made_from = owed.made_from.map(core::num::NonZeroU32::get);
        let by = if future {
            AggregateBy::Kept(row.aggregate_decl_id)
        } else if ended {
            AggregateBy::Ended(core::mem::take(&mut row.aggregate_decl_id))
        } else {
            AggregateBy::Current
        };
        let mut read = owed.read(row, by);
        if ended {
            read.subscribers = row.announced;
            read.queryables = row.asks.told().is_some();
            // What takes them back names no key.
            read.key = LinkKey::Every;
        }
        let told = !ended && row.aggregate && row.announced;
        let told = answer.call(&read, made_from, told);
        row.hold(told);
        if told.keeps_key {
            row.owed = owed.under_way();
        } else if !future {
            // The one handed: another its asker gave that id before may stand.
            rows.retain(|row| row.keeps_future() || row.interest_id != id || row.ended());
        }
        true
    }
}

/// More of what its set lends of the peer's aliases and interests, to write.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, SubscriberPeer<P>> {
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    /// Write into `answers`, for THIS peer, what the subscription table has done since it last
    /// looked: a FUTURE declaration for every subscription registered after one of its
    /// interests, and the retraction of every announced aggregate declaration that no
    /// subscription stands for any more.
    ///
    /// A table that serves many peers does not know them, and the application that registers a
    /// subscription does not know which session's peer asked for it. So each side compares the
    /// table's epoch with the one it last saw, and when they differ finds the subscriptions by
    /// their ids (an interest row remembers the id counter it was taken at, and a subscription at
    /// or after it is the FUTURE half of that interest). What it does not do is announce a
    /// subscription that was registered and withdrawn between two looks.
    ///
    /// A no-op when the table did not move.
    #[cfg(feature = "interest-future")]
    pub fn reconcile<L: LocalSubscribers + ?Sized>(
        &mut self,
        subs: &L,
        answers: &dyn DeclareReplySink,
    ) {
        let (table, keys) = self.parts();
        table.reconcile(keys, subs, answers)
    }

    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    /// Answer subscriber interest `ask` out of `subs`, the session's own subscribers, into
    /// `answers`, as [`SubscriberTable::respond_to_subscriber_interest_borrowed`] does out of its
    /// table: how many declarations the CURRENT dump wrote.
    pub fn answer_subscriber_interest<L: LocalSubscribers + ?Sized>(
        &mut self,
        subs: &mut L,
        ask: SubInterestAsk<'_>,
        answers: &dyn DeclareReplySink,
    ) -> usize {
        let (table, keys) = self.parts();
        table.answer_subscriber_interest(keys, subs, ask, answers)
    }

    /// Tell the peer, through `tell`, each declaration that answers an AGGREGATE Interest of its and
    /// says another thing now than it was told, of those `moved` may have changed or of all:
    /// `tell` is handed the kind, the id and the key it is declared by, and whether as complete, or
    /// `None` for its end. `queryable` says what stands for the queryables on a key, handed the
    /// peer's link. Whether all of them are settled: the first `tell` says was not told ends the
    /// walk, and is told by the next.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "interest-answer",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    pub fn settle_aggregates<L: LocalSubscribers + ?Sized>(
        &mut self,
        subs: &L,
        moved: Option<Moved<'_>>,
        queryable: &dyn Fn(&str, FaceLink) -> Option<bool>,
        tell: &mut TellAggregate<'_>,
    ) -> bool {
        let (table, keys) = self.parts();
        table.settle_aggregates(keys, subs, moved, queryable, tell)
    }

    /// Whether the peer is told a subscriber on `key` itself, and for what.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "interest-answer",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    pub fn itself(&mut self, id: crate::wire_id::EntityId, key: &str) -> Itself {
        let (table, keys) = self.parts();
        table.itself(keys, id, key)
    }

    /// Whether a FUTURE Interest of the peer's found no row since its link came up.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "interest-answer",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    pub fn interests_past_rows(&mut self) -> bool {
        let (table, _) = self.parts();
        table.interests_past_rows()
    }

    /// The peer's link came up and is told every subscriber the session holds, whatever it asks, as
    /// the end of that push says (the `DeclareFinal` of the initial interest).
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "interest-answer",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    pub fn tell_every_unasked(&mut self) {
        let (table, _) = self.parts();
        table.interests.unasked = Unasked::Every;
    }
}

/// What its set lends of the peer's aliases and interests to change that reaches no row.
impl<'v, P: Storage> crate::table_view::TableViewMut<'v, SubscriberPeer<P>> {
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    /// Hold this side to the `MAX_INBOUND_SUB_INTERESTS` the session's creator resolved: an
    /// interest that would leave it with more rows than `quota` admits is not remembered, as a
    /// full fixed table does not remember it (a FUTURE one is counted in
    /// [`SubInterestRefusals::future_interests`], an AGGREGATE CURRENT one is not answered),
    /// and the rows already held are kept. A limit of each peer's, so it is the peer's side that
    /// holds it, whatever table its interests are answered through.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    pub fn limit_interests_to(&mut self, quota: crate::limits::MaxInboundSubInterestsHeld) {
        self.parts().0.limit_interests_to(quota)
    }
}

/// The interest plane of one peer's side: what it registered and what could not be answered.
#[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
impl<P: Storage> SubscriberPeer<P> {
    /// Hold this side to the `MAX_INBOUND_SUB_INTERESTS` the session's creator resolved: an
    /// interest that would leave it with more rows than `quota` admits is not remembered, as a
    /// full fixed table does not remember it (a FUTURE one is counted in
    /// [`SubInterestRefusals::future_interests`], an AGGREGATE CURRENT one is not answered),
    /// and the rows already held are kept. A limit of each peer's, so it is the peer's side that
    /// holds it, whatever table its interests are answered through.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    pub fn limit_interests_to(&mut self, quota: crate::limits::MaxInboundSubInterestsHeld) {
        self.interests.quota = quota;
    }

    /// The bound [`Self::limit_interests_to`] stated.
    #[cfg(all(test, feature = "interest-future"))]
    pub(crate) fn interest_quota(&self) -> crate::limits::MaxInboundSubInterestsHeld {
        self.interests.quota
    }

    /// The counted refusals of the answers to this peer's interests. All zero on the growable
    /// backing with no quota stated; see [`SubInterestRefusals`].
    pub fn interest_refusals(&self) -> SubInterestRefusals {
        self.interests.refusals
    }

    /// How many interests this peer has registered and not cancelled.
    #[cfg(feature = "interest-future")]
    pub(crate) fn interest_count(&self, keys: &P::Keys) -> usize {
        let rows = self.interests.rows_ref(keys).into_rows();
        rows.filter(|row| row.keeps_future()).count()
    }

    /// [`TableViewMut::reconcile`](crate::table_view::TableViewMut) over this side, its keys
    /// `keys`: the FUTURE declarations and the retractions the subscription table's moves since
    /// the last look owe the peer, written into `answers`.
    #[cfg(feature = "interest-future")]
    pub(crate) fn reconcile<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &L,
        answers: &dyn DeclareReplySink,
    ) {
        let epoch = subs.epoch();
        if self.interests.reconciled_epoch == epoch {
            return;
        }
        self.interests.reconciled_epoch = epoch;
        let next = subs.next_subscription_id();
        // FUTURE declarations. An aggregate interest is told ONCE that something matches, however
        // many matching subscriptions arrived, under its own keyexpr and by the id its row took;
        // any other is told of each, under that subscription's own keyexpr. No terminating
        // `Final`: an unsolicited FUTURE declaration, not a CURRENT dump.
        let face = self.interests.face;
        for row in InterestSide::<P>::rows_mut(&mut self.interests.rows, keys).iter_mut() {
            if !row.keeps_future() {
                continue;
            }
            let (interest_id, aggregate, watermark) =
                (row.interest_id, row.aggregate, row.watermark);
            let mut told = false;
            subs.for_each_subscription(face, &mut |subscription_id, pattern, origin| {
                if subscription_id < watermark
                    || !origin.allows_remote()
                    || !subscription_matches_interest(pattern, Some(&*row.keyexpr))
                {
                    return;
                }
                if !aggregate {
                    let _ = answers.send_declare_subscriber_reply(
                        subscription_id,
                        pattern,
                        interest_id,
                    );
                    return;
                }
                if told {
                    return;
                }
                told = true;
                let _ = answers.send_declare_subscriber_reply(
                    u64::from(row.aggregate_decl_id),
                    &row.keyexpr,
                    interest_id,
                );
                #[cfg(feature = "declare-undeclare")]
                {
                    row.announced = true;
                }
            });
            row.watermark = next;
        }
        #[cfg(feature = "declare-undeclare")]
        self.interests.retract_emptied(keys, subs, answers);
    }

    /// Answer subscriber interest `ask` out of `subs`, the session's own subscribers, into
    /// `answers`, as [`SubscriberTable::respond_to_subscriber_interest_borrowed`] does out of
    /// its table: how many declarations the CURRENT dump wrote.
    pub(crate) fn answer_subscriber_interest<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &mut L,
        ask: SubInterestAsk<'_>,
        answers: &dyn DeclareReplySink,
    ) -> usize {
        self.interests.answer(keys, subs, ask, answers)
    }

    /// A linked peer's Interest `interest`, sent as `sender`, read for an answer its caller
    /// writes from its own tables where the Interest is read, with nothing staged: its end retires
    /// the row this side keeps of it, but for what stands for the declarations its peer holds
    /// (`InterestSide::end`); a FUTURE one that asks for subscribers is kept where `keeps`
    /// says its peer is told a subscriber only as the Interests it keeps ask (counted as not kept
    /// where no row holds it); a CURRENT one is handed to `answer` with `subs`, its key
    /// resolved through this peer's names and the session's own, and the id its kept row took. An
    /// Interest whose key names a declaration the peer never made is answered with nothing, as
    /// every sibling plane drops one. `answer` says whether it told the peer the declaration of
    /// the aggregated subscribers by the kept row's id, which the row then holds as told, so the
    /// last subscriber it stood for retracts it ([`Self::settle_aggregates`]).
    #[cfg(all(
        feature = "storage-profile",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn take_link_interest<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &mut L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        keeps: bool,
        answer: OnLinkInterest<'_, L>,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) {
        self.read_link_interest(
            keys,
            subs,
            interest,
            sender,
            keeps,
            LinkAnswer::Now(answer),
            out,
        );
    }

    /// [`Self::take_link_interest`], its CURRENT half answered as `answer` says: now, or, while
    /// the answer to an earlier Interest of the peer is under way, kept owed
    /// (`InterestSide::owe`), one asked again under the id of one owed taking its place.
    #[cfg(all(
        feature = "storage-profile",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    // Out of line: one body every caller of the read shares, whichever other read inlines the
    // same body.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn read_link_interest<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &mut L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        keeps: bool,
        answer: LinkAnswer<'_, L>,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) {
        self.read_link_interest_as(keys, subs, interest, sender, keeps, answer, out);
    }

    /// [`Self::read_link_interest`] of a session that answers an id once while its answer is owed
    /// (`TableViewMut::owe_link_interest_once`): the same read, out of line, its CURRENT half
    /// answered as [`OnceAnswer`] answers it.
    #[cfg(wz_owes_interest)]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn read_link_interest_once<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &mut L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        keeps: bool,
        made_from: Option<crate::wire_id::EntityId>,
        under_way: Option<LinkInterest<'_>>,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) -> OnceRead {
        self.read_link_interest_as(
            keys,
            subs,
            interest,
            sender,
            keeps,
            OnceAnswer {
                made_from,
                under_way,
                settled: None,
            },
            out,
        )
    }

    /// The one body of a read of a linked peer's Interest: its end retires what the side keeps
    /// of it, its FUTURE half is kept, and its CURRENT half answered as `answer` answers it.
    /// Inline in each read, so the read every session makes is the one it was before another
    /// way of answering shared it.
    #[cfg(all(
        feature = "storage-profile",
        feature = "interest-future",
        feature = "declare-undeclare"
    ))]
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn read_link_interest_as<L: LocalSubscribers + ?Sized, A: CurrentAnswer<P, L>>(
        &mut self,
        keys: &P::Keys,
        subs: &mut L,
        interest: &wz_codecs::interest::InterestView<'_>,
        sender: u64,
        keeps: bool,
        mut answer: A,
        out: crate::wireexpr_resolve::KeyexprOut<'_>,
    ) -> A::Out {
        let SubscriberPeer {
            naming, interests, ..
        } = self;
        let id = interest.interest_id;
        let Some(body) = crate::interest_build::interest_body(&interest.header_c_or_f) else {
            interests.end(keys, id);
            return A::ENDED;
        };
        #[cfg(wz_owes_interest)]
        if answer.forgets_first() {
            interests.forget_owed(keys, id);
        }
        let key = match body.keyexpr.as_option() {
            Some(w) => match crate::wireexpr_resolve::resolve_wireexpr_viewed_over(
                &w.body,
                naming.spaces(keys).in_declarations().from_sender(sender),
                subs.own_space().as_ref(),
                out,
            ) {
                Ok(Some(key)) => LinkKey::Key(key),
                Ok(None) => {
                    answer.unresolved(interests, keys, id);
                    return A::ENDED;
                }
                Err(crate::wireexpr_resolve::KeyexprPastBound) => LinkKey::PastBound,
            },
            None => LinkKey::Every,
        };
        let pattern = match key {
            LinkKey::Every => Some(None),
            LinkKey::Key(key) => Some(Some(key)),
            LinkKey::PastBound => None,
        };
        let asked = LinkInterest {
            id,
            subscribers: body.su(),
            queryables: body.qu(),
            tokens: body.to(),
            aggregate: body.ag(),
            key,
            by: AggregateBy::Current,
        };
        answer.settle(interests, keys, &asked, interest.c());
        let to_keep = RowAsks::of(body.su(), body.qu() && body.ag(), interest.c())
            .filter(|_| keeps && interest.f());
        // A key past the bound is held by no row, and its CURRENT half reaches no declaration.
        let kept = pattern.zip(to_keep).and_then(|(pattern, asks)| {
            interests
                .keep(keys, subs, id, pattern, body.ag(), asks)
                .ok()
        });
        let unkept = to_keep.is_some() && kept.is_none();
        // One whose key is past the bound names none to answer it under.
        let open = unkept && asked.aggregate && interest.c() && pattern.is_some();
        if unkept {
            interests.count_unkept_future();
            interests.past_rows = true;
            if body.su() && !open && interests.unasked != Unasked::Every {
                interests.unasked = Unasked::Since;
            }
        }
        if !interest.c() {
            return A::ENDED;
        }
        let by = match kept {
            Some(id) => AggregateBy::Kept(id),
            // The id `0` where the session has handed out every other.
            None if open => AggregateBy::Open(subs.take_entity_id().unwrap_or_default()),
            None => AggregateBy::Current,
        };
        let read = LinkInterest { by, ..asked };
        answer.answer(interests, keys, &*subs, &read)
    }

    /// Whether a FUTURE Interest of the peer's found no row since its link came up.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    pub(crate) fn interests_past_rows(&self) -> bool {
        self.interests.past_rows
    }

    /// Whether the peer was told subscriber `id` on `key` itself ([`Self::itself`]): one told in
    /// part counts as told where an Interest of its found no row, as every one since is.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    pub(crate) fn tells_itself(
        &self,
        keys: &P::Keys,
        id: crate::wire_id::EntityId,
        key: &str,
    ) -> bool {
        match self.itself(keys, id, key) {
            Itself::No | Itself::Ended => false,
            Itself::InPart => self.interests.unasked == Unasked::Since,
            Itself::Asked | Itself::Unasked => true,
        }
    }

    /// Whether the peer is told subscriber `id` on `key` itself, and for what.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    pub(crate) fn itself(&self, keys: &P::Keys, id: crate::wire_id::EntityId, key: &str) -> Itself {
        if self.interests.unasked == Unasked::Since {
            return Itself::InPart;
        }
        let mut asked = Itself::No;
        for row in self.interests.rows_ref(keys).into_rows() {
            match row.itself(id, key) {
                Itself::Asked => return Itself::Asked,
                Itself::InPart => asked = Itself::InPart,
                Itself::No | Itself::Unasked | Itself::Ended => {}
            }
        }
        match self.interests.unasked {
            // Told as its link came up, whatever an answer told of it since.
            Unasked::Every if asked == Itself::No => Itself::Unasked,
            Unasked::Every => Itself::Asked,
            #[cfg(wz_owes_interest)]
            Unasked::Ended if asked == Itself::No => Itself::Ended,
            _ => asked,
        }
    }

    /// Hand `each` the id and the key of every AGGREGATE declaration the peer holds: told it and
    /// not told its end.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    pub(crate) fn each_aggregate_told(&self, keys: &P::Keys, each: &mut dyn FnMut(u32, &str)) {
        for row in self.interests.rows_ref(keys).into_rows() {
            if row.aggregate && row.announced {
                each(row.aggregate_decl_id, &row.keyexpr);
            }
        }
    }

    /// Hand `each` the id, the key and the completeness of every declaration of aggregated queryables
    /// the peer holds.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    pub(crate) fn each_queryables_told(
        &self,
        keys: &P::Keys,
        each: &mut dyn FnMut(u32, &str, bool),
    ) {
        for row in self.interests.rows_ref(keys).into_rows() {
            if let Some(complete) = row.asks.told() {
                each(row.aggregate_decl_id, &row.keyexpr, complete);
            }
        }
    }

    /// Tell the peer, through `tell`, each declaration it holds or lacks in answer to an AGGREGATE
    /// Interest this side keeps that says another thing now than it was told: that a subscriber of
    /// `subs` stands for it, or that a queryable does and whether as complete, as `queryable` says,
    /// handed the declaration's key and the peer's link; `None` for its end. What `tell` says was
    /// told is held as told, and the first it says was not ends the walk: whether all of them are
    /// settled. With `moved`, only those its going or coming may have changed. The one place that
    /// holds what stands against what was told, so a declaration told in part whose entity went, and
    /// one told twice, are both settled by it. A row whose Interest its asker ended tells it nothing it
    /// does not hold, and goes with the last it does.
    #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
    pub(crate) fn settle_aggregates<L: LocalSubscribers + ?Sized>(
        &mut self,
        keys: &P::Keys,
        subs: &L,
        moved: Option<Moved<'_>>,
        queryable: &dyn Fn(&str, FaceLink) -> Option<bool>,
        tell: &mut TellAggregate<'_>,
    ) -> bool {
        #[cfg(not(feature = "declare-queryable"))]
        let _ = queryable;
        let face = self.interests.face;
        let of = |kind| moved.is_none_or(|moved| moved.kind == kind);
        let mut rows = InterestSide::<P>::rows_mut(&mut self.interests.rows, keys);
        let mut over = false;
        for row in rows.iter_mut() {
            if !row.aggregate {
                continue;
            }
            let ended = row.ended();
            let key = moved.map_or(&*row.keyexpr, |moved| moved.key);
            // One whose peer was told what the change leaves it saying is not matched against its key.
            if of(DeclaredKind::Subscriber)
                && (row.announced || !ended)
                && moved.is_none_or(|moved| moved.stands.is_some() != row.announced)
                && row.asks_for(key)
            {
                let now = moved.is_some_and(|moved| moved.stands.is_some())
                    || any_matches(subs, Some(&*row.keyexpr), face);
                if now != row.announced {
                    let word = now.then_some(false);
                    if !tell(
                        DeclaredKind::Subscriber,
                        row.aggregate_decl_id,
                        &row.keyexpr,
                        word,
                    ) {
                        return false;
                    }
                    row.announced = now;
                }
            }
            #[cfg(feature = "declare-queryable")]
            if of(DeclaredKind::Queryable)
                && (row.asks.told().is_some() || !ended)
                && moved.is_none_or(|moved| moved.may_change(row.asks.told()))
                && row.asks_for_queryable(key)
            {
                let now = queryable(&row.keyexpr, face);
                if now != row.asks.told() {
                    let kind = DeclaredKind::Queryable;
                    if !tell(kind, row.aggregate_decl_id, &row.keyexpr, now) {
                        return false;
                    }
                    row.asks.tell(now);
                }
            }
            over |= ended && !row.holds_told();
        }
        if over {
            rows.retain(|row| !row.ended() || row.holds_told());
        }
        true
    }

    /// Forget this peer's interests, because its
    /// session ended; see [`Self::forget_peer`]. Named for the interest plane's
    /// own callers.
    pub(crate) fn forget_interests(&mut self, keys: &P::Keys) {
        self.interests.forget(keys);
    }
}

/// The session's own subscribers, as the paths that deliver to them and answer for them read
/// them: the subscriptions and their patterns, the count that moves when one comes or goes, and
/// the sinks a sample on a key reaches (`docs/c-abi-l3-tables.md`, section 6). Implemented by the
/// subscriber table of both storage profiles ([`SubscriberTable`]) and by the session's one table
/// set ([`crate::session_tables::SessionTables`]), so a path written over it serves either.
pub trait LocalSubscribers {
    /// What a matching subscription is delivered through, with the context the dispatch is
    /// handed ([`SampleDelivery`]): the row's own record of its subscriber.
    type Sink;
    /// The id the table gives a subscription's row, which a delivery names it by.
    type RowId: Copy;
    /// The storage policy of the table of the key expressions the session declared, which
    /// `Self::own_space` is read under.
    type OwnPolicy: Storage;

    /// Our own id space, when the subscriptions are kept in the session's one table set, which
    /// holds the key expressions the session declared: what an `M=0` key of a peer's message is
    /// read against where no space is installed on the peer's side. `None` for a table of
    /// subscriptions alone.
    #[cfg(feature = "storage-profile")]
    fn own_space(&self) -> Option<crate::wireexpr_resolve::OwnSpace<'_, Self::OwnPolicy>> {
        None
    }

    /// The key ids every node of the deployment shares, which `Self::own_space` lends beside the
    /// session's rows, without those rows.
    #[cfg(all(feature = "shared-key-ids", feature = "storage-profile"))]
    fn key_ids_beside(&self) -> Option<&crate::shared_key_ids::KeyIds> {
        None
    }

    /// The keys an entity a peer declares is taken on, by the gate over the session's keys
    /// ([`KeyGate::declared_keys`]).
    fn declared_keys(&self) -> crate::key_gate::DeclaredKeys<'static>;

    /// A count that moves after every registration and retirement: an answer read off the
    /// subscriptions while this read the same still holds.
    fn epoch(&self) -> u64;

    /// The id the next subscription takes: every subscription registered from here on has an id
    /// at least this one.
    fn next_subscription_id(&self) -> u64;

    /// Hand `f` each subscription a peer through the face of `to` may be told of (its links
    /// admit `to`): its id, its pattern and the origins it hears.
    fn for_each_subscription(
        &self,
        to: FaceLink,
        f: &mut dyn FnMut(u64, &str, crate::locality::Locality),
    );

    /// Whether `f` holds for any subscription a peer through the face of `to` may be told of,
    /// asked in registration order until it does.
    fn any_subscription(
        &self,
        to: FaceLink,
        f: &mut dyn FnMut(u64, &str, crate::locality::Locality) -> bool,
    ) -> bool;

    /// The pattern of subscription `id`.
    fn pattern_of(&self, id: u64) -> Option<&str>;

    /// The entity id a declaration of the session takes (a subscription, or the aggregate
    /// declaration an interest is answered with), now handed out; `None` once every one has been.
    fn take_entity_id(&mut self) -> Option<u32>;

    /// Give back `id`, the last entity id [`Self::take_entity_id`] handed out, for a declaration
    /// refused after it was numbered, so the refusal spends no id where none was taken since.
    fn give_back_entity_id(&mut self, id: u32);

    /// Whether a subscription that hears what the session itself publishes intersects `key`.
    fn has_local_matching(&self, key: &str) -> bool;

    /// Whether a peer's subscriber Interest is kept, for its FUTURE half and its AGGREGATE form,
    /// as the session's `interest-future` policy says; where it is not, the Interest is answered
    /// by subscription and nothing of it is kept, as zenoh-pico's multicast answer is. `true`, the
    /// default, for a table told nothing.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    fn keeps_interests(&self) -> bool {
        true
    }

    /// Hand `deliver` the sink of each subscription whose pattern intersects `key` and whose
    /// origins admit a sample from the session itself (`local`) or from a peer, in the table's
    /// order: how many. The match is the receive path's: a key that came before at this
    /// [`Self::epoch`] is answered from what it matched then, and `repeats_previous` is the
    /// caller's word that `key` is the key of the call just before. No key gate is asked: a table
    /// that closes its key set gates and selects a peer's message before it matches one.
    fn fire_matching<D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        key: &str,
        local: bool,
        repeats_previous: bool,
        deliver: D,
    ) -> usize
    where
        Self: Sized;

    /// Deliver a message a peer sent on `key`: through the table's key gate, which may drop
    /// it or select its subscribers by the key's number, else to every subscription
    /// [`Self::fire_matching`] reaches from a peer. `class` is the row of the image's
    /// allowance the session found for the peer. How many sinks were handed it.
    fn deliver_from_peer<D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        key: &str,
        class: Option<ClassId>,
        how: PeerDelivery,
        deliver: D,
    ) -> usize
    where
        Self: Sized;

    /// What the delivery plan `plan` of `key`, kept in the row of the peer's alias of the key,
    /// names in these tables ([`crate::session_tables::SessionTables::read_plan`]): `None` from
    /// tables that plan nothing, a table of subscriptions alone, whose peers' messages walk it.
    fn read_plan(
        &self,
        _key: &str,
        _plan: &crate::session_tables::KeyPlan,
    ) -> Option<crate::session_tables::Planned> {
        None
    }

    /// [`Self::deliver_from_peer`] of a message read in place, on a key the peer declared and
    /// named by its id with no suffix, over what its delivery plan named as the message was read,
    /// `plan` ([`Self::read_plan`]): put to the key gate, then handed to the rows the plan names
    /// that hear it, with no pattern matched. Tables that plan nothing deliver as
    /// `deliver_from_peer` delivers a message read in place.
    fn deliver_from_peer_planned<D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        key: &str,
        class: Option<ClassId>,
        face: FaceLink,
        _plan: crate::session_tables::Planned,
        deliver: D,
    ) -> usize
    where
        Self: Sized,
    {
        self.deliver_from_peer(
            key,
            class,
            PeerDelivery {
                no_allocation: true,
                face,
                ..PeerDelivery::default()
            },
            deliver,
        )
    }

    /// The frame whose plain `Put`s were just delivered has no more records: `cx` is told of
    /// every row ([`SampleDelivery::end_plain_frame`]), matched or not.
    #[cfg(feature = "alloc")]
    fn end_plain_frame<X: SampleDelivery<Self::Sink, Self::RowId>>(&mut self, cx: &mut X)
    where
        Self: Sized;

    /// Deliver `sample`, which the session itself published, through `cx` to every subscription
    /// whose pattern intersects its key and whose origins admit the session's own messages: how
    /// many. zenoh-pico's `_z_session_deliver_push_locally`
    /// (`vendor/zenoh-pico/src/session/loopback.c` 70-100); whether the publisher's locality allows
    /// a local delivery at all is the caller's to ask first (`vendor/zenoh-pico/src/net/primitives.c`
    /// 198-202).
    fn local_publish<X: SampleDelivery<Self::Sink, Self::RowId>>(
        &mut self,
        cx: &mut X,
        sample: &SampleRef<'_>,
    ) -> usize
    where
        Self: Sized,
    {
        let mut turn = FanOut::begin();
        self.fire_matching(sample.keyexpr, true, false, |id, row| {
            cx.deliver(id, row, sample, turn);
            turn = FanOut::later();
        })
    }
}

/// How a message from a peer is delivered ([`LocalSubscribers::deliver_from_peer`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeerDelivery {
    /// The key is the key of the message delivered just before, to the same table: the next
    /// record of a frame naming the same key.
    pub repeats_previous: bool,
    /// The delivery may not allocate (the in-place receive path): a table whose match cache
    /// allocates a slot the first time it sees a key matches afresh instead.
    pub no_allocation: bool,
    /// The link of the face the message came in on: a row of a table several faces share
    /// hears it only when its links admit this one.
    pub face: FaceLink,
}

impl<C, P: Storage, I: EntityIdSource> LocalSubscribers for SubscriberTable<C, P, I> {
    type Sink = C;
    type RowId = SubscriptionId;
    type OwnPolicy = P;

    fn declared_keys(&self) -> crate::key_gate::DeclaredKeys<'static> {
        self.key_gate.declared_keys()
    }

    fn epoch(&self) -> u64 {
        self.epoch.get()
    }

    fn next_subscription_id(&self) -> u64 {
        // A spent source hands out no id, so no subscription is at or past one past the last.
        self.ids
            .next()
            .map_or(u64::from(u32::MAX).saturating_add(1), u64::from)
    }

    fn for_each_subscription(
        &self,
        to: FaceLink,
        f: &mut dyn FnMut(u64, &str, crate::locality::Locality),
    ) {
        for subscriber in self.subscribers.iter().filter(|row| row.links.admits(to)) {
            f(
                subscriber.id.as_u64(),
                &subscriber.pattern,
                subscriber.allowed_origin,
            );
        }
    }

    fn any_subscription(
        &self,
        to: FaceLink,
        f: &mut dyn FnMut(u64, &str, crate::locality::Locality) -> bool,
    ) -> bool {
        self.subscribers.iter().any(|subscriber| {
            subscriber.links.admits(to)
                && f(
                    subscriber.id.as_u64(),
                    &subscriber.pattern,
                    subscriber.allowed_origin,
                )
        })
    }

    fn pattern_of(&self, id: u64) -> Option<&str> {
        self.subscribers
            .iter()
            .find(|subscriber| subscriber.id.as_u64() == id)
            .map(|subscriber| &*subscriber.pattern)
    }

    fn take_entity_id(&mut self) -> Option<u32> {
        self.ids.take()
    }

    fn give_back_entity_id(&mut self, id: u32) {
        self.ids.give_back(id);
    }

    fn has_local_matching(&self, key: &str) -> bool {
        any_local_match(&self.subscribers, key)
    }

    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    fn keeps_interests(&self) -> bool {
        !self.drops_interests
    }

    fn fire_matching<D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        key: &str,
        local: bool,
        repeats_previous: bool,
        deliver: D,
    ) -> usize {
        fire_into_memoized(
            &mut self.subscribers,
            &mut self.memo,
            self.epoch.get(),
            key,
            HeardFrom::remote_through(!local, FaceLink::UNNAMED),
            repeats_previous,
            deliver,
        )
    }

    fn deliver_from_peer<D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        key: &str,
        class: Option<ClassId>,
        how: PeerDelivery,
        mut deliver: D,
    ) -> usize {
        match self.admission(key, true, class) {
            Admission::Refused => return 0,
            Admission::Numbered(id) => {
                if let Some(fired) = self.deliver_by_selection(id, key, how.face, &mut deliver) {
                    return fired;
                }
            }
            Admission::Matched => {}
        }
        let heard = HeardFrom::Peer(how.face);
        // A heap table's cache slot allocates the first time it sees a key (the key's text and
        // the list of what it matched): where that is not allowed the key is matched as text,
        // which costs the heap nothing. A fixed table's slots are already in place, so there the
        // cache costs no allocation and is used.
        if how.no_allocation && !P::ENFORCES_CAPACITY {
            return scan_subscribers(&mut self.subscribers, key, heard, deliver, |_| {})
                .unwrap_or(0);
        }
        fire_into_memoized(
            &mut self.subscribers,
            &mut self.memo,
            self.epoch.get(),
            key,
            heard,
            how.repeats_previous,
            deliver,
        )
    }

    #[cfg(feature = "alloc")]
    fn end_plain_frame<X: SampleDelivery<Self::Sink, Self::RowId>>(&mut self, cx: &mut X) {
        for subscriber in self.subscribers.iter_mut() {
            cx.end_plain_frame(subscriber.id, RowAccess::Held(&mut subscriber.sink));
        }
    }
}

impl<C> SubscriberRegistry<C, Profile> {
    /// New empty registry over an explicit sink backing `C`, of this build's storage
    /// profile. Subscriber ids start at 1 so 0 stays available as a sentinel "no
    /// subscription" value for any caller-side wrapper that needs one.
    ///
    /// R311gb-2b — the generic constructor (the no-`alloc` / MCU entry
    /// point, paired with [`register_sink`](SubscriberTable::register_sink)). AP
    /// callers use the inferring `new`
    /// shorthand, which fixes `C = BoxedSink`; this mirrors the std
    /// `HashMap::new` (default hasher) vs `with_hasher` split, so a bare
    /// `SubscriberRegistry::new()` resolves its type parameter without a
    /// turbofish. Defined for the profile alone, so it names its storage policy by
    /// itself; code generic over a policy builds a registry with `Default`.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

impl<C, P: Storage, I: EntityIdSource> SubscriberRegistry<C, P, I> {
    /// The peer's side of this registry, for a caller that wants its counters or
    /// its tables by name.
    pub fn peer(&self) -> crate::table_view::TableView<'_, SubscriberPeer<P>> {
        crate::table_view::TableView::new(&self.peer, &self.keys)
    }

    /// The two halves apart: the application's `SubscriberTable<C, P>` and the peer's `SubscriberPeer<P>`, for a caller
    /// that hands the second to a method of the first, as an answer to a peer must.
    pub fn split_mut(
        &mut self,
    ) -> (
        &mut SubscriberTable<C, P, I>,
        crate::table_view::TableViewMut<'_, SubscriberPeer<P>>,
    ) {
        (
            &mut self.table,
            crate::table_view::TableViewMut::new(&mut self.peer, &self.keys),
        )
    }

    /// [`SubscriberPeer::limit_interests_to`] for this registry's peer.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    pub fn limit_interests_to(&mut self, quota: crate::limits::MaxInboundSubInterestsHeld) {
        self.peer.limit_interests_to(quota);
    }

    /// [`SubscriberPeer::limit_aliases_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_aliases_to(&mut self, quota: crate::limits::MaxPeerKeyexprAliasesHeld) {
        self.peer.limit_aliases_to(quota);
    }

    /// [`SubscriberPeer::limit_keys_to`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn limit_peer_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.peer.limit_keys_to(quota);
    }

    /// Write into `answers` what the subscription table's moves since this registry's peer last
    /// looked owe it ([`TableViewMut::reconcile`](crate::table_view::TableViewMut)): a FUTURE
    /// declaration for each subscription registered after one of its interests, and the
    /// retraction of each announced aggregate no subscription stands for any more. A registration
    /// or a retirement owes the peer nothing until this is asked, which a session asks before
    /// every dispatch, so the answer is written where the session writes to its peer.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    pub fn reconcile(&mut self, answers: &dyn DeclareReplySink) {
        self.peer.reconcile(&self.keys, &self.table, answers);
    }

    /// [`SubscriberPeer::set_own_mapping_space`] for this registry's peer.
    #[cfg(feature = "alloc")]
    pub fn set_own_mapping_space(&mut self, space: SharedOwnMappingSpace)
    where
        P: Storage<OwnHandle = crate::session_tables::Present>,
    {
        self.peer.set_own_mapping_space(space);
    }

    /// [`SubscriberPeer::clear_own_mapping_space`] for this registry's peer.
    #[cfg(feature = "alloc")]
    pub fn clear_own_mapping_space(&mut self) {
        self.peer.clear_own_mapping_space();
    }

    /// [`SubscriberPeer::set_shared_key_ids`] for this registry's peer.
    #[cfg(feature = "shared-key-ids")]
    pub fn set_shared_key_ids(&mut self, ids: crate::shared_key_ids::KeyIds)
    where
        P: Storage<OwnHandle = crate::session_tables::Present>,
    {
        self.peer.set_shared_key_ids(ids);
    }

    /// [`SubscriberPeer::follow_link`] for this registry's peer.
    #[cfg(all(
        any(feature = "static-key-ids", feature = "shared-key-ids"),
        feature = "storage-profile"
    ))]
    pub fn follow_link(&mut self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        self.peer.follow_link(event);
    }

    /// `SubscriberPeer::mapping_spaces` for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn mapping_spaces(&self) -> MappingSpaces<'_, P> {
        self.peer.mapping_spaces(&self.keys)
    }

    /// `SubscriberPeer::resolve_inbound_mapping` for this registry's peer.
    #[cfg(feature = "alloc")]
    pub fn resolve_inbound_mapping(&self, id: crate::wire_id::ExprId) -> Option<String> {
        self.peer.resolve_inbound_mapping(&self.keys, id)
    }

    /// R231 — install this session's own zid (1..=16 bytes); see
    /// [`SubscriberPeer::set_own_zid_bytes`]. `false` for a length outside that
    /// range, with nothing changed.
    #[cfg(feature = "alloc")]
    pub fn set_own_zid(&mut self, zid: alloc::vec::Vec<u8>) -> bool {
        self.peer.set_own_zid_bytes(&zid)
    }

    /// [`SubscriberPeer::clear_own_zid`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn clear_own_zid(&mut self) {
        self.peer.clear_own_zid();
    }

    /// [`SubscriberPeer::own_zid`] for this registry's peer.
    #[cfg(feature = "storage-profile")]
    pub fn own_zid(&self) -> Option<&[u8]> {
        self.peer.own_zid()
    }

    /// [`Self::dispatch_record_answering`] of a peer answered nothing: what an Interest of its is
    /// answered with is dropped ([`crate::declare_reply_sink::Unanswered`]).
    #[cfg(all(feature = "storage-profile", wz_lent_records))]
    pub fn dispatch_record(&mut self, record: &crate::driver_loop::InPlaceRecord<'_, '_>)
    where
        C: SampleSink,
    {
        self.dispatch_record_answering(record, &crate::declare_reply_sink::Unanswered);
    }

    /// [`SubscriberTable::dispatch_record`] for this registry's peer, its Interests answered
    /// into `answers` where they are read.
    #[cfg(all(feature = "storage-profile", wz_lent_records))]
    pub fn dispatch_record_answering(
        &mut self,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        answers: &dyn DeclareReplySink,
    ) where
        C: SampleSink,
    {
        self.table.dispatch_record(
            crate::table_view::TableViewMut::new(&mut self.peer, &self.keys),
            record,
            answers,
        );
    }

    /// [`Self::dispatch_answering`] of a peer answered nothing: what an Interest of its is
    /// answered with is dropped ([`crate::declare_reply_sink::Unanswered`]).
    #[cfg(feature = "alloc")]
    pub fn dispatch(&mut self, message: &NetworkMessage, reliability: Reliability)
    where
        C: SampleSink,
    {
        self.dispatch_answering(message, reliability, &crate::declare_reply_sink::Unanswered);
    }

    /// [`SubscriberTable::dispatch`] for this registry's peer, its Interests answered into
    /// `answers` where they are read.
    #[cfg(feature = "alloc")]
    pub fn dispatch_answering(
        &mut self,
        message: &NetworkMessage,
        reliability: Reliability,
        answers: &dyn DeclareReplySink,
    ) where
        C: SampleSink,
    {
        self.table.dispatch(
            crate::table_view::TableViewMut::new(&mut self.peer, &self.keys),
            message,
            reliability,
            answers,
        );
    }

    /// [`SubscriberTable::respond_to_subscriber_interest_borrowed`] for this
    /// registry's peer.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    pub fn respond_to_subscriber_interest_borrowed(
        &mut self,
        ask: SubInterestAsk<'_>,
        answers: &dyn DeclareReplySink,
    ) -> usize {
        self.table.respond_to_subscriber_interest_borrowed(
            crate::table_view::TableViewMut::new(&mut self.peer, &self.keys),
            ask,
            answers,
        )
    }

    /// [`SubscriberPeer::set_shm_resolver`] for this registry's peer.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver(
        &mut self,
        resolver: alloc::boxed::Box<dyn crate::extshm::ShmResolver + Send + Sync>,
    ) {
        self.peer.set_shm_resolver(resolver)
    }

    /// [`SubscriberPeer::set_shm_resolver_shared`] for this registry's peer.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver_shared(
        &mut self,
        resolver: alloc::sync::Arc<dyn crate::extshm::ShmResolver + Send + Sync>,
    ) {
        self.peer.set_shm_resolver_shared(resolver)
    }

    /// [`SubscriberPeer::shm_unresolved_drops`] for this registry's peer.
    #[cfg(feature = "transport-shm")]
    pub fn shm_unresolved_drops(&self) -> u64 {
        self.peer.shm_unresolved_drops()
    }

    /// [`SubscriberPeer::set_shm_negotiated`] for this registry's peer.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_negotiated(&mut self, negotiated: bool) {
        self.peer.set_shm_negotiated(negotiated)
    }

    /// [`SubscriberPeer::set_shm_handoff`] for this registry's peer.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_handoff(
        &mut self,
        handoff: Option<alloc::boxed::Box<dyn crate::extshm::ShmHandoff>>,
    ) {
        self.peer.set_shm_handoff(handoff)
    }

    /// [`SubscriberPeer::set_shm_handoff_shared`] for this registry's peer.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_handoff_shared(
        &mut self,
        handoff: Option<alloc::sync::Arc<dyn crate::extshm::ShmHandoff>>,
    ) {
        self.peer.set_shm_handoff_shared(handoff)
    }

    /// [`SubscriberPeer::has_shm_handoff`] for this registry's peer.
    #[cfg(feature = "transport-shm")]
    pub fn has_shm_handoff(&self) -> bool {
        self.peer.has_shm_handoff()
    }

    /// [`SubscriberPeer::shm_negotiated`] for this registry's peer.
    #[cfg(feature = "transport-shm")]
    pub fn shm_negotiated(&self) -> bool {
        self.peer.shm_negotiated()
    }

    /// [`SubscriberPeer::shm_unnegotiated_drops`] for this registry's peer.
    #[cfg(feature = "transport-shm")]
    pub fn shm_unnegotiated_drops(&self) -> u64 {
        self.peer.shm_unnegotiated_drops()
    }

    /// [`SubscriberPeer::in_place_fallbacks`] for this registry's peer.
    #[cfg(all(
        feature = "storage-profile",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    pub fn in_place_fallbacks(&self) -> InPlaceFallbacks {
        self.peer.in_place_fallbacks()
    }

    /// [`SubscriberPeer::interest_refusals`] for this registry's peer.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    pub fn interest_refusals(&self) -> SubInterestRefusals {
        self.peer.interest_refusals()
    }
}

/// R311gb-2b — AP / `alloc`-profile convenience constructors on the TABLE. The
/// closure-taking `register` / `register_with_locality` wrappers live here (on
/// the `BoxedSink` instantiation only) because they heap-box the closure via
/// [`BoxedSink`]; a table with many peers registers through them as the
/// application, and writes nothing to any peer
/// (`SubscriberPeer::reconcile` does, from the epoch they bump).
#[cfg(feature = "alloc")]
impl SubscriberTable<BoxedSink> {
    /// New empty table backed by heap-boxed closures ([`BoxedSink`]).
    pub fn new() -> Self {
        Self::with_sink_backing()
    }
}

/// The closure-taking registrations of a table of heap-boxed closures, whatever count it numbers
/// its subscriptions from.
#[cfg(feature = "alloc")]
impl<I: EntityIdSource> SubscriberTable<BoxedSink, Profile, I> {
    /// [`SubscriberRegistry::register`] for a table: the closure is boxed and
    /// registered under [`Locality::Any`](crate::locality::Locality). It refuses
    /// as [`register_sink`](Self::register_sink) does, for the reason
    /// [`SubscriberRegistry::register`] gives.
    pub fn register(
        &mut self,
        keyexpr_pattern: &str,
        callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
    ) -> Result<SubscriptionId, RegisterError> {
        self.register_with_locality(keyexpr_pattern, crate::locality::Locality::Any, callback)
    }

    /// [`SubscriberRegistry::register_with_locality`] for a table.
    pub fn register_with_locality(
        &mut self,
        keyexpr_pattern: &str,
        allowed_origin: crate::locality::Locality,
        callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
    ) -> Result<SubscriptionId, RegisterError> {
        self.register_sink(keyexpr_pattern, allowed_origin, BoxedSink::new(callback))
    }
}

/// R311gb-2b — AP / `alloc`-profile convenience constructors. The
/// closure-taking `register` / `register_with_locality` wrappers live
/// here (on the `BoxedSink` instantiation only) because they heap-box
/// the closure via [`BoxedSink`]; the no-`alloc` profile registers a
/// consumer-supplied sink through the generic
/// [`register_sink`](SubscriberTable::register_sink) instead.
#[cfg(feature = "alloc")]
impl SubscriberRegistry<BoxedSink> {
    /// New empty AP registry backed by heap-boxed closures
    /// ([`BoxedSink`]). The inferring shorthand for
    /// [`with_sink_backing`](SubscriberRegistry::with_sink_backing):
    /// `SubscriberRegistry::new()` fixes `C = BoxedSink` so the
    /// closure-taking [`register`](Self::register) /
    /// [`register_with_locality`](Self::register_with_locality) wrappers
    /// are in reach without a turbofish.
    pub fn new() -> Self {
        Self::with_sink_backing()
    }

    /// Register a subscriber closure for a keyexpr pattern. The
    /// closure receives `&SampleRef<'_>` — the resolved keyexpr,
    /// SampleKind, payload bytes, and reliability (R311gb-2b: the seam
    /// accessor contract replaces the prior owned `&Sample`; this is
    /// the `feedback_signature_stability` wire-data principled
    /// exemption, taken so one registry backs both heap and no-heap
    /// profiles). The closure is heap-boxed via [`BoxedSink`].
    ///
    /// R223 — defaults [`Locality::Any`](crate::locality::Locality)
    /// so both session-local and remote-origin samples fire the
    /// closure. Use [`register_with_locality`](Self::register_with_locality)
    /// to restrict to one origin class.
    ///
    /// Admission to a bounded resource is a partial operation, so this
    /// returns what [`register_sink`](SubscriberTable::register_sink)
    /// returns on every backing. No backing makes it total: a fixed backing
    /// fills, and a growable one is held to the quota its creator stated
    /// ([`SubscriberTable::limit_to`]), which is a value the open path reads at
    /// run time and no type can see. A caller that knows its table admits the
    /// registration says so where it calls, with the reason it knows.
    pub fn register(
        &mut self,
        keyexpr_pattern: &str,
        callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
    ) -> Result<SubscriptionId, RegisterError> {
        self.register_with_locality(keyexpr_pattern, crate::locality::Locality::Any, callback)
    }

    /// R223 — variant of [`register`](Self::register) that pins the
    /// locality filter explicitly. Stores `allowed_origin` on the
    /// subscriber record; `dispatch_push`
    /// consults the filter before firing the closure.
    ///
    /// wz today treats every Push reaching `dispatch_push` as
    /// remote (no self-publish loopback). So a
    /// [`Locality::SessionLocal`](crate::locality::Locality)
    /// subscription registered now will not fire until a future
    /// round wires up loopback; this is the correct
    /// surface-mirrors-zenoh-pico shape, not a bug.
    ///
    /// It refuses as [`register`](Self::register) does.
    pub fn register_with_locality(
        &mut self,
        keyexpr_pattern: &str,
        allowed_origin: crate::locality::Locality,
        callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
    ) -> Result<SubscriptionId, RegisterError> {
        self.register_sink(keyexpr_pattern, allowed_origin, BoxedSink::new(callback))
    }
}

// R311du — the test module gates on the full pub/sub data-plane feature
// union it exercises: codec-push (Push records), codec-declare
// (DeclareVariant + absorb_declare peer-keyexpr-table population),
// codec-response-final (NetworkMessage::ResponseFinal), and the
// pubsub-{put,delete,attachment,timestamp} dispatch arms. The workspace
// lane (cargo test --workspace) runs these because wz-runtime-tokio's
// default features enable all of them; the explicit `-p wz-session-core`
// C1d lane enumerates the same union so the coverage is non-implicit
// (R311ds-c1c precedent).
// Shared Push builders for BOTH test modules below. The `mod tests`
// suite requires put+delete (+ more), while `mod decode_isolation_tests`
// requires put XOR delete — disjoint gates, so neither can host helpers
// the other reaches. This module's gate is the EXACT union of the two
// consumer gates (codec-push factored out) so it compiles iff at least
// one consumer does — no dead-code arm, no `#[allow]`.
#[cfg(all(
    test,
    feature = "codec-push",
    any(
        all(
            feature = "codec-declare",
            feature = "codec-response-final",
            feature = "pubsub-put",
            feature = "pubsub-delete",
            feature = "pubsub-attachment",
            feature = "pubsub-timestamp"
        ),
        all(feature = "pubsub-put", not(feature = "pubsub-delete")),
        all(not(feature = "pubsub-put"), feature = "pubsub-delete"),
    )
))]
mod push_fixtures {
    use super::*;
    use wz_codecs::lent::{Push, Wireexpr, WireexprLocal, WireexprVariant};

    /// A Put-bodied Push for `suffix` (literal local wireexpr, id=0).
    /// `Push::default()` already carries a `CodecZenohMsgPut` body, so the
    /// keyexpr is the only field overridden. Constructible regardless of
    /// `pubsub-put` — that feature gates the dispatch consumer, not the
    /// `codec-push` wire variant.
    pub(super) fn push_with_keyexpr(suffix: &str) -> PushOwned {
        Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 0,
                    suffix_len: Some(suffix.len() as u64).into(),
                    suffix: Some(sce_forge_runtime::codec::Text::try_from(suffix).unwrap()).into(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// A Del-bodied Push for `suffix`. Constructible regardless of
    /// `pubsub-delete` (same reason as [`push_with_keyexpr`]).
    pub(super) fn push_with_del_body(suffix: &str) -> PushOwned {
        let mut push = push_with_keyexpr(suffix);
        push.body = PushOwnedVariant::CodecZenohMsgDel(
            wz_codecs::lent::MsgDel::default()
                .try_into_owned_in::<crate::wire::WireStorage>()
                .unwrap(),
        );
        push
    }
}

#[cfg(all(
    test,
    feature = "codec-push",
    feature = "codec-declare",
    feature = "codec-response-final",
    feature = "pubsub-put",
    feature = "pubsub-delete",
    feature = "pubsub-attachment",
    feature = "pubsub-timestamp"
))]
mod tests {
    use super::push_fixtures::{push_with_del_body, push_with_keyexpr};
    use super::*;
    use hashbrown::HashMap;
    // no_std test prelude: the std prelude (String / Vec / Box / vec!)
    // is absent here, so the alloc-provided forms are imported
    // explicitly. `.to_vec()` needs no import (inherent slice method
    // once alloc is linked).
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    // Fixtures build the borrowed codec views then `.into_owned()` at the
    // dispatch boundary (`NetworkMessage::*` carriers store `*Owned`).
    use wz_codecs::lent::{Push, Wireexpr, WireexprNonlocal, WireexprVariant};

    /// An own zid of all zero bytes is none, as one cleared is; one set reads back its bytes.
    /// Turned red by `OwnZid::held` reading a length of zero as a zid.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn an_own_zid_of_zero_bytes_is_none() {
        // SAFETY: sixteen bytes and a length, all integers.
        let zeroed: OwnZid = unsafe { core::mem::zeroed() };
        assert_eq!(zeroed.held(), None);
        assert_eq!(OwnZid::NONE.held(), None);
        let set = OwnZid::of(&[1, 2, 3]).unwrap();
        assert_eq!(set.held(), Some(&[1_u8, 2, 3][..]));
    }

    /// A match memory of the region policy, whose tables hold no values, is made no slot whatever
    /// its creator states, so every key is matched by the scan. Turned red by a region memory that
    /// holds a slot.
    #[test]
    fn a_region_match_memory_is_made_no_slot() {
        let mut memo = MatchMemo::<crate::bounded::Region>::new(8);
        memo.make_slots(8);
        assert_eq!(memo.slot_count(), 0);
        assert!(memo.slots.is_empty());
    }

    /// A match memory of all zero bytes remembers no answer; one answered remembers its slot until
    /// it forgets it. Turned red by `last_answer` reading a zero `last_at` as slot 0.
    #[test]
    fn a_match_memory_of_zero_bytes_remembers_no_answer() {
        // SAFETY: `MatchMemo` is `ZeroEmpty`.
        let mut memo: MatchMemo<crate::bounded::Region> = unsafe { core::mem::zeroed() };
        assert_eq!(memo.last_answer(), None);
        assert_eq!(memo.slot_count(), 0);
        memo.answered_by(0);
        assert_eq!(memo.last_answer(), Some(0));
        memo.last_at = 0;
        assert_eq!(memo.last_answer(), None);
    }

    #[test]
    fn dispatch_fires_callback_on_matching_keyexpr() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        let _id = registry
            .register("topic/a", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("topic/a");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "matching keyexpr fires the callback exactly once"
        );
    }

    /// A peer's push reaches the session's one table set by the same receive path: the peer's
    /// side resolves the key and the table set matches it.
    #[test]
    fn a_peers_push_reaches_the_table_set_through_the_peers_side() {
        use crate::session_tables::{KeyForm, RowCallbacks};
        enum Boxed {}
        impl RowCallbacks for Boxed {
            type Subscriber = BoxedSink;
            type Queryable = u32;
            type LivelinessSubscriber = u32;
            type Matching = u32;
            type Reply = u32;
            type Latch = crate::row_callback::NoCalls;
            type QueryablePresence = crate::session_tables::Present;
            type LivelinessPresence = crate::session_tables::Present;
            type FilterPresence = crate::session_tables::Present;
            type GetPresence = crate::session_tables::Present;
            type Told = crate::session_tables::told::Untold;
            type GetLegs = crate::get_legs::OwedLegs<1, 2>;
            type Published<Row> = crate::session_tables::Unpublished;
        }
        let counter = Arc::new(AtomicUsize::new(0));
        let counted = counter.clone();
        let mut tables = crate::built_tables::of_build::<Boxed>();
        tables
            .declare_subscriber(
                "topic/a",
                crate::locality::Locality::Any,
                KeyForm::default(),
                BoxedSink::new(move |_| {
                    counted.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .expect("a table of the build's bound has room");
        let mut peer: SubscriberPeer = SubscriberPeer::default();
        peer.dispatch(
            &Default::default(),
            &mut *tables,
            &mut (),
            &NetworkMessage::Push(Box::new(push_with_keyexpr("topic/a"))),
            Reliability::Reliable,
            &crate::declare_reply_sink::Unanswered,
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
        peer.dispatch(
            &Default::default(),
            &mut *tables,
            &mut (),
            &NetworkMessage::Push(Box::new(push_with_keyexpr("topic/b"))),
            Reliability::Reliable,
            &crate::declare_reply_sink::Unanswered,
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
        assert_eq!(counter.load(Ordering::SeqCst), 1, "the matching key, once");
    }

    /// A peer's push reaches a subscriber restricted to some links only through a face whose link
    /// the restriction names: the side hands the table the face it was told it is.
    #[cfg(feature = "link-sets")]
    #[test]
    fn a_peers_push_reaches_a_restricted_subscriber_only_through_a_named_face() {
        use crate::link_restriction::{FaceLink, LinkRestriction, LinkSlot, RowLinks};
        let counter = Arc::new(AtomicUsize::new(0));
        let counted = counter.clone();
        let mut table = SubscriberTable::<BoxedSink>::new();
        table
            .register_sink_linked(
                "topic/a",
                crate::locality::Locality::Any,
                RowLinks::of(LinkRestriction::only([2]).expect("one slot")),
                BoxedSink::new(move |_| {
                    counted.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .expect("an empty table has room");
        let mut peer: SubscriberPeer = SubscriberPeer::default();
        let push = || NetworkMessage::Push(Box::new(push_with_keyexpr("topic/a")));
        peer.dispatch(
            &Default::default(),
            &mut table,
            &mut (),
            &push(),
            Reliability::Reliable,
            &crate::declare_reply_sink::Unanswered,
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "a face with no link named"
        );
        peer.set_face_link(FaceLink::of(LinkSlot::new(1)));
        peer.dispatch(
            &Default::default(),
            &mut table,
            &mut (),
            &push(),
            Reliability::Reliable,
            &crate::declare_reply_sink::Unanswered,
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "a link the set does not name"
        );
        peer.set_face_link(FaceLink::of(LinkSlot::new(2)));
        peer.dispatch(
            &Default::default(),
            &mut table,
            &mut (),
            &push(),
            Reliability::Reliable,
            &crate::declare_reply_sink::Unanswered,
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
        assert_eq!(counter.load(Ordering::SeqCst), 1, "the link the set names");
        assert_eq!(peer.face_link(), FaceLink::of(LinkSlot::new(2)));
    }

    /// R2662 (open-debt item 763) — A WILDCARD-ADDRESSED PUT REACHES A CONCRETE
    /// SUBSCRIBER. This is the witness for the delivery half of the migration
    /// the QUERY plane completed first.
    ///
    /// Before this round `fire_to_subscribers` compared the subscriber pattern
    /// against the arriving keyexpr as a LITERAL, so `topic/*` matched the
    /// subscriber `topic/*` character-for-character and reached `topic/a`
    /// NEVER. Upstream's subscriber rule is intersection, and such keys really
    /// do arrive: `wz_storage_wildcard_update_pico_interop` fires `demo/**`
    /// from a real zenoh-pico `z_put` and the storage plane applies it — so the
    /// sample crosses the node correctly and only LOCAL delivery dropped it.
    ///
    /// ⛔ THE SECOND ASSERTION IS WHY THIS IS NOT A WIDENING-BY-ACCIDENT: a
    /// wildcard that does NOT cover the subscriber must still not fire. A
    /// change that merely made intersection permissive would pass the first
    /// assertion and fail this one.
    #[test]
    fn dispatch_fires_a_concrete_subscriber_on_a_wildcard_addressed_put() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        let _id = registry
            .register("topic/a", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("topic/*");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "a `topic/*` PUT intersects the subscriber `topic/a`, so it must be \
             delivered; 0 here is the one-sided match this round replaced"
        );

        // NEGATIVE CONTROL — a wildcard under a DIFFERENT prefix stays out.
        let push = push_with_keyexpr("other/*");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "`other/*` does not intersect `topic/a`; intersection must not mean \
             'fires for any wildcard'"
        );
    }

    #[test]
    fn dispatch_skips_callback_on_non_matching_keyexpr() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        let _id = registry
            .register("topic/a", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("topic/b");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "non-matching keyexpr does not fire the callback"
        );
    }

    #[test]
    fn dispatch_fires_all_matching_subscribers_in_registration_order() {
        let mut registry = SubscriberRegistry::new();
        let log = Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));

        let log1 = log.clone();
        registry
            .register("topic/a", move |_push| {
                log1.lock().unwrap().push("first");
            })
            .expect("no quota is stated on this table");
        let log2 = log.clone();
        registry
            .register("topic/a", move |_push| {
                log2.lock().unwrap().push("second");
            })
            .expect("no quota is stated on this table");
        let log3 = log.clone();
        registry
            .register("topic/b", move |_push| {
                log3.lock().unwrap().push("other");
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("topic/a");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        let log = log.lock().unwrap();
        assert_eq!(
            log.as_slice(),
            &["first", "second"],
            "both topic/a callbacks fire in registration order, topic/b skipped"
        );
    }

    #[test]
    fn dispatch_skips_pushes_with_nonzero_mapping_id() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("topic/a", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        // Push referencing a DECLARE-established mapping id (no
        // inline suffix). The registry has no resolver for the id so
        // the dispatch path is a no-op — documented R98 scope limit.
        // R125c2: keyexpr is now a tagged-union; Nonlocal arm chosen
        // because a peer-declared mapping id is by definition not the
        // sender's local key (M=0 on wire ⇔ Nonlocal arm).
        let push = Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                    id: 7,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "non-zero mapping id pushes are filtered out (DECLARE table not modeled)"
        );
    }

    // ── R226 — reliability projection ──

    #[test]
    fn dispatch_reliable_records_reliable_on_sample() {
        let mut registry = SubscriberRegistry::new();
        let captured = Arc::new(std::sync::Mutex::new(None::<Reliability>));
        let captured_clone = captured.clone();
        registry
            .register("topic/a", move |sample| {
                *captured_clone.lock().unwrap() = Some(sample.reliability);
            })
            .expect("no quota is stated on this table");
        let push = push_with_keyexpr("topic/a");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(*captured.lock().unwrap(), Some(Reliability::Reliable));
    }

    #[test]
    fn dispatch_best_effort_records_best_effort_on_sample() {
        let mut registry = SubscriberRegistry::new();
        let captured = Arc::new(std::sync::Mutex::new(None::<Reliability>));
        let captured_clone = captured.clone();
        registry
            .register("topic/a", move |sample| {
                *captured_clone.lock().unwrap() = Some(sample.reliability);
            })
            .expect("no quota is stated on this table");
        let push = push_with_keyexpr("topic/a");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push)),
            Reliability::BestEffort,
        );
        assert_eq!(*captured.lock().unwrap(), Some(Reliability::BestEffort));
    }

    #[cfg(all(
        feature = "codec-frame",
        any(feature = "session-unicast", wz_group_frames)
    ))]
    #[test]
    fn dispatch_iteration_event_projects_frame_reliable_bool_to_sample() {
        let mut registry = SubscriberRegistry::new();
        let captured = Arc::new(std::sync::Mutex::new(None::<Reliability>));
        let captured_clone = captured.clone();
        registry
            .register("topic/a", move |sample| {
                *captured_clone.lock().unwrap() = Some(sample.reliability);
            })
            .expect("no quota is stated on this table");
        let push = push_with_keyexpr("topic/a");
        let outcome = crate::driver_loop::DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: false,
            sn: 0,
            messages: vec![NetworkMessage::Push(Box::new(push))],
            has_ext: false,
        };
        // A build that lends every record hands the Push lent, taken by its kind.
        crate::driver_loop::deliver_frame(&outcome, |event| {
            if let crate::driver_loop::IterationEvent::InPlace(record) = event {
                registry.dispatch_record(&record);
            }
        });
        assert_eq!(
            *captured.lock().unwrap(),
            Some(Reliability::BestEffort),
            "FramePayload.reliable=false must project to Sample.reliability=BestEffort"
        );
    }

    /// A publication's Request, a Put or a Del body, reaches the subscribers its key matches as
    /// the Push of that body does, of the body's kind, whether the receive copies the record or
    /// lends it where its frame lies, and a key the subscriber does not match reaches no one.
    /// Turned red by a subscriber side that takes a Request for no sample, the publication then
    /// lost though its sender is answered.
    #[cfg(all(feature = "codec-request", feature = "request-put-del"))]
    #[test]
    fn a_publications_request_reaches_the_subscribers_as_its_push_does() {
        let request = |rid, push| {
            NetworkMessage::Request(Box::new(
                crate::network_message::request_publication::request_of(rid, push),
            ))
        };
        let messages = || {
            vec![
                request(1, push_with_keyexpr("topic/a")),
                request(2, push_with_del_body("topic/b")),
                request(3, push_with_keyexpr("elsewhere/c")),
            ]
        };
        let expected = [
            (crate::sample_kind::SampleKind::Put, String::from("topic/a")),
            (crate::sample_kind::SampleKind::Del, String::from("topic/b")),
        ];
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut registry = SubscriberRegistry::new();
        let into = heard.clone();
        registry
            .register("topic/**", move |sample| {
                into.lock()
                    .unwrap()
                    .push((sample.kind, sample.keyexpr.to_string()));
            })
            .expect("no quota is stated on this table");
        for message in messages() {
            registry.dispatch(&message, Reliability::Reliable);
        }
        assert_eq!(*heard.lock().unwrap(), expected, "copied");
        #[cfg(all(
            feature = "codec-frame",
            feature = "rx-push",
            any(feature = "session-unicast", wz_group_frames)
        ))]
        {
            heard.lock().unwrap().clear();
            let outcome = crate::driver_loop::DriverLoopOutcome::FramePayload {
                priority: crate::qos::Priority::DEFAULT,
                reliable: true,
                sn: 0,
                messages: messages(),
                has_ext: false,
            };
            crate::driver_loop::deliver_frame(&outcome, |event| {
                if let crate::driver_loop::IterationEvent::InPlace(record) = event {
                    registry.dispatch_record(&record);
                }
            });
            assert_eq!(*heard.lock().unwrap(), expected, "lent");
        }
    }

    /// A publication's Request counts as no Push left untaken on the copying path either, whether
    /// a subscriber takes it or none does, while the Push of the same body that none takes counts
    /// one. Turned red by a Request arm that returns the count of the Push it reads it as.
    #[cfg(all(feature = "codec-request", feature = "request-put-del"))]
    #[test]
    fn a_publications_request_counts_as_no_untaken_push_when_copied() {
        use crate::network_message::request_publication::request_of;
        let counter = Arc::new(AtomicUsize::new(0));
        let counted = counter.clone();
        let mut table = SubscriberTable::<BoxedSink>::new();
        table
            .register_sink(
                "topic/a",
                crate::locality::Locality::Any,
                BoxedSink::new(move |_| {
                    counted.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .expect("an empty table has room");
        let mut peer: SubscriberPeer = SubscriberPeer::default();
        let mut untaken = |message: NetworkMessage| {
            peer.dispatch(
                &Default::default(),
                &mut table,
                &mut (),
                &message,
                Reliability::Reliable,
                &crate::declare_reply_sink::Unanswered,
                (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
            )
        };
        let request =
            |rid, key| NetworkMessage::Request(Box::new(request_of(rid, push_with_keyexpr(key))));
        assert_eq!(untaken(request(1, "topic/a")), 0, "taken");
        assert_eq!(untaken(request(2, "topic/b")), 0, "taken by none");
        assert_eq!(
            untaken(NetworkMessage::Push(Box::new(push_with_keyexpr("topic/b")))),
            1,
            "CONTROL: the Push none takes"
        );
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "the subscribed key, once"
        );
    }

    /// A publication's Request the lent form does not represent is handed as the owned Push of
    /// its body: its key, its chain and its Put or Del under the Push's kind, read where the
    /// Request's reader left them. Turned red by a projection of the Request that hands none, or
    /// one of another body or key.
    #[cfg(all(
        wz_request_publication,
        feature = "alloc",
        not(feature = "rx-lent-only")
    ))]
    #[test]
    fn a_publications_request_projects_to_the_push_of_its_body() {
        use crate::network_message::request_publication::request_of;
        use crate::network_message::{Publication, RequestRead};
        use sce_forge_runtime::codec::SceCursor;
        for push in [push_with_keyexpr("topic/a"), push_with_del_body("topic/b")] {
            let expected = push.try_as_borrowed().expect("a view").encode_to_vec();
            let wire = request_of(7, push)
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec();
            let view = wz_codecs::request::RequestView::decode(&mut SceCursor::new(&wire))
                .expect("the record decodes");
            let read = RequestRead { view, wire: &wire };
            let owned = Publication::Request(&read)
                .owned()
                .expect("a publication's Request projects to its Push");
            assert_eq!(
                owned.try_as_borrowed().expect("a view").encode_to_vec(),
                expected
            );
        }
    }

    #[test]
    fn reliability_from_reliable_bool_matches_canonical_pairing() {
        assert_eq!(Reliability::from_reliable_bool(true), Reliability::Reliable);
        assert_eq!(
            Reliability::from_reliable_bool(false),
            Reliability::BestEffort
        );
    }

    #[test]
    fn dispatch_ignores_non_push_messages() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("topic/a", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        // R98 scope routes Push only. ResponseFinal (or any other
        // variant) flowing through dispatch must not invoke any
        // subscriber callback.
        use wz_codecs::lent::ResponseFinal;
        registry.dispatch(
            &NetworkMessage::ResponseFinal(
                ResponseFinal::default()
                    .try_into_owned_in::<crate::transport_profile::TransportStorage>()
                    .unwrap(),
            ),
            Reliability::Reliable,
        );

        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "non-Push variants do not fire subscriber callbacks in R98 scope"
        );
    }

    // ── R100 wildcard matcher behaviour ──

    #[test]
    fn keyexpr_matches_literal_equality() {
        assert!(keyexpr_matches("home/temp", "home/temp"));
        assert!(!keyexpr_matches("home/temp", "home/humid"));
        assert!(!keyexpr_matches("home", "home/temp"));
        assert!(!keyexpr_matches("home/temp", "home"));
    }

    #[test]
    fn keyexpr_matches_single_chunk_wildcard() {
        // `*` matches exactly one chunk.
        assert!(keyexpr_matches("home/*/temp", "home/kitchen/temp"));
        assert!(keyexpr_matches("home/*/temp", "home/bedroom/temp"));
        // The wildcard does NOT match zero chunks.
        assert!(!keyexpr_matches("home/*/temp", "home/temp"));
        // The wildcard does NOT span chunk boundaries.
        assert!(!keyexpr_matches("home/*/temp", "home/kitchen/sub/temp"));
    }

    #[test]
    fn keyexpr_matches_double_star_zero_or_more() {
        // `**` matches zero chunks.
        assert!(keyexpr_matches("home/**", "home"));
        // `**` matches one chunk.
        assert!(keyexpr_matches("home/**", "home/temp"));
        // `**` matches many chunks.
        assert!(keyexpr_matches("home/**", "home/kitchen/temp/c"));
        // `**` at the prefix.
        assert!(keyexpr_matches("**/temp", "home/kitchen/temp"));
        assert!(keyexpr_matches("**/temp", "temp"));
        // `**` in the middle.
        assert!(keyexpr_matches("home/**/temp", "home/temp"));
        assert!(keyexpr_matches("home/**/temp", "home/kitchen/temp"));
        assert!(keyexpr_matches("home/**/temp", "home/a/b/c/temp"));
        // Negative: literal suffix must still align.
        assert!(!keyexpr_matches("home/**/temp", "home/kitchen/humid"));
    }

    // ── R220 `$*` intra-chunk DSL matcher behaviour ──

    #[test]
    fn keyexpr_matches_dsl_prefix_suffix_anchors() {
        // `prefix$*suffix` anchors both ends: target must start with
        // "sensor_" and end with "_temp", with any (possibly empty)
        // bytes in between within the same chunk.
        assert!(keyexpr_matches("sensor_$*_temp", "sensor_room1_temp"));
        assert!(keyexpr_matches("sensor_$*_temp", "sensor__temp"));
        // Missing the required suffix → no match.
        assert!(!keyexpr_matches("sensor_$*_temp", "sensor_room1_humid"));
        // Missing the required prefix → no match.
        assert!(!keyexpr_matches("sensor_$*_temp", "device_room1_temp"));
    }

    #[test]
    fn keyexpr_matches_dsl_leading_only_floats_prefix() {
        // `$*foo` lets the leading sub-part float; target need only
        // end with "foo".
        assert!(keyexpr_matches("$*foo", "barfoo"));
        assert!(keyexpr_matches("$*foo", "foo"));
        // Target lacks the required suffix.
        assert!(!keyexpr_matches("$*foo", "barfo"));
    }

    #[test]
    fn keyexpr_matches_dsl_trailing_only_floats_suffix() {
        // `foo$*` lets the trailing sub-part float; target need only
        // start with "foo".
        assert!(keyexpr_matches("foo$*", "foobar"));
        assert!(keyexpr_matches("foo$*", "foo"));
        // Target lacks the required prefix.
        assert!(!keyexpr_matches("foo$*", "fobar"));
    }

    #[test]
    fn keyexpr_matches_dsl_multiple_dsl_in_order() {
        // Multiple `$*` in one chunk anchor sub-parts in order
        // without overlap, mirroring zenoh-pico's
        // _z_chunk_right_contains_all_stardsl_subchunks_of_left.
        assert!(keyexpr_matches("$*aa$*bb$*", "xxaaYYbbZZ"));
        // The order is enforced: "bb" before "aa" must not match.
        assert!(!keyexpr_matches("$*aa$*bb$*", "xxbbYYaaZZ"));
        // Overlap is rejected: two non-overlapping "foo" needed.
        assert!(keyexpr_matches("$*foo$*foo$*", "foofoo"));
        assert!(!keyexpr_matches("$*foo$*foo$*", "foofo"));
    }

    #[test]
    fn keyexpr_matches_dsl_does_not_cross_chunk_boundary() {
        // `foo$*bar` is bounded by the same `/` separator the pattern
        // chunk is, so the matching content for `$*` cannot span
        // across chunks. The target chunk that aligns with the
        // pattern chunk is `foobaz`; the next pattern chunk is `bar`
        // which must align with the next target chunk independently.
        assert!(!keyexpr_matches("home/foo$*bar", "home/foobaz/bar"));
        // Same chunk → match.
        assert!(keyexpr_matches("home/foo$*bar", "home/foobazbar"));
    }

    #[test]
    fn keyexpr_matches_dsl_chunk_alone_acts_like_single_star() {
        // A non-canonical `$*`-only chunk behaves like `*`: any
        // single-chunk target content matches at the matcher level.
        // After R221 the registry call sites canonicalize on register
        // so a registered `home/$*/temp` is stored as
        // `home/*/temp`; this test exercises the matcher
        // directly with the pre-canonical shape to document the
        // matcher's own fallback semantics for non-canonical input.
        assert!(keyexpr_matches("home/$*/temp", "home/kitchen/temp"));
        assert!(keyexpr_matches("home/$*/temp", "home/x/temp"));
        // Still does not span chunk boundaries.
        assert!(!keyexpr_matches("home/$*/temp", "home/a/b/temp"));
        // Still does not collapse to zero chunks.
        assert!(!keyexpr_matches("home/$*/temp", "home/temp"));
    }

    #[test]
    fn keyexpr_matches_dsl_combines_with_double_star() {
        // `**` traversal and intra-chunk `$*` interact orthogonally:
        // `**` consumes whole chunks, `$*` consumes intra-chunk
        // substrings within a single chunk.
        assert!(keyexpr_matches(
            "sensors/**/id_$*",
            "sensors/room1/sub1/id_42"
        ));
        assert!(keyexpr_matches("sensors/**/id_$*", "sensors/id_42"));
        // The literal in the DSL chunk must still align.
        assert!(!keyexpr_matches(
            "sensors/**/id_$*",
            "sensors/room1/value_42"
        ));
    }

    // ── R293 keyexpr_intersects — honest 2-pattern matcher ──
    //
    // `keyexpr_intersects(a, b)` returns true
    // iff at least one literal keyexpr exists that both `a` and `b`
    // would match. The function backs `has_matching` on the
    // RemoteQueryableRegistry and RemoteSubscriberRegistry; the
    // pre-R293 implementation used a bidirectional asymmetric
    // pattern-match approximation (peer-pattern over literal-query
    // OR query-pattern over literal-peer) that missed two-pattern
    // overlap cases such as `home/*/temp ∩ */sensor/temp`.

    #[test]
    fn intersect_literals_equal() {
        let a = "home/temp";
        let b = "home/temp";
        assert!(keyexpr_intersects(a, b));
    }

    #[test]
    fn intersect_literals_differ() {
        let a = "home/temp";
        let b = "home/door";
        assert!(!keyexpr_intersects(a, b));
        let c = "kitchen/temp";
        assert!(!keyexpr_intersects(a, c));
    }

    #[test]
    fn intersect_pattern_covers_literal_either_side() {
        // The pre-R293 asymmetric form caught these; the new matcher
        // must keep them green.
        let pat = "home/**";
        let lit = "home/temp";
        assert!(keyexpr_intersects(pat, lit));
        assert!(keyexpr_intersects(lit, pat));

        let mid_star = "sensors/*/temp";
        let exact = "sensors/room1/temp";
        assert!(keyexpr_intersects(mid_star, exact));
        assert!(keyexpr_intersects(exact, mid_star));
    }

    #[test]
    fn intersect_two_patterns_share_literal_via_mid_star() {
        // `home/*/temp ∩ */sensor/temp` shares `home/sensor/temp`
        // (and any `<x>/sensor/temp` for `<x> == home`). This is
        // the textbook two-pattern overlap case the pre-R293
        // approximation missed.
        let a = "home/*/temp";
        let b = "*/sensor/temp";
        assert!(keyexpr_intersects(a, b));
        assert!(keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_two_patterns_no_shared_literal() {
        // `home/* ∩ kitchen/*` share no literal: first chunk
        // disagrees on the literal anchor.
        let a = "home/*";
        let b = "kitchen/*";
        assert!(!keyexpr_intersects(a, b));
    }

    #[test]
    fn intersect_double_star_consumes_zero() {
        // `home/** ∩ home/temp` — `**` consumes zero on the empty
        // tail; `home/temp` exhausts after two chunks, `home/**`
        // consumes one chunk then `**` swallows the trailing
        // `temp` (or zero, depending on the recursion arm).
        let a = "home/**";
        let b = "home/temp";
        assert!(keyexpr_intersects(a, b));
        let c = "home";
        assert!(keyexpr_intersects(a, c));
        let d = "home/**";
        assert!(keyexpr_intersects(a, d));
    }

    #[test]
    fn intersect_double_star_both_sides_overlap_mid() {
        // `**/temp ∩ home/**` shares `home/temp` (and any
        // `home/<x>.../temp`).
        let a = "**/temp";
        let b = "home/**";
        assert!(keyexpr_intersects(a, b));
        assert!(keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_double_star_disjoint_anchors() {
        // `home/**/temp ∩ kitchen/**/temp` — literal anchors on
        // both sides disagree at position 0, no `**` shape can
        // bridge them.
        let a = "home/**/temp";
        let b = "kitchen/**/temp";
        assert!(!keyexpr_intersects(a, b));
    }

    #[test]
    fn intersect_double_star_match_anywhere() {
        // `**` alone is the zenoh match-everything pattern; it
        // intersects with every chunk shape.
        let star_star = "**";
        for ke in [
            "home/temp",
            "**",
            "*",
            "a/b/c/d/e",
            "sensors/$*",
            "home/*/door",
        ] {
            assert!(
                keyexpr_intersects(star_star, ke),
                "** should intersect with {ke}"
            );
            assert!(
                keyexpr_intersects(ke, star_star),
                "{ke} should intersect with ** (symmetric)"
            );
        }
    }

    #[test]
    fn intersect_dsl_one_side_matches_other_literal_chunk() {
        // `pre$*post ∩ prefix_post` — single-side $*; the DSL chunk
        // covers the literal chunk on the other side.
        let a = "a/pre$*post/b";
        let b = "a/prefix_post/b";
        assert!(keyexpr_intersects(a, b));
        assert!(keyexpr_intersects(b, a));
        // And a negative case: literal does not satisfy DSL anchors.
        let c = "a/wrongprefix_post/b";
        // `pre$*post` requires `pre` prefix and `post` suffix.
        assert!(!keyexpr_intersects(a, c));
    }

    #[test]
    fn intersect_dsl_both_sides_lead_trail_anchor() {
        // R296 closure: two-side `$*` is exact (not an
        // over-approximation) — equivalent to zenoh-pico's
        // intersects-mode chunk matcher. The lead/trail anchor
        // pair is both necessary and sufficient because middle
        // `$*`-separated sub-parts always interleave in a single
        // shared chunk literal.

        // `pre$*` ∩ `$*post` — shared literal `prepost` exists.
        let a = "pre$*";
        let b = "$*post";
        assert!(keyexpr_intersects(a, b));

        // Identical DSL chunks: trivially intersect.
        let c = "a$*b";
        let d = "a$*b";
        assert!(keyexpr_intersects(c, d));
    }

    #[test]
    fn intersect_dsl_both_sides_lead_anchor_mismatch_rejects() {
        // Lead anchors `A` vs `B` are byte-distinct (neither is a
        // prefix of the other) — no shared chunk literal possible.
        let a = "A$*Z";
        let b = "B$*Z";
        assert!(!keyexpr_intersects(a, b));
        assert!(!keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_dsl_both_sides_trail_anchor_mismatch_rejects() {
        // Trail anchors `A` vs `B` are byte-distinct — no shared
        // chunk literal.
        let a = "X$*A";
        let b = "X$*B";
        assert!(!keyexpr_intersects(a, b));
        assert!(!keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_dsl_both_sides_lead_prefix_compatible_accepts() {
        // Lead anchor `AB` extends `A` — the shorter is a prefix
        // of the longer. Shared literal exists (`AB...` family
        // covers both patterns when trails align).
        let a = "A$*Z";
        let b = "AB$*Z";
        assert!(keyexpr_intersects(a, b));
        assert!(keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_dsl_both_sides_trail_suffix_compatible_accepts() {
        // Trail anchor `BC` extends `C` — the shorter is a suffix
        // of the longer. Shared literal exists in the `...BC`
        // family (lead empties trivially align).
        let a = "$*C";
        let b = "$*BC";
        assert!(keyexpr_intersects(a, b));
        assert!(keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_dsl_both_sides_middle_sub_parts_always_fit() {
        // Middle sub-parts in arbitrary order on either side fit
        // in a shared chunk literal via alternating interleaving.
        // a = "$*A$*B$*"   — middles [A, B] in order
        // b = "$*B$*A$*"   — middles [B, A] in opposite order
        // Lead/trail both empty → compatible. Shared literal e.g.
        // "BABA" satisfies both pattern orderings.
        let a = "$*A$*B$*";
        let b = "$*B$*A$*";
        assert!(keyexpr_intersects(a, b));
        assert!(keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_dsl_both_sides_distinct_middles_accept() {
        // Distinct middle sub-parts on both sides ("ABC" vs
        // "XYZ") — shared chunk literal `ABCXYZ` (or any
        // concatenation) satisfies both. zenoh-pico matches the
        // outcome via the `right has $*` over-approximation
        // branch (line 156 of keyexpr_match_template.h).
        let a = "$*ABC$*";
        let b = "$*XYZ$*";
        assert!(keyexpr_intersects(a, b));
        assert!(keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_dsl_both_sides_lead_prefix_with_trail_suffix_overlap() {
        // Lead "AB" extends "A", trail "BA" extends "A" — both
        // anchor checks pass. Shared literal example: "ABA"
        // (a pattern: "AB" + "" + "A"; b pattern: "A" + "B" + "A").
        let a = "AB$*A";
        let b = "A$*BA";
        assert!(keyexpr_intersects(a, b));
        assert!(keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_dsl_both_sides_byte_overlap_lead_rejects() {
        // Lead "AB" and "AX" share the first byte 'A' but diverge
        // at the second byte. Neither is a prefix of the other —
        // no shared literal with both `AB` and `AX` prefixes.
        let a = "AB$*Z";
        let b = "AX$*Z";
        assert!(!keyexpr_intersects(a, b));
        assert!(!keyexpr_intersects(b, a));
    }

    #[test]
    fn intersect_symmetry_under_swap() {
        // Spot-check symmetry: every honest input pair should give
        // the same answer regardless of arg order.
        let cases: &[(&str, &str)] = &[
            ("home/temp", "home/temp"),
            ("home/*", "home/temp"),
            ("home/*/temp", "*/sensor/temp"),
            ("home/**", "home/temp"),
            ("**/temp", "home/**"),
            ("home/**/temp", "kitchen/**/temp"),
            ("**", "anything/at/all"),
            ("a/$*/b", "a/literal/b"),
        ];
        for &(lhs, rhs) in cases {
            assert_eq!(
                keyexpr_intersects(lhs, rhs),
                keyexpr_intersects(rhs, lhs),
                "symmetry must hold for {lhs} vs {rhs}",
            );
        }
    }

    // ── R221 canonicalization-on-register behaviour ──

    #[test]
    fn register_canonicalizes_lone_dollar_star_chunk_to_single_star() {
        // `home/$*/temp` is non-canonical; the registry should
        // canonicalize to `home/*/temp` on register so the stored
        // chunks behave identically to a peer's canonical wire form.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/$*/temp", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("home/kitchen/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "canonicalized `home/$*/temp` (== `home/*/temp`) matches single-chunk middle"
        );

        // Boundary check: still does not collapse to zero chunks.
        let push = push_with_keyexpr("home/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "canonicalized `*` does not match the zero-chunk case"
        );
    }

    /// R311y564 — this test used to assert the OPPOSITE, and asserting it is
    /// what kept the defect alive for the whole life of the canonizer.
    ///
    /// `home/**/*/temp` canonicalizes to `home/*/**/temp`: the `*` is
    /// REORDERED ahead of the `**`, not absorbed by it. The two say different
    /// things and this registry is where the difference is observable —
    /// `home/**/temp` matches `home/temp`, while `home/**/*/temp` requires at
    /// least one chunk in between. wz was absorbing, so every subscriber of
    /// this shape was silently WIDENED and received samples upstream would not
    /// have delivered.
    ///
    /// Both real references were probed and both reorder; see
    /// [`keyexpr_canon`](crate::keyexpr_canon::KeyexprDialect).
    #[test]
    fn register_canonicalizes_single_star_after_double_star() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/**/*/temp", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        // The zero-extra-chunk case must NOT match: one wild chunk is required.
        let push = push_with_keyexpr("home/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "`home/**/*/temp` requires at least one chunk between `home` and \
             `temp`; matching `home/temp` is the widening this canon rule fixed"
        );

        // One chunk, and more than one, both match.
        for target in ["home/a/temp", "home/a/b/temp"] {
            let push = push_with_keyexpr(target);
            registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        }
        assert_eq!(
            counter.load(Ordering::SeqCst),
            2,
            "`home/*/**/temp` matches one or more intervening chunks"
        );
    }

    #[test]
    fn register_canonicalizes_dsl_run_collapse() {
        // `home/$*$*$*foo` canonicalizes to `home/$*foo` via the
        // singleify pass; the DSL matcher then anchors the trailing
        // "foo" against the target chunk.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/$*$*$*foo", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("home/barfoo");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "canonicalized `$*foo` (post-singleify) matches the target's trailing 'foo'"
        );
    }

    #[test]
    fn register_falls_back_to_raw_on_invalid_pattern() {
        // Structurally invalid pattern (`?` is reserved) — the
        // registry should not panic; it should store the raw form
        // and emit a warning (not asserted here). The matcher will
        // simply never fire since no canonical wire keyexpr
        // contains `?`.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/foo?bar", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        // Registry accepted the registration without panicking.
        assert_eq!(registry.len(), 1);
        // Dispatch with a structurally valid keyexpr that does NOT
        // contain `?` — no callback fires.
        let push = push_with_keyexpr("home/foobar");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "invalid pattern stored raw does not spuriously match canonical traffic"
        );
    }

    // ── R223 Locality filter behaviour ──

    #[test]
    fn register_defaults_to_locality_any_and_fires_on_inbound() {
        // Default register() uses Locality::Any; inbound Pushes
        // (which wz treats as remote) fire the callback as they did
        // before R223. Regression guard for the default path.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/temp", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("home/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "Locality::Any default fires on inbound (remote) Push"
        );
    }

    #[test]
    fn register_with_locality_remote_fires_on_inbound() {
        // Locality::Remote is the canonical setting for the
        // wire-only subscription; inbound Pushes still fire because
        // they originate from the wire (== remote).
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register_with_locality("home/temp", Locality::Remote, move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("home/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "Locality::Remote fires for wire-arrived Push"
        );
    }

    #[test]
    fn register_with_locality_session_local_does_not_fire_on_inbound() {
        // Wire-arrived Push reaches dispatch_push with `is_remote =
        // true`; the locality predicate is therefore
        // `allows_remote()`, which is false for SessionLocal.
        // SessionLocal subscribers fire only through the
        // `local_publish` loopback path (R227) — never on inbound.
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register_with_locality("home/temp", Locality::SessionLocal, move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("home/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "Locality::SessionLocal suppresses wire-arrived (is_remote=true) Push"
        );
    }

    #[test]
    fn locality_filter_applies_per_subscriber_not_globally() {
        // Two subscribers on the same keyexpr — one Any, one
        // SessionLocal — share a registry. An inbound Push fires
        // exactly the Any one; the SessionLocal one is silent.
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        let any_counter = Arc::new(AtomicUsize::new(0));
        let local_counter = Arc::new(AtomicUsize::new(0));
        let any_clone = any_counter.clone();
        let local_clone = local_counter.clone();
        registry
            .register("home/temp", move |_push| {
                any_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry
            .register_with_locality("home/temp", Locality::SessionLocal, move |_push| {
                local_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("home/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            any_counter.load(Ordering::SeqCst),
            1,
            "Locality::Any subscriber fires on inbound"
        );
        assert_eq!(
            local_counter.load(Ordering::SeqCst),
            0,
            "Locality::SessionLocal subscriber does not fire on inbound"
        );
    }

    #[test]
    fn locality_filter_runs_before_keyexpr_match() {
        // Even when the keyexpr would match, locality must filter
        // first — a SessionLocal subscriber on a wildcard pattern
        // still does not fire on an inbound Push. Guards against
        // a future refactor that accidentally inverts the check
        // order.
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register_with_locality("**", Locality::SessionLocal, move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("home/kitchen/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "locality short-circuits before keyexpr match (`**` matches everything but is suppressed)"
        );
    }

    // ── R222 Push -> Sample projection behaviour ──

    fn push_with_payload(keyexpr: &str, payload: &[u8]) -> PushOwned {
        let mut push = push_with_keyexpr(keyexpr);
        if let PushOwnedVariant::CodecZenohMsgPut(ref mut put) = push.body {
            *put = crate::put_payload::inline(payload).unwrap();
        }
        push
    }

    #[test]
    fn dispatch_projects_put_push_into_sample_put_with_payload() {
        use crate::sample::SampleKind;
        use std::sync::Mutex;
        let mut registry = SubscriberRegistry::new();
        let captured = Arc::new(Mutex::new(None::<crate::sample::Sample>));
        let captured_clone = captured.clone();
        registry
            .register("home/temp", move |sample| {
                *captured_clone.lock().unwrap() = Some(Sample::from_record(sample));
            })
            .expect("no quota is stated on this table");

        let push = push_with_payload("home/temp", b"23.5");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        let observed = captured.lock().unwrap().clone().expect("callback fired");
        assert_eq!(observed.keyexpr, "home/temp");
        assert_eq!(observed.kind, SampleKind::Put);
        assert_eq!(observed.payload, b"23.5");
    }

    #[test]
    fn dispatch_projects_del_push_into_sample_del_with_empty_payload() {
        use crate::sample::SampleKind;
        use std::sync::Mutex;
        let mut registry = SubscriberRegistry::new();
        let captured = Arc::new(Mutex::new(None::<crate::sample::Sample>));
        let captured_clone = captured.clone();
        registry
            .register("clear/me", move |sample| {
                *captured_clone.lock().unwrap() = Some(Sample::from_record(sample));
            })
            .expect("no quota is stated on this table");

        let push = push_with_del_body("clear/me");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        let observed = captured.lock().unwrap().clone().expect("callback fired");
        assert_eq!(observed.keyexpr, "clear/me");
        assert_eq!(observed.kind, SampleKind::Del);
        assert!(
            observed.payload.is_empty(),
            "Del has no payload on the wire"
        );
    }

    #[test]
    fn dispatch_sample_keyexpr_carries_resolved_form_not_wire_id() {
        // Models the DECLARE-then-Push flow: peer declares mapping
        // id=7 → "sensors/room1/temp"; subsequent Push with id=7 +
        // suffix=None must surface Sample.keyexpr == the resolved
        // literal, NOT the raw id form.
        use std::sync::Mutex;
        let mut registry = SubscriberRegistry::new();
        let captured = Arc::new(Mutex::new(None::<String>));
        let captured_clone = captured.clone();
        registry
            .register("sensors/**", move |sample| {
                *captured_clone.lock().unwrap() = Some(sample.keyexpr.to_string());
            })
            .expect("no quota is stated on this table");

        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(7, "sensors/room1/temp"))),
            Reliability::Reliable,
        );
        let push = push_with_mapping_id(7, None);
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        let observed = captured.lock().unwrap().clone().expect("callback fired");
        assert_eq!(
            observed, "sensors/room1/temp",
            "Sample.keyexpr surfaces the resolved literal, not the mapping id"
        );
    }

    #[test]
    fn dispatch_fires_callback_on_wildcard_match() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("sensors/*/temp", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("sensors/room1/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "single-chunk `*` matches the target's middle chunk"
        );
    }

    #[test]
    fn dispatch_fires_callback_on_double_star_prefix() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/**", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let push = push_with_keyexpr("home/kitchen/sensor/c");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "`home/**` matches any descendant of `home`"
        );
    }

    #[test]
    fn dispatch_skips_callback_on_wildcard_mismatch() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("sensors/*/temp", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        // `sensors/temp` lacks the middle chunk that `*` requires.
        let push = push_with_keyexpr("sensors/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "`*` does not collapse to zero chunks"
        );
    }

    #[test]
    fn unregister_removes_subscriber_idempotently() {
        let mut registry = SubscriberRegistry::new();
        let id = registry
            .register("topic/a", |_push| {})
            .expect("no quota is stated on this table");
        assert_eq!(registry.len(), 1);
        assert!(registry.unregister(id));
        assert_eq!(registry.len(), 0);
        // Second call to unregister returns false (idempotent) and
        // does not panic.
        assert!(!registry.unregister(id));
    }

    /// A group member's keyexpr reaches the alias table under the member's tag, so another
    /// sender's same id reads nothing of it; one the member declared past the ids it may hold
    /// binds nothing and is counted with the declarations the table had no room for.
    #[cfg(all(
        feature = "session-multicast",
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "alloc",
        feature = "codec-declare",
        feature = "session-unicast",
    ))]
    #[test]
    fn a_members_keyexpr_binds_under_its_tag_and_one_past_its_bound_is_counted() {
        use crate::driver_loop::InPlaceRecord;
        let declare = wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                wz_codecs::lent::DeclKexpr {
                    id: 7,
                    keyexpr: wz_codecs::lent::Wireexpr {
                        body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                            id: 0,
                            suffix_len: Some(12).into(),
                            suffix: Some(
                                sce_forge_runtime::codec::Text::try_from("theirs/seven").unwrap(),
                            )
                            .into(),
                        }),
                    },
                    ..Default::default()
                },
            ),
            ..Default::default()
        }
        .encode_to_vec();
        let declare = wz_codecs::declare::DeclareView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&declare),
        )
        .expect("it decodes");
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Declare(&declare),
            true,
            0,
            crate::qos::Priority::DEFAULT,
        )
        .sent_by(3);
        let mut registry = SubscriberRegistry::new();
        registry.dispatch_record(&record);
        let spaces = registry.mapping_spaces();
        assert_eq!(
            spaces.from_sender(3).peer().get(&7),
            Some("theirs/seven"),
            "the member's alias is bound under its tag"
        );
        assert!(
            spaces.peer().get(&7).is_none(),
            "the one peer of a link reads nothing of a member's id"
        );
        let bound = crate::caps::MAX_MEMBER_KEYEXPRS;
        // A member that may declare every id is asked for some past a microcontroller's 16.
        let most = u16::try_from(bound.min(40)).expect("the bound fits an id");
        let mut declare = |id: u16| {
            let wire = fx::stamped(fx::declare(fx::decl_kexpr(id.into(), "theirs/more")))
                .try_as_borrowed()
                .expect("a borrowed view")
                .encode_to_vec();
            let declare = wz_codecs::declare::DeclareView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&wire),
            )
            .expect("it decodes");
            registry.dispatch_record(
                &InPlaceRecord::of_frame(
                    crate::driver_loop::RecordView::Declare(&declare),
                    true,
                    0,
                    crate::qos::Priority::DEFAULT,
                )
                .sent_by(3),
            );
            (
                registry.peer().alias_count(),
                registry.peer().alias_refusals(),
            )
        };
        // The id above is one of the member's.
        for id in 100..100 + most - 1 {
            assert_eq!(declare(id).1, 0, "id {id} is within the member's bound");
        }
        let one_more = if bound > 40 { (41, 0) } else { (bound, 1) };
        assert_eq!(
            declare(99),
            one_more,
            "past the member's bound: nothing bound, one refusal counted"
        );
        assert_eq!(
            declare(7),
            one_more,
            "CONTROL: an id it holds is declared again"
        );
    }

    // ── R121d DECLARE-resolver behaviour ──

    /// Build a Declare envelope carrying a DeclKexpr that maps
    /// `id` to the literal keyexpr suffix `s`. Models the wire
    /// shape zenoh-pico emits on `z_declare_keyexpr` when the
    /// argument is a string (no prefix mapping).
    fn declare_kexpr_literal(
        mapping_id: u64,
        s: &str,
    ) -> crate::transport_profile::owned::DeclareOwned {
        wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                wz_codecs::lent::DeclKexpr {
                    id: mapping_id,
                    keyexpr: wz_codecs::lent::Wireexpr {
                        body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                            id: 0,
                            suffix_len: Some(s.len() as u64).into(),
                            suffix: Some(sce_forge_runtime::codec::Text::try_from(s).unwrap())
                                .into(),
                        }),
                    },
                    ..Default::default()
                },
            ),
            ..Default::default()
        }
        .try_into_owned_in::<crate::transport_profile::TransportStorage>()
        .unwrap()
    }

    /// R2385 — a DeclKexpr whose declared keyexpr is itself SCOPED: `mapping_id`
    /// is bound to `scope`'s literal plus `suffix`.
    ///
    /// The arm is `WireexprLocal` because that is what wz's decoder produces for
    /// every inbound DeclKexpr — `out/wz-codecs/decl_kexpr.rs` passes the arm
    /// selector as the literal `0x1u8`, since the D_KEXPR header has no bit 6 to
    /// derive it from. So this is the wire shape, not a choice the fixture makes.
    fn declare_kexpr_scoped(
        mapping_id: u64,
        scope: crate::wire_id::ExprId,
        suffix: &str,
    ) -> crate::transport_profile::owned::DeclareOwned {
        wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                wz_codecs::lent::DeclKexpr {
                    id: mapping_id,
                    keyexpr: wz_codecs::lent::Wireexpr {
                        body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                            id: scope,
                            suffix_len: Some(suffix.len() as u64).into(),
                            suffix: Some(sce_forge_runtime::codec::Text::try_from(suffix).unwrap())
                                .into(),
                        }),
                    },
                    ..Default::default()
                },
            ),
            ..Default::default()
        }
        .try_into_owned_in::<crate::transport_profile::TransportStorage>()
        .unwrap()
    }

    fn undeclare_kexpr(mapping_id: u64) -> crate::transport_profile::owned::DeclareOwned {
        wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohUndeclKexpr(
                wz_codecs::lent::UndeclKexpr {
                    id: mapping_id,
                    ..Default::default()
                },
            ),
            ..Default::default()
        }
        .try_into_owned_in::<crate::transport_profile::TransportStorage>()
        .unwrap()
    }

    fn push_with_mapping_id(
        mapping_id: crate::wire_id::ExprId,
        inline_suffix: Option<&str>,
    ) -> PushOwned {
        Push {
            keyexpr: wz_codecs::lent::Wireexpr {
                body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                    id: mapping_id,
                    suffix_len: inline_suffix.map(|s| s.len() as u64).into(),
                    suffix: inline_suffix
                        .map(|s| sce_forge_runtime::codec::Text::try_from(s).unwrap())
                        .into(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// An `M=0` (`Mapping::Receiver`) aliased Push — the id names OUR space.
    /// This is what a zenoh peer emits for an id we declared, because
    /// `get_best_key` prefers `ctx.remote_expr_id` and stamps it
    /// `Mapping::Receiver` (`dispatcher/resource.rs:625`).
    fn push_with_own_mapping_id(
        mapping_id: crate::wire_id::ExprId,
        inline_suffix: Option<&str>,
    ) -> PushOwned {
        Push {
            keyexpr: wz_codecs::lent::Wireexpr {
                body: WireexprVariant::WireexprNonlocal(wz_codecs::lent::WireexprNonlocal {
                    id: mapping_id,
                    suffix_len: inline_suffix.map(|s| s.len() as u64).into(),
                    suffix: inline_suffix
                        .map(|s| sce_forge_runtime::codec::Text::try_from(s).unwrap())
                        .into(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// R311y739 — OUR id space as a bare table, installed on the registry.
    fn own_space(
        id: crate::wire_id::ExprId,
        literal: &str,
    ) -> alloc::sync::Arc<HashMap<crate::wire_id::ExprId, String>> {
        let mut t = HashMap::new();
        t.insert(id, literal.to_string());
        alloc::sync::Arc::new(t)
    }

    /// R311y739 — an `M=0` alias fires the subscriber registered against the
    /// literal WE declared for that id.
    ///
    /// THE DISCRIMINATOR is the peer declaration of the SAME id 4 under a
    /// different literal: if the resolver read the wrong space it would resolve
    /// `peer/only/temp` and fire the OTHER subscriber, so a swapped lookup is
    /// caught as a wrong fire rather than as silence.
    #[test]
    fn an_own_space_alias_fires_the_subscriber_that_matches_our_literal() {
        let mut registry = SubscriberRegistry::new();
        registry.set_own_mapping_space(own_space(4, "ours/temp"));

        let ours = Arc::new(AtomicUsize::new(0));
        let theirs = Arc::new(AtomicUsize::new(0));
        let (o, t) = (ours.clone(), theirs.clone());
        registry
            .register("ours/temp", move |_| {
                o.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry
            .register("peer/only/temp", move |_| {
                t.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        // The PEER declares id 4 too, under its own literal. Both spaces now
        // hold 4, which is the collision the mapping bit exists to resolve.
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(4, "peer/only/temp"))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_own_mapping_id(4, None))),
            Reliability::Reliable,
        );

        assert_eq!(
            ours.load(Ordering::SeqCst),
            1,
            "an M=0 alias names OUR space; id 4 is `ours/temp` there",
        );
        assert_eq!(
            theirs.load(Ordering::SeqCst),
            0,
            "reading the peer's space for an M=0 alias is the wrong-space read \
             -- it would have fired this subscriber instead",
        );
    }

    /// ANTI-VACUITY twin. With NO own space installed the same Push resolves
    /// nothing and fires nobody — so the test above is measuring the install,
    /// not merely that some table was consulted. This is also the pre-R311y739
    /// behaviour, i.e. the defect this round removed: the peer's traffic was
    /// silently dropped.
    #[test]
    fn without_an_installed_own_space_the_same_alias_fires_nobody() {
        let mut registry = SubscriberRegistry::new();
        let ours = Arc::new(AtomicUsize::new(0));
        let theirs = Arc::new(AtomicUsize::new(0));
        let (o, t) = (ours.clone(), theirs.clone());
        registry
            .register("ours/temp", move |_| {
                o.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry
            .register("peer/only/temp", move |_| {
                t.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(4, "peer/only/temp"))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_own_mapping_id(4, None))),
            Reliability::Reliable,
        );
        assert_eq!(ours.load(Ordering::SeqCst), 0);
        assert_eq!(
            theirs.load(Ordering::SeqCst),
            0,
            "no own space must mean NO resolution -- never a fallback read of \
             the peer's table, which holds id 4",
        );
    }

    /// The install is releasable, and releasing it restores the refusal. Pins
    /// that the two states are reachable in both directions from one registry,
    /// so a session re-init cannot leave a stale space answering for ids the
    /// new session never declared.
    #[test]
    fn clearing_the_own_space_restores_the_refusal() {
        let mut registry = SubscriberRegistry::new();
        registry.set_own_mapping_space(own_space(4, "ours/temp"));
        let ours = Arc::new(AtomicUsize::new(0));
        let o = ours.clone();
        registry
            .register("ours/temp", move |_| {
                o.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_own_mapping_id(4, None))),
            Reliability::Reliable,
        );
        assert_eq!(ours.load(Ordering::SeqCst), 1);

        registry.clear_own_mapping_space();
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_own_mapping_id(4, None))),
            Reliability::Reliable,
        );
        assert_eq!(
            ours.load(Ordering::SeqCst),
            1,
            "after clear, the same alias must resolve nothing again",
        );
    }

    /// The suffix composes on the `M=0` arm too: `ours/` + `temp`.
    #[test]
    fn an_own_space_alias_composes_its_inline_suffix() {
        let mut registry = SubscriberRegistry::new();
        registry.set_own_mapping_space(own_space(6, "ours/"));
        let fired = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        registry
            .register("ours/temp", move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_own_mapping_id(6, Some("temp")))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 1);
    }

    /// An `M=0` LITERAL (`id == 0`) consults no space at all, so it kept
    /// working before this round and must keep working now. The regression
    /// guard: the overwhelming majority of wire keyexprs take this path, and
    /// keying the refusal on the ARM rather than on `id != 0` would silence
    /// them all.
    #[test]
    fn an_own_space_literal_needs_no_install() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        registry
            .register("home/temp", move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_own_mapping_id(0, Some("home/temp")))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 1);
    }

    /// R311y750 (carry N38) — the peer half has ONE door out of this registry,
    /// and that door does not answer the pair's question.
    ///
    /// N38 carried a zero-caller accessor, `SubscriberRegistry`'s bare
    /// `peer_keyexpr_table()`, kept for "the caller that binds INTO the peer's
    /// space". No such caller could ever have existed: it lent a `&`, and the
    /// binding site reaches the field. What a zero-caller accessor costs is not
    /// the dead code — it is that the WEAKER of two doors stays in reach of a
    /// consumer who only wants to read something, and reading the peer half
    /// where the pair was needed is a confident wrong answer, not a miss.
    ///
    /// THE DISCRIMINATOR is that wrong answer made real: id 7 is declared by
    /// the peer as `theirs/seven` and by US as `ours/seven`. The narrow half
    /// yields the peer's literal; the pair, asked about an `M=0` alias for the
    /// same id, yields ours. A test that only checked "the table is readable"
    /// would pass with the two spaces swapped.
    #[test]
    fn the_peer_half_is_reachable_only_through_the_pair_and_cannot_answer_for_it() {
        let mut registry = SubscriberRegistry::new();
        registry.set_own_mapping_space(own_space(7, "ours/seven"));
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(7, "theirs/seven"))),
            Reliability::Reliable,
        );

        // ONE door: what `absorb_declare` bound is what the pair yields.
        assert_eq!(
            registry
                .mapping_spaces()
                .peer()
                .get(&7)
                .map(AsRef::<str>::as_ref),
            Some("theirs/seven"),
            "the pair's peer half IS the table the DeclKexpr absorb binds into",
        );
        // The single-id resolver reads that same table, so the two readers
        // cannot drift apart into two tables holding two answers.
        assert_eq!(
            registry.resolve_inbound_mapping(7).as_deref(),
            Some("theirs/seven"),
            "the single-id form names the PEER half by contract",
        );

        // The half is NOT the pair, and this is the half's whole hazard: an
        // `M=0` alias for the SAME id resolves in our space, which the peer
        // table neither holds nor can be asked about.
        let spaces = registry.mapping_spaces();
        assert!(spaces.has_own(), "the own space was installed above");
        let own_alias = push_with_own_mapping_id(7, None);
        assert_eq!(
            resolve_wireexpr_in(&own_alias.keyexpr.body, spaces).as_deref(),
            Some("ours/seven"),
            "an M=0 alias names OUR space; substituting the peer half here \
             would have answered `theirs/seven` with full confidence",
        );
    }

    /// A peer's `DeclareKeyExpr` id wider than an `ExprId` binds the id upstream
    /// narrows it to, so the scope a later message names finds it, and its
    /// `UndeclareKeyExpr` of the same wide id unbinds it.
    #[test]
    fn a_declared_id_wider_than_an_expr_id_binds_and_unbinds_the_narrowed_id() {
        let mut registry = SubscriberRegistry::new();
        let wide = (1u64 << 16) | 7;
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(wide, "theirs/seven"))),
            Reliability::Reliable,
        );
        assert_eq!(
            registry.resolve_inbound_mapping(7).as_deref(),
            Some("theirs/seven")
        );
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(undeclare_kexpr(wide))),
            Reliability::Reliable,
        );
        assert_eq!(registry.resolve_inbound_mapping(7), None);
    }

    /// R2385 — a peer declaring a mapping ROOTED IN A PREFIX WE DECLARED now
    /// binds, and the Push that follows fires the subscriber.
    ///
    /// This is zenoh's inbound reading of a D_KEXPR scope: `register_expr`
    /// resolves it through `Mapping::DEFAULT`, which is `Receiver`, so the scope
    /// names `FaceState::local_mappings` — the ids the RECEIVER declared. wz's
    /// decoder pins the `WireexprLocal` arm on this message (bit 6 of the
    /// D_KEXPR header is Reserved, so there is nothing to derive it from), which
    /// sent the lookup to the peer's table; id 4 is not there, so the whole
    /// declaration used to bind NOTHING and every later reference to id 9 went
    /// unresolved.
    ///
    /// THE DISCRIMINATOR is the second subscriber. If the scope had been read
    /// out of the peer's space the declaration would bind nothing and NEITHER
    /// callback fires, so a silent regression here reads as zero rather than as
    /// the wrong one — and the `theirs/temp` registration is what proves the
    /// resolution went to our space rather than to whichever table was
    /// non-empty.
    #[test]
    fn a_peer_mapping_scoped_on_a_prefix_we_declared_binds_and_fires() {
        let mut registry = SubscriberRegistry::new();
        registry.set_own_mapping_space(own_space(4, "ours/temp"));

        let ours = Arc::new(AtomicUsize::new(0));
        let theirs = Arc::new(AtomicUsize::new(0));
        let (o, t) = (ours.clone(), theirs.clone());
        registry
            .register("ours/temp/inner", move |_| {
                o.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry
            .register("theirs/temp/inner", move |_| {
                t.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        // The peer mints id 9 for "<the prefix you called 4>/inner".
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_scoped(9, 4, "/inner"))),
            Reliability::Reliable,
        );
        assert_eq!(
            registry.resolve_inbound_mapping(9).as_deref(),
            Some("ours/temp/inner"),
            "the scope names an id WE declared; before R2385 this bound nothing",
        );

        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_mapping_id(9, None))),
            Reliability::Reliable,
        );
        assert_eq!(ours.load(Ordering::SeqCst), 1);
        assert_eq!(theirs.load(Ordering::SeqCst), 0);
    }

    /// ANTI-VACUITY for the test above, and the pico reading kept intact: a
    /// scope naming an id THE PEER declared still resolves in the peer's space.
    ///
    /// pico decodes a D_KEXPR wireexpr with `remote_mapping = true` and stamps
    /// the peer token, so `_z_register_resource_inner` takes
    /// `peer->_remote_resources`. That is the arm wz always had; if R2385 had
    /// merely swapped which table it reads, this test breaks.
    #[test]
    fn a_peer_mapping_scoped_on_a_prefix_the_peer_declared_still_binds() {
        let mut registry = SubscriberRegistry::new();
        registry.set_own_mapping_space(own_space(4, "ours/temp"));
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(5, "theirs/temp"))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_scoped(9, 5, "/inner"))),
            Reliability::Reliable,
        );
        assert_eq!(
            registry.resolve_inbound_mapping(9).as_deref(),
            Some("theirs/temp/inner"),
        );
    }

    /// A scope BOTH spaces claim, under different literals, binds nothing.
    ///
    /// The wire has no bit to say which was meant — zenoh would take ours, pico
    /// the peer's — and a wrong base makes every later reference to id 9
    /// confidently wrong. Before R2385 this bound `theirs/temp/inner` without
    /// hesitating.
    #[test]
    fn a_scope_both_spaces_claim_differently_binds_nothing() {
        let mut registry = SubscriberRegistry::new();
        registry.set_own_mapping_space(own_space(4, "ours/temp"));
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(4, "theirs/temp"))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_scoped(9, 4, "/inner"))),
            Reliability::Reliable,
        );
        assert_eq!(
            registry.resolve_inbound_mapping(9),
            None,
            "two candidate bases and no bit to choose: bind nothing",
        );
        assert_eq!(
            registry.resolve_inbound_mapping(4).as_deref(),
            Some("theirs/temp"),
            "the ambiguous scope must not disturb the binding it read",
        );
    }

    #[test]
    fn declare_then_push_with_mapping_id_resolves_via_table() {
        // Models the zenoh-pico z_put flow: peer first declares
        // a literal keyexpr under mapping id 1, then publishes
        // referencing that id. The registry's resolver must
        // resolve id=1 to "demo/test" and fire the matching
        // subscriber.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("demo/test", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(1, "demo/test"))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_mapping_id(1, None))),
            Reliability::Reliable,
        );

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "Push referencing a declared mapping id must resolve via the table \
             and fire the matching subscriber"
        );
    }

    #[test]
    fn undeclare_removes_mapping_so_later_push_no_longer_resolves() {
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("demo/test", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(1, "demo/test"))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_mapping_id(1, None))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(undeclare_kexpr(1))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_mapping_id(1, None))),
            Reliability::Reliable,
        );

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "post-undeclare Push referencing the same id must not resolve / fire"
        );
    }

    #[test]
    fn push_with_mapping_id_and_inline_suffix_appends_to_base() {
        // The Zenoh mapping-id + optional inline suffix composition:
        // resolved keyexpr = table[id] + suffix.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/sensor/temp", move |_push| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(5, "home/sensor/"))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_mapping_id(5, Some("temp")))),
            Reliability::Reliable,
        );

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "Push id=5 + suffix=temp must resolve to 'home/sensor/temp' \
             via the base+suffix composition rule"
        );
    }

    // ── R237 resolve_inbound_mapping single-id accessor ──

    #[test]
    fn resolve_inbound_mapping_returns_none_for_unknown_id() {
        // A fresh registry has no peer-declared mappings; every id
        // queried must resolve to None. This pins the "absent =
        // None" contract so a future refactor that defaults a
        // missing slot to the empty string (silent mis-mapping)
        // surfaces here.
        let registry = SubscriberRegistry::new();
        assert_eq!(registry.resolve_inbound_mapping(0), None);
        assert_eq!(registry.resolve_inbound_mapping(1), None);
        assert_eq!(
            registry.resolve_inbound_mapping(crate::wire_id::ExprId::MAX),
            None
        );
    }

    #[test]
    fn resolve_inbound_mapping_returns_literal_after_decl_kexpr() {
        // After absorbing a `Declare(DeclKexpr(id=7, "home/temp"))`,
        // the resolver must return Some("home/temp") for id=7 and
        // None for every other id. The returned String is owned —
        // the caller may drop the registry borrow before further
        // use, matching the R234 outbound mirror contract.
        let mut registry = SubscriberRegistry::new();
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(7, "home/temp"))),
            Reliability::Reliable,
        );
        assert_eq!(
            registry.resolve_inbound_mapping(7),
            Some("home/temp".to_string()),
        );
        assert_eq!(registry.resolve_inbound_mapping(8), None);
    }

    #[test]
    fn resolve_inbound_mapping_returns_none_after_undecl_kexpr() {
        // `Declare(UndeclKexpr(id))` removes the entry; the
        // resolver must immediately reflect the retraction
        // (mirrors zenoh-pico's `_z_unregister_resource` flushing
        // `_z_session_t._remote_resources` so subsequent
        // resolutions miss).
        let mut registry = SubscriberRegistry::new();
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(7, "home/temp"))),
            Reliability::Reliable,
        );
        assert_eq!(
            registry.resolve_inbound_mapping(7),
            Some("home/temp".to_string()),
        );
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(undeclare_kexpr(7))),
            Reliability::Reliable,
        );
        assert_eq!(
            registry.resolve_inbound_mapping(7),
            None,
            "post-undeclare resolution must return None — the peer \
             retracted the mapping and any further reference is \
             unresolvable until a fresh DeclKexpr arrives"
        );
    }

    #[test]
    fn resolve_inbound_mapping_returns_latest_literal_on_redeclare() {
        // Two `DeclKexpr` records for the same id must overwrite
        // (latest-wins semantics) — mirrors zenoh-pico's
        // `_z_register_resource` accepting an overwrite without
        // raising an error. The resolver must reflect the latest
        // declared literal so an application-visible publish
        // routed under the same id lands on the new literal's
        // subscriber set rather than the stale one.
        let mut registry = SubscriberRegistry::new();
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(7, "home/temp"))),
            Reliability::Reliable,
        );
        registry.dispatch(
            &NetworkMessage::Declare(Box::new(declare_kexpr_literal(7, "home/humid"))),
            Reliability::Reliable,
        );
        assert_eq!(
            registry.resolve_inbound_mapping(7),
            Some("home/humid".to_string()),
            "second DeclKexpr(7) must overwrite the first literal"
        );
    }

    // ── R218 absorb_declare explicit-arm coverage ──

    /// R218 — every non-keyexpr `DeclareVariant` arm must be a
    /// no-op against the peer keyexpr alias table. Each arm is
    /// dispatched in isolation against a fresh registry; the
    /// table must remain empty. Failure here means a future
    /// codegen change accidentally routed a non-keyexpr arm
    /// through the keyexpr path, OR the explicit match acquired
    /// an erroneous side-effect on one of the no-op arms.
    #[test]
    fn absorb_declare_non_keyexpr_arms_leave_table_empty() {
        let keys = crate::bounded::InlineKeys;
        use wz_codecs::lent::{
            DeclFinal, DeclQueryable, DeclSubscriber, DeclToken, DeclareVariant, UndeclQueryable,
            UndeclSubscriber, UndeclToken,
        };

        let arms: Vec<(&str, DeclareVariant)> = vec![
            (
                "DeclSubscriber",
                DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriber::default()),
            ),
            (
                "UndeclSubscriber",
                DeclareVariant::CodecZenohUndeclSubscriber(UndeclSubscriber::default()),
            ),
            (
                "DeclQueryable",
                DeclareVariant::CodecZenohDeclQueryable(DeclQueryable::default()),
            ),
            (
                "UndeclQueryable",
                DeclareVariant::CodecZenohUndeclQueryable(UndeclQueryable::default()),
            ),
            (
                "DeclToken",
                DeclareVariant::CodecZenohDeclToken(DeclToken::default()),
            ),
            (
                "UndeclToken",
                DeclareVariant::CodecZenohUndeclToken(UndeclToken::default()),
            ),
            (
                "DeclFinal",
                DeclareVariant::CodecZenohDeclFinal(DeclFinal::default()),
            ),
            (
                "Default",
                DeclareVariant::Default {
                    // A tag within Declare's five bits that no arm names.
                    tag: wz_codecs::declare::DeclareUnknownTag::new(0x1F)
                        .expect("0x1F is no arm's tag of Declare"),
                    body: DeclFinal::default(),
                },
            ),
        ];

        for (name, body) in arms {
            let mut registry = SubscriberRegistry::new();
            // `absorb_declare` takes the owned variant; deep-copy the
            // borrowed test arm at the boundary.
            let body = body
                .try_into_owned_in::<crate::transport_profile::TransportStorage>()
                .unwrap();
            registry.peer.absorb_declare(
                &keys,
                &body,
                None::<&crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
                (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
            );
            assert!(
                registry.mapping_spaces().peer().is_empty(),
                "{name} arm must not mutate the peer keyexpr table"
            );
        }
    }

    // ── R227 Self-publish loopback (local_publish) ──

    #[test]
    fn local_publish_fires_any_locality_subscriber() {
        // Locality::Any subscribers fire on both wire-arrived and
        // loopback paths. The loopback path runs through
        // `fire_to_subscribers` with `is_remote = false`, which
        // selects `allows_local()` — true for `Any`.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/temp", move |_sample| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let sample = Sample::new_put("home/temp", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(fired, 1, "Any subscriber fires on loopback");
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn local_publish_fires_session_local_subscriber() {
        // Locality::SessionLocal is the canonical loopback-only
        // setting: `allows_local()` true, `allows_remote()` false. A
        // SessionLocal subscription was dormant pre-R227; R227
        // activates it through `local_publish`.
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register_with_locality("home/temp", Locality::SessionLocal, move |_sample| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let sample = Sample::new_put("home/temp", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(
            fired, 1,
            "Locality::SessionLocal fires on R227 loopback (is_remote=false)"
        );
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn local_publish_suppresses_remote_only_subscriber() {
        // Locality::Remote is the wire-only setting: `allows_remote()`
        // true, `allows_local()` false. A Remote subscriber must
        // never see a self-publish loopback Sample — mirrors
        // zenoh-pico's `_z_locality_allows_local(Z_LOCALITY_REMOTE)`
        // returning false.
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register_with_locality("home/temp", Locality::Remote, move |_sample| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let sample = Sample::new_put("home/temp", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(
            fired, 0,
            "Locality::Remote suppresses loopback (allows_local() == false)"
        );
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    // ── R311y788 — has_local_matching, the SESSION-LOCAL half of a
    // publisher's matching status. Each case pairs the predicate with the
    // delivery it is supposed to predict, so a divergence between "would
    // match" and "would fire" fails the test rather than passing quietly.

    #[test]
    fn has_local_matching_sees_a_session_local_subscriber() {
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        registry
            .register_with_locality("home/temp", Locality::SessionLocal, |_s| {})
            .expect("no quota is stated on this table");
        assert!(
            registry.has_local_matching("home/temp"),
            "a SessionLocal subscriber is a local matching target"
        );
        // The prediction agrees with the delivery.
        let sample = Sample::new_put("home/temp", b"1".to_vec());
        assert_eq!(registry.local_publish(&mut (), &sample.record()), 1);
    }

    /// A criterion of a session that counts none of its own subscribers (its `local-subscriber`
    /// policy off) sees none of them, whatever the publisher's destination admits, and one that
    /// counts them, as a criterion does unless told otherwise, sees the subscriber that hears the
    /// session. Red on `PublisherCriterion::matches_local` not reading `counts_own`.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_criterion_that_counts_no_own_subscriber_sees_none() {
        use crate::declare::subscriber::PublisherCriterion;
        use crate::locality::Locality;
        let mut table = SubscriberTable::<crate::sink::BoxedSink>::new();
        table
            .register_with_locality("home/temp", Locality::Any, |_s| {})
            .expect("no quota is stated on this table");
        for destination in [Locality::Any, Locality::SessionLocal] {
            let criterion = PublisherCriterion::new("home/*", destination).expect("a short key");
            assert!(criterion.counts_own, "{destination:?}");
            assert!(criterion.matches_local(&table), "{destination:?}");
            assert!(
                !criterion.counting_own(false).matches_local(&table),
                "{destination:?}: a session that counts none of its own sees none"
            );
        }
    }

    #[test]
    fn has_local_matching_ignores_a_remote_only_subscriber() {
        // The DISCRIMINATOR against reading the table alone: the entry is
        // there and intersects, and it still is not a local target, because
        // `local_publish` would not fire it (pico gates the local count on
        // `_z_locality_allows_local(sub->_allowed_origin)`).
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        registry
            .register_with_locality("home/temp", Locality::Remote, |_s| {})
            .expect("no quota is stated on this table");
        assert!(
            !registry.has_local_matching("home/temp"),
            "a Remote-only subscriber is not a target for its own session's publisher"
        );
        let sample = Sample::new_put("home/temp", b"1".to_vec());
        assert_eq!(
            registry.local_publish(&mut (), &sample.record()),
            0,
            "and the delivery agrees"
        );
    }

    #[test]
    fn has_local_matching_is_a_two_pattern_intersection() {
        // Both sides may be wildcards — this is `intersect`, not the
        // one-sided `matches` the dispatch path runs against a literal
        // sample keyexpr. `home/*/temp` and `home/kitchen/**` share
        // `home/kitchen/temp`, so a publisher on the latter matches.
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        registry
            .register_with_locality("home/*/temp", Locality::Any, |_s| {})
            .expect("no quota is stated on this table");
        assert!(registry.has_local_matching("home/kitchen/**"));
        assert!(
            !registry.has_local_matching("garden/kitchen/temp"),
            "a disjoint keyexpr does not match"
        );
    }

    #[test]
    fn has_local_matching_is_false_on_an_empty_registry() {
        // Anti-vacuity: the true cases above must be caused by the
        // subscriber, not by a predicate that answers true for anything.
        let registry: SubscriberRegistry<crate::pubsub::BoxedSink> = SubscriberRegistry::new();
        assert!(!registry.has_local_matching("home/temp"));
    }

    #[test]
    fn has_local_matching_follows_the_undeclare() {
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        let id = registry
            .register_with_locality("home/temp", Locality::Any, |_s| {})
            .expect("no quota is stated on this table");
        assert!(registry.has_local_matching("home/temp"));
        assert!(registry.unregister(id));
        assert!(
            !registry.has_local_matching("home/temp"),
            "the last local subscriber leaving flips the verdict back"
        );
    }

    #[test]
    fn local_publish_mixed_locality_isolation() {
        // Three subscribers on the same keyexpr, each pinned to a
        // different Locality. Loopback fires Any + SessionLocal,
        // suppresses Remote. Wire-path (dispatch on equivalent Push)
        // fires Any + Remote, suppresses SessionLocal. Same registry,
        // single source of truth for the Locality contract.
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        let any_hits = Arc::new(AtomicUsize::new(0));
        let local_hits = Arc::new(AtomicUsize::new(0));
        let remote_hits = Arc::new(AtomicUsize::new(0));
        {
            let any_clone = any_hits.clone();
            registry
                .register_with_locality("home/temp", Locality::Any, move |_sample| {
                    any_clone.fetch_add(1, Ordering::SeqCst);
                })
                .expect("no quota is stated on this table");
        }
        {
            let local_clone = local_hits.clone();
            registry
                .register_with_locality("home/temp", Locality::SessionLocal, move |_sample| {
                    local_clone.fetch_add(1, Ordering::SeqCst);
                })
                .expect("no quota is stated on this table");
        }
        {
            let remote_clone = remote_hits.clone();
            registry
                .register_with_locality("home/temp", Locality::Remote, move |_sample| {
                    remote_clone.fetch_add(1, Ordering::SeqCst);
                })
                .expect("no quota is stated on this table");
        }

        let sample = Sample::new_put("home/temp", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(
            fired, 2,
            "loopback fires Any + SessionLocal, suppresses Remote"
        );
        assert_eq!(any_hits.load(Ordering::SeqCst), 1);
        assert_eq!(local_hits.load(Ordering::SeqCst), 1);
        assert_eq!(remote_hits.load(Ordering::SeqCst), 0);

        // Same registry, wire-arrived Push: fires Any + Remote,
        // suppresses SessionLocal. Both paths converge on
        // `fire_to_subscribers`; the discriminator is `is_remote`.
        let push = push_with_keyexpr("home/temp");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(
            any_hits.load(Ordering::SeqCst),
            2,
            "Any subscriber fires on both wire and loopback origins"
        );
        assert_eq!(
            local_hits.load(Ordering::SeqCst),
            1,
            "SessionLocal subscriber stays at 1 after wire-arrived dispatch"
        );
        assert_eq!(
            remote_hits.load(Ordering::SeqCst),
            1,
            "Remote subscriber fires on wire-arrived dispatch only"
        );
    }

    #[test]
    fn local_publish_returns_zero_with_empty_registry() {
        // No subscribers registered → no callbacks fire → count is 0.
        // The empty-registry case must not panic on any internal
        // iteration assumption.
        let mut registry = SubscriberRegistry::new();
        let sample = Sample::new_put("home/temp", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(fired, 0);
    }

    #[test]
    fn local_publish_returns_zero_when_pattern_mismatches() {
        // Subscriber registered on a literal that does not match the
        // Sample's keyexpr — locality predicate passes (Any), but the
        // pattern matcher rejects, so no callback fires.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("kitchen/temp", move |_sample| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let sample = Sample::new_put("home/temp", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(fired, 0);
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn local_publish_returns_count_for_multiple_matching_subscribers() {
        // Two subscribers on overlapping literals that both match the
        // Sample's keyexpr. `local_publish` returns the total count of
        // subscriber callbacks that fired (2) so loopback callers can
        // verify multi-listener delivery.
        let mut registry = SubscriberRegistry::new();
        let hits_a = Arc::new(AtomicUsize::new(0));
        let hits_b = Arc::new(AtomicUsize::new(0));
        {
            let clone = hits_a.clone();
            registry
                .register("home/temp", move |_sample| {
                    clone.fetch_add(1, Ordering::SeqCst);
                })
                .expect("no quota is stated on this table");
        }
        {
            let clone = hits_b.clone();
            registry
                .register("home/*", move |_sample| {
                    clone.fetch_add(1, Ordering::SeqCst);
                })
                .expect("no quota is stated on this table");
        }

        let sample = Sample::new_put("home/temp", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(fired, 2, "both matching subscribers fire");
        assert_eq!(hits_a.load(Ordering::SeqCst), 1);
        assert_eq!(hits_b.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn local_publish_matches_double_star_wildcard() {
        // Pattern `home/**` matches `home/kitchen/temp` through the
        // `**` zero-or-more-chunks rule. The matcher is the same
        // `keyexpr_intersects` the wire path uses, so wildcard
        // semantics carry across origins.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/**", move |_sample| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let sample = Sample::new_put("home/kitchen/temp", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(fired, 1, "`home/**` matches `home/kitchen/temp`");
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn local_publish_matches_intra_chunk_dsl() {
        // R220 intra-chunk `$*` DSL works on loopback too — same
        // matcher engine, just routed with `is_remote = false`.
        // Pattern `home/temp_$*` matches `home/temp_42` because
        // `$*` floats the trailing chunk content.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("home/temp_$*", move |_sample| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let sample = Sample::new_put("home/temp_42", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(fired, 1);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn local_publish_propagates_sample_fields_to_callback() {
        // The Sample handed to `local_publish` reaches the callback
        // unmodified — keyexpr / kind / payload / reliability /
        // qos / attachment / timestamp / encoding / source_info
        // are all caller-owned. R227 does not synthesize any field.
        use crate::sample::{QosLevel, Reliability as Rel};
        let mut registry = SubscriberRegistry::new();
        let observed = Arc::new(std::sync::Mutex::new(None::<Sample>));
        let observed_clone = observed.clone();
        registry
            .register("home/temp", move |sample| {
                *observed_clone.lock().unwrap() = Some(Sample::from_record(sample));
            })
            .expect("no quota is stated on this table");

        let sample = Sample::new_put("home/temp", b"payload".to_vec())
            .with_reliability(Rel::BestEffort)
            .with_qos(QosLevel::from_raw(0x12))
            .with_attachment(b"attach".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(fired, 1);

        let got = observed
            .lock()
            .unwrap()
            .clone()
            .expect("callback fired and stored the Sample");
        assert_eq!(got.keyexpr, "home/temp");
        assert_eq!(got.kind, SampleKind::Put);
        assert_eq!(got.payload, b"payload");
        assert_eq!(got.reliability, Rel::BestEffort);
        assert_eq!(got.qos, Some(QosLevel::from_raw(0x12)));
        assert_eq!(got.attachment.as_deref(), Some(b"attach".as_slice()));
    }

    #[test]
    fn local_publish_del_kind_routes_to_subscriber() {
        // Sample::new_del routes through the same `fire_to_subscribers`
        // branch as Put; the kind discriminator is opaque to the
        // dispatcher. The subscriber observes SampleKind::Del with an
        // empty payload.
        let mut registry = SubscriberRegistry::new();
        let observed = Arc::new(std::sync::Mutex::new(None::<SampleKind>));
        let observed_clone = observed.clone();
        registry
            .register("home/temp", move |sample| {
                *observed_clone.lock().unwrap() = Some(sample.kind);
                assert!(sample.payload.is_empty(), "Del Sample carries no payload");
            })
            .expect("no quota is stated on this table");

        let sample = Sample::new_del("home/temp");
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(fired, 1);
        assert_eq!(*observed.lock().unwrap(), Some(SampleKind::Del));
    }

    #[test]
    fn local_publish_passes_only_locality_predicate_not_keyexpr() {
        // Regression guard for the ordering bug class: even when the
        // pattern matches, a subscriber whose locality predicate
        // rejects the loopback origin must not fire. The locality
        // check runs before the pattern match in
        // `fire_to_subscribers`; this test pins that ordering.
        use crate::locality::Locality;
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register_with_locality("home/**", Locality::Remote, move |_sample| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        let sample = Sample::new_put("home/kitchen/temp", b"22.5".to_vec());
        let fired = registry.local_publish(&mut (), &sample.record());
        assert_eq!(
            fired, 0,
            "Locality::Remote suppresses loopback even when the wildcard pattern matches"
        );
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    // ─── R231: self-echo dedup ─────────────────────────────────────

    /// Build a literal-keyexpr Push (id=0, suffix=keyexpr) carrying a
    /// MsgPut body whose extension chain contains a source_info entry
    /// with the supplied zid prefix (1..=16 bytes), eid=0, sn=0. The
    /// wire-form source_info payload mirrors
    /// `session_glue::encode_source_info_ext_body`: header byte
    /// `(zidlen-1) << 4`, raw zid bytes, then VLE eid + sn.
    fn push_put_literal_with_source_info(keyexpr: &str, source_zid: &[u8]) -> PushOwned {
        assert!(
            (1..=16).contains(&source_zid.len()),
            "test helper: source_zid len must be 1..=16"
        );
        let mut ext = wz_codecs::lent::ExtEntry::new();
        ext.set_ext_id(0x01); // source_info ext_id
        ext.set_enc(0x02); // ENC_ZBUF
        let mut payload = vec![((source_zid.len() as u8) - 1) << 4];
        payload.extend_from_slice(source_zid);
        payload.push(0); // VLE eid = 0
        payload.push(0); // VLE sn = 0
        ext.body = wz_codecs::lent::ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
            value_len: payload.len() as u64,
            value: sce_forge_runtime::codec::Bytes::try_from(&payload[..]).unwrap(),
        });
        // The owned `MsgPut` holds its chain in the profile's list; deep-copy the
        // borrowed ext in.
        let mut put: crate::wire::parts::MsgPutOwned = crate::put_payload::inline(b"").unwrap();
        crate::put_payload::set_chain(
            &mut put,
            [ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap()],
        )
        .unwrap();
        let mut push = Push {
            keyexpr: wz_codecs::lent::Wireexpr {
                body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                    id: 0,
                    suffix_len: Some(keyexpr.len() as u64).into(),
                    suffix: Some(sce_forge_runtime::codec::Text::try_from(keyexpr).unwrap()).into(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        push.body = PushOwnedVariant::CodecZenohMsgPut(put);
        push
    }

    // Requires pubsub-source-info: the suppression assertion only holds
    // when the subscriber decodes the wire source_info to recognise the
    // self-echo. With the feature off the dispatch cautious-fires (see
    // dispatch_push_fires_when_source_zid_differs_from_own, which holds
    // in both configurations).
    #[cfg(feature = "pubsub-source-info")]
    #[test]
    fn dispatch_push_suppresses_self_echo_when_zid_matches() {
        // Self-publish via Locality::Any fires the loopback path; the
        // mesh / router then echoes the wire form back to us with the
        // same source_info.zid we just sent. Without dedup the
        // Any-locality subscriber would fire twice. With own_zid
        // installed the wire-arrival path matches and suppresses.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("demo/temp", move |_s| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        let own = vec![0x01, 0x02, 0x03, 0x04];
        assert!(registry.set_own_zid(own.clone()));

        // Trailing zeros are no part of a zid, so a source that writes ours with one is ours still.
        let padded = [0x01, 0x02, 0x03, 0x04, 0x00];
        for source in [own.as_slice(), &padded] {
            let push = push_put_literal_with_source_info("demo/temp", source);
            registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
            assert_eq!(
                counter.load(Ordering::SeqCst),
                0,
                "wire-arrived self-echo (source_info.zid == own_zid) must not fire local subscribers"
            );
        }
    }

    /// transport-shm — an SHM Put whose descriptor cannot be resolved (here: no
    /// resolver installed) delivers nothing AND increments the observable drop
    /// counter, so a missing-`set_shm_resolver` misconfiguration is a readable
    /// number rather than silently vanishing samples (R311xr review remediation).
    #[cfg(all(feature = "transport-shm", feature = "codec-push"))]
    #[test]
    fn shm_put_with_no_resolver_drops_observably() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        registry
            .register("demo/shm", move |_s| {
                f.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        // R311y516 — negotiate FIRST so this test still measures what it is
        // named for. The negotiation gate added in R311y516 runs BEFORE the
        // resolve and would otherwise absorb this Put into
        // `shm_unnegotiated_drops`, leaving the missing-resolver precondition
        // untested behind a green assertion.
        registry.set_shm_negotiated(true);
        // No resolver installed -> the descriptor is unresolvable.
        let descriptor = crate::extshm::ShmDescriptor {
            data_len: 4,
            metadata_id: 0x12,
            metadata_index: 0x34,
            generation: 0,
        };
        let push = crate::push_build::build_push_shm_literal(
            "demo/shm",
            &descriptor,
            &crate::metadata::PushMetadata::default(),
        )
        .expect("build the SHM Put");
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "an unresolvable SHM Put delivers nothing"
        );
        assert_eq!(
            registry.shm_unresolved_drops(),
            1,
            "but the drop is COUNTED, so the missing-resolver misconfiguration is observable"
        );
    }

    // R3042 -- the doubles the acknowledgement tests read through live in
    // `extshm::test_support`, shared with the reply registry's tests.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    use crate::extshm::test_support::{
        publication::AlwaysResolves, CountingResolver, RecordingHandoff,
    };

    /// A negotiated registry with a recording handoff, a subscriber, and the
    /// recorded bands to read.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    fn handoff_registry() -> (
        SubscriberRegistry<BoxedSink>,
        Arc<std::sync::Mutex<Vec<usize>>>,
        Arc<AtomicUsize>,
    ) {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        registry
            .register("demo/shm", move |_s| {
                f.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry.set_shm_negotiated(true);
        let bands = Arc::new(std::sync::Mutex::new(Vec::new()));
        registry.set_shm_handoff(Some(Box::new(RecordingHandoff(bands.clone()))));
        (registry, bands, fired)
    }

    /// A shared-memory Put for `demo/shm`, at the QoS byte `qos` (`None` for a
    /// message that carries none).
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    fn shm_push(qos: Option<u8>) -> PushOwned {
        let descriptor = crate::extshm::ShmDescriptor {
            data_len: 7,
            metadata_id: 0x12,
            metadata_index: 0x34,
            generation: 0,
        };
        let mut push = crate::push_build::build_push_shm_literal(
            "demo/shm",
            &descriptor,
            &crate::metadata::PushMetadata::default(),
        )
        .expect("build the SHM Put");
        // The QoS extension is put on by hand, as `push_put_with_qos` does, and not
        // through the builder: the builder writes it only under `pubsub-qos`, while
        // the band an acknowledgement is owed at is read from the wire whether or
        // not that feature is compiled in. This fixture is the receive side alone.
        if let Some(raw) = qos {
            let mut ext = wz_codecs::lent::ExtEntry::new();
            ext.set_ext_id(0x01); // QOS_EXT_ID
            ext.set_enc(0x01); // ENC_ZINT
            ext.body =
                wz_codecs::lent::ExtEntryVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                    value: u64::from(raw),
                });
            push.extensions = Some(crate::held_list::one_entry(
                ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap(),
            ))
            .into();
            push.header |= 0x80;
        }
        push
    }

    /// R3040 -- THE ACKNOWLEDGEMENT: each shared-memory slice received is told to
    /// the handoff once, at the priority the message was sent at. A message at
    /// priority 2 acknowledges band 2, and one with no QoS extension acknowledges
    /// the default band 5, which is the counter index a zenoh sender at its default
    /// priority names (MEASURED: its counter at index 5 climbed with every put).
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn a_shm_slice_is_acknowledged_once_at_its_messages_priority() {
        let (mut registry, bands, fired) = handoff_registry();
        registry.set_shm_resolver(Box::new(AlwaysResolves));

        registry.dispatch(
            &NetworkMessage::Push(Box::new(shm_push(Some(0x02)))),
            Reliability::Reliable,
        );
        assert_eq!(*bands.lock().expect("bands"), [2], "priority 2");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(shm_push(None))),
            Reliability::Reliable,
        );
        assert_eq!(
            *bands.lock().expect("bands"),
            [2, 5],
            "no QoS extension reads as the default priority"
        );
        assert_eq!(fired.load(Ordering::SeqCst), 2, "and both were delivered");
    }

    /// R3040 -- a slice that does NOT resolve is acknowledged all the same, as
    /// upstream calls `handoff.on_rx` before it looks at the result: the sender
    /// counted that slice sent, and an acknowledgement withheld because the read
    /// failed would pin a buffer nobody can read for the life of the transport.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn an_unresolvable_shm_slice_is_acknowledged_all_the_same() {
        let (mut registry, bands, fired) = handoff_registry();
        // No resolver installed: the descriptor cannot be resolved.
        registry.dispatch(
            &NetworkMessage::Push(Box::new(shm_push(None))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 0, "nothing was delivered");
        assert_eq!(registry.shm_unresolved_drops(), 1);
        assert_eq!(
            *bands.lock().expect("bands"),
            [5],
            "but the sender is still told the slice arrived"
        );
    }

    /// R3040 -- a Put with no shared-memory slice acknowledges nothing: the
    /// sender counts only the slices it sent as shared memory, so an inline
    /// message acknowledged would lower a counter that was never raised.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn an_inline_put_acknowledges_nothing() {
        let (mut registry, bands, fired) = handoff_registry();
        let push = push_put_with_qos("demo/shm", 0x00);
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(fired.load(Ordering::SeqCst), 1, "the inline Put delivers");
        assert!(bands.lock().expect("bands").is_empty());
    }

    /// R3049 -- A PUT WHOSE PAYLOAD IS ONE SHARED-MEMORY BUFFER IS DELIVERED AS THE
    /// BUFFER THE RESOLVER RETURNED. The address is the witness: the subscriber is
    /// handed bytes that start where the resolver's storage starts, which a copy
    /// cannot be made to do, where comparing the bytes with the ones sent passes a
    /// copy too.
    #[cfg(all(
        feature = "transport-shm",
        feature = "pubsub-put",
        feature = "rx-shared-bytes"
    ))]
    #[test]
    fn a_put_of_one_shm_buffer_is_delivered_as_the_storage_the_resolver_lent() {
        let storage = Arc::new(b"seven b".to_vec());
        let delivered = Arc::new(AtomicUsize::new(0));
        let mut registry = SubscriberRegistry::<BoxedSink>::new();
        let seen = delivered.clone();
        registry
            .register("demo/shm", move |sample| {
                seen.store(sample.payload.as_ptr() as usize, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        registry.set_shm_negotiated(true);
        registry.set_shm_resolver(Box::new(crate::extshm::test_support::LendsStorage(
            storage.clone(),
        )));

        registry.dispatch(
            &NetworkMessage::Push(Box::new(shm_push(None))),
            Reliability::Reliable,
        );

        assert_eq!(
            delivered.load(Ordering::SeqCst),
            storage.as_ptr() as usize,
            "the sample's bytes are the storage the resolver lent and not a copy of it"
        );
    }

    /// A shared-memory Put for `demo/shm` whose payload is TWO shared-memory buffers.
    ///
    /// Gated on its one caller's features and not wider: a build with shared memory and no
    /// shared bytes would carry it as dead code, which `-D warnings` rejects.
    #[cfg(all(
        feature = "transport-shm",
        feature = "pubsub-put",
        feature = "rx-shared-bytes"
    ))]
    fn shm_push_of_two_buffers() -> PushOwned {
        use sce_forge_runtime::codec::SceList;

        let mut push = shm_push(None);
        let second = crate::extshm::ShmDescriptor {
            data_len: 5,
            metadata_id: 0x13,
            metadata_index: 0x35,
            generation: 0,
        };
        let second = crate::put_payload::shm_slices::<crate::wire::WireStorage, _, _>(
            &crate::extshm::encode_shm_descriptor(&second),
        )
        .expect("one slice for the second buffer");
        let crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) = &mut push.body else {
            panic!("a Put");
        };
        let wz_codecs::msg_put::MsgPutExtensionsHas0x12::Has0x12 { slices, .. } =
            &mut put.extensions_has_0x12
        else {
            panic!("the sliced layout");
        };
        // The first buffer's slices, then the second's, in the list the field holds.
        let first = core::mem::replace(slices, second);
        let mut list = first.into_inner();
        for slice in SceList::as_slice(slices.inner()) {
            list.try_push(slice.clone()).expect("a second slice fits");
        }
        *slices = sce_forge_runtime::codec::Bounded::new(list).expect("two slices are in bound");
        put.slice_count = Some(2).into();
        push
    }

    /// R3124 -- A PUT OF TWO SHARED-MEMORY BUFFERS IS DELIVERED AS THE TWO BUFFERS. The addresses
    /// are the witness, as for one buffer: the subscriber is handed a payload whose slices start
    /// where the two storages the resolver lent start, in the order the Put named them, which a
    /// join of the two cannot be made to do. Read as one run the payload is the two joined.
    #[cfg(all(
        feature = "transport-shm",
        feature = "pubsub-put",
        feature = "rx-shared-bytes"
    ))]
    #[test]
    fn a_put_of_two_shm_buffers_is_delivered_as_the_two_storages_the_resolver_lent() {
        let first = Arc::new(b"seven b".to_vec());
        let second = Arc::new(b"five!".to_vec());
        let seen: Arc<std::sync::Mutex<Vec<(usize, usize)>>> = Arc::default();
        let joined: Arc<std::sync::Mutex<Vec<u8>>> = Arc::default();
        let mut registry = SubscriberRegistry::<BoxedSink>::new();
        let (slices_seen, joined_seen) = (seen.clone(), joined.clone());
        registry
            .register("demo/shm", move |sample| {
                let payload = sample.payload_shared.expect("a shared payload");
                *slices_seen.lock().expect("seen") = payload
                    .slices()
                    .map(|slice| (slice.as_ptr() as usize, slice.len()))
                    .collect();
                *joined_seen.lock().expect("joined") = sample.payload.to_vec();
            })
            .expect("no quota is stated on this table");
        registry.set_shm_negotiated(true);
        registry.set_shm_resolver(Box::new(
            crate::extshm::test_support::publication::LendsEach(std::sync::Mutex::new(
                [first.clone(), second.clone()].into(),
            )),
        ));

        registry.dispatch(
            &NetworkMessage::Push(Box::new(shm_push_of_two_buffers())),
            Reliability::Reliable,
        );

        assert_eq!(
            *seen.lock().expect("seen"),
            [
                (first.as_ptr() as usize, first.len()),
                (second.as_ptr() as usize, second.len())
            ],
            "two slices, each the storage the resolver lent for its descriptor, in order"
        );
        assert_eq!(
            *joined.lock().expect("joined"),
            b"seven bfive!",
            "and read as one run, the two joined"
        );
    }

    /// R3040 -- a session that never negotiated shared memory acknowledges
    /// nothing: the Put is refused before any slice is read, so no counter of a
    /// peer this node has no agreement with is written.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn an_unnegotiated_session_acknowledges_nothing() {
        let (mut registry, bands, _fired) = handoff_registry();
        registry.set_shm_negotiated(false);
        registry.dispatch(
            &NetworkMessage::Push(Box::new(shm_push(None))),
            Reliability::Reliable,
        );
        assert_eq!(registry.shm_unnegotiated_drops(), 1);
        assert!(bands.lock().expect("bands").is_empty());
    }

    /// The same shared-memory Put, addressed to an id the peer never declared, so
    /// routing refuses it.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    fn unroutable(mut push: PushOwned) -> PushOwned {
        push.keyexpr = push_with_mapping_id(9, None).keyexpr;
        push
    }

    /// R3041 -- A PUT THAT ROUTING REFUSES HAS STILL ARRIVED. Its slice is read,
    /// which gives back the reference its sender took for this receiver, and
    /// acknowledged, though nothing is delivered: upstream un-swaps a message
    /// before it routes it, so a refused message is dropped with its buffers
    /// already released. Before this, the keyexpr was resolved first and the
    /// return skipped both, and the sender pinned the buffer, confirmed, until the
    /// transport ended. The twin is the same message to a declared key, which pays
    /// the same and also delivers, so the counter is read to count and not to be
    /// always zero.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn an_unroutable_shm_put_is_still_released_and_acknowledged() {
        let (mut registry, bands, fired) = handoff_registry();
        let resolved = Arc::new(AtomicUsize::new(0));
        registry.set_shm_resolver(Box::new(CountingResolver(resolved.clone())));

        registry.dispatch(
            &NetworkMessage::Push(Box::new(unroutable(shm_push(Some(0x02))))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 0, "routing refused it");
        assert_eq!(
            resolved.load(Ordering::SeqCst),
            1,
            "yet its slice was read, which releases the sender's reference"
        );
        assert_eq!(
            *bands.lock().expect("bands"),
            [2],
            "and acknowledged at the message's own priority"
        );

        registry.dispatch(
            &NetworkMessage::Push(Box::new(shm_push(Some(0x02)))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 1, "the twin is delivered");
        assert_eq!(resolved.load(Ordering::SeqCst), 2, "and read once");
        assert_eq!(
            *bands.lock().expect("bands"),
            [2, 2],
            "and acknowledged once"
        );
    }

    /// R3041 -- the settlement is for SLICES: an inline Put routing refuses
    /// touches no resolver and no counter, so a flood to an undeclared id costs
    /// what it cost before and lowers nothing it never raised.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn an_unroutable_inline_put_settles_nothing() {
        let (mut registry, bands, fired) = handoff_registry();
        let resolved = Arc::new(AtomicUsize::new(0));
        registry.set_shm_resolver(Box::new(CountingResolver(resolved.clone())));

        registry.dispatch(
            &NetworkMessage::Push(Box::new(unroutable(push_put_with_qos("demo/shm", 0x00)))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 0);
        assert_eq!(resolved.load(Ordering::SeqCst), 0, "no slice, nothing read");
        assert!(
            bands.lock().expect("bands").is_empty(),
            "nothing acknowledged"
        );
        assert_eq!(registry.shm_unresolved_drops(), 0);
        assert_eq!(registry.shm_unnegotiated_drops(), 0);
    }

    /// R3041 -- a session that never negotiated shared memory refuses a sliced Put
    /// the same way whether or not its key routes: counted, nothing read, nothing
    /// acknowledged. The count was silent when the key was refused first.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn an_unroutable_put_of_an_unnegotiated_session_is_counted_and_not_read() {
        let (mut registry, bands, _fired) = handoff_registry();
        let resolved = Arc::new(AtomicUsize::new(0));
        registry.set_shm_resolver(Box::new(CountingResolver(resolved.clone())));
        registry.set_shm_negotiated(false);

        registry.dispatch(
            &NetworkMessage::Push(Box::new(unroutable(shm_push(None)))),
            Reliability::Reliable,
        );
        assert_eq!(registry.shm_unnegotiated_drops(), 1);
        assert_eq!(resolved.load(Ordering::SeqCst), 0, "no segment was opened");
        assert!(bands.lock().expect("bands").is_empty());
    }

    /// The shared-memory state is the peer's: one table of subscriptions that two peers'
    /// pushes reach reads the slice of the peer it negotiated with and refuses the other's,
    /// each counted on the side of the peer that sent it.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn shared_memory_is_negotiated_per_peer_over_one_table() {
        let keys = crate::bounded::InlineKeys;
        let mut table = SubscriberTable::<BoxedSink>::new();
        let mut negotiated: SubscriberPeer = SubscriberPeer::default();
        let mut refused: SubscriberPeer = SubscriberPeer::default();
        let resolved = Arc::new(AtomicUsize::new(0));
        negotiated.set_shm_resolver(Box::new(CountingResolver(resolved.clone())));
        negotiated.set_shm_negotiated(true);
        refused.set_shm_resolver(Box::new(CountingResolver(resolved.clone())));
        let push = NetworkMessage::Push(Box::new(unroutable(shm_push(None))));

        table.dispatch(
            crate::table_view::TableViewMut::new(&mut refused, &keys),
            &push,
            Reliability::Reliable,
            &crate::declare_reply_sink::Unanswered,
        );
        assert_eq!(refused.shm_unnegotiated_drops(), 1);
        assert_eq!(resolved.load(Ordering::SeqCst), 0, "no segment was opened");

        table.dispatch(
            crate::table_view::TableViewMut::new(&mut negotiated, &keys),
            &push,
            Reliability::Reliable,
            &crate::declare_reply_sink::Unanswered,
        );
        assert_eq!(negotiated.shm_unnegotiated_drops(), 0);
        assert_eq!(
            resolved.load(Ordering::SeqCst),
            1,
            "the slice of the peer negotiated with is read"
        );
        assert_eq!(
            refused.shm_unnegotiated_drops(),
            1,
            "and the other's count stays"
        );
    }

    /// R3040 -- a registry with no handoff (the peer named no counters, as a
    /// zenoh sender does on a best-effort link) delivers exactly as before and
    /// acknowledges nothing, and the handoff can be withdrawn.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn a_registry_without_a_handoff_still_delivers_and_a_handoff_can_be_withdrawn() {
        let (mut registry, bands, fired) = handoff_registry();
        registry.set_shm_resolver(Box::new(AlwaysResolves));
        assert!(registry.has_shm_handoff());
        registry.set_shm_handoff(None);
        assert!(!registry.has_shm_handoff());

        registry.dispatch(
            &NetworkMessage::Push(Box::new(shm_push(None))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 1);
        assert!(
            bands.lock().expect("bands").is_empty(),
            "a withdrawn handoff is not written to"
        );
    }

    #[test]
    fn dispatch_push_fires_when_source_zid_differs_from_own() {
        // Genuine remote-origin sample (peer's zid differs from
        // ours). Dedup must not engage; the subscriber must fire.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("demo/temp", move |_s| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        assert!(registry.set_own_zid(vec![0x01, 0x02, 0x03, 0x04]));

        let push = push_put_literal_with_source_info("demo/temp", &[0xAA, 0xBB, 0xCC, 0xDD]);
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "remote-origin sample (source zid differs from own) must fire the subscriber"
        );
    }

    #[test]
    fn dispatch_push_fires_when_source_info_absent() {
        // No source_info on the wire → dedup cannot decide → cautious
        // default is to fire. Suppressing a metadata-stripped sample
        // would silently swallow legitimate publishes from older /
        // simpler peers that never attach source_info.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("demo/temp", move |_s| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        assert!(registry.set_own_zid(vec![0x01, 0x02, 0x03, 0x04]));

        // push_with_mapping_id builds a Push::default() body which
        // has no MsgPut extensions and therefore no source_info.
        // To reach dispatch_push's PushVariant arm with no source_info
        // we hand in a MsgPut with `extensions = None`.
        let push =
            Push {
                keyexpr: wz_codecs::lent::Wireexpr {
                    body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                        id: 0,
                        suffix_len: Some("demo/temp".len() as u64).into(),
                        suffix: Some(
                            sce_forge_runtime::codec::Text::try_from("demo/temp").unwrap(),
                        )
                        .into(),
                    }),
                },
                body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(
                    wz_codecs::lent::MsgPut::default(),
                ),
                ..Push::default()
            }
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "absent source_info means cautious default fires the subscriber"
        );
    }

    // ─── receive-side metadata field-projection isolation ────────────
    //
    // dispatch_push's Put arm projects the wire-carried `encoding` /
    // `source_info` into the `Sample` only when the consumer feature is
    // ON; with it OFF the per-arm populator yields `None` (the
    // `#[cfg(not(feature = "pubsub-encoding"))]` / `..-source-info`
    // branches above). The wire bytes still carry the field — the codec
    // `MsgPut.encoding` field and the source_info ext are ungated
    // (struct stability) — so an un-gating regression (projecting
    // unconditionally) would leak the field into the Sample on a build
    // that never opted in, and no behavioural test would catch it (Layer
    // F only proves the OFF feature shrinks the binary). These symmetric
    // POS/NEG pairs pin both directions: with the feature ON the wire
    // field projects (Some); with it OFF the SAME wire projects None
    // while the subscriber still fires — only the metadata field is
    // dropped, not the whole dispatch (distinguishing a gated field from
    // a dropped message). The C1d pubsub lane runs both arms: its first
    // invocation omits pubsub-encoding / pubsub-source-info (NEG arm),
    // its second enables them (POS arm).

    /// A literal-keyexpr Put (id=0, suffix=keyexpr) carrying a wire
    /// `encoding` (packed_id, no schema). The codec `MsgPut.encoding`
    /// field is ungated, so this is constructible regardless of
    /// `pubsub-encoding` — that feature gates only the subscriber-side
    /// projection.
    fn push_put_with_encoding(keyexpr: &str, packed_id: u32) -> PushOwned {
        let put = wz_codecs::lent::MsgPut {
            encoding: Some(wz_codecs::lent::Encoding {
                packed_id,
                schema_len: Default::default(),
                schema: Default::default(),
            })
            .into(),
            ..wz_codecs::lent::MsgPut::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        let mut push = Push {
            keyexpr: wz_codecs::lent::Wireexpr {
                body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                    id: 0,
                    suffix_len: Some(keyexpr.len() as u64).into(),
                    suffix: Some(sce_forge_runtime::codec::Text::try_from(keyexpr).unwrap()).into(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        push.body = PushOwnedVariant::CodecZenohMsgPut(put);
        push
    }

    #[cfg(feature = "pubsub-encoding")]
    #[test]
    fn inbound_put_encoding_is_projected_when_pubsub_encoding_on() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        registry
            .register("home/temp", move |sample| {
                f.fetch_add(1, Ordering::SeqCst);
                if sample.encoding_hint().is_some() {
                    p.fetch_add(1, Ordering::SeqCst);
                }
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_put_with_encoding("home/temp", 4))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 1, "subscriber fires");
        assert_eq!(
            present.load(Ordering::SeqCst),
            1,
            "wire encoding projects to Sample.encoding when pubsub-encoding is on"
        );
    }

    #[cfg(not(feature = "pubsub-encoding"))]
    #[test]
    fn inbound_put_encoding_is_dropped_when_pubsub_encoding_off() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        registry
            .register("home/temp", move |sample| {
                f.fetch_add(1, Ordering::SeqCst);
                if sample.encoding.is_some() {
                    p.fetch_add(1, Ordering::SeqCst);
                }
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_put_with_encoding("home/temp", 4))),
            Reliability::Reliable,
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "subscriber still fires — only the metadata field is dropped"
        );
        assert_eq!(
            present.load(Ordering::SeqCst),
            0,
            "wire encoding must NOT project to Sample.encoding when pubsub-encoding is off"
        );
    }

    #[cfg(feature = "pubsub-source-info")]
    #[test]
    fn inbound_put_source_info_is_projected_when_pubsub_source_info_on() {
        // No own_zid installed → dedup cannot engage → the sample fires
        // and carries the projected source_info.
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        registry
            .register("demo/temp", move |sample| {
                f.fetch_add(1, Ordering::SeqCst);
                if sample.source_info.is_some() {
                    p.fetch_add(1, Ordering::SeqCst);
                }
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_put_literal_with_source_info(
                "demo/temp",
                &[0xAA, 0xBB, 0xCC, 0xDD],
            ))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 1, "subscriber fires");
        assert_eq!(
            present.load(Ordering::SeqCst),
            1,
            "wire source_info projects to Sample.source_info when pubsub-source-info is on"
        );
    }

    #[cfg(not(feature = "pubsub-source-info"))]
    #[test]
    fn inbound_put_source_info_is_dropped_when_pubsub_source_info_off() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        registry
            .register("demo/temp", move |sample| {
                f.fetch_add(1, Ordering::SeqCst);
                if sample.source_info.is_some() {
                    p.fetch_add(1, Ordering::SeqCst);
                }
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_put_literal_with_source_info(
                "demo/temp",
                &[0xAA, 0xBB, 0xCC, 0xDD],
            ))),
            Reliability::Reliable,
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "subscriber still fires — only the metadata field is dropped"
        );
        assert_eq!(
            present.load(Ordering::SeqCst),
            0,
            "wire source_info must NOT project to Sample.source_info when pubsub-source-info is off"
        );
    }

    /// A literal-keyexpr Put carrying an OUTER QoS ext (ext_id 0x01,
    /// ENC_ZINT, packed byte = `raw`). The outer ext lives on
    /// `Push.extensions`; the codec carries it ungated, so this is
    /// constructible regardless of the QoS-byte consumer features — they
    /// gate only the subscriber-side projection (`extract_qos`).
    fn push_put_with_qos(keyexpr: &str, raw: u8) -> PushOwned {
        let mut ext = wz_codecs::lent::ExtEntry::new();
        ext.set_ext_id(0x01); // QOS_EXT_ID
        ext.set_enc(0x01); // ENC_ZINT
        ext.body =
            wz_codecs::lent::ExtEntryVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                value: u64::from(raw),
            });
        let mut push =
            Push {
                keyexpr: wz_codecs::lent::Wireexpr {
                    body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                        id: 0,
                        suffix_len: Some(keyexpr.len() as u64).into(),
                        suffix: Some(sce_forge_runtime::codec::Text::try_from(keyexpr).unwrap())
                            .into(),
                    }),
                },
                body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(
                    wz_codecs::lent::MsgPut::default(),
                ),
                ..Push::default()
            }
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        push.extensions = Some(crate::held_list::one_entry(
            ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap(),
        ))
        .into();
        push
    }

    #[cfg(feature = "pubsub-qos")]
    #[test]
    fn inbound_put_qos_is_projected_when_a_qos_consumer_on() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        registry
            .register("home/temp", move |sample| {
                f.fetch_add(1, Ordering::SeqCst);
                if sample.qos.is_some() {
                    p.fetch_add(1, Ordering::SeqCst);
                }
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_put_with_qos("home/temp", 0xBE))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 1, "subscriber fires");
        assert_eq!(
            present.load(Ordering::SeqCst),
            1,
            "wire QoS projects to Sample.qos when a QoS-byte consumer is on"
        );
    }

    #[cfg(not(feature = "pubsub-qos"))]
    #[test]
    fn inbound_put_qos_is_dropped_when_all_qos_consumers_off() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        registry
            .register("home/temp", move |sample| {
                f.fetch_add(1, Ordering::SeqCst);
                if sample.qos.is_some() {
                    p.fetch_add(1, Ordering::SeqCst);
                }
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_put_with_qos("home/temp", 0xBE))),
            Reliability::Reliable,
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "subscriber still fires — only the metadata field is dropped"
        );
        assert_eq!(
            present.load(Ordering::SeqCst),
            0,
            "wire QoS must NOT project to Sample.qos when all QoS-byte consumers are off"
        );
    }

    // timestamp / attachment POS arm — the wire-decode projection ON
    // contrast for the NEG arm in `metadata_decode_isolation_tests` (which
    // can only build with pubsub-timestamp / pubsub-attachment OFF). The
    // module gate forces both features ON here, so these run in C1d /
    // default; together with the NEG module they complete the wire-decode
    // POS/NEG matrix for every pubsub metadata field.

    /// A Put carrying a wire `timestamp` (time + 4-byte zid).
    fn push_put_with_timestamp(keyexpr: &str) -> PushOwned {
        let zid = [0x09u8, 0x0A, 0x0B, 0x0C];
        let put = wz_codecs::lent::MsgPut {
            timestamp: Some(wz_codecs::lent::Timestamp {
                time: 0x1122_3344_5566_7788,
                zid_len: zid.len() as u64,
                zid: sce_forge_runtime::codec::Bytes::try_from(&zid[..]).unwrap(),
            })
            .into(),
            ..wz_codecs::lent::MsgPut::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        let mut push = Push {
            keyexpr: wz_codecs::lent::Wireexpr {
                body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                    id: 0,
                    suffix_len: Some(keyexpr.len() as u64).into(),
                    suffix: Some(sce_forge_runtime::codec::Text::try_from(keyexpr).unwrap()).into(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        push.body = PushOwnedVariant::CodecZenohMsgPut(put);
        push
    }

    /// A Put carrying a wire attachment ext (ext_id 0x03 ZBuf).
    fn push_put_with_attachment(keyexpr: &str, bytes: &[u8]) -> PushOwned {
        let mut ext = wz_codecs::lent::ExtEntry::new();
        ext.set_ext_id(0x03); // ATTACHMENT_EXT_ID_PUSH
        ext.set_enc(0x02); // ENC_ZBUF
        ext.body = wz_codecs::lent::ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
            value_len: bytes.len() as u64,
            value: sce_forge_runtime::codec::Bytes::try_from(bytes).unwrap(),
        });
        let mut put: crate::wire::parts::MsgPutOwned = crate::put_payload::inline(b"").unwrap();
        crate::put_payload::set_chain(
            &mut put,
            [ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap()],
        )
        .unwrap();
        let mut push = Push {
            keyexpr: wz_codecs::lent::Wireexpr {
                body: WireexprVariant::WireexprLocal(wz_codecs::lent::WireexprLocal {
                    id: 0,
                    suffix_len: Some(keyexpr.len() as u64).into(),
                    suffix: Some(sce_forge_runtime::codec::Text::try_from(keyexpr).unwrap()).into(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        push.body = PushOwnedVariant::CodecZenohMsgPut(put);
        push
    }

    #[test]
    fn inbound_put_timestamp_is_projected_when_pubsub_timestamp_on() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        registry
            .register("home/temp", move |sample| {
                f.fetch_add(1, Ordering::SeqCst);
                if sample.timestamp_hint().is_some() {
                    p.fetch_add(1, Ordering::SeqCst);
                }
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_put_with_timestamp("home/temp"))),
            Reliability::Reliable,
        );
        assert_eq!(fired.load(Ordering::SeqCst), 1, "subscriber fires");
        assert_eq!(
            present.load(Ordering::SeqCst),
            1,
            "wire timestamp projects to Sample.timestamp when pubsub-timestamp is on"
        );
    }

    #[test]
    fn inbound_put_attachment_is_projected_when_pubsub_attachment_on() {
        let mut registry = SubscriberRegistry::new();
        let captured: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let cap = captured.clone();
        registry
            .register("home/temp", move |sample| {
                *cap.lock().unwrap() = sample.attachment.map(<[u8]>::to_vec);
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_put_with_attachment(
                "home/temp",
                &[0xDE, 0xAD, 0xBE, 0xEF],
            ))),
            Reliability::Reliable,
        );
        assert_eq!(
            captured.lock().unwrap().as_deref(),
            Some(&[0xDE, 0xAD, 0xBE, 0xEF][..]),
            "wire attachment projects to Sample.attachment verbatim when pubsub-attachment is on"
        );
    }

    #[test]
    fn dispatch_push_fires_when_own_zid_not_set() {
        // Without an installed own_zid the registry cannot recognise
        // self-echo. Fire normally — this is the default state from
        // SubscriberRegistry::new() and the production behaviour
        // before the session-FSM handshake settles.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("demo/temp", move |_s| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        assert!(
            registry.own_zid().is_none(),
            "fresh registry must have no own_zid installed"
        );

        let push = push_put_literal_with_source_info("demo/temp", &[0x01, 0x02, 0x03, 0x04]);
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "no own_zid installed → no dedup, subscriber fires"
        );
    }

    #[test]
    fn dispatch_push_does_not_dedup_on_length_mismatch_prefix_collision() {
        // own_zid = 4 bytes, peer zid = 8 bytes whose first 4 bytes
        // coincide with own. The padded [u8;16] representations both
        // begin with the same 4 bytes, so a naive memcmp on the
        // padded buffer would false-positive. The zid_len-based
        // comparison must reject this.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("demo/temp", move |_s| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        assert!(registry.set_own_zid(vec![0x01, 0x02, 0x03, 0x04]));

        let push = push_put_literal_with_source_info(
            "demo/temp",
            &[0x01, 0x02, 0x03, 0x04, 0xAA, 0xBB, 0xCC, 0xDD],
        );
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);

        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "length-mismatched zid (4 vs 8) must not match even when prefix coincides"
        );
    }

    #[test]
    fn local_publish_ignores_own_zid_dedup() {
        // Loopback path (is_remote=false) bypasses the dedup branch.
        // Otherwise a `Session::publish(Locality::SessionLocal, ...)`
        // by a session that has installed its own_zid would never fire
        // any subscriber — applying the dedup to loopback would
        // silently swallow legitimate in-process publishes.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("demo/temp", move |_s| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        let own = vec![0x01, 0x02, 0x03, 0x04];
        assert!(registry.set_own_zid(own.clone()));

        // Loopback sample carrying source_info.zid == own_zid. dedup
        // must NOT engage because is_remote=false.
        let sample = Sample::new_put("demo/temp", b"local".to_vec())
            .with_source_info(crate::sample::SourceInfo::new(&own, 0, 0));
        let fired = registry.local_publish(&mut (), &sample.record());

        assert_eq!(
            fired, 1,
            "loopback path must fire even when source matches own_zid"
        );
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn set_own_zid_rejects_invalid_lengths() {
        // 0 bytes or 17 bytes are outside the zenoh-pico _Z_ID_LENGTH
        // wire-form range. The setter must reject without mutating
        // state — a silent accept of length 0 would store an own_zid
        // that names no node.
        let mut registry = SubscriberRegistry::new();
        assert!(!registry.set_own_zid(vec![]));
        assert!(registry.own_zid().is_none());
        assert!(!registry.set_own_zid(vec![0u8; 17]));
        assert!(registry.own_zid().is_none());
        assert!(registry.set_own_zid(vec![0x42]));
        assert_eq!(registry.own_zid(), Some(&[0x42u8][..]));
        assert!(registry.set_own_zid(vec![0u8; 16]));
        assert_eq!(registry.own_zid(), Some(&[0u8; 16][..]));
    }

    // Requires pubsub-source-info: the first dispatch asserts a
    // suppressed self-echo, which only engages when source_info is
    // decoded from the wire (see the sibling suppress test).
    #[cfg(feature = "pubsub-source-info")]
    #[test]
    fn clear_own_zid_reenables_callback_fire() {
        // After clear_own_zid a wire-arrived push that would
        // previously have been suppressed as self-echo fires the
        // subscriber. Models the session-close / re-init path.
        let mut registry = SubscriberRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        registry
            .register("demo/temp", move |_s| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
        let own = vec![0x09, 0x08, 0x07, 0x06];
        assert!(registry.set_own_zid(own.clone()));

        // First dispatch: self-echo, suppressed.
        let push = push_put_literal_with_source_info("demo/temp", &own);
        registry.dispatch(&NetworkMessage::Push(Box::new(push)), Reliability::Reliable);
        assert_eq!(counter.load(Ordering::SeqCst), 0);

        // clear_own_zid re-disables dedup.
        registry.clear_own_zid();
        assert!(registry.own_zid().is_none());

        // Same wire content now fires — no dedup state to suppress it.
        let push2 = push_put_literal_with_source_info("demo/temp", &own);
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push2)),
            Reliability::Reliable,
        );
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "clear_own_zid must re-enable normal fire on wire-arrived samples"
        );
    }

    /// R311gb (Track 2) — direct exercise of the no-heap fire entry
    /// `dispatch_borrowed`: the wire path reaches `fire_to_subscribers`
    /// via `dispatch_push`, but this proves the public no-heap entry
    /// itself delivers a borrowed `SampleRef` to a matching sink (and
    /// filters non-matches) without an owned `Sample`.
    #[test]
    fn dispatch_borrowed_delivers_borrowed_sample_to_matching_sink() {
        let mut reg = SubscriberRegistry::new();
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        reg.register("home/temp", move |v: &SampleRef<'_>| {
            assert_eq!(v.keyexpr, "home/temp");
            h.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");
        let fired = reg.dispatch_borrowed(
            &SampleRef::new(
                "home/temp",
                b"21.5",
                SampleKind::Put,
                Reliability::BestEffort,
            ),
            /* is_remote = */ true,
        );
        assert_eq!(fired, 1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let none = reg.dispatch_borrowed(
            &SampleRef::new("other/x", b"", SampleKind::Put, Reliability::BestEffort),
            true,
        );
        assert_eq!(none, 0, "non-matching keyexpr does not fire");
    }

    /// The match memory delivers a repeated key to exactly the subscribers a fresh match
    /// finds, and never a stale set: a subscription registered or retired between two
    /// messages is seen by the second, a key that matches several subscribers reaches them
    /// all in the table's order, and the locality an answer was worked out for is part of
    /// it (a Remote-only subscriber answers a wire-arrived key and not a local-origin one).
    #[test]
    fn the_match_memory_follows_the_subscriptions_and_the_locality() {
        use crate::locality::Locality;

        use std::sync::Mutex;
        use std::vec::Vec;

        let order: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
        let log = |name: &'static str| {
            let order = order.clone();
            move |_: &SampleRef<'_>| order.lock().unwrap().push(name)
        };
        let key = |keyexpr: &'static str| {
            SampleRef::new(keyexpr, b"x", SampleKind::Put, Reliability::Reliable)
        };
        let mut reg = SubscriberRegistry::new();
        let wildcard = reg
            .register("a/*", log("wildcard"))
            .expect("no quota is stated on this table");

        // Three messages on one key: the first is matched, the next two are remembered.
        for _ in 0..3 {
            assert_eq!(reg.dispatch_borrowed(&key("a/x"), true), 1);
        }
        assert_eq!(order.lock().unwrap().len(), 3);

        // A subscription registered now moves the epoch: the next message reaches both,
        // in the table's order, and the one after that (remembered) still does.
        reg.register("a/x", log("exact"))
            .expect("no quota is stated on this table");
        order.lock().unwrap().clear();
        for _ in 0..2 {
            assert_eq!(reg.dispatch_borrowed(&key("a/x"), true), 2);
        }
        assert_eq!(
            *order.lock().unwrap(),
            ["wildcard", "exact", "wildcard", "exact"]
        );

        // A subscription retired moves it again: only the exact one is left.
        assert!(reg.unregister(wildcard));
        order.lock().unwrap().clear();
        for _ in 0..2 {
            assert_eq!(reg.dispatch_borrowed(&key("a/x"), true), 1);
        }
        assert_eq!(*order.lock().unwrap(), ["exact", "exact"]);

        // A key nobody matches is a remembered nobody, and stays so.
        for _ in 0..2 {
            assert_eq!(reg.dispatch_borrowed(&key("other/y"), true), 0);
        }

        // The locality is part of the answer: a Remote-only subscriber is fired for a
        // wire-arrived key and not for a local-origin one, whichever was asked first.
        reg.register_with_locality("loc/k", Locality::Remote, log("remote-only"))
            .expect("no quota is stated on this table");
        order.lock().unwrap().clear();
        assert_eq!(reg.dispatch_borrowed(&key("loc/k"), false), 0);
        assert_eq!(reg.dispatch_borrowed(&key("loc/k"), true), 1);
        assert_eq!(reg.dispatch_borrowed(&key("loc/k"), false), 0);
        assert_eq!(reg.dispatch_borrowed(&key("loc/k"), true), 1);
        assert_eq!(*order.lock().unwrap(), ["remote-only", "remote-only"]);
    }

    /// With slots the memory answers a key that comes again without matching it, and with none
    /// (the build's slot count for its profile's storage policy, `MATCH_MEMO_SLOTS` on the heap
    /// and `MATCH_MEMO_FIXED_SLOTS` on fixed tables, of 0) every message is matched: the one
    /// difference between the two builds, which the test above shows is not a difference in what
    /// is delivered. A key a subscription's registration made stale is matched again either way.
    #[test]
    fn a_repeated_key_is_matched_once_with_slots_and_every_time_without() {
        let scans = || MATCH_SCANS.with(|count| count.get());
        let key = |keyexpr: &'static str| {
            SampleRef::new(keyexpr, b"x", SampleKind::Put, Reliability::Reliable)
        };
        // `SubscriberRegistry::new()` is of this build's profile, so the count that applies is the
        // one its storage policy reads.
        let remembered = if memo_slots::<Profile>(caps::MATCH_MEMO_SLOTS) == 0 {
            5
        } else {
            1
        };
        let mut reg = SubscriberRegistry::new();
        reg.register("a/*", |_: &SampleRef<'_>| {})
            .expect("no quota is stated on this table");

        let start = scans();
        for _ in 0..5 {
            assert_eq!(reg.dispatch_borrowed(&key("a/x"), true), 1);
        }
        let first_key = scans() - start;
        assert_eq!(first_key, remembered, "five messages on one key");

        reg.register("a/x", |_: &SampleRef<'_>| {})
            .expect("no quota is stated on this table");
        let start = scans();
        for _ in 0..5 {
            assert_eq!(reg.dispatch_borrowed(&key("a/x"), true), 2);
        }
        assert_eq!(
            scans() - start,
            remembered,
            "a registration is seen by the next message, then the key is remembered again"
        );
    }

    /// A key is matched by every row whatever the facts of the key an answer reads: a wildcard
    /// row and an equal row reach it, a row that differs does not, and on the fixed backing a key
    /// deeper than the matcher's bound reaches no row, the wildcard one included. Turned red by a
    /// walk that delivers an over-depth key to a wildcard row, or an equal row answered from the
    /// key's facts wrongly.
    #[test]
    fn a_key_reaches_the_rows_it_matches_and_an_over_depth_one_none() {
        const DEEP: &str = "k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k/k";
        assert_eq!(DEEP.split('/').count(), MAX_KEYEXPR_CHUNKS + 1);
        let key = |keyexpr: &'static str| {
            SampleRef::new(keyexpr, b"x", SampleKind::Put, Reliability::Reliable)
        };
        let mut reg = SubscriberRegistry::new();
        for pattern in ["**", "a/b", "a/*"] {
            reg.register(pattern, |_: &SampleRef<'_>| {})
                .expect("no quota is stated on this table");
        }
        assert_eq!(reg.dispatch_borrowed(&key("a/b"), true), 3);
        assert_eq!(reg.dispatch_borrowed(&key("a/c"), true), 2);
        assert_eq!(reg.dispatch_borrowed(&key("b"), true), 1);
        assert_eq!(reg.dispatch_borrowed(&key("a/*"), true), 3);
        // The wildcard row alone reaches it where no bound applies.
        let deep_reaches = usize::from(!crate::bounded::ENFORCES_CAPACITY);
        assert_eq!(reg.dispatch_borrowed(&key(DEEP), true), deep_reaches);
    }

    /// A table of the fixed storage policy holds its cache in RAM and so reads its own count,
    /// `MATCH_MEMO_FIXED_SLOTS` (0 unless the image asks): with slots a repeated key is matched
    /// once and a registration is seen by the next message, with none every message is matched,
    /// and either way a key longer than a slot holds is matched every time it arrives.
    #[test]
    fn a_fixed_table_remembers_a_key_where_its_own_slots_ask_and_never_one_too_long() {
        use crate::bounded::Static;

        struct Noop;
        impl SampleSink for Noop {
            fn deliver(&mut self, _sample: &SampleRef<'_>) {}
        }

        let scans = || MATCH_SCANS.with(|count| count.get());
        let key = |keyexpr: &'static str| {
            SampleRef::new(keyexpr, b"x", SampleKind::Put, Reliability::Reliable)
        };
        let remembered = if caps::MATCH_MEMO_FIXED_SLOTS == 0 {
            5
        } else {
            1
        };
        let mut reg: SubscriberRegistry<Noop, Static> = SubscriberRegistry::default();
        reg.register_sink("a/*", crate::locality::Locality::Any, Noop)
            .expect("one subscription fits");

        let start = scans();
        for _ in 0..5 {
            assert_eq!(reg.dispatch_borrowed(&key("a/x"), true), 1);
        }
        assert_eq!(scans() - start, remembered, "five messages on one key");

        reg.register_sink("a/x", crate::locality::Locality::Any, Noop)
            .expect("two subscriptions fit");
        let start = scans();
        for _ in 0..5 {
            assert_eq!(reg.dispatch_borrowed(&key("a/x"), true), 2);
        }
        assert_eq!(
            scans() - start,
            remembered,
            "a registration is seen by the next message"
        );

        // A key longer than `MATCH_MEMO_KEY_BYTES` is delivered, and matched each time.
        let long: &'static str = std::boxed::Box::leak(
            std::format!("a/{}", "k".repeat(caps::MATCH_MEMO_KEY_BYTES)).into_boxed_str(),
        );
        let start = scans();
        for _ in 0..5 {
            assert_eq!(reg.dispatch_borrowed(&key(long), true), 1);
        }
        assert_eq!(scans() - start, 5, "a key too long for a slot");
    }

    /// A pattern and a key with no wildcard are compared as text, from the facts each was read
    /// for once, and only a wildcard on either side walks the two: a concrete key delivered past
    /// two concrete subscriptions and a wildcard one walks the wildcard one alone, and a wildcard
    /// key walks every subscription.
    #[test]
    fn a_concrete_key_walks_only_the_wildcard_subscriptions() {
        use crate::bounded::Static;

        struct Noop;
        impl SampleSink for Noop {
            fn deliver(&mut self, _sample: &SampleRef<'_>) {}
        }

        if caps::MAX_SUBSCRIPTIONS < 3 {
            return;
        }
        let walks = crate::keyexpr_match::intersect_walks;
        let key = |keyexpr: &'static str| {
            SampleRef::new(keyexpr, b"x", SampleKind::Put, Reliability::Reliable)
        };
        let mut reg: SubscriberRegistry<Noop, Static> = SubscriberRegistry::default();
        for pattern in ["s/one", "s/two", "s/*"] {
            reg.register_sink(pattern, crate::locality::Locality::Any, Noop)
                .expect("three subscriptions fit");
        }

        let start = walks();
        assert_eq!(reg.dispatch_borrowed(&key("s/one"), true), 2);
        assert_eq!(walks() - start, 1, "the wildcard subscription alone");

        let start = walks();
        assert_eq!(reg.dispatch_borrowed(&key("s/other"), true), 1);
        assert_eq!(walks() - start, 1, "a key no concrete subscription equals");

        let start = walks();
        assert_eq!(reg.dispatch_borrowed(&key("s/*"), true), 3);
        assert_eq!(
            walks() - start,
            3,
            "a wildcard key walks every subscription"
        );
    }
}

// ── decode-side feature-isolation NEG (asymmetric pubsub-put /
// pubsub-delete) ──
//
// The main `mod tests` above is gated on BOTH pubsub-put AND
// pubsub-delete (its Del-body POS tests construct the Del variant and
// assert `SampleKind::Del`), so it is entirely cfg'd out under an
// asymmetric build and cannot host these guards. `dispatch_push` routes
// the variant whose consumer feature is OFF to the `_ => return`
// silent-drop (the put arm is `cfg(feature = "pubsub-put")`, the del arm
// `cfg(feature = "pubsub-delete")`). Layer F proves the off feature
// SHRINKS the binary; only these pin the receive BEHAVIOUR — an inbound
// Push of the off variant fires NO subscriber callback, while the ON
// variant still dispatches (so the drop is variant-selective, not a dead
// registry). Each test runs only in the single-variant build its `cfg`
// selects; the run-ci C1d asymmetric lanes
// (`--features codec-push,pubsub-put` and `…,pubsub-delete`) compile
// exactly those two builds, which the symmetric (both-on) lanes never do.
#[cfg(test)]
#[cfg(all(
    feature = "storage-profile",
    feature = "codec-push",
    any(
        all(feature = "pubsub-put", not(feature = "pubsub-delete")),
        all(not(feature = "pubsub-put"), feature = "pubsub-delete"),
    )
))]
mod decode_isolation_tests {
    use super::push_fixtures::{push_with_del_body, push_with_keyexpr};
    use super::*;
    use alloc::boxed::Box;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[cfg(all(feature = "pubsub-put", not(feature = "pubsub-delete")))]
    #[test]
    fn inbound_del_push_is_silently_dropped_when_pubsub_delete_off() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        registry
            .register("home/temp", move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        // Del variant → `pubsub-delete` arm cfg'd out → `_ => return`.
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_del_body("home/temp"))),
            Reliability::Reliable,
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "inbound Del must not fire the subscriber when pubsub-delete is off"
        );

        // Put still dispatches — proves the drop is variant-selective,
        // not a dead/unwired registry.
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_keyexpr("home/temp"))),
            Reliability::Reliable,
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "inbound Put still fires when pubsub-put is on"
        );
    }

    #[cfg(all(not(feature = "pubsub-put"), feature = "pubsub-delete"))]
    #[test]
    fn inbound_put_push_is_silently_dropped_when_pubsub_put_off() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        registry
            .register("home/temp", move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");

        // Put variant → `pubsub-put` arm cfg'd out → `_ => return`.
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_keyexpr("home/temp"))),
            Reliability::Reliable,
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "inbound Put must not fire the subscriber when pubsub-put is off"
        );

        // Del still dispatches — proves the drop is variant-selective.
        registry.dispatch(
            &NetworkMessage::Push(Box::new(push_with_del_body("home/temp"))),
            Reliability::Reliable,
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "inbound Del still fires when pubsub-delete is on"
        );
    }
}

// ── receive-side timestamp / attachment field-drop NEG ──
//
// The main `mod tests` gates on pubsub-timestamp + pubsub-attachment ON
// (the data-plane union), so it cannot host the OFF arm of those two
// projection gates. This module pins it: in a build with `pubsub-put`
// ON but `pubsub-timestamp` / `pubsub-attachment` OFF, dispatch_push's
// Put arm yields `None` for those fields (the
// `#[cfg(not(feature = "pubsub-timestamp"))]` / `..-attachment`
// branches) even though the wire body carries them — the codec
// `MsgPut.timestamp` field and the attachment ext (ext_id 0x03 ZBuf)
// are ungated (struct stability). An un-gating regression would leak
// the field into the Sample on a build that never opted in, and only
// this lane would catch it; Layer F proves the OFF feature shrinks the
// binary, not that the field is dropped. Companion of the encoding /
// source_info pairs in `mod tests` (whose OFF arm the C1d-first lane
// covers); these two metadata fields have no put-on / feature-off build
// there, so they get a dedicated module. The run-ci C1d
// `--features codec-push,pubsub-put` lane (added with the put/delete
// `decode_isolation_tests`) builds exactly this profile — pubsub-put ON,
// every metadata feature OFF — so these RUN there.
#[cfg(test)]
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    feature = "codec-push",
    feature = "pubsub-put",
    not(feature = "pubsub-timestamp"),
    not(feature = "pubsub-attachment"),
))]
mod metadata_decode_isolation_tests {
    use super::*;
    use alloc::boxed::Box;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use sce_forge_runtime::codec::{Bounded, FrameSlice, FrameText, Maybe};
    use std::sync::Arc;
    use wz_codecs::lent::{Push, Wireexpr, WireexprLocal, WireexprVariant};

    /// A literal-keyexpr Put with a `Push::default()` body (no metadata).
    fn put_push_literal(keyexpr: &str) -> PushOwned {
        Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 0,
                    suffix_len: Maybe::some(keyexpr.len() as u64),
                    suffix: Maybe::some(Bounded::new(FrameText::new(keyexpr)).unwrap()),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// A Put carrying a wire `timestamp` (time + 4-byte zid). The codec
    /// `MsgPut.timestamp` field is ungated, so this is constructible with
    /// `pubsub-timestamp` off — that feature gates only the projection.
    fn put_push_with_timestamp(keyexpr: &str) -> PushOwned {
        let zid = [0x01u8, 0x02, 0x03, 0x04];
        let put = wz_codecs::lent::MsgPut {
            timestamp: Maybe::some(wz_codecs::lent::Timestamp {
                time: 0x0102_0304_0506_0708,
                zid_len: zid.len() as u64,
                zid: Bounded::new(FrameSlice::new(&zid[..])).unwrap(),
            }),
            ..wz_codecs::lent::MsgPut::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        let mut push = put_push_literal(keyexpr);
        push.body = PushOwnedVariant::CodecZenohMsgPut(put);
        push
    }

    /// A Put carrying a wire attachment ext (ext_id 0x03 ZBuf). Built by
    /// hand (the `crate::attachment` helper is `attachment-bytes`-gated
    /// and absent in this profile); the wire form is the raw ZBuf value.
    fn put_push_with_attachment(keyexpr: &str, bytes: &[u8]) -> PushOwned {
        let mut ext = wz_codecs::lent::ExtEntry::new();
        ext.set_ext_id(0x03); // ATTACHMENT_EXT_ID_PUSH
        ext.set_enc(0x02); // ENC_ZBUF
        ext.body = wz_codecs::lent::ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
            value_len: bytes.len() as u64,
            value: Bounded::new(FrameSlice::new(bytes)).unwrap(),
        });
        let mut put: crate::wire::parts::MsgPutOwned = crate::put_payload::inline(b"").unwrap();
        crate::put_payload::set_chain(
            &mut put,
            [ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap()],
        )
        .unwrap();
        let mut push = put_push_literal(keyexpr);
        push.body = PushOwnedVariant::CodecZenohMsgPut(put);
        push
    }

    #[test]
    fn inbound_put_timestamp_is_dropped_when_pubsub_timestamp_off() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        registry
            .register("home/temp", move |sample| {
                f.fetch_add(1, Ordering::SeqCst);
                if sample.timestamp.is_some() {
                    p.fetch_add(1, Ordering::SeqCst);
                }
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(put_push_with_timestamp("home/temp"))),
            Reliability::Reliable,
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "subscriber still fires — only the metadata field is dropped"
        );
        assert_eq!(
            present.load(Ordering::SeqCst),
            0,
            "wire timestamp must NOT project to Sample.timestamp when pubsub-timestamp is off"
        );
    }

    #[test]
    fn inbound_put_attachment_is_dropped_when_pubsub_attachment_off() {
        let mut registry = SubscriberRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        registry
            .register("home/temp", move |sample| {
                f.fetch_add(1, Ordering::SeqCst);
                if sample.attachment.is_some() {
                    p.fetch_add(1, Ordering::SeqCst);
                }
            })
            .expect("no quota is stated on this table");
        registry.dispatch(
            &NetworkMessage::Push(Box::new(put_push_with_attachment(
                "home/temp",
                &[0xDE, 0xAD, 0xBE, 0xEF],
            ))),
            Reliability::Reliable,
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "subscriber still fires — only the metadata field is dropped"
        );
        assert_eq!(
            present.load(Ordering::SeqCst),
            0,
            "wire attachment must NOT project to Sample.attachment when pubsub-attachment is off"
        );
    }
}

/// The answers to subscriber interests on the FIXED backing, where the interest
/// table refuses by its storage. On the growable backing none of
/// these refusals is reachable with no quota stated, so the module is gated to
/// the fixed one; a stated quota is the enforcement tests' (`limits.rs`). Interests use the
/// keyexpr-less match-all form so no wildcard feature decides the outcome.
#[cfg(all(
    test,
    feature = "declare-subscriber",
    feature = "interest-future",
    any(not(feature = "alloc"), feature = "bounded-heapless")
))]
mod fixed_backing_interest_tests {
    use super::*;
    use crate::declare_reply_sink::Recorder;
    use alloc::string::String;

    struct Noop;
    impl SampleSink for Noop {
        fn deliver(&mut self, _sample: &SampleRef<'_>) {}
    }

    /// A registry of `subscriptions` subscriptions, each on a key of its own.
    fn registry_with(subscriptions: usize) -> SubscriberRegistry<Noop> {
        let mut reg = SubscriberRegistry::with_sink_backing();
        for id in 0..subscriptions {
            let mut pattern: crate::bounded::BoundedString<16> =
                crate::bounded::BoundedString::default();
            core::fmt::Write::write_fmt(&mut pattern, format_args!("t/{id}")).unwrap();
            reg.register_sink(pattern.as_str(), crate::locality::Locality::Any, Noop)
                .expect("below MAX_SUBSCRIPTIONS");
        }
        reg
    }

    /// Ask `reg` the match-all interest `interest_id` of these flags, its answer written into
    /// `answers`: how many declarations it wrote.
    fn ask(
        reg: &mut SubscriberRegistry<Noop>,
        interest_id: u64,
        (aggregate, current, future): (bool, bool, bool),
        answers: &Recorder,
    ) -> usize {
        reg.respond_to_subscriber_interest_borrowed(
            SubInterestAsk {
                interest_id,
                pattern: None,
                aggregate,
                current,
                future,
            },
            answers,
        )
    }

    /// Two CURRENT dumps of every subscription the table holds are each written whole, where the
    /// interest is read, the second as whole as the first: nothing is held between them that
    /// could fill and cut the second short or refuse it. Turned red by an answer held to a bound
    /// of its own between the read and the write.
    #[test]
    fn every_current_chain_is_written_whole() {
        let n = caps::MAX_SUBSCRIPTIONS;
        let mut reg = registry_with(n);
        let written = Recorder::default();
        for interest in [1u64, 2] {
            assert_eq!(ask(&mut reg, interest, (false, true, false), &written), n);
            let chain = written.take();
            assert_eq!(
                chain.len(),
                n + 1,
                "interest {interest}: each match and the Final"
            );
            assert_eq!(
                chain.last().map(String::as_str),
                Some(alloc::format!("final {interest}").as_str())
            );
        }
        assert_eq!(reg.interest_refusals(), SubInterestRefusals::default());
    }

    /// A FUTURE interest the full table cannot remember loses the push of a
    /// later subscription to that publisher. That loss is counted.
    #[test]
    fn a_future_interest_the_full_table_cannot_hold_is_counted() {
        let mut reg = registry_with(0);
        let written = Recorder::default();
        for id in 0..caps::INLINE_SUB_INTERESTS as u64 {
            ask(&mut reg, id, (false, false, true), &written);
        }
        assert_eq!(reg.interest_refusals().future_interests, 0);
        ask(&mut reg, 99, (false, false, true), &written);
        assert_eq!(reg.interest_refusals().future_interests, 1);
        assert!(
            written.take().is_empty(),
            "a FUTURE-only interest is answered with nothing"
        );
    }

    /// An AGGREGATE CURRENT interest is declared by the id its row takes. With the table full
    /// there is no row, and a `Final` alone would tell the peer that no subscription matches
    /// while one does: the chain is left unanswered and counted. Turned red by a bare `Final`
    /// written for it, or by an aggregate declared under an id no row holds.
    #[test]
    fn an_aggregate_current_interest_without_its_row_is_refused_not_answered_empty() {
        let mut reg = registry_with(1);
        let written = Recorder::default();
        for id in 0..caps::INLINE_SUB_INTERESTS as u64 {
            ask(&mut reg, id, (false, false, true), &written);
        }
        assert!(written.take().is_empty());
        assert_eq!(ask(&mut reg, 99, (true, true, false), &written), 0);
        assert_eq!(reg.interest_refusals().chains, 1);
        assert!(
            written.take().is_empty(),
            "no bare Final for a chain that could not be answered"
        );
    }
}

/// A subscription's id is the `DeclSubscriber.id` it is announced under, a
/// `u32` upstream's decoder refuses to read wider, so the table hands out ids
/// up to `u32::MAX` and refuses past it.
#[cfg(all(test, feature = "alloc"))]
mod entity_id_space_tests {
    use super::*;
    use crate::locality::Locality;

    #[test]
    fn the_last_u32_id_is_handed_out_and_the_next_registration_is_refused() {
        let mut table = SubscriberTable::new();
        table.ids = OwnEntityIds::from_next(Some(u32::MAX));

        let last = table
            .register_sink("topic/a", Locality::Any, BoxedSink::new(|_| {}))
            .expect("the last id is free");
        assert_eq!(last.entity_id(), u32::MAX);
        assert_eq!(last.as_u64(), u64::from(u32::MAX));

        let epoch = table.epoch.get();
        assert_eq!(
            table.register_sink("topic/b", Locality::Any, BoxedSink::new(|_| {})),
            Err(RegisterError::IdsExhausted)
        );
        assert_eq!(table.len(), 1, "the refused subscription is not stored");
        assert_eq!(
            table.epoch.get(),
            epoch,
            "a refusal does not move the table"
        );

        // Retiring a subscription frees its row, not its id: an id a peer may
        // still hold for the retired declaration is not handed out again.
        assert!(table.unregister(last));
        assert_eq!(
            table.register_sink("topic/c", Locality::Any, BoxedSink::new(|_| {})),
            Err(RegisterError::IdsExhausted)
        );
    }

    #[test]
    fn ids_start_at_one_and_count_up() {
        let mut table = SubscriberTable::new();
        let first = table
            .register_sink("topic/a", Locality::Any, BoxedSink::new(|_| {}))
            .expect("registers");
        let second = table
            .register_sink("topic/b", Locality::Any, BoxedSink::new(|_| {}))
            .expect("registers");
        assert_eq!((first.entity_id(), second.entity_id()), (1, 2));
    }

    /// A sink a test can tell apart from another.
    struct Tagged(u8);

    impl SampleSink for Tagged {
        fn deliver(&mut self, _sample: &SampleRef<'_>) {}
    }

    /// A subscription is read and taken by its place in the table's order, the ones after it
    /// closing the gap, and its sink is handed back to the taker; a place past the end takes
    /// nothing and moves nothing.
    #[test]
    fn a_row_is_read_and_taken_by_its_place() {
        let mut table = SubscriberTable::<Tagged>::with_sink_backing();
        for (key, tag) in [("topic/a", 1), ("topic/b", 2), ("topic/c", 3)] {
            table
                .register_sink(key, Locality::Any, Tagged(tag))
                .expect("registers");
        }
        assert_eq!(
            table.row_at(1).map(|(key, sink)| (key, sink.0)),
            Some(("topic/b", 2))
        );
        assert!(table.row_at(3).is_none());
        let epoch = table.epoch.get();
        assert_eq!(table.take_at(1).map(|sink| sink.0), Some(2));
        assert_eq!(table.epoch.get(), epoch + 1, "a removal moves the table");
        assert_eq!(table.len(), 2);
        assert_eq!(table.row_at(1).map(|(key, _)| key), Some("topic/c"));
        assert!(table.take_at(2).is_none(), "nothing past the end");
        assert_eq!(
            table.epoch.get(),
            epoch + 1,
            "a take of nothing moves nothing"
        );
    }

    /// A subscription is found by what its sink holds, at its place in the table's order.
    #[test]
    fn a_row_is_found_by_its_sink() {
        let mut table = SubscriberTable::<Tagged>::with_sink_backing();
        for (key, tag) in [("topic/a", 1), ("topic/b", 2)] {
            table
                .register_sink(key, Locality::Any, Tagged(tag))
                .expect("registers");
        }
        assert_eq!(table.position_of(|sink| sink.0 == 2), Some(1));
        assert_eq!(table.position_of(|sink| sink.0 == 3), None);
        assert!(table.take_at(0).is_some());
        assert_eq!(table.position_of(|sink| sink.0 == 2), Some(0));
    }

    /// A table holding as many subscriptions as its limit admits is full, and refuses the next;
    /// one taken out makes it not full again. The limit is the one its creator resolved: a table
    /// that was given none holds the build's growable bound, which no count reaches. A build that
    /// keeps its own count alone refuses the statement and holds a table to that count. Turned red
    /// by a growable table whose count the build fixes and nothing compares.
    #[test]
    fn a_table_at_its_limit_is_full() {
        use crate::limit_binding::LimitSpec;
        let mut limits = crate::limits::SessionLimits::defaults();
        let stated = limits.select_max_subscriptions(crate::limit_binding::Quota::at_most(2));
        let most = if crate::limits::MaxSubscriptions::DOMAIN.is_singleton() {
            assert!(stated.is_err(), "a build of one value refuses another");
            caps::MAX_SUBSCRIPTIONS
        } else {
            stated.expect("inside the build's domain");
            caps::MAX_SUBSCRIPTIONS.min(2)
        };
        let mut table = SubscriberTable::<Tagged>::with_sink_backing();
        table.limit_to(limits.max_subscriptions_held());
        let mut held = 0;
        while !table.is_full() {
            table
                .register_sink(&alloc::format!("topic/{held}"), Locality::Any, Tagged(0))
                .expect("a table that is not full takes one more");
            held += 1;
            assert!(held <= most, "the bound is reached");
        }
        assert_eq!(held, most, "full only at its bound");
        assert_eq!(
            table
                .register_sink("topic/past", Locality::Any, Tagged(0))
                .map(|_| ()),
            Err(RegisterError::TableFull),
            "a full table refuses as it said"
        );
        assert!(table.take_at(0).is_some());
        assert!(!table.is_full());
    }

    /// An aggregate interest's reply takes its declaration id from the same
    /// counter, so a table with no id left stores no row for it and refuses
    /// the chain rather than answer under an id it does not have.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    #[test]
    fn an_aggregate_interest_is_refused_once_the_ids_are_spent() {
        use crate::declare_reply_sink::Recorder;
        let ask = SubInterestAsk {
            interest_id: 7,
            pattern: Some("topic/a"),
            aggregate: true,
            current: true,
            future: false,
        };
        let mut control = SubscriberRegistry::new();
        let id = control
            .register_sink("topic/a", Locality::Any, BoxedSink::new(|_| {}))
            .expect("registers");
        let written = Recorder::default();
        assert_eq!(
            control.respond_to_subscriber_interest_borrowed(ask, &written),
            1,
            "a table with ids left answers the aggregate interest"
        );
        assert_eq!(
            written.take(),
            [
                alloc::format!("decl {} topic/a 7", id.as_u64() + 1),
                alloc::string::String::from("final 7")
            ],
            "the aggregate under the next id, then the Final"
        );

        let mut spent = SubscriberRegistry::new();
        spent.table.ids = OwnEntityIds::from_next(Some(u32::MAX));
        spent
            .register_sink("topic/a", Locality::Any, BoxedSink::new(|_| {}))
            .expect("the last id is free");
        assert_eq!(
            spent.respond_to_subscriber_interest_borrowed(ask, &written),
            0,
            "no id is left for the aggregate reply"
        );
        assert!(
            written.take().is_empty(),
            "no bare Final for a chain that could not be answered"
        );
    }

    /// A session whose subscriber table and queryable registry number from one count declares a
    /// subscriber, a queryable and the aggregate reply of a peer's Interest under three ids, none
    /// of them another's, and leaves the count past all three; a table and a registry of their
    /// own counts, the control, each declare under 1. Red on a registry that numbers from a count
    /// of its own while it is given one, or on an aggregate reply that does not take its id from
    /// its table's source.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "interest-future",
        target_has_atomic = "64"
    ))]
    #[test]
    fn a_sessions_subscriber_queryable_and_aggregate_reply_take_three_ids() {
        use crate::declare_reply_sink::Recorder;
        use crate::entity_ids::NodeIds;
        use crate::query::QueryableRegistry;
        use crate::query_sink::BoxedQuerySink;
        let ask = SubInterestAsk {
            interest_id: 7,
            pattern: Some("topic/a"),
            aggregate: true,
            current: true,
            future: false,
        };

        let mut own_subscribers = SubscriberRegistry::new();
        let mut own_queryables = QueryableRegistry::new();
        let own = (
            own_subscribers
                .register_sink("topic/a", Locality::Any, BoxedSink::new(|_| {}))
                .expect("registers")
                .entity_id(),
            own_queryables
                .register_sink(
                    "topic/a",
                    Locality::Any,
                    false,
                    BoxedQuerySink::new(|_, _| {}),
                )
                .expect("registers")
                .entity_id(),
        );
        assert_eq!(own, (1, 1), "two counts of their own each hand out 1");

        let session = NodeIds::new();
        let mut subscribers =
            SubscriberRegistry::<BoxedSink, Profile, &NodeIds>::numbered_by(&session);
        let mut queryables =
            QueryableRegistry::<BoxedQuerySink, Profile, &NodeIds>::numbered_by(&session);
        let subscriber = subscribers
            .register_sink("topic/a", Locality::Any, BoxedSink::new(|_| {}))
            .expect("registers");
        let queryable = queryables
            .register_sink(
                "topic/a",
                Locality::Any,
                false,
                BoxedQuerySink::new(|_, _| {}),
            )
            .expect("registers");
        let written = Recorder::default();
        assert_eq!(
            subscribers.respond_to_subscriber_interest_borrowed(ask, &written),
            1,
            "the aggregate interest is answered"
        );
        assert_eq!(
            (subscriber.entity_id(), queryable.entity_id()),
            (1, 2),
            "the queryable takes the id after the subscriber's"
        );
        assert_eq!(
            written.take(),
            [
                alloc::string::String::from("decl 3 topic/a 7"),
                alloc::string::String::from("final 7")
            ],
            "the aggregate reply takes the id after the queryable's"
        );
        assert_eq!(
            session.next(),
            Some(4),
            "the one count stands past all three"
        );
    }
}

/// The answer of a build that keeps no peer's interest (`interest-answer` without
/// `interest-future`, the zenoh-pico preset's group): a CURRENT interest is answered by one
/// declaration for each subscription it reaches and its `Final`, an AGGREGATE one too, and nothing
/// of an interest is kept, so its FUTURE half and its cancellation are answered with nothing.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-answer",
    not(feature = "interest-future")
))]
mod current_answer_tests {
    use super::*;
    use crate::declare_reply_sink::Recorder;
    use crate::locality::Locality;

    /// Ask `reg` interest `interest_id` on `pattern` of these flags: how many declarations it
    /// wrote, and what it wrote.
    fn asked(
        reg: &mut SubscriberRegistry<BoxedSink>,
        interest_id: u64,
        pattern: Option<&str>,
        (aggregate, current, future): (bool, bool, bool),
    ) -> (usize, std::vec::Vec<String>) {
        let written = Recorder::default();
        let count = reg.respond_to_subscriber_interest_borrowed(
            SubInterestAsk {
                interest_id,
                pattern,
                aggregate,
                current,
                future,
            },
            &written,
        );
        (count, written.take())
    }

    /// An AGGREGATE CURRENT and FUTURE interest on `topic/a` is answered by the one subscription
    /// on that key, under its own id, and the `Final`; the subscription on `topic/b` is not
    /// named. Turned red by an answer written in the aggregate form, or by a chain left without
    /// its `Final`.
    #[test]
    fn a_current_interest_is_answered_by_subscription() {
        let mut reg = SubscriberRegistry::new();
        let a = reg
            .register_sink("topic/a", Locality::Any, BoxedSink::new(|_| {}))
            .expect("registers");
        reg.register_sink("topic/b", Locality::Any, BoxedSink::new(|_| {}))
            .expect("registers");
        assert_eq!(
            asked(&mut reg, 7, Some("topic/a"), (true, true, true)),
            (
                1,
                std::vec![
                    std::format!("decl {} topic/a 7", a.as_u64()),
                    String::from("final 7")
                ]
            ),
            "the subscription's own declaration, then the Final"
        );
    }

    /// A FUTURE-only interest and the interest's cancellation are answered with nothing. The
    /// CONTROL is a CURRENT interest asked after them, whose chain is written. Turned red by a
    /// FUTURE-only interest answered with a `Final`.
    #[test]
    fn a_future_only_interest_and_its_cancellation_write_nothing() {
        let mut reg = SubscriberRegistry::new();
        assert_eq!(
            asked(&mut reg, 8, Some("topic/a"), (false, false, true)),
            (0, std::vec![]),
            "a FUTURE-only interest owes nothing"
        );
        let a = reg
            .register_sink("topic/a", Locality::Any, BoxedSink::new(|_| {}))
            .expect("registers");
        assert_eq!(
            asked(&mut reg, 8, None, (false, false, false)),
            (0, std::vec![]),
            "a cancellation owes nothing"
        );
        assert_eq!(
            asked(&mut reg, 9, None, (false, true, false)),
            (
                1,
                std::vec![
                    std::format!("decl {} topic/a 9", a.as_u64()),
                    String::from("final 9")
                ]
            ),
            "the control: a CURRENT interest is answered"
        );
    }
}

/// The receive match cache of a heap table that has grown past the 65536 positions a slot keeps
/// in 16 bits: a key that matched a subscriber beyond them is delivered by the scan each time and
/// never answered from a slot, where a position cut to 16 bits would name another subscriber.
///
/// The table is filled with real rows rather than a cache slot written by hand: 65537 rows of a
/// short pattern cost a few megabytes and three scans of them a few milliseconds, and the test
/// then goes through the same registration and delivery a session does.
///
/// Only a build whose subscriber tables may grow past the positions has the case: a fixed build
/// states its capacity as every table's quota (`MAX_SUBSCRIPTIONS`), a table on the heap policy
/// included, and that capacity fits the 16 bits by the build-time assertion beside the cache.
#[cfg(all(test, feature = "alloc", not(feature = "bounded-heapless")))]
mod match_memo_position_tests {
    use super::*;
    use crate::bounded::Heap;
    use crate::locality::Locality;
    use crate::sample::{Reliability, SampleKind};

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Counts each delivery into the counter it shares.
    struct Count(Arc<AtomicUsize>);
    impl SampleSink for Count {
        fn deliver(&mut self, _sample: &SampleRef<'_>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    // A build whose engine lends the tables at the open (`limits-lent-at-open`) states the build's
    // count as a heap table's quota too, so its table refuses the rows this case needs.
    #[cfg(not(feature = "limits-lent-at-open"))]
    #[test]
    fn a_key_matched_past_the_16_bit_positions_is_scanned_each_time_and_not_remembered() {
        let scans = || MATCH_SCANS.with(|count| count.get());
        let elsewhere = Arc::new(AtomicUsize::new(0));
        let target = Arc::new(AtomicUsize::new(0));
        let mut table: SubscriberTable<Count, Heap> = SubscriberTable::default();
        // Every position 16 bits can name holds a subscriber the key does not reach.
        for _ in 0..=usize::from(u16::MAX) {
            table
                .register_sink("other/x", Locality::Any, Count(elsewhere.clone()))
                .expect("a heap table grows");
        }
        // The one it reaches is at 65536, which is position 0 once cut to 16 bits.
        table
            .register_sink("k", Locality::Any, Count(target.clone()))
            .expect("a heap table grows");
        assert_eq!(table.len(), usize::from(u16::MAX) + 2);

        let sample = SampleRef::new("k", b"x", SampleKind::Put, Reliability::Reliable);
        let start = scans();
        for _ in 0..3 {
            assert_eq!(table.dispatch_borrowed(&sample, false), 1);
        }
        assert_eq!(
            target.load(Ordering::Relaxed),
            3,
            "each message reaches the subscriber the key matches"
        );
        assert_eq!(elsewhere.load(Ordering::Relaxed), 0, "and no other");
        assert_eq!(
            scans() - start,
            3,
            "the key is matched by the scan each time, never answered from a slot"
        );
    }

    /// The count a heap table's creator states is the count its cache holds: none matches a
    /// repeated key every time, one remembers it after the first, and each delivers the same.
    #[test]
    fn a_heap_table_remembers_as_many_keys_as_its_creator_states() {
        let scans = || MATCH_SCANS.with(|count| count.get());
        let delivered = Arc::new(AtomicUsize::new(0));
        let mut table: SubscriberTable<Count, Heap> = SubscriberTable::default();
        table
            // A literal key: a build without the wildcard features matches `a/*` only as text.
            .register_sink("a/x", Locality::Any, Count(delivered.clone()))
            .expect("a heap table grows");
        let sample = SampleRef::new("a/x", b"x", SampleKind::Put, Reliability::Reliable);
        for (stated, matched) in [(0, 5), (1, 1)] {
            table.limit_memo_to(stated);
            assert_eq!(table.memo_slot_count(), stated);
            let start = scans();
            for _ in 0..5 {
                assert_eq!(table.dispatch_borrowed(&sample, true), 1);
            }
            assert_eq!(
                scans() - start,
                matched,
                "{stated} slots, five messages on one key"
            );
        }
        assert_eq!(
            delivered.load(Ordering::Relaxed),
            10,
            "every message is delivered"
        );
    }

    /// A stream of one key is answered from the slot the message before it was, without hashing
    /// the key again, though no caller says the key repeats; a different key is not answered from
    /// that slot, and a registration between two messages is seen by the second.
    #[test]
    fn a_stream_of_one_key_is_answered_without_hashing_it_again() {
        let hashes = || MEMO_HASHES.with(|count| count.get());
        let scans = || MATCH_SCANS.with(|count| count.get());
        let delivered = Arc::new(AtomicUsize::new(0));
        let mut table: SubscriberTable<Count, Heap> = SubscriberTable::default();
        table
            // A literal key: a build without the wildcard features matches a pattern only as text.
            .register_sink("a/x", Locality::Any, Count(delivered.clone()))
            .expect("a heap table grows");
        table.limit_memo_to(1);
        let sample = |keyexpr: &'static str| {
            SampleRef::new(keyexpr, b"x", SampleKind::Put, Reliability::Reliable)
        };

        let (hashed, scanned) = (hashes(), scans());
        for _ in 0..5 {
            assert_eq!(table.dispatch_borrowed(&sample("a/x"), true), 1);
        }
        assert_eq!(
            hashes() - hashed,
            1,
            "the key is hashed for its first message alone"
        );
        assert_eq!(scans() - scanned, 1, "and matched for it alone");

        assert_eq!(
            table.dispatch_borrowed(&sample("a/y"), true),
            0,
            "another key is not answered from the slot the stream left"
        );
        assert_eq!(delivered.load(Ordering::Relaxed), 5);

        table
            .register_sink("a/x", Locality::Any, Count(delivered.clone()))
            .expect("a heap table grows");
        let scanned = scans();
        assert_eq!(table.dispatch_borrowed(&sample("a/x"), true), 2);
        assert_eq!(
            scans() - scanned,
            1,
            "a registration is seen by the next message"
        );
        assert_eq!(delivered.load(Ordering::Relaxed), 7);
    }
}

/// The announcements a heap table writes: every row of its interests is read where the table's
/// moves are reconciled, so a heap table holding more rows than a table of the fixed policy
/// (`INLINE_SUB_INTERESTS`) announces to every one of them, where a list of the build's fixed policy would stop at that
/// many without counting the rest.
///
/// Only a build whose interest tables may grow past that count has the case: a fixed build, and
/// one whose engine lends the tables at the open (`limits-lent-at-open`), states the count as
/// every table's quota, a table on the heap policy included
/// ([`SubscriberPeer::limit_interests_to`]), so no table of it holds more rows than its lists do.
#[cfg(all(
    test,
    feature = "alloc",
    not(feature = "bounded-heapless"),
    not(feature = "limits-lent-at-open"),
    feature = "declare-subscriber",
    feature = "interest-future",
    any(feature = "keyexpr-wildcard-double", feature = "declare-undeclare")
))]
mod heap_table_interest_answer_tests {
    use super::*;
    use crate::bounded::Heap;
    use crate::declare_reply_sink::Recorder;
    use crate::locality::Locality;

    struct Noop;
    impl SampleSink for Noop {
        fn deliver(&mut self, _sample: &SampleRef<'_>) {}
    }

    /// One interest more than a table of the fixed policy holds.
    const INTERESTS: u64 = caps::INLINE_SUB_INTERESTS as u64 + 1;

    /// Ask `reg` the match-all interest `interest_id` of these flags, its answer written into
    /// `answers`.
    fn ask(
        reg: &mut SubscriberRegistry<Noop, Heap>,
        interest_id: u64,
        (aggregate, current, future): (bool, bool, bool),
        answers: &Recorder,
    ) {
        reg.respond_to_subscriber_interest_borrowed(
            SubInterestAsk {
                interest_id,
                pattern: None,
                aggregate,
                current,
                future,
            },
            answers,
        );
    }

    /// A match-all FUTURE interest is stored under `**`, so a subscription matches it only
    /// where the matcher reads `**` as a wildcard.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_new_subscription_is_announced_to_every_future_interest_of_a_heap_table() {
        let mut reg: SubscriberRegistry<Noop, Heap> = SubscriberRegistry::default();
        let written = Recorder::default();
        for interest in 0..INTERESTS {
            ask(&mut reg, interest, (false, false, true), &written);
        }
        assert!(
            written.take().is_empty(),
            "a FUTURE-only interest writes nothing"
        );
        assert_eq!(reg.peer().interest_count() as u64, INTERESTS);
        let id = reg
            .register_sink("t/0", Locality::Any, Noop)
            .expect("a heap table grows");
        reg.reconcile(&written);
        let mut told = written.take();
        told.sort();
        let mut each: std::vec::Vec<std::string::String> = (0..INTERESTS)
            .map(|interest| std::format!("decl {} t/0 {interest}", id.as_u64()))
            .collect();
        each.sort();
        assert_eq!(told, each, "one announcement to each interest");
        assert_eq!(
            reg.peer().interest_refusals(),
            SubInterestRefusals::default()
        );
    }

    /// Every announced aggregate of a heap table is retracted when the last subscription it stood
    /// for goes, however many rows the table holds.
    #[cfg(feature = "declare-undeclare")]
    #[test]
    fn a_retirement_retracts_every_announced_aggregate_of_a_heap_table() {
        let mut reg: SubscriberRegistry<Noop, Heap> = SubscriberRegistry::default();
        let id = reg
            .register_sink("t/0", Locality::Any, Noop)
            .expect("a heap table grows");
        let written = Recorder::default();
        for interest in 0..INTERESTS {
            ask(&mut reg, interest, (true, true, true), &written);
        }
        assert_eq!(
            written.take().len() as u64,
            2 * INTERESTS,
            "each aggregate declared and its Final"
        );
        assert!(reg.unregister(id));
        reg.reconcile(&written);
        let retracted = written.take();
        assert_eq!(retracted.len() as u64, INTERESTS, "one retraction each");
        assert!(retracted.iter().all(|line| line.starts_with("undecl ")));
    }

    /// An answer whose link refuses one of its declarations ends there, with no `Final`, which
    /// would tell the peer that it was told every subscription that matches. The CONTROL is the
    /// same answer on a link that takes it. Turned red by `write_concrete_chain` writing past a
    /// refusal.
    #[test]
    fn an_answer_refused_a_declaration_ends_without_its_final() {
        let mut reg: SubscriberRegistry<Noop, Heap> = SubscriberRegistry::default();
        let [first, second] = ["t/0", "t/1"].map(|key| {
            reg.register_sink(key, Locality::Any, Noop)
                .expect("a heap table grows")
                .as_u64()
        });
        let written = Recorder::default();
        ask(&mut reg, 1, (false, true, false), &written);
        let whole = written.take();
        assert_eq!(whole.len(), 3, "CONTROL: {whole:?}");
        let refusing = Recorder::refusing(
            &std::format!("decl {second} "),
            crate::send_wire_error::SendWireError::Expired,
        );
        ask(&mut reg, 2, (false, true, false), &refusing);
        assert_eq!(refusing.take(), [std::format!("decl {first} t/0 2")]);
    }

    /// An AGGREGATE answer whose link refuses its declaration ends with no `Final`, and its row is
    /// held as untold, so nothing is retracted of it as its subscription goes. The CONTROL is the
    /// same answer on a link that takes it, retracted once. Turned red by `answer_kept` writing
    /// the `Final` past a refusal, or holding a refused aggregate as told.
    #[cfg(feature = "declare-undeclare")]
    #[test]
    fn an_aggregate_answer_refused_its_declaration_is_held_as_untold() {
        let why = crate::send_wire_error::SendWireError::Expired;
        for (link, told, retracted) in [
            (Recorder::default(), 2, 1),
            (Recorder::refusing("decl ", why), 0, 0),
        ] {
            let mut reg: SubscriberRegistry<Noop, Heap> = SubscriberRegistry::default();
            let id = reg
                .register_sink("t/0", Locality::Any, Noop)
                .expect("a heap table grows");
            ask(&mut reg, 1, (true, true, true), &link);
            let answer = link.take();
            assert_eq!(answer.len(), told, "{answer:?}");
            assert!(reg.unregister(id));
            reg.reconcile(&link);
            let after = link.take();
            assert_eq!(after.len(), retracted, "{after:?}");
        }
    }

    /// The side lists the key of each interest it keeps a row of, a CURRENT-only one among them,
    /// and none once the interest's `Final` retired it. One that names no key is kept, for the
    /// subscribers on every key, and listed by none, as upstream lists only an Interest that holds
    /// a resource (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `i.res.as_ref()`). The CONTROL is
    /// the count of the rows kept, the keyless one's among them. Turned red by a key read off
    /// another row, a retired interest still listed, or a keyless row listed under `**`.
    #[test]
    fn the_kept_future_interests_are_listed_by_their_keys() {
        let mut reg: SubscriberRegistry<Noop, Heap> = SubscriberRegistry::default();
        let written = Recorder::default();
        let keyed = |reg: &mut SubscriberRegistry<Noop, Heap>, interest_id, pattern, flags| {
            let (current, future) = flags;
            reg.respond_to_subscriber_interest_borrowed(
                SubInterestAsk {
                    interest_id,
                    pattern: Some(pattern),
                    aggregate: false,
                    current,
                    future,
                },
                &written,
            );
        };
        keyed(&mut reg, 1, "demo/a", (false, true));
        keyed(&mut reg, 3, "demo/c", (true, false));
        ask(&mut reg, 2, (false, false, true), &written);
        assert_eq!(reg.peer().interest_count(), 3, "CONTROL: each is kept");
        let mut keys: std::vec::Vec<&str> = reg.peer().interest_keys().collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["demo/a", "demo/c"],
            "the keyless one is listed by no key"
        );
        keyed(&mut reg, 3, "demo/c", (false, false));
        ask(&mut reg, 2, (false, false, false), &written);
        assert_eq!(
            reg.peer().interest_count(),
            1,
            "CONTROL: the two are retired"
        );
        let keys: std::vec::Vec<&str> = reg.peer().interest_keys().collect();
        assert_eq!(keys, ["demo/a"]);
    }
}

#[cfg(all(test, feature = "alloc"))]
mod local_subscribers_tests {
    use super::*;
    use crate::locality::Locality;

    /// The subscriber table reads as the session's local subscribers: its ids, patterns and
    /// origins, the count that moves with them, and the sinks a key reaches from each origin.
    /// A table told to keep no peer's Interest answers a FUTURE subscriber Interest by
    /// subscription and keeps no row of it, so a subscription declared later is told nothing; the
    /// CONTROL is the same Interest on a table told nothing, which keeps the row and tells the later
    /// subscription. Red on `SubscriberTable::keeps_interests` not reading what `keep_interests`
    /// was told.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    #[test]
    fn a_table_told_to_keep_no_interest_keeps_no_row_of_one() {
        for keeps in [false, true] {
            let mut table = SubscriberTable::<BoxedSink>::new();
            if !keeps {
                table.keep_interests(false);
            }
            table.register("a/b", |_| {}).unwrap();
            let mut peer: SubscriberPeer = SubscriberPeer::default();
            let keys = <crate::bounded::Profile as crate::bounded::Storage>::Keys::default();
            let written = crate::declare_reply_sink::Recorder::default();
            let ask = SubInterestAsk {
                interest_id: 7,
                pattern: Some("a/*"),
                aggregate: false,
                current: true,
                future: true,
            };
            peer.answer_subscriber_interest(&keys, &mut table, ask, &written);
            assert_eq!(
                written.take().last().map(String::as_str),
                Some("final 7"),
                "keeps {keeps}: the CURRENT half is answered and ends with its Final"
            );
            assert_eq!(
                peer.interest_count(&keys),
                usize::from(keeps),
                "keeps {keeps}"
            );
            let later = table.register("a/c", |_| {}).unwrap();
            peer.reconcile(&keys, &table, &written);
            assert_eq!(
                written
                    .take()
                    .contains(&std::format!("decl {} a/c 7", later.as_u64())),
                keeps,
                "keeps {keeps}: the later subscription is told the Interest's peer"
            );
        }
    }

    #[test]
    fn the_table_reads_as_the_sessions_local_subscribers() {
        let mut table = SubscriberTable::<BoxedSink>::new();
        let epoch = LocalSubscribers::epoch(&table);
        let next = table.next_subscription_id();
        let any = table.register("a/b", |_| {}).unwrap();
        let remote = table
            .register_with_locality("a/b", Locality::Remote, |_| {})
            .unwrap();
        assert_eq!(any.as_u64(), next);
        assert_ne!(LocalSubscribers::epoch(&table), epoch);
        assert!(table.next_subscription_id() > remote.as_u64());
        assert_eq!(table.pattern_of(remote.as_u64()), Some("a/b"));
        let mut seen = std::vec::Vec::new();
        table.for_each_subscription(FaceLink::UNNAMED, &mut |id, _pattern, origin| {
            seen.push((id, origin))
        });
        assert_eq!(
            seen,
            std::vec![
                (any.as_u64(), Locality::Any),
                (remote.as_u64(), Locality::Remote)
            ]
        );
        assert!(LocalSubscribers::has_local_matching(&table, "a/b"));
        assert!(!LocalSubscribers::has_local_matching(&table, "b"));
        let mut calls = 0usize;
        assert_eq!(
            table.fire_matching("a/b", false, false, |_, _row: RowAccess<'_, BoxedSink>| {
                calls += 1
            }),
            2
        );
        assert_eq!(calls, 2, "from a peer, both subscriptions hear it");
        assert_eq!(
            table.fire_matching("a/b", true, false, |_, _row: RowAccess<'_, BoxedSink>| {
                calls += 1
            }),
            1
        );
        assert_eq!(
            calls, 3,
            "from the session, only the one that hears any origin"
        );
    }

    /// The delivery the trait offers is the receive path's: each subscription it reaches is
    /// handed the sample through its own sink, and a subscription that hears only peers is not
    /// reached by what the session publishes.
    #[test]
    fn a_local_sample_reaches_only_the_sinks_that_hear_the_session() {
        use crate::sample::{Reliability, SampleKind};

        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let mut table = SubscriberTable::<BoxedSink>::new();
        let any_heard = Arc::new(AtomicUsize::new(0));
        let remote_heard = Arc::new(AtomicUsize::new(0));
        let heard = any_heard.clone();
        table
            .register("a/b", move |_| {
                heard.fetch_add(1, Ordering::Relaxed);
            })
            .unwrap();
        let heard = remote_heard.clone();
        table
            .register_with_locality("a/b", Locality::Remote, move |_| {
                heard.fetch_add(1, Ordering::Relaxed);
            })
            .unwrap();
        let sample = SampleRef::new("a/b", b"x", SampleKind::Put, Reliability::Reliable);
        assert_eq!(
            table.fire_matching("a/b", true, false, |id, row: RowAccess<'_, BoxedSink>| {
                SampleDelivery::<BoxedSink, _>::deliver(&mut (), id, row, &sample, FanOut::begin())
            }),
            1
        );
        assert_eq!(any_heard.load(Ordering::Relaxed), 1);
        assert_eq!(remote_heard.load(Ordering::Relaxed), 0);
        assert_eq!(
            table.fire_matching("a/b", false, false, |id, row: RowAccess<'_, BoxedSink>| {
                SampleDelivery::<BoxedSink, _>::deliver(&mut (), id, row, &sample, FanOut::begin())
            }),
            2
        );
        assert_eq!(any_heard.load(Ordering::Relaxed), 2);
        assert_eq!(remote_heard.load(Ordering::Relaxed), 1);
    }

    /// A row restricted to some links hears a peer's message only through a face of one of them,
    /// an answer the match memory kept for one face's message is not handed another face's, and
    /// the session's own publish, which comes through no link, reaches it.
    #[cfg(feature = "link-sets")]
    #[test]
    fn a_restricted_row_hears_a_peer_only_through_a_face_its_links_name() {
        use crate::link_restriction::{FaceLink, LinkRestriction, LinkSlot, RowLinks};
        let mut table = SubscriberTable::<BoxedSink>::new();
        let near = FaceLink::of(LinkSlot::new(1));
        let far = FaceLink::of(LinkSlot::new(2));
        let any = table.register("a/b", |_| {}).unwrap();
        let only_far = table
            .register_sink_linked(
                "a/b",
                Locality::Any,
                RowLinks::of(LinkRestriction::only([2]).expect("one slot")),
                BoxedSink::new(|_| {}),
            )
            .unwrap();
        let mut heard = |face: FaceLink| {
            let mut ids = std::vec::Vec::new();
            let how = PeerDelivery {
                face,
                ..PeerDelivery::default()
            };
            let fired =
                table.deliver_from_peer("a/b", None, how, |id, _row: RowAccess<'_, BoxedSink>| {
                    ids.push(id)
                });
            assert_eq!(fired, ids.len());
            ids
        };
        assert_eq!(heard(far), std::vec![any, only_far]);
        assert_eq!(
            heard(near),
            std::vec![any],
            "the far face's kept answer is not the near one's"
        );
        assert_eq!(heard(FaceLink::UNNAMED), std::vec![any]);
        assert_eq!(heard(far), std::vec![any, only_far]);
        assert_eq!(
            table.fire_matching("a/b", true, false, |_, _row: RowAccess<'_, BoxedSink>| {}),
            2,
            "the session's own publish reaches both"
        );
    }

    /// A subscriber whose rule hears every link (`LinkRule::HEAR_ALL`) hears a peer through a
    /// face its set does not name, while the faces it may be told to stay its set's. CONTROL: the
    /// same set with no rule hears that face's message not. Turned red by `row_reaches_asked`
    /// judging the face by `RowLinks::admits` again.
    #[cfg(all(feature = "link-sets", feature = "entity-link-rules"))]
    #[test]
    fn a_subscriber_that_hears_every_link_hears_a_face_its_set_does_not_name() {
        use crate::link_restriction::{FaceLink, LinkRestriction, LinkRule, LinkSlot, RowLinks};
        let mut table = SubscriberTable::<BoxedSink>::new();
        let near = FaceLink::of(LinkSlot::new(1));
        let set = LinkRestriction::only([2]).expect("one slot");
        let rule = LinkRule::of_bits(LinkRule::HEAR_ALL, true).expect("a subscriber's rule");
        let hearing = RowLinks::ruled(set, rule, 0);
        let all = table
            .register_sink_linked("a/b", Locality::Any, hearing, BoxedSink::new(|_| {}))
            .unwrap();
        let plain = table
            .register_sink_linked(
                "a/b",
                Locality::Any,
                RowLinks::of(set),
                BoxedSink::new(|_| {}),
            )
            .unwrap();
        let mut ids = std::vec::Vec::new();
        let how = PeerDelivery {
            face: near,
            ..PeerDelivery::default()
        };
        table.deliver_from_peer("a/b", None, how, |id, _row: RowAccess<'_, BoxedSink>| {
            ids.push(id)
        });
        assert_eq!(
            ids,
            std::vec![all],
            "CONTROL: the row of no rule hears it not"
        );
        assert_ne!(all, plain);
        assert!(!hearing.admits(near), "told to its set alone");
    }

    /// A peer's interest is answered with the subscriptions its face may be told of: one
    /// restricted to another link is left out of the answer.
    #[cfg(all(
        feature = "link-sets",
        feature = "declare-subscriber",
        feature = "interest-answer"
    ))]
    #[test]
    fn an_interest_is_answered_with_the_subscriptions_its_face_may_be_told_of() {
        let keys = crate::bounded::InlineKeys;
        use crate::link_restriction::{LinkRestriction, LinkSlot};
        let mut table = SubscriberTable::<BoxedSink>::new();
        table.register("a/b", |_| {}).unwrap();
        table
            .register_sink_linked(
                "a/c",
                Locality::Any,
                RowLinks::of(LinkRestriction::only([2]).expect("one slot")),
                BoxedSink::new(|_| {}),
            )
            .unwrap();
        let mut near: SubscriberPeer = SubscriberPeer::default();
        near.set_face_link(FaceLink::of(LinkSlot::new(1)));
        let mut far: SubscriberPeer = SubscriberPeer::default();
        far.set_face_link(FaceLink::of(LinkSlot::new(2)));
        let ask = SubInterestAsk {
            interest_id: 1,
            pattern: None,
            aggregate: false,
            current: true,
            future: false,
        };
        assert_eq!(
            table.respond_to_subscriber_interest_borrowed(
                crate::table_view::TableViewMut::new(&mut near, &keys),
                ask,
                &crate::declare_reply_sink::Unanswered
            ),
            1,
            "the near face is not told of the subscription restricted to the far link"
        );
        assert_eq!(
            table.respond_to_subscriber_interest_borrowed(
                crate::table_view::TableViewMut::new(&mut far, &keys),
                ask,
                &crate::declare_reply_sink::Unanswered
            ),
            2
        );
    }
}
