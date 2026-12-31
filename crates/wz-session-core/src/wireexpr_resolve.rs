// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R310.5a / R311di-13 — `resolve_wireexpr` peer-keyexpr-table lookup.
//!
//! Free-standing helper shared by the application-layer remote-
//! declaration registries (`RemoteSubscriberRegistry`,
//! `RemoteQueryableRegistry`, `LivelinessRegistry`,
//! `LivelinessSubscriberRegistry`). Mirrors the resolver inside
//! `wz-runtime-tokio::pubsub::SubscriberRegistry` so the four sibling
//! registries don't need a reference back to that registry to compose
//! a literal keyexpr from a Wireexpr + the peer mapping table.
//!
//! (Every intra-doc link in THIS module header is fully qualified on purpose:
//! the outer `///` on `pub mod wireexpr_resolve;` in `lib.rs` merges with it and
//! the pair resolves in the CRATE ROOT scope, where these names are not
//! imported. R311y739 paid five broken links to relearn it.)
//!
//! ## The table is ONE id space, and the wire says which one it meant
//!
//! R311y604 — a keyexpr id means nothing on its own: it is an index into the
//! id space of whoever DECLARED it, and the `M` bit picks the space. Every
//! caller here holds the PEER's space, so an `M=1` (`Mapping::Sender`)
//! reference resolves and an `M=0` (`Mapping::Receiver`) one — which names OUR
//! space — resolves to `None` instead of being read out of the peer's table.
//!
//! Both upstreams keep the two apart: zenoh's face holds `remote_mappings` and
//! `local_mappings` and selects on the bit (`dispatcher/face.rs:126-127`), and
//! zenoh-pico carries `_mapping` on every `_z_wireexpr_t` for exactly this
//! reason — its own header says the field exists because "there are collisions
//! on `_id` value between peers/local" (`protocol/core.h:148-151`).
//!
//! **R311y739 — resolving OUR ids is now built.**
//! [`MappingSpaces`] carries the
//! two spaces side by side exactly as zenoh's face does, and a caller that owns
//! an [`OwnMappingSpace`] hands it over
//! with `MappingSpaces::with_own`; an
//! `M=0` alias then resolves out of OUR space and never out of the peer's. A
//! caller that genuinely has only the peer's space (a relay face, which absorbs
//! the peer's declarations and emits none of its own) keeps
//! `MappingSpaces::peer_only`
//! and keeps refusing `M=0` aliases — the refusal
//! is still the right answer THERE, because there is no second space to read.
//!
//! What the refusal cost while it was the only answer: a zenoh peer PREFERS the
//! id we declared and stamps it `Mapping::Receiver`, so every session that
//! called `send_declare_keyexpr` started losing the peer's aliased traffic on
//! the next message. The table was already being written (the session's own
//! declarations, `crate::declared_keyexprs`); only the plumbing to the registries
//! was missing.

#[cfg(feature = "alloc")]
use alloc::string::{String, ToString};

#[cfg(feature = "alloc")]
use hashbrown::HashMap;

use crate::bounded::{BoundedString, InlineKeys, KeyBacking, Static, Storage};
use crate::caps;
use crate::id_map::{IdRead, PairedIds, PeerAliases};
use crate::row_pool::PeerSlot;
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant};
use sce_forge_runtime::codec::Lent;
use wz_codecs::wireexpr::{
    WireexprLentStorage, WireexprOwnedVariant, WireexprStorage, WireexprVariantIn,
};

/// The `(id, suffix)` a Wireexpr carries, whichever mapping arm holds them.
///
/// Generic over the storage profile because both planes carry Wireexprs: a
/// `Declare`'s key expression is on the default profile and a received
/// `Push`'s is on [`WireStorage`](crate::wire::WireStorage), and every reader in
/// this module serves both. The text is read through the field's `as_text`,
/// which every profile's text container provides.
///
/// Public so an observer that reads a Wireexpr off a received message
/// (`wz-capture`) asks the same function, rather than re-spelling the two-arm
/// match against a text container whose type depends on the build.
pub fn id_and_suffix<S: WireexprStorage>(
    body: &WireexprOwnedVariant<S>,
) -> (crate::wire_id::ExprId, Option<&str>) {
    match body {
        WireexprOwnedVariant::WireexprLocal(arm) => (
            arm.id,
            arm.suffix
                .as_option()
                .map(|s| s.as_text().into_inner().as_str()),
        ),
        WireexprOwnedVariant::WireexprNonlocal(arm) => (
            arm.id,
            arm.suffix
                .as_option()
                .map(|s| s.as_text().into_inner().as_str()),
        ),
    }
}

/// Resolve a `Wireexpr` to its literal keyexpr string using a peer
/// mapping table.
///
/// Composition rule (mirrors zenoh-pico
/// `_z_keyexpr_resolve_in_keyexprs_map`):
/// - `id == 0` → suffix verbatim (no table lookup, either mapping).
/// - `id != 0` **and `M=1`** → `table[id] + suffix` (table-base prefix +
///   optional per-message suffix).
/// - `id != 0` **and `M=0`** → `None`: the id names OUR space, not the
///   peer's, and `resolve_wireexpr` holds only the peer's (R311y604).
///
/// Returns `None` when `id != 0` and the table has no entry for
/// the id (the peer references a mapping it never declared). The
/// caller decides whether to skip the dispatch (preferred, the
/// declaration is incomplete) or surface the half-truth (currently
/// no caller does the latter).
/// Whether `body` is the EMPTY wire keyexpr (`id == 0` with no — or an empty —
/// suffix): zenoh's `WireExpr::empty()`, carried by keyexpr-less replies such
/// as the synthesized timeout `Err` (`build_response_err_empty`). A relay MUST
/// NOT route such a message through `resolve_wireexpr` (which returns `None`
/// for it — an empty keyexpr resolves to nothing) but pass it through with only
/// the rid rewritten, exactly as zenoh's `route_send_response` forwards a reply
/// with NO keyexpr resolution at all (`dispatcher/queries.rs:595-635`).
pub fn wireexpr_is_empty<S: WireexprStorage>(body: &WireexprOwnedVariant<S>) -> bool {
    let (id, suffix_opt) = id_and_suffix(body);
    id == 0 && suffix_opt.is_none_or(str::is_empty)
}

/// R2908 — whether a Wireexpr names a DECLARED keyexpr whole: an id with no
/// suffix, which resolves to exactly what a `DeclareKeyExpr` bound. Upstream
/// resolves such an expression to an existing routing `Resource`, the only
/// kind of expression it keeps a route for
/// (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `None => compute_route(),`);
/// an id plus a suffix may name a child no one declared, so it is not
/// answered here.
pub fn wireexpr_names_a_declaration<S: WireexprStorage>(body: &WireexprOwnedVariant<S>) -> bool {
    let (id, suffix_opt) = id_and_suffix(body);
    parts_name_a_declaration(id, suffix_opt)
}

/// [`wireexpr_names_a_declaration`] over the parts a wireexpr carries, read off it before: the
/// one rule, whichever form carried them.
pub fn parts_name_a_declaration(id: crate::wire_id::ExprId, suffix: Option<&str>) -> bool {
    id != 0 && suffix.is_none_or(str::is_empty)
}

/// The TWO id spaces a Wireexpr's mapping bit can name.
///
/// A keyexpr id is only meaningful inside the space of whoever declared it,
/// and the wire says which one with the `M` bit. zenoh's face carries the two
/// tables side by side and picks between them on receive —
/// `Mapping::Sender => remote_mappings`, `Mapping::Receiver => local_mappings`
/// (`zenoh/src/net/routing/dispatcher/face.rs:126-127`). zenoh-pico draws the
/// same distinction with `_z_wireexpr_is_local` and encodes it as
/// `is_local ? M=1 : M=0` (`src/protocol/codec/network.c:42,116,250`).
///
/// In our codec the bit is already the variant tag: `WireexprLocal` is `M=1`
/// (the SENDER's space) and `WireexprNonlocal` is `M=0` (the RECEIVER's — that
/// is, OUR — space).
///
/// **Why an id in our own space arrives at all**, rather than being a
/// theoretical arm: zenoh PREFERS it. When it renders a keyexpr for a face it
/// takes `ctx.remote_expr_id` — the id the PEER declared — before its own
/// `local_expr_id`, and stamps the first with `Mapping::Receiver`
/// (`dispatcher/resource.rs:550-560` and the `get_best_key` match at `:625`).
/// So the moment wz calls `send_declare_keyexpr`, a zenoh peer starts naming
/// that id back at us with `M=0`, and reading it out of the peer's space would
/// silently resolve a DIFFERENT keyexpr — or none.
///
/// `table` is the PEER's id space, and only that space. An `M=0`
/// (`Mapping::Receiver`) reference names OUR space, which this resolver is not
/// given and therefore answers `None` for — never a lookup in the peer's table.
///
/// Answering out of the wrong space is worse than answering nothing. Both sides
/// number their mappings from 1, so a wrong-space read very likely FINDS an
/// entry and returns a confident, wrong keyexpr; `None` instead takes each
/// callsite's existing "the peer referenced a mapping it never declared" path
/// and drops the message. Until R311y604 both arms read `table`, which is the
/// wrong-space read.
///
/// R311y739 — a caller that DOES hold our own space calls
/// [`resolve_wireexpr_in`] with [`MappingSpaces::with_own`] and gets the `M=0`
/// arm answered out of the right space. This peer-only form stays for the
/// callers that have no second space to offer.
///
/// The heap profile's form: it returns a `String` out of a `HashMap`. The bounded
/// forms ([`resolve_wireexpr_into`], [`resolve_wireexpr_view`]) are the slot's.
#[cfg(feature = "alloc")]
pub fn resolve_wireexpr<S: WireexprStorage>(
    body: &WireexprOwnedVariant<S>,
    table: &HashMap<u64, String>,
) -> Option<String> {
    resolve_wireexpr_in(body, MappingSpaces::peer_only(table))
}

/// OUR id space — the one an `M=0` (`Mapping::Receiver`) Wireexpr names.
///
/// A trait rather than a second `HashMap` parameter because the space already
/// EXISTS behind a lock somewhere else: the session's own declarations
/// (`crate::declared_keyexprs`) are written as each is sent and read one id at a
/// time through `resolve_outbound_mapping`. Handing that surface over directly keeps ONE
/// copy of the fact — a second table shadowing it is the dual-write shape this
/// workspace has repeatedly found diverging, and it would go stale the moment
/// `send_undeclare_kexpr` pruned the original.
///
/// Per-id rather than borrow-the-whole-table for the same reason: a `Mutex`ed
/// table cannot lend a `&HashMap` past the guard, and a resolution needs
/// exactly one id.
pub trait OwnMappingSpace {
    /// The literal keyexpr this node declared for `id`, or `None` when it
    /// declared none (or retracted it). `id == 0` is never asked — it names no
    /// mapping on either arm. Heap profile only: it answers with a `String`, and
    /// a space with no allocator is read through [`Self::append_own_mapping`].
    #[cfg(feature = "alloc")]
    fn resolve_own_mapping(&self, id: crate::wire_id::ExprId) -> Option<String>;

    /// [`Self::resolve_own_mapping`] appended to `out` instead of returned, for
    /// the resolver that composes a keyexpr without a heap
    /// ([`resolve_wireexpr_view`]): `None` when this node declared nothing for
    /// `id`, `Some(Err(..))` when the literal does not fit what `out` has left.
    ///
    /// On the heap profile the provided form goes through
    /// [`Self::resolve_own_mapping`], so it pays that answer's `String`; a space
    /// that can lend its literal for the length of the call overrides it and
    /// copies straight into `out`. A build with no allocator has no
    /// [`Self::resolve_own_mapping`], and every space it holds writes this one.
    #[cfg(feature = "alloc")]
    fn append_own_mapping(
        &self,
        id: crate::wire_id::ExprId,
        out: &mut KeyexprOut<'_>,
    ) -> Option<Result<(), crate::bounded::CapacityFull<()>>> {
        let literal = self.resolve_own_mapping(id)?;
        Some(out.push_str(&literal))
    }

    /// See the heap form of this method: with no allocator it is the only answer a
    /// space gives.
    #[cfg(not(feature = "alloc"))]
    fn append_own_mapping(
        &self,
        id: crate::wire_id::ExprId,
        out: &mut KeyexprOut<'_>,
    ) -> Option<Result<(), crate::bounded::CapacityFull<()>>>;
}

/// A plain table is an own space too — the shape tests and any future per-face
/// local-mapping table use, without reaching for the locked session surface.
#[cfg(feature = "alloc")]
impl OwnMappingSpace for HashMap<crate::wire_id::ExprId, String> {
    fn resolve_own_mapping(&self, id: crate::wire_id::ExprId) -> Option<String> {
        self.get(&id).cloned()
    }

    fn append_own_mapping(
        &self,
        id: crate::wire_id::ExprId,
        out: &mut KeyexprOut<'_>,
    ) -> Option<Result<(), crate::bounded::CapacityFull<()>>> {
        self.get(&id).map(|literal| out.push_str(literal))
    }
}

/// The shared handle an installed [`OwnMappingSpace`] is held by — one pointer
/// per concurrency profile, chosen by the target rather than by a feature.
///
/// R311y740. The space is INSTALLED, not owned (see
/// [`SubscriberRegistry::set_own_mapping_space`](crate::pubsub::SubscriberRegistry::set_own_mapping_space)):
/// the live table lives on the session's actions bundle and the registry only
/// holds a second handle to it. So the handle has to be whatever refcounted
/// pointer that profile already shares the bundle through, and the two profiles
/// do not agree:
///
/// - **AP** (`x86_64` and every target with `target_has_atomic = "ptr"`) shares
///   the bundle as `Arc<SessionLinkActions<..>>` because the drive task may move
///   across worker threads, so the handle is `Arc` and carries `Send + Sync`.
/// - **MCU** (ARMv6-M / Cortex-M0+) has no atomic pointer CAS, so
///   `alloc::sync::Arc` is *absent from `alloc` entirely* on that target — code
///   that merely NAMES it fails to compile. That profile already shares the same
///   bundle as `Rc<SessionLinkActions<..>>` (the `SessionRuntime::ActionsHandle`
///   GAT — named rather than linked, because that associated type is itself
///   feature-gated and the link would dangle in every subset without it),
///   its drive loop is single-task, and `Rc` lowers to plain loads / stores.
///
/// This is the same per-profile-pointer split the bundle handle and `LinkSink`
/// already make, for the same reason and with the same discipline: each profile
/// carries exactly the auto-traits and refcount cost its concurrency model
/// needs, and neither profile pays for the other's.
///
/// ## Alternatives rejected
///
/// - **`#[cfg(target_has_atomic = "ptr")]` on the field** (the
///   `response_sink.rs` shape) would compile, but it deletes the surface on
///   M0 rather than porting it: an MCU that declares a keyexpr would go back to
///   dropping every `M=0` alias the peer names back at it — the exact defect
///   R311y739 closed, silently reintroduced on one profile.
/// - **`portable_atomic_util::Arc`** would keep one uniform type, but it buys
///   an atomic refcount (critical-section-bracketed on M0) for a bundle that a
///   single-task loop never shares across tasks, and adds a dependency
///   wz-session-core does not otherwise carry. `Rc` is the correct lowering for
///   that model, which is why the bundle handle itself already uses it.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
pub type SharedOwnMappingSpace = alloc::sync::Arc<dyn OwnMappingSpace + Send + Sync>;

/// See the `target_has_atomic = "ptr"` arm for the full rationale: ARMv6-M has
/// no `alloc::sync::Arc` to name, and its single-task drive loop shares the
/// session bundle as `Rc` already.
#[cfg(all(feature = "alloc", not(target_has_atomic = "ptr")))]
pub type SharedOwnMappingSpace = alloc::rc::Rc<dyn OwnMappingSpace>;

/// The TWO id spaces a face can consult, carried side by side.
///
/// This is zenoh's `FaceState` shape: `remote_mappings` and `local_mappings`
/// held together, with the `M` bit — not the caller — deciding which one a
/// reference reads (`dispatcher/face.rs:126-127`). zenoh-pico draws the same
/// line with `_z_wireexpr_is_local`.
///
/// `peer_only` is not a degraded form: a relay face absorbs
/// the peer's declarations and emits none of its own, so it HAS no second
/// space and refusing `M=0` is its correct answer. The distinction is
/// deliberate — a constructor that silently substituted the peer's table for a
/// missing own space would reintroduce the wrong-space read this type exists to
/// prevent.
///
/// `P` is the storage policy of the peer's alias table and `O` the one of our own
/// declarations' table: each half is read by the policy that keeps it, chosen when the pair is
/// built, so a build reads only the policies it keeps. They are two parameters because the
/// two tables are two values a caller may hold under two policies (a peer's side and a
/// session's tables).
#[repr(transparent)]
pub struct MappingSpaces<'a, P: Storage, O: Storage = P>(
    PairRows<'a, P, O::Key, O::KeyLen, O::Layout>,
);

/// A [`MappingSpaces`] apart from the policy of our own space: its row type, as
/// [`OwnSpaceRepr`] is. The pair is this value itself, so a reader lends the whole pair by one
/// reference whichever policy keeps our own table.
struct PairRows<'a, P: Storage, Key, Len, Rows: crate::slot_map::RowLayout> {
    half: PeerHalf<'a, P>,
    own: Option<OwnSpaceRepr<'a, Key, Len, Rows>>,
}

impl<P: Storage, Key, Len, Rows: crate::slot_map::RowLayout> Clone
    for PairRows<'_, P, Key, Len, Rows>
{
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Storage, Key, Len, Rows: crate::slot_map::RowLayout> Copy
    for PairRows<'_, P, Key, Len, Rows>
{
}

// By hand rather than derived: a derive would ask the policies themselves to be `Copy`, and
// the pair holds only references to their tables.
impl<P: Storage, O: Storage> Clone for MappingSpaces<'_, P, O> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Storage, O: Storage> Copy for MappingSpaces<'_, P, O> {}

/// The peer's half of a [`MappingSpaces`] and the dictionary beside it, over the peer's policy
/// alone: what the resolver reads in place of the pair, so a pair of any own policy lends it
/// as it lies.
struct PeerHalf<'a, P: Storage> {
    peer: PeerSpace<'a, P>,
    /// The key ids every node of the deployment shares, when the session holds them
    /// ([`MappingSpaces::with_shared`]): read for an id the space its `M` bit names does not
    /// hold.
    #[cfg(feature = "shared-key-ids")]
    shared: Option<&'a crate::shared_key_ids::KeyIds>,
    /// Which ids are read in that dictionary, held by the half or lent beside our own space given
    /// apart ([`MappingSpaces::reading_key_table`]): any other a peer never declared reads as nothing.
    #[cfg(feature = "shared-key-ids")]
    reads_shared: crate::driver_loop::DictionaryRead,
    /// Whether the build's key table is read beside the spaces ([`MappingSpaces::with_key_table`]):
    /// on a link whose peer announced the same table, for an id the space its `M` bit names does
    /// not hold. Not read otherwise, so an id a peer never declared reads as nothing.
    #[cfg(feature = "static-key-ids")]
    key_table: bool,
    /// The keys an entity the peer declares is taken on, once its key is resolved
    /// ([`MappingSpaces::of_declarations`]).
    declared: crate::key_gate::DeclaredKeys<'a>,
}

impl<P: Storage> Clone for PeerHalf<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Storage> Copy for PeerHalf<'_, P> {}

impl<'a, P: Storage> PeerHalf<'a, P> {
    /// The peer's space with no dictionary beside it.
    fn of(peer: PeerSpace<'a, P>) -> Self {
        Self {
            peer,
            #[cfg(feature = "shared-key-ids")]
            shared: None,
            #[cfg(feature = "shared-key-ids")]
            reads_shared: crate::driver_loop::DictionaryRead::Unread,
            #[cfg(feature = "static-key-ids")]
            key_table: false,
            declared: crate::key_gate::DeclaredKeys::EVERY,
        }
    }

    /// Whether an id of the space `arm` names is read in the dictionary. One of a scope whose wire
    /// says no space is read where the peer's are: it may be the peer's.
    #[cfg(feature = "shared-key-ids")]
    fn reads_dictionary(&self, arm: Space) -> bool {
        use crate::driver_loop::DictionaryRead;
        // A member of a group that holds another list numbers keys of its own.
        #[cfg(feature = "group-key-form")]
        let holds = self.peer.sender & crate::wire_id::HOLDS_NO_LIST == 0;
        #[cfg(not(feature = "group-key-form"))]
        let holds = true;
        match arm {
            Space::Own => self.reads_shared != DictionaryRead::Unread,
            Space::Peer | Space::Declared => {
                holds
                    && matches!(
                        self.reads_shared,
                        DictionaryRead::Every | DictionaryRead::Vouched
                    )
            }
        }
    }

    /// The key the dictionary the half holds names `id` of the space `arm` names, `None` where the
    /// half does not read it.
    #[cfg(feature = "shared-key-ids")]
    fn dictionary_literal(&self, arm: Space, id: crate::wire_id::ExprId) -> Option<&'a str> {
        if !self.reads_dictionary(arm) {
            return None;
        }
        self.shared.and_then(|ids| ids.key_of(id))
    }

    /// The key the shared dictionary names `id`, when the half holds one that does.
    #[cfg(all(feature = "shared-key-ids", not(feature = "static-key-ids")))]
    fn shared_literal(&self, arm: Space, id: crate::wire_id::ExprId) -> Option<&'a str> {
        self.dictionary_literal(arm, id)
    }

    /// The key the ids every node of the deployment holds name `id`: the dictionary the half
    /// holds, then the build's key table where the half reads it. The two agree where both name
    /// an id (`crate::shared_key_ids::KeyIds::new` refuses an entry that contradicts the table).
    #[cfg(all(feature = "shared-key-ids", feature = "static-key-ids"))]
    fn shared_literal(&self, arm: Space, id: crate::wire_id::ExprId) -> Option<&'a str> {
        self.dictionary_literal(arm, id)
            .or_else(|| self.table_literal(id))
    }

    /// The key the build's key table names `id`, where the half reads it: a build without the
    /// shared key ids holds no other dictionary, and needs no allocator to read this one.
    #[cfg(all(not(feature = "shared-key-ids"), feature = "static-key-ids"))]
    fn shared_literal(&self, _arm: Space, id: crate::wire_id::ExprId) -> Option<&'a str> {
        self.table_literal(id)
    }

    /// The key the build's key table names `id`, `None` where the half does not read the table.
    #[cfg(feature = "static-key-ids")]
    fn table_literal(&self, id: crate::wire_id::ExprId) -> Option<&'a str> {
        if !self.key_table {
            return None;
        }
        crate::static_key_ids::BUILT.key_of(id)
    }

    /// No dictionary in a build without the shared key ids or a table of its own.
    #[cfg(not(any(feature = "shared-key-ids", feature = "static-key-ids")))]
    #[inline(always)]
    fn shared_literal(&self, _arm: Space, _id: crate::wire_id::ExprId) -> Option<&'a str> {
        None
    }
}

/// OUR id space as a [`MappingSpaces`] reads it: the session's one table of the key expressions
/// it declared under the storage policy `P`, read where it lies, or a space a host keeps behind a
/// handle of its own.
///
/// Closed, as [`PeerSpace`] is: a session that keeps its declarations in its own table set is
/// read with no call through a vtable, and only a host's handle is one. The policy is a type
/// parameter and not an arm, so the table is read by the one policy the space was built over;
/// what is read of it is its row alone, so the policies that keep one row (the lent and the
/// region policies') are read by one body.
pub struct OwnSpace<'a, P: Storage>(OwnSpaceRepr<'a, P::Key, P::KeyLen, P::Layout>);

impl<P: Storage> Clone for OwnSpace<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Storage> Copy for OwnSpace<'_, P> {}

/// An [`OwnSpace`] apart from its policy: the row type of its table, `Key` and `Len` the policy's
/// key and the integer its length is kept in, `Rows` how its table's rows lie.
enum OwnSpaceRepr<'a, Key, Len, Rows: crate::slot_map::RowLayout> {
    /// A space a host keeps behind a handle (a link's table, a test's map).
    Handle(&'a dyn OwnMappingSpace),
    /// The session's table of its declarations; under the lent policy its keys lie in the
    /// session's key arena.
    Table(
        crate::slot_map::SlotsRef<
            'a,
            crate::session_tables::kind::Keyexpr,
            crate::session_tables::KeyDeclarationRow<Key>,
            Rows,
            crate::session_tables::KeyexprHead<Len>,
        >,
        /// The key ids every node of the deployment shares, which the tables hold for the session
        /// (`crate::session_tables::SessionTables::shared_key_ids`).
        #[cfg(feature = "shared-key-ids")]
        Option<&'a crate::shared_key_ids::KeyIds>,
    ),
}

impl<Key, Len, Rows: crate::slot_map::RowLayout> Clone for OwnSpaceRepr<'_, Key, Len, Rows> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Key, Len, Rows: crate::slot_map::RowLayout> Copy for OwnSpaceRepr<'_, Key, Len, Rows> {}

impl<'a, Key: KeyBacking, Len: crate::bounded::KeyLength, Rows: crate::slot_map::RowLayout>
    OwnSpaceRepr<'a, Key, Len, Rows>
{
    /// The literal a table of the session's declarations holds for `id`, read where it lies;
    /// `None` for a handle, which is asked through its own methods.
    fn literal(&self, id: crate::wire_id::ExprId) -> Option<&'a str> {
        match *self {
            Self::Handle(_) => None,
            Self::Table(table, ..) => {
                crate::session_tables::keyexpr_row_by_id(table, id).map(|(_, row)| row.key())
            }
        }
    }

    /// Our own literal for `id` appended to `out`, as [`OwnMappingSpace::append_own_mapping`].
    fn append(
        &self,
        id: crate::wire_id::ExprId,
        out: &mut KeyexprOut<'_>,
    ) -> Option<Result<(), crate::bounded::CapacityFull<()>>> {
        match *self {
            Self::Handle(own) => own.append_own_mapping(id, out),
            Self::Table(..) => self.literal(id).map(|literal| out.push_str(literal)),
        }
    }

    /// The key ids every node of the deployment shares, where the tables the space is of hold them;
    /// none for a handle, whose host tells the peer's side of them.
    #[cfg(feature = "shared-key-ids")]
    fn shared(&self) -> Option<&'a crate::shared_key_ids::KeyIds> {
        match *self {
            Self::Handle(_) => None,
            Self::Table(_, shared) => shared,
        }
    }

    /// The key the dictionary beside the space names `id`, where there is one.
    #[cfg(feature = "shared-key-ids")]
    fn shared_literal(&self, id: crate::wire_id::ExprId) -> Option<&'a str> {
        self.shared().and_then(|ids| ids.key_of(id))
    }
}

impl<'a, P: Storage> OwnSpace<'a, P> {
    /// A space a host keeps behind a handle.
    pub fn of_handle(own: &'a dyn OwnMappingSpace) -> Self {
        Self(OwnSpaceRepr::Handle(own))
    }

    /// The session's table of its declarations, as its own space.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn of_keyexprs(table: crate::session_tables::KeyexprsRef<'a, P>) -> Self {
        Self(OwnSpaceRepr::Table(
            table,
            #[cfg(feature = "shared-key-ids")]
            None,
        ))
    }

    /// This space with `ids`, the key ids every node of the deployment shares, beside it: read, as
    /// [`MappingSpaces::with_shared`] reads them, for an id the space its `M` bit names does not
    /// hold. A handle takes none.
    #[cfg(all(feature = "shared-key-ids", feature = "storage-profile"))]
    pub(crate) fn with_shared(self, ids: Option<&'a crate::shared_key_ids::KeyIds>) -> Self {
        Self(match self.0 {
            OwnSpaceRepr::Handle(own) => OwnSpaceRepr::Handle(own),
            OwnSpaceRepr::Table(table, _) => OwnSpaceRepr::Table(table, ids),
        })
    }

    /// The key ids beside the space ([`Self::with_shared`]).
    #[cfg(all(feature = "shared-key-ids", feature = "storage-profile"))]
    pub(crate) fn shared(&self) -> Option<&'a crate::shared_key_ids::KeyIds> {
        self.0.shared()
    }
}

impl<P: Storage> OwnMappingSpace for OwnSpace<'_, P> {
    #[cfg(feature = "alloc")]
    fn resolve_own_mapping(&self, id: crate::wire_id::ExprId) -> Option<String> {
        match self.0 {
            OwnSpaceRepr::Handle(own) => own.resolve_own_mapping(id),
            OwnSpaceRepr::Table(..) => self.0.literal(id).map(String::from),
        }
    }

    fn append_own_mapping(
        &self,
        id: crate::wire_id::ExprId,
        out: &mut KeyexprOut<'_>,
    ) -> Option<Result<(), crate::bounded::CapacityFull<()>>> {
        self.0.append(id, out)
    }
}

/// The peer's id space as a [`MappingSpaces`] reads it: the alias table a session of the
/// storage policy `P` keeps ([`PeerAliases`]), or, with an allocator, a plain map (a router
/// face, a multicast peer, a test) or our own table standing in the sender's half.
///
/// Closed, and not a trait object: the policy of the alias table is a type parameter, so a
/// build reads the tables of the policies it holds and no other, and a reader never needs to
/// know which one it is.
pub struct PeerSpace<'a, P: Storage> {
    repr: PeerSpaceRepr<'a, P>,
    /// Whose declarations an id is read as: a table that holds the aliases of more than one
    /// sender (the members of a group) keys each by its sender and id
    /// ([`crate::wire_id::sender_peer_key`]), and a table of one peer's reads them as sender 0.
    sender: u64,
}

impl<P: Storage> Clone for PeerSpace<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Storage> Copy for PeerSpace<'_, P> {}

enum PeerSpaceRepr<'a, P: Storage> {
    /// A plain map; a build with no allocator has none, and only the growable policy makes one
    /// ([`Storage::HeapForm`]), so a bounded policy's reads carry no arm for it.
    #[cfg(feature = "alloc")]
    Map(&'a HashMap<u64, String>, P::HeapForm),
    /// Our own table standing in the sender's half, for a message this node sends
    /// ([`MappingSpaces::as_sent`]): it is keyed by the ids we allocate. The growable policy's
    /// alone, as the plain map is.
    #[cfg(feature = "alloc")]
    Ours(
        &'a crate::declared_keyexprs::DeclaredKeyexprs<crate::bounded::Heap>,
        P::HeapForm,
    ),
    /// The alias table of the session's policy; under the lent policy its keys lie in the
    /// session's key arena.
    Aliases(AliasesRef<'a, P>),
}

/// The alias table of the session's policy beside its owner's keys, lent them at each read
/// ([`PairedIds`]): held as the pair and not as the lent table, which keeps the spaces covariant
/// in `'a`, so a pair is handed on to a resolver whose buffer lives shorter than the tables.
type AliasesRef<'a, P> = PairedIds<'a, PeerAliases<P>, <P as Storage>::Keys>;

impl<P: Storage> Clone for PeerSpaceRepr<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Storage> Copy for PeerSpaceRepr<'_, P> {}

impl<'a, P: Storage> PeerSpace<'a, P> {
    /// `repr` as a peer space, its ids read as sender 0's.
    fn of(repr: PeerSpaceRepr<'a, P>) -> Self {
        Self { repr, sender: 0 }
    }

    /// The alias table of the session's policy, lent by its owner, as a peer space.
    fn of_aliases(table: AliasesRef<'a, P>) -> Self {
        Self::of(PeerSpaceRepr::Aliases(table))
    }

    /// The key the peer declared for `id`, found once: its text, and, when its table keeps it in
    /// the session's key arena (the lent policy's), the row's own key, whose block a holder may
    /// keep. `None` for an id the peer did not declare.
    #[inline(always)]
    fn declared(
        &self,
        id: crate::wire_id::ExprId,
    ) -> Option<(&'a str, Option<&'a crate::key_arena::KeyRef>)> {
        self.declared_row(id).map(|(text, held, _)| (text, held))
    }

    /// [`Self::declared`], and the delivery plan kept for the key in its row
    /// (`crate::id_map::AliasRow::plan`), read off the row the one lookup found. A plain map, our
    /// own table and a policy that keeps no plan hold none.
    #[inline(always)]
    fn declared_row(&self, id: crate::wire_id::ExprId) -> Option<HeldPlanned<'a>> {
        let key = crate::wire_id::sender_peer_key(self.sender, id);
        match self.repr {
            #[cfg(feature = "alloc")]
            PeerSpaceRepr::Map(map, heap) => {
                crate::bounded::HeapOnly::granted(heap);
                map.get(&key).map(|text| (text.as_str(), None, None))
            }
            #[cfg(feature = "alloc")]
            PeerSpaceRepr::Ours(table, heap) => {
                crate::bounded::HeapOnly::granted(heap);
                table.literal(id).map(|text| (text, None, None))
            }
            PeerSpaceRepr::Aliases(table) => aliased::<P>(table, key).map(|row| {
                (
                    KeyBacking::as_str(row.key()),
                    KeyBacking::held(row.key()),
                    row.plan(),
                )
            }),
        }
    }

    /// The literal keyexpr the peer declared for `id`.
    ///
    /// A peer's table holds ids widened to 64 bits, as the id map every
    /// session table shares does (`crate::id_map::IdMap`); an `ExprId` is
    /// looked up widened, under the sender the space reads ([`crate::wire_id::sender_peer_key`]).
    /// Our own table standing in the sender's half is keyed by our ids alone.
    // Out of line: the resolver that composes a key and the reader of one that lies whole look a
    // literal up by this one body.
    #[inline(never)]
    fn literal(&self, id: crate::wire_id::ExprId) -> Option<&'a str> {
        let key = crate::wire_id::sender_peer_key(self.sender, id);
        match self.repr {
            #[cfg(feature = "alloc")]
            PeerSpaceRepr::Map(map, heap) => {
                crate::bounded::HeapOnly::granted(heap);
                map.get(&key).map(String::as_str)
            }
            #[cfg(feature = "alloc")]
            PeerSpaceRepr::Ours(table, heap) => {
                crate::bounded::HeapOnly::granted(heap);
                table.literal(id)
            }
            PeerSpaceRepr::Aliases(table) => {
                aliased::<P>(table, key).map(|row| KeyBacking::as_str(row.key()))
            }
        }
    }
}

/// The row `table` holds `key` in ([`crate::wire_id::sender_peer_key`]), or, of a group's member that
/// declared nothing by that id at the address it speaks from, the one it declared by it at another: a
/// node may number its keys once for all of them.
#[inline(always)]
fn aliased<'a, P: Storage>(
    table: AliasesRef<'a, P>,
    key: u64,
) -> Option<&'a crate::id_map::PeerAliasRow<P>> {
    let own = table.find(key);
    #[cfg(feature = "session-multicast")]
    if own.is_none() && key > u64::from(crate::wire_id::ExprId::MAX) {
        return crate::id_map::said_elsewhere(&table, key, &[0]).map(|(_, row)| row);
    }
    own
}

/// The forms of a peer space only the growable policy makes, whose arms a bounded policy's reads
/// do not carry ([`Storage::HeapForm`]).
#[cfg(feature = "alloc")]
impl<'a> PeerSpace<'a, crate::bounded::Heap> {
    /// A plain map, as a peer space.
    fn of_map(map: &'a HashMap<u64, String>) -> Self {
        Self::of(PeerSpaceRepr::Map(map, ()))
    }

    /// Our own table standing in the sender's half, as a peer space.
    fn of_ours(
        table: &'a crate::declared_keyexprs::DeclaredKeyexprs<crate::bounded::Heap>,
    ) -> Self {
        Self::of(PeerSpaceRepr::Ours(table, ()))
    }
}

/// The peer's half of a [`MappingSpaces`] as a table to inspect: what
/// [`MappingSpaces::peer`] answers, on every storage policy.
pub struct PeerSpaceView<'a, P: Storage>(PeerSpace<'a, P>);

impl<P: Storage> Clone for PeerSpaceView<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Storage> Copy for PeerSpaceView<'_, P> {}

impl<'a, P: Storage> PeerSpaceView<'a, P> {
    /// The literal the peer declared for `id`.
    pub fn get(&self, id: &crate::wire_id::ExprId) -> Option<&'a str> {
        self.0.literal(*id)
    }

    /// How many ids the peer has declared.
    pub fn len(&self) -> usize {
        match self.0.repr {
            #[cfg(feature = "alloc")]
            PeerSpaceRepr::Map(map, heap) => {
                crate::bounded::HeapOnly::granted(heap);
                map.len()
            }
            #[cfg(feature = "alloc")]
            PeerSpaceRepr::Ours(table, heap) => {
                crate::bounded::HeapOnly::granted(heap);
                table.len()
            }
            PeerSpaceRepr::Aliases(table) => table.count(),
        }
    }

    /// Whether the peer has declared no id.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many ids the peer declared that its table refused for want of room since the table
    /// was made: a message that names one of them reads as one naming an id never declared. A
    /// plain map and our own table bound nothing, so they refuse none.
    pub fn refusals(&self) -> u32 {
        match self.0.repr {
            #[cfg(feature = "alloc")]
            PeerSpaceRepr::Map(..) | PeerSpaceRepr::Ours(..) => 0,
            PeerSpaceRepr::Aliases(table) => table.refusals(),
        }
    }

    /// Whether an id the table does not hold may be one its peer did declare: the table refused one
    /// for want of room, or the ids are a group's member's, whose declaration a datagram may lose.
    /// What a link loses its table does not know.
    pub fn may_miss_an_id(&self) -> bool {
        self.refusals() != 0 || self.0.sender != 0
    }
}

/// The peer's table is an own space too, from the other end of the link: a check
/// that reads a message WE send resolves its `M=1` through the ids this node declared
/// and its `M=0` through the ones the peer did, so the peer's table is the "own" half
/// of that pair. Whatever table the storage policy keeps it in.
impl<P: Storage> OwnMappingSpace for PeerSpaceView<'_, P> {
    #[cfg(feature = "alloc")]
    fn resolve_own_mapping(&self, id: crate::wire_id::ExprId) -> Option<String> {
        self.get(&id).map(String::from)
    }

    fn append_own_mapping(
        &self,
        id: crate::wire_id::ExprId,
        out: &mut KeyexprOut<'_>,
    ) -> Option<Result<(), crate::bounded::CapacityFull<()>>> {
        self.get(&id).map(|literal| out.push_str(literal))
    }
}

impl<'a, P: Storage, O: Storage> MappingSpaces<'a, P, O> {
    /// This pair with the peer's half read as `sender`'s declarations, in a table that holds the
    /// aliases of more than one sender (the members of a group): an id is looked up under its
    /// sender ([`crate::wire_id::sender_peer_key`]). A pair is built reading sender 0, the one
    /// peer of a table that holds one.
    pub fn from_sender(mut self, sender: u64) -> Self {
        self.0.half.peer.sender = sender;
        self
    }

    /// The id `id` the sender these spaces read declares an entity of `kind` under, where it names one, and
    /// a `0` as the member of a group that said it is held ([`crate::wire_id::sender_entity_id`]): by the
    /// member's tag alone where the key names the entity, at whichever of its addresses it is said, and
    /// with the address where the `0` is an id as any other (`declare::remote::said_by_key`).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[inline(always)]
    pub(crate) fn sourced(&self, kind: crate::declare::remote::DeclKind, id: u64) -> u64 {
        #[cfg(feature = "session-multicast")]
        if id == 0 {
            core::hint::cold_path();
            let mut sender = self.0.half.peer.sender;
            if crate::declare::remote::said_by_key(kind, 0) {
                sender = crate::wire_id::sender_tag(sender);
            }
            return crate::wire_id::sender_entity_id(sender, 0);
        }
        #[cfg(not(feature = "session-multicast"))]
        let _ = kind;
        id
    }

    /// This pair without its own space: the peer's half alone, for a reader whose wire
    /// form names its key in the sender's space only (the `ext_keyexpr` of an
    /// undeclaration) and must not be handed an `M=0` half it would silently read.
    pub fn without_own(self) -> Self {
        Self(PairRows {
            own: None,
            ..self.0
        })
    }

    /// This pair with the key ids every node of the deployment shares beside it. An id the
    /// dictionary holds names the same key in both spaces, since every node holds the same
    /// dictionary and declares nothing under its ids; it is read only for an id the space the
    /// `M` bit names does not hold, so a peer's own declaration of an id is read first, and the
    /// two declared spaces are still never read for each other. Read whatever the link says of its
    /// peer, until [`Self::reading_key_table`] says otherwise.
    #[cfg(feature = "shared-key-ids")]
    pub fn with_shared(self, ids: &'a crate::shared_key_ids::KeyIds) -> Self {
        Self(PairRows {
            half: PeerHalf {
                shared: Some(ids),
                reads_shared: crate::driver_loop::DictionaryRead::Every,
                ..self.0.half
            },
            ..self.0
        })
    }

    /// This pair with `ids` as the dictionary beside it where it holds none
    /// ([`Self::with_shared`]): the session's tables', beside a peer's side a host told its own.
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "codec-declare",
        feature = "storage-profile",
        wz_lent_records
    ))]
    pub(crate) fn or_shared(mut self, ids: Option<&'a crate::shared_key_ids::KeyIds>) -> Self {
        if self.0.half.shared.is_none() {
            self.0.half.shared = ids;
        }
        self
    }

    /// This pair with the build's key table read beside it where `reads`: for a link whose peer
    /// announced the same table (`crate::extkeytable`), an id neither declared space holds is read
    /// in the table. Without, the table is not read, whatever the build holds.
    #[cfg(feature = "static-key-ids")]
    pub fn with_key_table(self, reads: bool) -> Self {
        Self(PairRows {
            half: PeerHalf {
                key_table: reads,
                ..self.0.half
            },
            ..self.0
        })
    }

    /// This pair read as `reading` says of the build's key table (`Self::with_key_table`) and of
    /// the dictionary, wherever the pair is given it: beside it (`Self::with_shared`) or beside
    /// our own space given apart. For a reader that holds the link's reading as its receive told
    /// it, once the pair holds its dictionary.
    #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
    pub fn reading_key_table(self, reading: crate::driver_loop::KeyTableReading) -> Self {
        #[cfg(feature = "static-key-ids")]
        let this = self.with_key_table(reading.reads_table());
        #[cfg(not(feature = "static-key-ids"))]
        let this = self;
        #[cfg(feature = "shared-key-ids")]
        let this = Self(PairRows {
            half: PeerHalf {
                reads_shared: reading.dictionary(),
                ..this.0.half
            },
            ..this.0
        });
        this
    }

    /// This pair as the key of a declaration or of an Interest is read over it, where the link reads
    /// an id of its peer's in the dictionary in those alone
    /// (`crate::driver_loop::DictionaryRead::Said`).
    #[inline(always)]
    pub fn in_declarations(self) -> Self {
        #[cfg(feature = "shared-key-ids")]
        let this = {
            use crate::driver_loop::DictionaryRead;
            let mut this = self;
            if this.0.half.reads_shared == DictionaryRead::Said {
                this.0.half.reads_shared = DictionaryRead::Every;
            }
            this
        };
        #[cfg(not(feature = "shared-key-ids"))]
        let this = self;
        this
    }

    /// This pair as the entity a peer declares is read over it ([`Self::in_declarations`]), taken on
    /// the keys `declared` admits, which its session's gate holds
    /// ([`crate::key_gate::KeyGate::declared_keys`]).
    #[inline(always)]
    pub fn of_declarations(self, declared: crate::key_gate::DeclaredKeys<'a>) -> Self {
        let mut this = self.in_declarations();
        this.0.half.declared = declared;
        this
    }

    /// The keys an entity declared over this pair is taken on: every key unless
    /// [`Self::of_declarations`] said which.
    #[inline(always)]
    pub fn declared_keys(&self) -> crate::key_gate::DeclaredKeys<'a> {
        self.0.half.declared
    }

    /// No list of key ids in this build: the pair as it is.
    #[cfg(not(any(feature = "static-key-ids", feature = "shared-key-ids")))]
    #[inline(always)]
    pub fn reading_key_table(self, _reading: crate::driver_loop::KeyTableReading) -> Self {
        self
    }

    /// The key the shared dictionary names `id`, when the pair holds one that does: read by the
    /// resolvers that compose a key on the heap, the only ones that ask the pair and not its half.
    #[cfg(feature = "alloc")]
    fn shared_literal(&self, arm: Space, id: crate::wire_id::ExprId) -> Option<&'a str> {
        self.0.half.shared_literal(arm, id)
    }

    /// This pair with `own` as its own space, the peer's half unchanged: what a
    /// caller that holds the peer's table through a pair and has an own space of
    /// its own to put beside it needs, without a table type to name.
    pub fn with_own_space(self, own: &'a dyn OwnMappingSpace) -> Self {
        Self(PairRows {
            own: Some(OwnSpaceRepr::Handle(own)),
            ..self.0
        })
    }

    /// The pair over the peer's aliases in the table of its storage policy, beside the keys of the
    /// owner that holds it ([`PairedIds`]), with `own` as our own space: the session's table of
    /// its declarations, or a space a host keeps behind a handle.
    pub(crate) fn of_aliases(peer: AliasesRef<'a, P>, own: Option<OwnSpace<'a, O>>) -> Self {
        Self(PairRows {
            half: PeerHalf::of(PeerSpace::of_aliases(peer)),
            own: own.map(|own| own.0),
        })
    }

    /// The peer's half as a raw table, for a caller that must INSPECT it rather
    /// than resolve one reference against it — enumerating what the peer has
    /// declared, which no single-reference resolution can answer.
    ///
    /// R311y750 (carry N38) — the doc this replaces said it was for a caller
    /// that must BIND into the table, and that was not a missing caller but an
    /// impossible one: this yields a `&`, so nothing could ever have bound
    /// through it. The binding site (`SubscriberRegistry::absorb_declare`)
    /// reaches its own field, which is the only shape an insert can take.
    ///
    /// It is deliberately the NARROW half and cannot stand in for the pair: it
    /// answers about the peer's space only, so a caller reaching for it to
    /// resolve a reference re-creates the wrong-space read
    /// `resolve_wireexpr_in` exists to prevent. That is also why it is
    /// reachable only THROUGH the pair — a consumer holding it has already been
    /// handed the `M=0` half it would otherwise silently refuse.
    ///
    /// A [`PeerSpaceView`] answers the three questions an inspector has (the literal
    /// of an id, how many ids, none at all) whatever table the policy keeps: the
    /// growable policy's map is not lent as a `HashMap`, because a pair of the static
    /// policy has none to lend and the answer must not depend on which it holds.
    pub fn peer(&self) -> PeerSpaceView<'a, P> {
        PeerSpaceView(self.0.half.peer)
    }

    /// Whether an `M=0` alias can resolve at all. Diagnostic: it separates
    /// "this node has no own space" from "this node declared no such id",
    /// which the `None` of a resolution cannot.
    pub fn has_own(&self) -> bool {
        self.0.own.is_some()
    }
}

impl<'a, P: Storage<Keys = InlineKeys>> MappingSpaces<'a, P> {
    /// The pair a session holds: the peer's aliases in the table of its storage policy
    /// ([`PeerAliases`]) and our own space when one is installed. The caller names the policy
    /// (`MappingSpaces::<P, P>::for_aliases`): a table type does not say which policy keeps it.
    /// Only for a policy whose keys are [`InlineKeys`], whose table keeps its rows itself: the
    /// lent policy's table is read only as its owner lends it.
    pub fn for_aliases(peer: &'a PeerAliases<P>, own: Option<&'a dyn OwnMappingSpace>) -> Self {
        // SAFETY: the one handle of a policy whose keys are `InlineKeys` names no space, so it is
        // every owner's handle: its tables keep their rows themselves and are lent nothing.
        let peer = unsafe { PairedIds::new(peer, &InlineKeys, PeerSlot::Aliases) };
        Self::of_aliases(peer, own.map(OwnSpace::of_handle))
    }
}

/// The pairs over a plain map, which only a build with an allocator has: the growable policy's.
#[cfg(feature = "alloc")]
impl<'a> MappingSpaces<'a, crate::bounded::Heap> {
    /// Only the peer's space is known. `M=0` aliases refuse.
    pub fn peer_only(peer: &'a HashMap<u64, String>) -> Self {
        Self(PairRows {
            half: PeerHalf::of(PeerSpace::of_map(peer)),
            own: None,
        })
    }

    /// Both spaces are known. `M=1` reads the peer's, `M=0` reads ours.
    pub fn with_own(peer: &'a HashMap<u64, String>, own: &'a dyn OwnMappingSpace) -> Self {
        Self(PairRows {
            half: PeerHalf::of(PeerSpace::of_map(peer)),
            own: Some(OwnSpaceRepr::Handle(own)),
        })
    }

    /// The pair for a message this node SENDS: its `M=1` names the ids we declared
    /// (`ours`, keyed by the `ExprId`s we allocate) and its `M=0` the ones the peer
    /// declared (`theirs`), the reverse of a message received.
    pub fn as_sent(
        ours: &'a crate::declared_keyexprs::DeclaredKeyexprs<crate::bounded::Heap>,
        theirs: &'a dyn OwnMappingSpace,
    ) -> Self {
        Self(PairRows {
            half: PeerHalf::of(PeerSpace::of_ours(ours)),
            own: Some(OwnSpaceRepr::Handle(theirs)),
        })
    }
}

/// A bare peer table IS a valid pair — the one with no own space in it.
///
/// This exists so the registry fan can take `impl Into<MappingSpaces<'a, P, O>>` and
/// accept both forms: production hands over the pair (via
/// `SubscriberRegistry::mapping_spaces`), while a caller that has only the
/// peer's table — a relay face, a unit test pinning peer-side behaviour — passes
/// it directly and gets exactly the pre-R311y739 semantics.
///
/// The lifetime is NAMED at every such parameter, never `'_`: an anonymous
/// lifetime is unstable in argument-position `impl Trait`, and because the
/// affected signatures are feature-gated it compiles in some subsets and not
/// others — this round saw it pass a default build and fail four rounds later
/// under a wider feature set.
///
/// It is deliberately NOT a widening: converting a table yields
/// [`MappingSpaces::peer_only`], so an `M=0` alias still refuses. The conversion
/// cannot invent a space the caller does not have.
#[cfg(feature = "alloc")]
impl<'a> From<&'a HashMap<u64, String>> for MappingSpaces<'a, crate::bounded::Heap> {
    fn from(peer: &'a HashMap<u64, String>) -> Self {
        Self::peer_only(peer)
    }
}

/// The static policy's table is a valid pair for the same reason, and on the
/// same terms: no own space in it.
impl<'a> From<&'a PeerAliases<Static>> for MappingSpaces<'a, Static> {
    fn from(peer: &'a PeerAliases<Static>) -> Self {
        Self::for_aliases(peer, None)
    }
}

/// [`resolve_wireexpr`] against BOTH id spaces.
///
/// - `id == 0` → suffix verbatim, no table consulted, either mapping.
/// - `id != 0`, `M=1` → the PEER's space.
/// - `id != 0`, `M=0` → OUR space, or `None` when the caller supplied none.
///
/// Never reads one space to answer for the other. Both sides number their
/// mappings from 1, so a wrong-space read very likely FINDS an entry and
/// returns a confident, wrong keyexpr.
#[cfg(feature = "alloc")]
pub fn resolve_wireexpr_in<S: WireexprStorage, P: Storage, O: Storage>(
    body: &WireexprOwnedVariant<S>,
    spaces: MappingSpaces<'_, P, O>,
) -> Option<String> {
    // The variant tag IS the mapping bit, so the arms cannot be folded: our
    // codec's `WireexprLocal` is `M=1` (the SENDER's space — the peer's, on an
    // inbound message) and `WireexprNonlocal` is `M=0` (the RECEIVER's = ours).
    let (id, suffix_opt) = id_and_suffix(body);
    let senders = matches!(body, WireexprOwnedVariant::WireexprLocal(_));
    resolve_parts_in(senders, id, suffix_opt, spaces)
}

/// [`resolve_wireexpr_in`] over the parts a wireexpr carries, read off it before: its id, its
/// suffix, and whether the id names the sender's space (`M=1`). What a reader that keeps the
/// parts of a key and resolves them later (the judged facts of a message) asks, by the one rule.
#[cfg(feature = "alloc")]
pub fn resolve_parts_in<P: Storage, O: Storage>(
    senders: bool,
    id: crate::wire_id::ExprId,
    suffix_opt: Option<&str>,
    spaces: MappingSpaces<'_, P, O>,
) -> Option<String> {
    if id == 0 {
        // id 0 names no mapping at all — the suffix IS the keyexpr, so it
        // resolves identically on either arm and consults no table. This is
        // why an `M=0` literal resolves even with no own space installed.
        return suffix_opt.map(str::to_string);
    }
    // An id the named space does not hold may still be one of the shared dictionary's, which
    // names the same key in both spaces; never the other declared space.
    let base = if senders {
        spaces
            .0
            .half
            .peer
            .literal(id)
            .or_else(|| spaces.shared_literal(Space::Peer, id))
            .map(str::to_string)?
    } else {
        spaces
            .0
            .own
            .and_then(|own| OwnSpace::<O>(own).resolve_own_mapping(id))
            .or_else(|| spaces.shared_literal(Space::Own, id).map(str::to_string))?
    };
    Some(match suffix_opt {
        Some(s) => {
            let mut out = base;
            out.push_str(s);
            out
        }
        None => base,
    })
}

/// Where a keyexpr is composed when it cannot be lent: a mapping's literal with
/// the message's suffix after it, or a literal of OUR space, which lives behind
/// the session's lock and cannot be lent past it.
///
/// Its capacity is [`MAX_KEYEXPR_BYTES`](crate::caps::MAX_KEYEXPR_BYTES), and it
/// is what the build's bounded backing makes it: a fixed buffer on the fixed
/// backing (`bounded-heapless`, and every build without `alloc`), where a
/// literal past the bound is refused ([`KeyexprPastBound`]), and a growable
/// string on the growable one, where nothing is refused and composing one
/// allocates, as `resolve_wireexpr_in` always does.
#[cfg(not(feature = "session-fixed-storage"))]
pub type KeyexprBuf = crate::bounded::BoundedString<{ crate::caps::MAX_KEYEXPR_BYTES }>;

/// Where a keyexpr is composed when it cannot be lent, in a build whose session's storage is
/// fixed at its open (`session-fixed-storage`): a fixed buffer of
/// [`MAX_KEYEXPR_BYTES`](crate::caps::MAX_KEYEXPR_BYTES) whatever the bounded backing, as a
/// [`KeyexprRow`] is, so composing one takes nothing of the heap and a literal past the bound,
/// which such a build's tables refuse to hold, is refused here too ([`KeyexprPastBound`]).
#[cfg(feature = "session-fixed-storage")]
pub type KeyexprBuf = KeyexprRow;

/// Whether [`KeyexprBuf`] is a fixed buffer, which refuses a keyexpr past its bound
/// ([`KeyexprPastBound`]): on the fixed backing, and in a build whose session's storage is fixed
/// at its open whatever the backing.
pub const KEYEXPR_BUF_IS_FIXED: bool =
    crate::bounded::ENFORCES_CAPACITY || cfg!(feature = "session-fixed-storage");

/// The keyexpr a wireexpr names is longer than [`KeyexprBuf`] holds, on a build
/// whose bounded backing is fixed. Never answered on the growable backing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyexprPastBound;

/// Where a keyexpr is composed: a buffer in the delivering call's frame, or the row a session holds
/// for it ([`ComposeRoom`]). The resolvers write through it, so one resolver serves every buffer,
/// and a buffer whose capacity is fixed refuses a key past it ([`KeyexprPastBound`]).
pub enum KeyexprOut<'k> {
    /// A buffer that grows, where the build's [`KeyexprBuf`] is one.
    #[cfg(all(
        feature = "alloc",
        not(feature = "bounded-heapless"),
        not(feature = "session-fixed-storage")
    ))]
    Buf(&'k mut KeyexprBuf),
    /// A row of the static policy.
    Row(&'k mut KeyexprRow),
}

impl<'k> KeyexprOut<'k> {
    /// Append `text`; refused, the buffer left as it was, where it does not fit.
    pub fn push_str(&mut self, text: &str) -> Result<(), crate::bounded::CapacityFull<()>> {
        match self {
            #[cfg(all(
                feature = "alloc",
                not(feature = "bounded-heapless"),
                not(feature = "session-fixed-storage")
            ))]
            Self::Buf(buf) => buf.push_str(text),
            Self::Row(row) => row.push_str(text),
        }
    }

    /// The buffer lent on, for a key read before another is composed in it.
    pub fn lent(&mut self) -> KeyexprOut<'_> {
        match self {
            #[cfg(all(
                feature = "alloc",
                not(feature = "bounded-heapless"),
                not(feature = "session-fixed-storage")
            ))]
            Self::Buf(buf) => KeyexprOut::Buf(buf),
            Self::Row(row) => KeyexprOut::Row(row),
        }
    }

    /// Empty the buffer.
    pub fn clear(&mut self) {
        match self {
            #[cfg(all(
                feature = "alloc",
                not(feature = "bounded-heapless"),
                not(feature = "session-fixed-storage")
            ))]
            Self::Buf(buf) => buf.clear(),
            Self::Row(row) => row.clear(),
        }
    }

    /// What the buffer holds.
    pub fn as_str(&self) -> &str {
        match self {
            #[cfg(all(
                feature = "alloc",
                not(feature = "bounded-heapless"),
                not(feature = "session-fixed-storage")
            ))]
            Self::Buf(buf) => buf.as_str(),
            Self::Row(row) => row.as_str(),
        }
    }

    /// What the buffer holds, for as long as it is lent.
    pub fn into_str(self) -> &'k str {
        match self {
            #[cfg(all(
                feature = "alloc",
                not(feature = "bounded-heapless"),
                not(feature = "session-fixed-storage")
            ))]
            Self::Buf(buf) => buf.as_str(),
            Self::Row(row) => row.as_str(),
        }
    }
}

#[cfg(all(
    feature = "alloc",
    not(feature = "bounded-heapless"),
    not(feature = "session-fixed-storage")
))]
impl<'k> From<&'k mut KeyexprBuf> for KeyexprOut<'k> {
    fn from(buf: &'k mut KeyexprBuf) -> Self {
        Self::Buf(buf)
    }
}

impl<'k> From<&'k mut KeyexprRow> for KeyexprOut<'k> {
    fn from(row: &'k mut KeyexprRow) -> Self {
        Self::Row(row)
    }
}

/// Whether a reader holds a peer's key past [`KeyexprRow`] in the session's key arena
/// ([`LongKey`](crate::key_arena::LongKey)) and hands the message on under it: in a build that reads
/// such keys and has no owned projection to compose them in
/// ([`OwedToProjection::BUILT`](crate::driver_loop::OwedToProjection::BUILT)).
pub const COMPOSES_LONG_KEYS: bool =
    caps::PEER_KEYS_RUN_LONGER && cfg!(any(not(feature = "alloc"), feature = "rx-lent-only"));

/// A [`KeyexprBuf`] of the static policy whatever the build's profile: the row a session composes
/// its peers' keys in where it holds one ([`ComposeInline`]), which refuses a key past
/// [`MAX_KEYEXPR_BYTES`](crate::caps::MAX_KEYEXPR_BYTES).
pub type KeyexprRow = BoundedString<{ caps::MAX_KEYEXPR_BYTES }, Static>;

/// Where a session whose tables are of a storage policy composes a key of a peer's it cannot lend
/// while it reads one of the peer's records ([`Storage::Compose`]). A session holds one, with its
/// own tables (`SlotObserverOf::room`), however many faces it holds, and a face none.
///
/// One room composes one key at a time, and the borrow says so: the buffer borrows the room whole,
/// so whoever composes a key is lent the room by who holds the session exclusively, and no other
/// key is composed in it while the first is read.
///
/// ```
/// use wz_session_core::wireexpr_resolve::{ComposeInline, ComposeRoom};
///
/// let mut room = ComposeInline::default();
/// let (mut one, mut other) = Default::default();
/// let mut first = room.buffer(&mut one);
/// assert!(first.push_str("demo/a").is_ok());
/// assert_eq!(first.as_str(), "demo/a");
/// room.buffer(&mut other).clear();
/// ```
///
/// A second key while the first is still read does not compile:
///
/// ```compile_fail
/// use wz_session_core::wireexpr_resolve::{ComposeInline, ComposeRoom};
///
/// let mut room = ComposeInline::default();
/// let (mut one, mut other) = Default::default();
/// let mut first = room.buffer(&mut one);
/// assert!(first.push_str("demo/a").is_ok());
/// room.buffer(&mut other).clear();
/// assert_eq!(first.as_str(), "demo/a");
/// ```
pub trait ComposeRoom: Default {
    /// What the reading call keeps in its own frame for [`Self::buffer`]: the buffer itself where
    /// the policy composes there, nothing where the room holds a row.
    type Frame: Default;

    /// The buffer a key is composed in: `frame`, or the row this room holds.
    fn buffer<'a>(&'a mut self, frame: &'a mut Self::Frame) -> KeyexprOut<'a>;
}

/// The room of the growable and the static policy, which holds no byte: a key is composed in the
/// reading call's frame, one past [`KeyexprBuf`] on the growable backing and refused on the fixed
/// one.
#[derive(Default)]
pub struct ComposeInFrame;

impl ComposeRoom for ComposeInFrame {
    type Frame = KeyexprBuf;

    fn buffer<'a>(&'a mut self, frame: &'a mut KeyexprBuf) -> KeyexprOut<'a> {
        frame.into()
    }
}

/// The row a session composes its peers' keys in, which it holds zeroed with its own tables, so
/// composing a key takes no memory after the open and nothing of the reading call's frame: the room
/// of every policy whose rows an open lends or a region places. A key past the row is refused, and
/// counted where its record is.
#[derive(Default)]
pub struct ComposeInline {
    row: KeyexprRow,
}

/// What a reading call keeps for a room that holds the row itself: no byte.
#[derive(Default)]
pub struct NoFrame;

impl ComposeRoom for ComposeInline {
    type Frame = NoFrame;

    fn buffer<'a>(&'a mut self, _frame: &'a mut NoFrame) -> KeyexprOut<'a> {
        KeyexprOut::Row(&mut self.row)
    }
}

// SAFETY: the room is a `KeyexprRow`, a static text whose zero bytes are the empty text.
unsafe impl crate::bounded::ZeroEmpty for ComposeInline {}

/// The `(id, suffix)` a wireexpr carries as it is decoded, where its frame
/// lies: [`id_and_suffix`] over the borrowed form, at any profile the lent form
/// holds its lists in (a wireexpr holds none, so the answer is the same).
pub fn id_and_suffix_view<'k, D: WireexprLentStorage>(
    body: &WireexprVariantIn<Lent<'k, D>>,
) -> (crate::wire_id::ExprId, Option<&'k str>) {
    match body {
        WireexprVariantIn::WireexprLocal(arm) => {
            (arm.id, arm.suffix.as_option().map(|s| s.inner().as_str()))
        }
        WireexprVariantIn::WireexprNonlocal(arm) => {
            (arm.id, arm.suffix.as_option().map(|s| s.inner().as_str()))
        }
    }
}

/// `resolve_wireexpr_in` over a wireexpr read where its frame lies, answering
/// without a `String`: the keyexpr is lent when one string IS it (the suffix of
/// an `id == 0` reference, or the peer's literal for an id with no suffix) and
/// composed in the caller's `out` otherwise, which is where the answer then
/// lies. The buffer is the caller's so that it can sit in the caller's frame and
/// the answer can be a plain `&str` either way.
///
/// The same rule as `resolve_wireexpr_in`, arm for arm: `id == 0` is the
/// suffix verbatim, `M=1` reads the peer's space, `M=0` reads ours or answers
/// `None` when no own space was given, and an id the space does not hold is
/// `None`. What it adds is the one answer a bounded buffer can give:
/// [`KeyexprPastBound`] when the composed keyexpr does not fit, which only the
/// fixed backing does. A caller that must still deliver such a message resolves
/// it through `resolve_wireexpr_in`; the receive path that delivers a record
/// in place does exactly that (`pubsub::SubscriberRegistry`), and counts it.
// The frame's lifetime `'f` is its own: the borrowed wireexpr is invariant in it, so it cannot
// shrink to the caller's buffer, and the suffix it lends outlives the answer.
pub fn resolve_wireexpr_view<'k, 'f: 'k, D: WireexprLentStorage, P: Storage, O: Storage>(
    body: &WireexprVariantIn<Lent<'f, D>>,
    spaces: MappingSpaces<'k, P, O>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    resolve_wireexpr_view_over(body, spaces, None::<&OwnSpace<'_, O>>, out)
}

/// [`resolve_wireexpr_view`] with our own space given apart from the pair, read where the pair
/// holds none: an `M=0` key is copied out of `own` into `out`, so the answer borrows the
/// frame, the peer's table and `out` alone, and the table `own` was read from may be written as
/// soon as this returns (the session's table set, which the delivery of the key then writes).
pub fn resolve_wireexpr_view_over<
    'k,
    'f: 'k,
    D: WireexprLentStorage,
    P: Storage,
    O: Storage,
    T: Storage,
>(
    body: &WireexprVariantIn<Lent<'f, D>>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    let (id, suffix) = id_and_suffix_view(body);
    let arm = match body {
        WireexprVariantIn::WireexprLocal(_) => Space::Peer,
        WireexprVariantIn::WireexprNonlocal(_) => Space::Own,
    };
    resolve_parts(arm, id, suffix, spaces, own, out, KeyHome::Lent)
}

/// [`resolve_wireexpr_view_over`], with the key of the session's key arena the answer is the
/// whole text of, when it is one: an `M=1` id of the peer's with no suffix, read out of a table
/// that keeps its keys there (`PeerSpace::held`). Every other answer, a suffix joined, our own
/// space's key copied, the shared dictionary's, is as `resolve_wireexpr_view_over` gives it, with
/// no key.
pub fn resolve_wireexpr_view_held_over<
    'k,
    'f: 'k,
    D: WireexprLentStorage,
    P: Storage,
    O: Storage,
    T: Storage,
>(
    body: &WireexprVariantIn<Lent<'f, D>>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<(&'k str, Option<&'k crate::key_arena::KeyRef>)>, KeyexprPastBound> {
    if let WireexprVariantIn::WireexprLocal(_) = body {
        let (id, suffix) = id_and_suffix_view(body);
        if id != 0 && suffix.is_none() {
            if let Some(found) = spaces.0.half.peer.declared(id) {
                return Ok(Some(found));
            }
        }
    }
    resolve_wireexpr_view_over(body, spaces, own, out).map(|text| text.map(|text| (text, None)))
}

/// The `(id, suffix)` a wireexpr read as its view (`WireexprView`) carries, as
/// [`id_and_suffix_view`] reads them, and whether its id names the sender's space (`M=1`, the
/// codec's `WireexprLocal` arm): what a Request lent by the in-place receive is kept by, and
/// what the judged facts of any record read where its frame lies hold its key as.
pub fn id_suffix_and_space_viewed<'f>(
    body: &wz_codecs::wireexpr::WireexprViewVariant<'f>,
) -> (crate::wire_id::ExprId, Option<&'f str>, bool) {
    use wz_codecs::wireexpr::WireexprViewVariant as V;
    let (body, sender) = match body {
        V::WireexprLocal(arm) => (WireexprVariantIn::WireexprLocal(arm.clone()), true),
        V::WireexprNonlocal(arm) => (WireexprVariantIn::WireexprNonlocal(arm.clone()), false),
    };
    let (id, suffix) = id_and_suffix_view(&body);
    (id, suffix, sender)
}

/// [`resolve_wireexpr_view`] over a wireexpr read as its view
/// (`WireexprView`): the same two arms, which the view holds as the codec's own arm types (a
/// wireexpr has no list, so each arm is its own view). The arm is copied into the codec's variant
/// (an id and a reference to the suffix, a few words) and the rule is the one rule.
pub fn resolve_wireexpr_viewed<'k, 'f: 'k, P: Storage, O: Storage>(
    body: &wz_codecs::wireexpr::WireexprViewVariant<'f>,
    spaces: MappingSpaces<'k, P, O>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    resolve_wireexpr_viewed_over(body, spaces, None::<&OwnSpace<'_, O>>, out)
}

/// [`resolve_wireexpr_viewed`] with our own space given apart from the pair
/// ([`resolve_wireexpr_view_over`]): what an Interest read as its view is answered by.
pub fn resolve_wireexpr_viewed_over<'k, 'f: 'k, P: Storage, O: Storage, T: Storage>(
    body: &wz_codecs::wireexpr::WireexprViewVariant<'f>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    use wz_codecs::wireexpr::WireexprViewVariant as V;
    let body = match body {
        V::WireexprLocal(arm) => WireexprVariantIn::WireexprLocal(arm.clone()),
        V::WireexprNonlocal(arm) => WireexprVariantIn::WireexprNonlocal(arm.clone()),
    };
    resolve_wireexpr_view_over(&body, spaces, own, out)
}

/// [`resolve_wireexpr_viewed`], with the key of the session's key arena the answer is the whole
/// text of, when it is one ([`resolve_wireexpr_view_held_over`]).
#[cfg(any(feature = "codec-request", feature = "codec-response"))]
pub fn resolve_wireexpr_viewed_held<'k, 'f: 'k, P: Storage, O: Storage>(
    body: &wz_codecs::wireexpr::WireexprViewVariant<'f>,
    spaces: MappingSpaces<'k, P, O>,
    out: KeyexprOut<'k>,
) -> Result<Option<(&'k str, Option<&'k crate::key_arena::KeyRef>)>, KeyexprPastBound> {
    resolve_wireexpr_viewed_held_over(body, spaces, None::<&OwnSpace<'_, O>>, out)
}

/// [`resolve_wireexpr_viewed_held`] with our own space given apart from the pair
/// ([`resolve_wireexpr_view_held_over`]): what a Push read as its view is delivered by.
#[cfg(any(
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-push"
))]
pub fn resolve_wireexpr_viewed_held_over<'k, 'f: 'k, P: Storage, O: Storage, T: Storage>(
    body: &wz_codecs::wireexpr::WireexprViewVariant<'f>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<(&'k str, Option<&'k crate::key_arena::KeyRef>)>, KeyexprPastBound> {
    resolve_viewed_parts_held_over(&ViewedParts::of(body), spaces, own, out)
}

/// What a wireexpr read as its view carries, read off it once: its id, its suffix, and whether
/// the id names the sender's space (`M=1`). A receive that both resolves a key and asks what the
/// key's id names reads the wireexpr once for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewedParts<'f> {
    /// The id, `0` for none.
    pub id: crate::wire_id::ExprId,
    /// The suffix, when the wireexpr carries one.
    pub suffix: Option<&'f str>,
    /// Whether the id is one the sender declared (`M=1`).
    pub senders: bool,
}

impl<'f> ViewedParts<'f> {
    /// The parts of `body`.
    #[inline]
    pub fn of(body: &wz_codecs::wireexpr::WireexprViewVariant<'f>) -> Self {
        let (id, suffix, senders) = id_suffix_and_space_viewed(body);
        Self {
            id,
            suffix,
            senders,
        }
    }

    /// The key these parts name in `spaces`, by the rule of [`resolve_wireexpr_viewed`]: for a
    /// reader that holds the parts and no longer the wireexpr they were read off.
    pub fn resolve<'k, P: Storage, O: Storage>(
        &self,
        spaces: MappingSpaces<'k, P, O>,
        out: KeyexprOut<'k>,
    ) -> Result<Option<&'k str>, KeyexprPastBound>
    where
        'f: 'k,
    {
        let arm = if self.senders {
            Space::Peer
        } else {
            Space::Own
        };
        resolve_parts(
            arm,
            self.id,
            self.suffix,
            spaces,
            None::<&OwnSpace<'_, O>>,
            out,
            KeyHome::Lent,
        )
    }

    /// The key these parts name in `spaces`, composed nowhere, as its two texts on end: the key of the
    /// id, empty for id 0, and what follows it. What a reader that found the key past the row it composes
    /// in asks, to hold it at its own length ([`KeyMaker::joined`]). `None` where the parts name no
    /// key, and for an id of our own space where the pair holds a handle and not our table.
    ///
    /// [`KeyMaker::joined`]: crate::bounded::KeyMaker::joined
    pub fn named<'k, P: Storage, O: Storage>(
        &self,
        spaces: &MappingSpaces<'k, P, O>,
    ) -> Option<(&'k str, &'f str)> {
        if self.id == 0 {
            return self.suffix.map(|suffix| ("", suffix));
        }
        let pair = &spaces.0;
        let named = if self.senders {
            pair.half.peer.literal(self.id)
        } else {
            pair.own.as_ref().and_then(|own| own.literal(self.id))
        };
        let arm = if self.senders {
            Space::Peer
        } else {
            Space::Own
        };
        let base = named.or_else(|| pair.half.shared_literal(arm, self.id))?;
        Some((base, self.suffix.unwrap_or("")))
    }

    /// The parts of `key`, a key said whole.
    #[cfg(any(
        wz_asked_requests,
        wz_asked_replies,
        all(
            feature = "storage-profile",
            feature = "codec-push",
            feature = "rx-push",
            any(feature = "pubsub-put", feature = "pubsub-delete")
        ),
        all(feature = "storage-profile", feature = "codec-response"),
    ))]
    pub(crate) fn whole(key: &'f str) -> Self {
        Self {
            id: 0,
            suffix: Some(key),
            senders: false,
        }
    }

    /// Whether the key these parts name lies whole where its frame or the sender's table keeps it:
    /// the literal of id 0, and an id the sender declared with nothing after it. Every other form
    /// is composed in the buffer [`Self::resolve`] is lent.
    #[cfg(all(feature = "request-query", feature = "storage-profile"))]
    #[inline]
    pub(crate) fn lies_whole(&self) -> bool {
        self.id == 0 || (self.senders && self.suffix.is_none())
    }

    /// [`Self::resolve`] with no buffer to compose a key in: a key that has to be composed
    /// ([`Self::lies_whole`]) is past the bound of it.
    #[cfg(all(feature = "request-query", feature = "storage-profile"))]
    pub(crate) fn resolve_whole<'k, P: Storage, O: Storage>(
        &self,
        spaces: &MappingSpaces<'k, P, O>,
    ) -> Result<Option<&'k str>, KeyexprPastBound>
    where
        'f: 'k,
    {
        if !self.lies_whole() {
            return Err(KeyexprPastBound);
        }
        if self.id == 0 {
            return Ok(self.suffix);
        }
        let half = &spaces.0.half;
        Ok(half
            .peer
            .literal(self.id)
            .or_else(|| half.shared_literal(Space::Peer, self.id)))
    }

    /// The key a sender's declaration is kept under ([`crate::wire_id::sender_peer_key`]) when
    /// these parts name one by its id alone: an id `sender` declared, in its own space, with no
    /// suffix, which names one key for as long as the sender's aliases do not change. `None` for
    /// a suffix, our own space, or the literal of id 0.
    #[inline]
    pub fn declared_by(&self, sender: u64) -> Option<u64> {
        (self.senders && self.id != 0 && self.suffix.is_none())
            .then(|| crate::wire_id::sender_peer_key(sender, self.id))
    }
}

/// [`resolve_wireexpr_viewed_held_over`] over the parts already read off the wireexpr: an id the
/// sender declared, with no suffix, is its row's text, found by one lookup of the sender's table
/// with nothing composed, and the row's key of the session's key arena when the table keeps it
/// there; the literal of id 0 is its suffix as it came; every other form is resolved by the one
/// rule ([`resolve_wireexpr_view_over`]).
///
/// The two short forms are what a message on a key its publisher declared, or named in full,
/// carries every time, so they are read in the caller; a suffix to join and our own space are
/// resolved out of line.
#[cfg(any(
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-push"
))]
#[inline(always)]
pub fn resolve_viewed_parts_held_over<'k, 'f: 'k, P: Storage, O: Storage, T: Storage>(
    parts: &ViewedParts<'f>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<(&'k str, Option<&'k crate::key_arena::KeyRef>)>, KeyexprPastBound> {
    if parts.id == 0 {
        return Ok(parts.suffix.map(|text| (text, None)));
    }
    if parts.senders && parts.suffix.is_none() {
        if let Some(found) = spaces.0.half.peer.declared(parts.id) {
            return Ok(Some(found));
        }
    }
    let arm = if parts.senders {
        Space::Peer
    } else {
        Space::Own
    };
    resolve_parts(arm, parts.id, parts.suffix, spaces, own, out, KeyHome::Lent)
        .map(|text| text.map(|text| (text, None)))
}

/// A key a sender declared, as the receive finds it by its id alone: its text, the row's
/// own key where the key arena keeps it, and the delivery plan kept for it in its row.
pub type HeldPlanned<'k> = (
    &'k str,
    Option<&'k crate::key_arena::KeyRef>,
    Option<&'k crate::session_tables::KeyPlan>,
);

/// Where [`resolve_viewed_parts_planned`] left the key it resolved, and the delivery plan kept
/// for it in its row, lent for as long as the sender's table is (`'s`).
#[cfg(any(
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-push"
))]
pub type KeyAtPlanned<'f, 's> = (KeyAt<'f>, Option<&'s crate::session_tables::KeyPlan>);

/// [`resolve_viewed_parts_held_over`], and the delivery plan kept for the key where the parts name a
/// key the sender declared by its id alone ([`crate::session_tables::KeyPlan`]), read off the row
/// the key is in the one lookup of the sender's table that finds it. No plan for any other form.
#[cfg(any(
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-push"
))]
#[inline(always)]
pub fn resolve_viewed_parts_held_planned<'k, 'f: 'k, P: Storage, O: Storage, T: Storage>(
    parts: &ViewedParts<'f>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<HeldPlanned<'k>>, KeyexprPastBound> {
    // A build that keeps no plan finds none: its lookup is the one the general resolve makes.
    if <P::PlanPresence as crate::session_tables::Presence>::KEPT {
        if let Some(found) = declared_row_of(parts, &spaces) {
            return Ok(Some(found));
        }
    }
    resolve_viewed_parts_held_over(parts, spaces, own, out)
        .map(|found| found.map(|(text, held)| (text, held, None)))
}

/// Where [`resolve_viewed_parts_copied`] left the key it resolved.
#[cfg(any(
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-push"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAt<'f> {
    /// The literal of id 0, where the frame keeps it.
    Frame(&'f str),
    /// Written whole into the buffer the resolver was handed.
    Out,
}

/// [`resolve_viewed_parts_held_over`], the key written whole into `out` unless it is the frame's
/// own literal: a peer's literal and the shared dictionary's are copied as our own space's is, so
/// a key held after the tables are let go borrows the frame or `out` and nothing the tables keep,
/// which a holder of the tables may reach exclusively while the key is held.
#[cfg(any(
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-push"
))]
pub fn resolve_viewed_parts_copied<'f, P: Storage, O: Storage, T: Storage>(
    parts: &ViewedParts<'f>,
    spaces: MappingSpaces<'_, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'_>,
) -> Result<Option<KeyAt<'f>>, KeyexprPastBound> {
    if parts.id == 0 {
        return Ok(parts.suffix.map(KeyAt::Frame));
    }
    let arm = if parts.senders {
        Space::Peer
    } else {
        Space::Own
    };
    let found = resolve_parts(arm, parts.id, parts.suffix, spaces, own, out, KeyHome::Out)?;
    Ok(found.map(|_| KeyAt::Out))
}

/// The row of the key `parts` name by an id of the sender's alone, where it lies in the sender's table,
/// whether or not the build keeps a plan in it. `None` for any other form, and an id the table does not
/// hold.
#[cfg(any(
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-push"
))]
#[inline(always)]
pub(crate) fn declared_row_of<'s, P: Storage, O: Storage>(
    parts: &ViewedParts<'_>,
    spaces: &MappingSpaces<'s, P, O>,
) -> Option<HeldPlanned<'s>> {
    if !parts.senders || parts.id == 0 || parts.suffix.is_some() {
        return None;
    }
    spaces.0.half.peer.declared_row(parts.id)
}

/// The key of [`declared_row_of`] and the delivery plan kept for it in its row, in the one lookup that
/// finds the row. `None` too in a build that keeps no plan, whose lookup is the one the general resolve
/// makes.
#[cfg(any(
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-push"
))]
#[inline(always)]
pub(crate) fn planned_row_of<'s, P: Storage, O: Storage>(
    parts: &ViewedParts<'_>,
    spaces: &MappingSpaces<'s, P, O>,
) -> Option<(&'s str, Option<&'s crate::session_tables::KeyPlan>)> {
    if !<P::PlanPresence as crate::session_tables::Presence>::KEPT {
        return None;
    }
    let (text, _, plan) = declared_row_of(parts, spaces)?;
    Some((text, plan))
}

/// [`resolve_viewed_parts_copied`], and the delivery plan kept for the key where the parts name a
/// key the sender declared by its id alone ([`crate::session_tables::KeyPlan`]): the plan is read
/// off the row the key is, in the one lookup of the sender's table that finds the key. No plan for
/// any other form.
#[cfg(any(
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-push"
))]
#[inline(always)]
pub fn resolve_viewed_parts_planned<'f, 's, P: Storage, O: Storage, T: Storage>(
    parts: &ViewedParts<'f>,
    spaces: MappingSpaces<'s, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    mut out: KeyexprOut<'_>,
) -> Result<Option<KeyAtPlanned<'f, 's>>, KeyexprPastBound> {
    if let Some((text, plan)) = planned_row_of(parts, &spaces) {
        out.clear();
        out.push_str(text).map_err(|_| KeyexprPastBound)?;
        return Ok(Some((KeyAt::Out, plan)));
    }
    resolve_viewed_parts_copied(parts, spaces, own, out).map(|at| at.map(|at| (at, None)))
}

/// [`resolve_wireexpr_view`] over an OWNED wireexpr: what a declaration, an
/// interest or a message decoded into its owned form carries. The rule is the
/// same arm for arm and the answer is the same shape, a `&str` lent from the
/// message, the peer's table or `out`, with no `String` built to hold it.
///
/// This is what lets the registries that consume owned `Declare` and `Interest`
/// records resolve a keyexpr on the fixed backing without the heap
/// (`resolve_wireexpr_in` answers a `String`, which allocates there as
/// everywhere): the table they then bind it into is fixed too, so the whole
/// absorb of one declaration is allocation-free once the message exists. On the
/// growable backing `out` is a growable string and this allocates exactly when
/// `resolve_wireexpr_in` did.
pub fn resolve_wireexpr_into<'k, S: WireexprStorage, P: Storage, O: Storage>(
    body: &'k WireexprOwnedVariant<S>,
    spaces: MappingSpaces<'k, P, O>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    resolve_wireexpr_into_over(body, spaces, None::<&OwnSpace<'_, O>>, out)
}

/// [`resolve_wireexpr_into`] with our own space given apart from the pair
/// ([`resolve_wireexpr_view_over`]).
pub fn resolve_wireexpr_into_over<'k, S: WireexprStorage, P: Storage, O: Storage, T: Storage>(
    body: &'k WireexprOwnedVariant<S>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    let (id, suffix) = id_and_suffix(body);
    let arm = match body {
        WireexprOwnedVariant::WireexprLocal(_) => Space::Peer,
        WireexprOwnedVariant::WireexprNonlocal(_) => Space::Own,
    };
    resolve_parts(arm, id, suffix, spaces, own, out, KeyHome::Lent)
}

/// [`resolve_wireexpr_view`] over the parts a reader took out of a record before: `sender_mapping`
/// is the `M` flag (the id is in the sender's space), and the rule and the answer are the same as
/// for the codec's own forms.
pub fn resolve_plain_parts<'k, P: Storage, O: Storage>(
    sender_mapping: bool,
    id: crate::wire_id::ExprId,
    suffix: Option<&'k str>,
    spaces: MappingSpaces<'k, P, O>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    resolve_plain_parts_over(
        sender_mapping,
        id,
        suffix,
        spaces,
        None::<&OwnSpace<'_, O>>,
        out,
    )
}

/// [`resolve_plain_parts`] with our own space given apart from the pair
/// ([`resolve_wireexpr_view_over`]).
pub fn resolve_plain_parts_over<'k, P: Storage, O: Storage, T: Storage>(
    sender_mapping: bool,
    id: crate::wire_id::ExprId,
    suffix: Option<&'k str>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    let arm = if sender_mapping {
        Space::Peer
    } else {
        Space::Own
    };
    resolve_parts(arm, id, suffix, spaces, own, out, KeyHome::Lent)
}

/// The resolution rule over the parts of a wireexpr, whichever form carried them, for the space
/// `arm` names. `id == 0` is the suffix verbatim. [`Space::Peer`] (`M=1`) reads the peer's
/// space; [`Space::Own`] (`M=0`) reads ours, or answers `None` when no own space was given;
/// [`Space::Declared`], the scope of a declaration whose wire carries no mapping bit, reads both and
/// binds where one of them holds the id or both hold it under one literal, `None` where they differ
/// ([`resolve_declared_keyexpr`]). An id no space read holds may be one of the shared
/// dictionary's, which names the same key in both spaces; otherwise it is `None`. A keyexpr that
/// has to be composed lies in `out`. `own`, when given, stands for the pair's own space.
///
/// `home` says where the caller lets the key lie: [`KeyHome::Lent`] answers a peer's or the
/// dictionary's literal with nothing after it where its table keeps it, [`KeyHome::Out`] writes
/// every key into `out`.
#[inline(always)]
fn resolve_parts<'k, P: Storage, O: Storage, T: Storage>(
    arm: Space,
    id: crate::wire_id::ExprId,
    suffix_opt: Option<&'k str>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
    home: KeyHome,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    // A whole key names no space, so its caller is answered with no call.
    if id == 0 {
        return Ok(suffix_opt);
    }
    // The pair is lent whole, as it lies, and not copied into a value of the resolver's: a copy
    // of both spaces, built again at every caller, was most of each call's cost, and a part of the
    // pair lent apart from it kept the whole pair rebuilt in a place of the call's own. The space
    // given apart comes lent from where its caller holds it, for the same reason.
    let apart = own.map(|own| &own.0);
    resolve_rows(arm, id, suffix_opt, &spaces.0, apart, out, home)
}

/// [`resolve_parts`] of an `id` other than `0`, over the pair's rows and the rows of our own space
/// apart from it: `installed`, the one the pair holds, read first, then `apart`.
// The one body every form of a wireexpr and every home of its key is resolved by, out of line and
// over the rows of our own spaces and not their policies: the policies that keep one row (a lent
// and a region table) share it.
#[inline(never)]
fn resolve_rows<
    'k,
    P: Storage,
    IK,
    IL,
    IR: crate::slot_map::RowLayout,
    AK,
    AL,
    AR: crate::slot_map::RowLayout,
>(
    arm: Space,
    id: crate::wire_id::ExprId,
    suffix_opt: Option<&'k str>,
    pair: &PairRows<'k, P, IK, IL, IR>,
    apart: Option<&OwnSpaceRepr<'_, AK, AL, AR>>,
    mut out: KeyexprOut<'k>,
    home: KeyHome,
) -> Result<Option<&'k str>, KeyexprPastBound>
where
    IK: KeyBacking,
    IL: crate::bounded::KeyLength,
    AK: KeyBacking,
    AL: crate::bounded::KeyLength,
{
    out.clear();
    // Ours, which lives behind the session's lock: copied out of it into `out`. The one read of
    // the own spaces.
    let ours = match arm {
        Space::Peer => None,
        Space::Own | Space::Declared => match &pair.own {
            Some(installed) => installed.append(id, &mut out),
            None => apart.and_then(|apart| apart.append(id, &mut out)),
        },
    };
    let ours = match ours {
        None => false,
        Some(Err(_)) => return Err(KeyexprPastBound),
        Some(Ok(())) => true,
    };
    // The peer's literal, lent from its table.
    let peer = match arm {
        Space::Own => None,
        Space::Peer | Space::Declared => pair.half.peer.literal(id),
    };
    if ours {
        // A declared scope the peer holds under another literal is one the wire cannot settle:
        // binding either side mis-routes every later reference to the id.
        if peer.is_some_and(|peer| peer != out.as_str()) {
            return Ok(None);
        }
    } else {
        // The peer's literal alone, or the dictionary's: lent as it is when nothing follows it
        // and the caller lets it lie where its table keeps it.
        let Some(base) = peer.or_else(|| pair.half.shared_literal(arm, id)) else {
            // The dictionary beside our own space given apart, which is lent for no longer than that
            // space: copied out of it, as a literal of the space is.
            #[cfg(feature = "shared-key-ids")]
            if let Some(base) = apart
                .filter(|_| pair.half.reads_dictionary(arm))
                .and_then(|apart| apart.shared_literal(id))
            {
                out.push_str(base).map_err(|_| KeyexprPastBound)?;
                if let Some(suffix) = suffix_opt {
                    out.push_str(suffix).map_err(|_| KeyexprPastBound)?;
                }
                return Ok(Some(out.into_str()));
            }
            return Ok(None);
        };
        if suffix_opt.is_none() && home == KeyHome::Lent {
            return Ok(Some(base));
        }
        out.push_str(base).map_err(|_| KeyexprPastBound)?;
    }
    if let Some(suffix) = suffix_opt {
        out.push_str(suffix).map_err(|_| KeyexprPastBound)?;
    }
    Ok(Some(out.into_str()))
}

/// Where a caller of [`resolve_parts`] lets the key it is answered lie.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyHome {
    /// Where a space keeps it, when it is a peer's or the shared dictionary's literal with nothing
    /// after it; in the buffer the resolver was handed otherwise.
    Lent,
    /// In the buffer the resolver was handed, always: for a caller that holds the key after the
    /// tables are let go.
    #[cfg(any(
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-push"
    ))]
    Out,
}

/// Resolve the keyexpr a `DeclKexpr` DECLARES — the one wireexpr on the wire
/// whose mapping bit does not exist.
///
/// Every other wireexpr-bearing message carries `M` in its own header, so
/// [`resolve_wireexpr_in`] reads the space off the variant tag and is right by
/// construction. `D_KEXPR` does not. Bit 6 of its header is RESERVED —
/// `commons/zenoh-protocol/src/network/declare.rs` @ `// pub const X: u8 = 1 << 6; // 0x40 Reserved`
/// leaves that message's flag module only `N` and `Z` — and zenoh's WireExpr
/// codec drops the field on the way out
/// (`commons/zenoh-codec/src/core/wire_expr.rs` @ `mapping: _,`) and reads it back as
/// the default (`commons/zenoh-codec/src/core/wire_expr.rs` @ `mapping: Mapping::DEFAULT,`).
/// So on THIS message the arm is a DECODER CONSTANT, not a wire fact — and the
/// two upstreams chose OPPOSITE constants:
///
/// - **zenoh** leaves the decoded `mapping` at its default, which IS `Receiver`
///   (`commons/zenoh-protocol/src/network/mod.rs` @ `pub const DEFAULT: Self = Self::Receiver;`),
///   so `zenoh/src/net/routing/dispatcher/resource.rs` @ `pub(crate) fn register_expr(`
///   resolves the scope through
///   `zenoh/src/net/routing/dispatcher/tables.rs` @ `0 => Some(&self.root_res),`
///   into
///   `zenoh/src/net/routing/dispatcher/face.rs` @ `Mapping::Receiver => self.local_mappings.get(prefixid),`
///   — the ids the RECEIVER declared.
/// - **zenoh-pico** decodes the same field with `remote_mapping` true
///   (`vendor/zenoh-pico/src/protocol/codec/declarations.c` @ `z_result_t _z_decl_kexpr_decode(`,
///   into
///   `vendor/zenoh-pico/src/protocol/codec/message.c` @ `ke->_mapping = (remote_mapping) ? mapping : _Z_KEYEXPR_MAPPING_LOCAL;`)
///   and stamps the peer token, so
///   `vendor/zenoh-pico/src/session/resource.c` @ `_z_resource_slist_t *parent_resources =`
///   reads the peer's remote resources — the SENDER's space.
///
/// wz's generated decoder pins the `WireexprLocal` arm
/// (the generated `decl_kexpr` decoder under `out/` passes the arm selector
/// `0x1u8` as a literal), which is pico's answer. NEITHER upstream EMITS a non-zero
/// scope here — zenoh's two producers write scope 0
/// (`zenoh/src/api/session.rs` @ `pub(crate) fn declare_prefix<'a>(` literally,
/// and `zenoh/src/net/routing/dispatcher/resource.rs` @ `pub fn decl_key(`
/// through `commons/zenoh-protocol/src/core/wire_expr.rs` @ `impl From<String> for WireExpr<'_> {`,
/// which pins it); pico's two set the declared wireexpr's id to its own
/// no-mapping sentinel
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_declare_resource(`)
/// and go through
/// `vendor/zenoh-pico/src/session/keyexpr.c` @ `_z_wireexpr_t _z_keyexpr_alias_to_wire(`,
/// which leaves the id null — so nothing has ever
/// exercised the disagreement. What it means is that the ARM CANNOT BE TRUSTED
/// TO NAME A SPACE on this message, so this resolver does not ask it. It
/// consults BOTH spaces and answers only where they cannot disagree:
///
/// - `id == 0` → suffix verbatim, no table consulted. The only shape either
///   upstream emits, and the reason the disagreement is latent rather than live.
/// - exactly ONE space knows `id` → that space's base. This is the arm that
///   WIDENS wz: a zenoh-style scope, naming an id WE declared, used to resolve
///   to nothing here because the pinned arm sent the lookup to the peer's table.
/// - both know it and AGREE → that base.
/// - both know it and DISAGREE → `None`. The wire cannot say which was meant,
///   and a wrong base makes every later reference to the newly-bound id
///   confidently wrong; the caller's existing "unresolvable, bind nothing" path
///   is the honest answer. This is the argument [`MappingSpaces`] already makes
///   for refusing a wrong-space read, applied where the bit that would have
///   decided it is ABSENT rather than merely unavailable.
/// - neither knows it → `None`, which is pico's `Unknown scope` error path.
///
/// A caller holding only the peer's space ([`MappingSpaces::peer_only`]) gets
/// exactly the pre-existing behaviour: with no second space there is nothing to
/// disagree with, and the rule collapses to the one-space lookup.
#[cfg(feature = "alloc")]
pub fn resolve_declared_keyexpr<S: WireexprStorage, P: Storage, O: Storage>(
    body: &WireexprOwnedVariant<S>,
    spaces: MappingSpaces<'_, P, O>,
) -> Option<String> {
    // The arm is deliberately NOT read for a space here — see the docblock.
    // Both variants carry the same two fields; only the tag differs, and on
    // D_KEXPR that tag came from the decoder rather than from a header bit.
    let (id, suffix_opt) = id_and_suffix(body);
    if id == 0 {
        return suffix_opt.map(str::to_string);
    }
    let peer_base = spaces.0.half.peer.literal(id).map(str::to_string);
    let own_base = spaces
        .0
        .own
        .and_then(|own| OwnSpace::<O>(own).resolve_own_mapping(id));
    let base = match (peer_base, own_base) {
        (Some(peer), Some(own)) if peer == own => peer,
        // Both spaces claim the id under DIFFERENT literals. zenoh would take
        // ours, pico would take the peer's, and the wire carries no bit to
        // settle it: binding either is a coin flip whose loser mis-routes every
        // later reference to the id this declaration is minting.
        (Some(_), Some(_)) => return None,
        (Some(peer), None) => peer,
        (None, Some(own)) => own,
        // Neither declared space knows it: the shared dictionary's, when it is one of its ids.
        (None, None) => spaces
            .shared_literal(Space::Declared, id)
            .map(str::to_string)?,
    };
    Some(match suffix_opt {
        Some(s) => {
            let mut out = base;
            out.push_str(s);
            out
        }
        None => base,
    })
}

/// `resolve_declared_keyexpr` without a `String`: the rule is the same, arm for
/// arm, and the answer is lent from the declaration, the peer's table or `out`.
///
/// The one place the two spaces have to be held at once is the disagreement
/// test, so our own literal is composed into `out` first and compared where it
/// lies against the peer's, which is borrowed; the answer is then built over
/// whichever of the two the rule picks. [`KeyexprPastBound`] is the one answer a
/// bounded buffer adds, as for [`resolve_wireexpr_into`].
pub fn resolve_declared_keyexpr_into<'k, S: WireexprStorage, P: Storage, O: Storage>(
    body: &'k WireexprOwnedVariant<S>,
    spaces: MappingSpaces<'k, P, O>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    resolve_declared_keyexpr_into_over(body, spaces, None::<&OwnSpace<'_, O>>, out)
}

/// [`resolve_declared_keyexpr_into`] with our own space given apart from the pair
/// ([`resolve_wireexpr_view_over`]).
pub fn resolve_declared_keyexpr_into_over<
    'k,
    S: WireexprStorage,
    P: Storage,
    O: Storage,
    T: Storage,
>(
    body: &'k WireexprOwnedVariant<S>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    let (id, suffix_opt) = id_and_suffix(body);
    resolve_parts(
        Space::Declared,
        id,
        suffix_opt,
        spaces,
        own,
        out,
        KeyHome::Lent,
    )
}

/// [`resolve_declared_keyexpr_into`] over a wireexpr read where its frame lies:
/// the same rule through one shared function, so a declaration the receive path
/// lends is bound under exactly the keyexpr the owned one is.
pub fn resolve_declared_keyexpr_view<'k, 'f: 'k, D: WireexprLentStorage, P: Storage, O: Storage>(
    body: &WireexprVariantIn<Lent<'f, D>>,
    spaces: MappingSpaces<'k, P, O>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    resolve_declared_keyexpr_view_over(body, spaces, None::<&OwnSpace<'_, O>>, out)
}

/// [`resolve_declared_keyexpr_view`] with our own space given apart from the pair
/// ([`resolve_wireexpr_view_over`]).
pub fn resolve_declared_keyexpr_view_over<
    'k,
    'f: 'k,
    D: WireexprLentStorage,
    P: Storage,
    O: Storage,
    T: Storage,
>(
    body: &WireexprVariantIn<Lent<'f, D>>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    let (id, suffix_opt) = id_and_suffix_view(body);
    // A key declared under another: most name a key of their own whole.
    if id != 0 {
        core::hint::cold_path();
    }
    resolve_parts(
        Space::Declared,
        id,
        suffix_opt,
        spaces,
        own,
        out,
        KeyHome::Lent,
    )
}

/// [`resolve_declared_keyexpr_view_over`] over a wireexpr read as its view (`WireexprView`):
/// the arm copied into the codec's variant, as [`resolve_wireexpr_viewed_over`] copies it, and
/// the one rule. What a Declare read as its view binds its keyexpr under.
pub fn resolve_declared_keyexpr_viewed_over<'k, 'f: 'k, P: Storage, O: Storage, T: Storage>(
    body: &wz_codecs::wireexpr::WireexprViewVariant<'f>,
    spaces: MappingSpaces<'k, P, O>,
    own: Option<&OwnSpace<'_, T>>,
    out: KeyexprOut<'k>,
) -> Result<Option<&'k str>, KeyexprPastBound> {
    use wz_codecs::wireexpr::WireexprViewVariant as V;
    let body = match body {
        V::WireexprLocal(arm) => WireexprVariantIn::WireexprLocal(arm.clone()),
        V::WireexprNonlocal(arm) => WireexprVariantIn::WireexprNonlocal(arm.clone()),
    };
    resolve_declared_keyexpr_view_over(&body, spaces, own, out)
}

/// The key a wireexpr read as its view spells out whole, under the id `0` that names no space: its
/// suffix, none where it has none, which is no key. `None` for one that names an id, which a space
/// resolves ([`resolve_declared_keyexpr_viewed_over`]).
#[cfg(all(
    feature = "codec-declare",
    feature = "storage-profile",
    wz_lent_records
))]
pub(crate) fn spelt_out<'f>(
    body: &wz_codecs::wireexpr::WireexprViewVariant<'f>,
) -> Option<Option<&'f str>> {
    use wz_codecs::wireexpr::WireexprViewVariant as V;
    let (id, suffix) = match body {
        V::WireexprLocal(arm) => (
            arm.id,
            arm.suffix.as_option().map(|suffix| suffix.inner().as_str()),
        ),
        V::WireexprNonlocal(arm) => (
            arm.id,
            arm.suffix.as_option().map(|suffix| suffix.inner().as_str()),
        ),
    };
    (id == 0).then_some(suffix)
}

/// Which space an arm names. Local to the resolver — the public surface says
/// it with the `M` bit already in the variant tag.
#[derive(Clone, Copy)]
enum Space {
    Peer,
    Own,
    /// The scope a `DeclKexpr` declares under, whose wire carries no `M` bit: both spaces read.
    Declared,
}

/// Absorb one keyexpr (un)declaration into a peer's `id -> literal` mapping
/// table — the SSOT shared by the unicast router faces (each
/// `RouterForwarder` per-face `keyexpr_table`) and the
/// multicast per-peer ingress plane
/// (`multicast_dispatch::absorb_declare_view_into`, §5.21 router-multicast-faces
/// I3a). A `DeclKexpr` resolves its own (possibly itself-aliased) keyexpr
/// against the table so far, then binds `id -> literal` (zenoh registers the
/// mapping under the declaring face's resource table); an `UndeclKexpr` drops
/// the binding. Any other declaration body is a no-op here. Before this moved
/// to `wz-session-core` (R311y196) a byte-identical copy lived in the
/// wz-runtime-tokio forwarder; the multicast ingress plane needs the
/// same absorb from the no_std session core, so the one definition lives here.
///
/// R2385 — the declared keyexpr's own scope goes through
/// [`resolve_declared_keyexpr`], not through [`resolve_wireexpr`], so this
/// absorb and `SubscriberRegistry::absorb_declare` share ONE rule for the one
/// message whose mapping bit is not on the wire. The behaviour HERE is
/// unchanged: a forwarder face holds only the peer's space — it absorbs the
/// peer's declarations and emits none of its own — so the pair collapses to the
/// single-space lookup this always did. The rule is shared anyway because two
/// copies of "which space does a D_KEXPR scope name" is two chances to answer
/// it differently, and the whole point of the question is that the wire does
/// not answer it.
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
pub fn absorb_keyexpr_into(table: &mut HashMap<u64, String>, declare: &DeclareOwned) {
    match &declare.body {
        DeclareOwnedVariant::CodecZenohDeclKexpr(d) => {
            // Bound to a `let` before the insert so the immutable spaces borrow
            // ends first, the same shape `absorb_declare` uses.
            let literal =
                resolve_declared_keyexpr(&d.keyexpr.body, MappingSpaces::peer_only(&*table));
            if let Some(literal) = literal {
                table.insert(crate::wire_id::declared_peer_key(d.id), literal);
            }
        }
        DeclareOwnedVariant::CodecZenohUndeclKexpr(u) => {
            table.remove(&crate::wire_id::declared_peer_key(u.id));
        }
        _ => {}
    }
}

/// A key declared whole is read off its wireexpr with no space asked.
#[cfg(all(
    test,
    feature = "codec-declare",
    feature = "storage-profile",
    wz_lent_records
))]
mod spelt_out_tests {
    use super::spelt_out;
    use wz_codecs::wireexpr::WireexprViewVariant;
    use wz_codecs::wireexpr_local::WireexprLocalView;
    use wz_codecs::wireexpr_nonlocal::WireexprNonlocalView;

    /// Under the id `0` a wireexpr is its suffix, or no key where it has none; under any other id
    /// it is for a space to resolve, whatever follows the id. Both arms read alike. Turned red by a
    /// reading that asks the suffix alone, or one arm alone (`spelt_out`).
    #[test]
    fn a_key_is_spelt_out_under_the_id_that_names_no_space() {
        let text = |key: &'static str| {
            sce_forge_runtime::codec::Text::try_from(key).expect("a key of the wire's bound")
        };
        for (id, suffix, whole) in [
            (0, Some("lab/a"), Some(Some("lab/a"))),
            (0, None, Some(None)),
            (7, None, None),
            (7, Some("/a"), None),
        ] {
            let suffix_len = suffix.map(|suffix: &str| suffix.len() as u64);
            let local = WireexprViewVariant::WireexprLocal(WireexprLocalView {
                id,
                suffix_len: suffix_len.into(),
                suffix: suffix.map(text).into(),
            });
            let nonlocal = WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView {
                id,
                suffix_len: suffix_len.into(),
                suffix: suffix.map(text).into(),
            });
            assert_eq!(spelt_out(&local), whole, "id {id}, the sender's");
            assert_eq!(spelt_out(&nonlocal), whole, "id {id}, ours");
        }
    }
}

/// The rule of the mapping bit as the forms that compose into a bounded buffer
/// read it, over the static policy's table: what a build with no allocator
/// resolves with, and the same tables in every build.
#[cfg(test)]
mod bounded_space_tests {
    use super::*;
    use crate::bounded::InlineKeys;
    use crate::codec_owned::owned_string;
    use crate::id_map::{key_text_as, IdMap};
    use wz_codecs::wireexpr_local::WireexprLocalOwned;
    use wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned;

    /// `M=1` — the id names the SENDER's space, which on an inbound message is
    /// the peer's.
    pub(super) fn sender_mapped(
        id: crate::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> WireexprOwnedVariant {
        WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
            id,
            suffix_len: suffix.map(|s| s.len() as u64).into(),
            suffix: suffix
                .map(owned_string)
                .transpose()
                .expect("suffix fits")
                .into(),
        })
    }

    /// `M=0` — the id names the RECEIVER's space, i.e. ours.
    pub(super) fn receiver_mapped(
        id: crate::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> WireexprOwnedVariant {
        WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
            id,
            suffix_len: suffix.map(|s| s.len() as u64).into(),
            suffix: suffix
                .map(owned_string)
                .transpose()
                .expect("suffix fits")
                .into(),
        })
    }

    /// A static table holding `literal` under id `7`, the id every test here
    /// asks about, so a read out of the wrong table finds the other literal.
    fn table_of(literal: &str) -> PeerAliases<Static> {
        let mut table: PeerAliases<Static> = Static::ids();
        let key = key_text_as::<Static>(&InlineKeys, literal).expect("the key fits a row");
        table
            .bind(
                crate::wire_id::peer_key(7),
                crate::id_map::AliasRow::new(key),
            )
            .expect("the table has room");
        table
    }

    #[test]
    fn each_mapping_bit_resolves_in_its_own_space() {
        let (peer, ours) = (table_of("peers/space/temp"), table_of("ours/space/temp"));
        let own = MappingSpaces::from(&ours).peer();
        let spaces = MappingSpaces::from(&peer).with_own_space(&own);
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolve_wireexpr_into(&sender_mapped(7, None), spaces, (&mut out).into()),
            Ok(Some("peers/space/temp"))
        );
        assert_eq!(
            resolve_wireexpr_into(&receiver_mapped(7, None), spaces, (&mut out).into()),
            Ok(Some("ours/space/temp")),
            "M=0 names OUR space; the peer's literal here is the wrong-space read"
        );
        assert_eq!(
            resolve_wireexpr_into(&sender_mapped(7, Some("/in")), spaces, (&mut out).into()),
            Ok(Some("peers/space/temp/in"))
        );
        assert_eq!(
            resolve_wireexpr_into(&receiver_mapped(7, Some("/in")), spaces, (&mut out).into()),
            Ok(Some("ours/space/temp/in"))
        );
    }

    /// The two texts of a key are those its parts are resolved to, read with none composed: a whole
    /// key's, an id's with what follows it, and none where an id names nothing. Turned red by a key
    /// that leaves out either part, or one read for an id nobody declared.
    #[cfg(any(
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-push"
    ))]
    #[test]
    fn the_texts_of_a_key_are_read_without_composing_it() {
        let peer = table_of("peers/space/temp");
        let spaces = MappingSpaces::from(&peer);
        let of = |id, suffix, senders| {
            ViewedParts {
                id,
                suffix,
                senders,
            }
            .named(&spaces)
        };
        for suffix in [None, Some("/in")] {
            let named = ("peers/space/temp", suffix.unwrap_or(""));
            assert_eq!(of(7, suffix, true), Some(named));
            assert_eq!(of(7, suffix, false), None, "no own space is held");
            assert_eq!(of(8, suffix, true), None, "an id nobody declared");
            assert_eq!(of(0, suffix, true), suffix.map(|suffix| ("", suffix)));
        }
    }

    /// An id of the build's table that neither space holds is read in the table where the pair
    /// reads it (a link whose peer announced the same table), named in the sender's space or in
    /// ours, with its suffix composed after it, and with no allocator: these spaces are the fixed
    /// policy's. A pair that does not read it, the pair of a link whose peer announced another
    /// table or none, reads the id as nothing. A declaration of the id in the space its `M` bit
    /// names is read before the table. Turned red by a resolver that reads the table for a link
    /// that did not agree it, before the declared space, or not at all.
    #[cfg(feature = "static-key-ids")]
    #[test]
    fn an_id_of_the_builds_table_is_read_there_when_no_space_holds_it() {
        let (id, key) = crate::static_key_ids::BUILT
            .iter()
            .next()
            .expect("the crate's tests are built with the fixture's keys");
        let (peer, ours): (PeerAliases<Static>, PeerAliases<Static>) =
            (Static::ids(), Static::ids());
        let own = MappingSpaces::from(&ours).peer();
        let unagreed = MappingSpaces::from(&peer).with_own_space(&own);
        let mut out = KeyexprBuf::new();
        for spaces in [unagreed, unagreed.with_key_table(false)] {
            assert_eq!(
                resolve_wireexpr_into(&sender_mapped(id, None), spaces, (&mut out).into()),
                Ok(None),
                "a link that did not agree the table"
            );
            assert_eq!(
                resolve_wireexpr_into(&receiver_mapped(id, None), spaces, (&mut out).into()),
                Ok(None),
                "a link that did not agree the table"
            );
        }
        let spaces = unagreed.with_key_table(true);
        assert_eq!(
            resolve_wireexpr_into(&sender_mapped(id, None), spaces, (&mut out).into()),
            Ok(Some(key))
        );
        assert_eq!(
            resolve_wireexpr_into(&receiver_mapped(id, None), spaces, (&mut out).into()),
            Ok(Some(key))
        );
        let composed = std::format!("{key}/in");
        assert_eq!(
            resolve_wireexpr_into(&sender_mapped(id, Some("/in")), spaces, (&mut out).into()),
            Ok(Some(composed.as_str()))
        );
        let mut declared: PeerAliases<Static> = Static::ids();
        let text = key_text_as::<Static>(&InlineKeys, "peers/own").expect("the key fits a row");
        declared
            .bind(
                crate::wire_id::peer_key(id),
                crate::id_map::AliasRow::new(text),
            )
            .expect("the table has room");
        let spaces = MappingSpaces::from(&declared).with_key_table(true);
        assert_eq!(
            resolve_wireexpr_into(&sender_mapped(id, None), spaces, (&mut out).into()),
            Ok(Some("peers/own")),
            "the peer's own declaration of the id goes before the table"
        );
    }

    /// The parts of a resolution read once, with whether the text was found at all, and whether it
    /// is a key of the session's key arena.
    #[cfg(any(
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-push"
    ))]
    fn resolved_parts<'k>(
        parts: ViewedParts<'k>,
        spaces: MappingSpaces<'k, Static>,
        out: &'k mut KeyexprBuf,
    ) -> Result<Option<(&'k str, bool)>, KeyexprPastBound> {
        resolve_viewed_parts_held_over(&parts, spaces, None::<&OwnSpace<'_, Static>>, out.into())
            .map(|found| found.map(|(text, held)| (text, held.is_some())))
    }

    /// A key resolved with no buffer lent is the one the lent buffer resolves, for each form that
    /// lies whole: the literal of id 0, an id the sender declared and one it never declared. A
    /// suffix joined to an id and our own space's id are refused, though the buffer resolves both.
    /// Turned red by a form counted among the whole ones that is composed
    /// (`ViewedParts::lies_whole`), or one resolved otherwise than by the shared rule.
    #[cfg(all(feature = "request-query", feature = "storage-profile"))]
    #[test]
    fn a_key_that_lies_whole_resolves_with_no_buffer() {
        let peer = table_of("peers/space/temp");
        let spaces = MappingSpaces::<Static, Static>::from(&peer);
        let parts = |id, suffix, senders| ViewedParts {
            id,
            suffix,
            senders,
        };
        for (whole, key) in [
            (parts(0, Some("demo/literal"), true), Some("demo/literal")),
            (parts(0, Some("demo/literal"), false), Some("demo/literal")),
            (parts(0, None, true), None),
            (parts(7, None, true), Some("peers/space/temp")),
            (parts(77, None, true), None),
        ] {
            assert!(whole.lies_whole(), "{whole:?}");
            assert_eq!(whole.resolve_whole(&spaces), Ok(key), "{whole:?}");
            let mut out = KeyexprBuf::new();
            assert_eq!(
                whole.resolve(spaces, (&mut out).into()),
                Ok(key),
                "{whole:?}: the buffer's"
            );
        }
        for (composed, key) in [
            (parts(7, Some("/in"), true), Some("peers/space/temp/in")),
            (parts(7, None, false), None),
        ] {
            assert!(!composed.lies_whole(), "{composed:?}");
            assert_eq!(composed.resolve_whole(&spaces), Err(KeyexprPastBound));
            let mut out = KeyexprBuf::new();
            assert_eq!(
                composed.resolve(spaces, (&mut out).into()),
                Ok(key),
                "{composed:?}"
            );
        }
    }

    /// An id the sender declared, named with no suffix, is its row's own text, found in the
    /// sender's table and composed nowhere; with a suffix it is composed, an `M=0` id with no own
    /// space is refused, an id never declared is nothing, and id 0 is the suffix as it came. The
    /// parts name the sender's declaration only for the first form. Turned red by a resolution
    /// that composes a declared id into the room, or reads the receiver's space for `M=1`.
    #[cfg(any(
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-push"
    ))]
    #[test]
    fn a_declared_id_with_no_suffix_is_its_rows_text_with_nothing_composed() {
        let peer = table_of("peers/space/temp");
        let spaces = MappingSpaces::from(&peer);
        let declared = ViewedParts {
            id: 7,
            suffix: None,
            senders: true,
        };
        let row = KeyBacking::as_str(peer.find(crate::wire_id::peer_key(7)).expect("bound").key());
        let mut out = KeyexprBuf::new();
        let found = resolved_parts(declared, spaces, &mut out);
        assert_eq!(found, Ok(Some(("peers/space/temp", false))));
        let Ok(Some((text, _))) = found else {
            unreachable!("asserted above");
        };
        assert!(core::ptr::eq(text, row), "lent from the row, not composed");
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolved_parts(
                ViewedParts {
                    suffix: Some("/in"),
                    ..declared
                },
                spaces,
                &mut out
            ),
            Ok(Some(("peers/space/temp/in", false)))
        );
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolved_parts(
                ViewedParts {
                    senders: false,
                    ..declared
                },
                spaces,
                &mut out
            ),
            Ok(None),
            "M=0 with no own space"
        );
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolved_parts(ViewedParts { id: 9, ..declared }, spaces, &mut out),
            Ok(None),
            "an id the sender never declared"
        );
        let literal = ViewedParts {
            id: 0,
            suffix: Some("home/temp"),
            senders: true,
        };
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolved_parts(literal, spaces, &mut out),
            Ok(Some(("home/temp", false)))
        );
        // The literal is read in the caller: in our own space too, and none for no suffix.
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolved_parts(
                ViewedParts {
                    senders: false,
                    ..literal
                },
                spaces,
                &mut out
            ),
            Ok(Some(("home/temp", false)))
        );
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolved_parts(
                ViewedParts {
                    suffix: None,
                    ..literal
                },
                spaces,
                &mut out
            ),
            Ok(None),
            "id 0 with no suffix names no key"
        );
        assert_eq!(
            declared.declared_by(3),
            Some(crate::wire_id::sender_peer_key(3, 7))
        );
        assert_eq!(
            ViewedParts {
                suffix: Some("/in"),
                ..declared
            }
            .declared_by(3),
            None
        );
        assert_eq!(
            ViewedParts {
                senders: false,
                ..declared
            }
            .declared_by(3),
            None
        );
        assert_eq!(literal.declared_by(3), None);
    }

    #[test]
    fn without_an_own_space_m0_refuses_and_a_literal_reads_no_space() {
        let peer = table_of("peers/space/temp");
        let spaces = MappingSpaces::from(&peer);
        assert!(!spaces.has_own());
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolve_wireexpr_into(&receiver_mapped(7, None), spaces, (&mut out).into()),
            Ok(None),
            "id 7 IS in the peer's table; reading it for M=0 is the defect"
        );
        assert_eq!(
            resolve_wireexpr_into(&sender_mapped(7, None), spaces, (&mut out).into()),
            Ok(Some("peers/space/temp"))
        );
        assert_eq!(
            resolve_wireexpr_into(&sender_mapped(9, None), spaces, (&mut out).into()),
            Ok(None),
            "an id the peer never declared"
        );
        for literal in [
            sender_mapped(0, Some("home/temp")),
            receiver_mapped(0, Some("home/temp")),
        ] {
            assert_eq!(
                resolve_wireexpr_into(&literal, spaces, (&mut out).into()),
                Ok(Some("home/temp"))
            );
        }
    }

    /// The declared scope, whose space the wire does not name: it binds where
    /// one space knows it or both agree, and nothing where they disagree.
    #[test]
    fn a_declared_scope_binds_only_where_the_spaces_cannot_disagree() {
        let (peer, ours) = (table_of("peers/space/temp"), table_of("ours/space/temp"));
        let agreeing = table_of("peers/space/temp");
        let empty: PeerAliases<Static> = Static::ids();
        let (own, same) = (
            MappingSpaces::from(&ours).peer(),
            MappingSpaces::from(&agreeing).peer(),
        );
        let mut out = KeyexprBuf::new();

        let only_ours = MappingSpaces::from(&empty).with_own_space(&own);
        assert_eq!(
            resolve_declared_keyexpr_into(
                &sender_mapped(7, Some("/inner")),
                only_ours,
                (&mut out).into()
            ),
            Ok(Some("ours/space/temp/inner"))
        );
        let only_theirs = MappingSpaces::from(&peer);
        assert_eq!(
            resolve_declared_keyexpr_into(
                &receiver_mapped(7, None),
                only_theirs,
                (&mut out).into()
            ),
            Ok(Some("peers/space/temp"))
        );
        let disagreeing = MappingSpaces::from(&peer).with_own_space(&own);
        assert_eq!(
            resolve_declared_keyexpr_into(&sender_mapped(7, None), disagreeing, (&mut out).into()),
            Ok(None)
        );
        let both_agree = MappingSpaces::from(&peer).with_own_space(&same);
        assert_eq!(
            resolve_declared_keyexpr_into(
                &sender_mapped(7, Some("/x")),
                both_agree,
                (&mut out).into()
            ),
            Ok(Some("peers/space/temp/x"))
        );
    }

    /// The declared scope is the third arm of the one rule: an id only the peer holds reads as an
    /// `M=1` reference to it reads, one only we hold as an `M=0` reference reads, with a suffix
    /// composed after either, and an id neither holds binds nothing. Turned red by a declared arm
    /// that skips our space, or that reads the peer's where only ours holds the id.
    #[test]
    fn a_declared_scope_one_space_holds_reads_as_that_spaces_reference() {
        let (peer, ours) = (table_of("peers/space/temp"), table_of("ours/space/temp"));
        let empty: PeerAliases<Static> = Static::ids();
        let own = MappingSpaces::from(&ours).peer();
        let only_theirs = MappingSpaces::from(&peer);
        let only_ours = MappingSpaces::from(&empty).with_own_space(&own);
        let neither = MappingSpaces::from(&empty);
        for (suffix, theirs, ours_text) in [
            (None, "peers/space/temp", "ours/space/temp"),
            (Some("/in"), "peers/space/temp/in", "ours/space/temp/in"),
        ] {
            let mut out = KeyexprBuf::new();
            assert_eq!(
                resolve_wireexpr_into(&sender_mapped(7, suffix), only_theirs, (&mut out).into()),
                Ok(Some(theirs))
            );
            let mut out = KeyexprBuf::new();
            assert_eq!(
                resolve_declared_keyexpr_into(
                    &receiver_mapped(7, suffix),
                    only_theirs,
                    (&mut out).into()
                ),
                Ok(Some(theirs)),
                "the declared scope reads the peer's space whatever arm the decoder pinned"
            );
            let mut out = KeyexprBuf::new();
            assert_eq!(
                resolve_wireexpr_into(&receiver_mapped(7, suffix), only_ours, (&mut out).into()),
                Ok(Some(ours_text))
            );
            let mut out = KeyexprBuf::new();
            assert_eq!(
                resolve_declared_keyexpr_into(
                    &sender_mapped(7, suffix),
                    only_ours,
                    (&mut out).into()
                ),
                Ok(Some(ours_text)),
                "and ours, whatever arm the decoder pinned"
            );
            let mut out = KeyexprBuf::new();
            assert_eq!(
                resolve_declared_keyexpr_into(
                    &sender_mapped(7, suffix),
                    neither,
                    (&mut out).into()
                ),
                Ok(None),
                "an id neither space holds"
            );
        }
    }

    /// A key held apart is written whole into the buffer whatever space it was read from, with
    /// what the buffer held before let go: a peer's alias with and without a suffix and our own
    /// space's; the frame's literal is the frame's, and an id no space holds is nothing. Red on a
    /// resolver that lends a peer's literal where its table keeps it to a caller that holds the key
    /// in its buffer (`resolve_rows`'s `KeyHome::Lent` test).
    #[cfg(any(
        feature = "codec-request",
        feature = "codec-response",
        feature = "codec-push"
    ))]
    #[test]
    fn a_key_held_apart_is_written_whole_into_the_buffer() {
        let (peer, ours) = (table_of("peers/space/temp"), table_of("ours/space/temp"));
        let own = MappingSpaces::from(&ours).peer();
        let spaces = MappingSpaces::from(&peer);
        let row = KeyBacking::as_str(peer.find(crate::wire_id::peer_key(7)).expect("bound").key());
        let parts = ViewedParts {
            id: 7,
            suffix: None,
            senders: true,
        };
        let own_space = Some(OwnSpace::<Static>::of_handle(&own));
        for (asked, own, key) in [
            (parts, None, "peers/space/temp"),
            (
                ViewedParts {
                    suffix: Some("/in"),
                    ..parts
                },
                None,
                "peers/space/temp/in",
            ),
            (
                ViewedParts {
                    senders: false,
                    ..parts
                },
                own_space,
                "ours/space/temp",
            ),
        ] {
            let mut out = KeyexprBuf::new();
            out.push_str("stale/key").expect("fits");
            assert_eq!(
                resolve_viewed_parts_copied(&asked, spaces, own.as_ref(), (&mut out).into()),
                Ok(Some(KeyAt::Out))
            );
            assert_eq!(out.as_str(), key);
            assert!(!core::ptr::eq(out.as_str(), row), "copied, not lent");
        }
        let mut out = KeyexprBuf::new();
        let literal = ViewedParts {
            id: 0,
            suffix: Some("home/temp"),
            senders: true,
        };
        assert_eq!(
            resolve_viewed_parts_copied(&literal, spaces, own_space.as_ref(), (&mut out).into()),
            Ok(Some(KeyAt::Frame("home/temp")))
        );
        for nothing in [
            ViewedParts { id: 9, ..parts },
            ViewedParts {
                senders: false,
                ..parts
            },
        ] {
            assert_eq!(
                resolve_viewed_parts_copied(
                    &nothing,
                    spaces,
                    None::<&OwnSpace<'_, Static>>,
                    (&mut out).into()
                ),
                Ok(None)
            );
        }
    }

    /// In a build whose session's storage is fixed at its open, a keyexpr is composed in a fixed
    /// buffer: the bound lies in the buffer itself, so composing takes nothing of the heap, and a
    /// key past it is refused. Turned red by a composing buffer of the growable policy in such a
    /// build, which holds a pointer to the heap and composes the long key.
    #[cfg(feature = "session-fixed-storage")]
    #[test]
    fn a_fixed_storage_build_composes_a_key_in_a_fixed_buffer() {
        assert!(core::mem::size_of::<KeyexprBuf>() >= caps::MAX_KEYEXPR_BYTES);
        let (peer, ours) = (table_of("peers/space/temp"), table_of("ours/space/temp"));
        let own = MappingSpaces::from(&ours).peer();
        let spaces = MappingSpaces::from(&peer).with_own_space(&own);
        let long = [b'a'; caps::MAX_KEYEXPR_BYTES];
        let long = core::str::from_utf8(&long).expect("ascii");
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolve_plain_parts(true, 7, Some(long), spaces, (&mut out).into()),
            Err(KeyexprPastBound)
        );
        let mut out = KeyexprBuf::new();
        assert_eq!(
            resolve_plain_parts(true, 7, Some("/in"), spaces, (&mut out).into()),
            Ok(Some("peers/space/temp/in"))
        );
    }

    /// A key longer than a fixed buffer is refused, not cut, on every arm and whether the caller
    /// lends the key or holds it: a peer's alias and our own space's, each with a suffix that does
    /// not fit after it. Red on a resolver that drops a failed write of the suffix.
    #[test]
    fn a_key_past_the_buffer_is_refused_on_every_arm() {
        let (peer, ours) = (table_of("peers/space/temp"), table_of("ours/space/temp"));
        let own = MappingSpaces::from(&ours).peer();
        let spaces = MappingSpaces::from(&peer).with_own_space(&own);
        let long = [b'a'; caps::MAX_KEYEXPR_BYTES];
        let long = core::str::from_utf8(&long).expect("ascii");
        for sender_mapping in [true, false] {
            let mut out = BoundedString::<{ caps::MAX_KEYEXPR_BYTES }, Static>::new_static();
            assert_eq!(
                resolve_plain_parts(sender_mapping, 7, Some(long), spaces, (&mut out).into()),
                Err(KeyexprPastBound)
            );
            let mut out = KeyexprBuf::new();
            assert_eq!(
                resolve_plain_parts(sender_mapping, 7, Some("/in"), spaces, (&mut out).into()),
                Ok(Some(if sender_mapping {
                    "peers/space/temp/in"
                } else {
                    "ours/space/temp/in"
                }))
            );
        }
        #[cfg(any(
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-push"
        ))]
        {
            let mut out = BoundedString::<{ caps::MAX_KEYEXPR_BYTES }, Static>::new_static();
            let parts = ViewedParts {
                id: 7,
                suffix: Some(long),
                senders: true,
            };
            assert_eq!(
                resolve_viewed_parts_copied(
                    &parts,
                    spaces,
                    None::<&OwnSpace<'_, Static>>,
                    (&mut out).into()
                ),
                Err(KeyexprPastBound)
            );
        }
    }
}

/// The heap profile's forms, which answer a `String` out of `HashMap` tables.
#[cfg(all(test, feature = "alloc"))]
mod mapping_bit_tests {
    use super::bounded_space_tests::{receiver_mapped, sender_mapped};
    use super::*;

    /// The peer's space, with ONE entry. Every test below asks about id `7`,
    /// which this table HAS — so a wrong-space read cannot fail by accident.
    fn peer_space() -> HashMap<u64, String> {
        let mut t = HashMap::new();
        t.insert(7, "peers/space/temp".to_string());
        t
    }

    /// THE DISCRIMINATOR. Id `7` is present in the peer's table, so the only
    /// thing that can distinguish the two arms is the mapping bit itself.
    ///
    /// Before R311y604 both arms read the peer table and this returned
    /// `Some("peers/space/temp")` for the `M=0` reference — a confident answer
    /// out of the wrong id space. A zenoh peer reaches this arm as soon as wz
    /// declares a keyexpr, because `get_best_key` prefers the id WE declared
    /// and stamps it `Mapping::Receiver` (`dispatcher/resource.rs:625`).
    #[test]
    fn an_alias_in_our_own_space_is_not_read_out_of_the_peers() {
        let peer = peer_space();
        assert_eq!(
            resolve_wireexpr(&sender_mapped(7, None), &peer).as_deref(),
            Some("peers/space/temp"),
            "M=1 names the peer's space and must still resolve there",
        );
        assert_eq!(
            resolve_wireexpr(&receiver_mapped(7, None), &peer),
            None,
            "M=0 names OUR space; resolving it out of the peer's table is the \
             wrong-space read this round removed",
        );
    }

    /// The suffix composes on the arm that does resolve, and the wrong-space
    /// refusal is not rescued by carrying one.
    #[test]
    fn the_suffix_composes_only_on_the_arm_that_owns_the_id() {
        let peer = peer_space();
        assert_eq!(
            resolve_wireexpr(&sender_mapped(7, Some("/in")), &peer).as_deref(),
            Some("peers/space/temp/in"),
        );
        assert_eq!(
            resolve_wireexpr(&receiver_mapped(7, Some("/in")), &peer),
            None
        );
    }

    /// `id == 0` names no mapping at all, so BOTH arms carry a literal keyexpr
    /// verbatim. This is the regression guard on the change: the overwhelming
    /// majority of wire keyexprs are `id == 0`, and had the refusal been keyed
    /// on the arm rather than on `id != 0` it would have silenced them.
    #[test]
    fn a_literal_keyexpr_is_carried_by_either_mapping() {
        let peer = peer_space();
        assert_eq!(
            resolve_wireexpr(&sender_mapped(0, Some("home/temp")), &peer).as_deref(),
            Some("home/temp"),
        );
        assert_eq!(
            resolve_wireexpr(&receiver_mapped(0, Some("home/temp")), &peer).as_deref(),
            Some("home/temp"),
            "an M=0 LITERAL consults no table and must keep working",
        );
    }

    /// An id the peer never declared still resolves to `None` on the arm that
    /// does own the space — the pre-existing "incomplete declaration" path is
    /// unchanged, so a caller cannot tell the two refusals apart by shape.
    #[test]
    fn an_undeclared_id_still_refuses_on_the_owning_arm() {
        let peer = peer_space();
        assert_eq!(resolve_wireexpr(&sender_mapped(9, None), &peer), None);
    }

    /// OUR space, holding the SAME id `7` as [`peer_space`] under a DIFFERENT
    /// literal. Every two-space test below asks about `7`, so a read out of the
    /// wrong table cannot fail by accident — it fails by returning the other
    /// string, which is exactly the confident-wrong-answer this design refuses.
    fn own_space() -> HashMap<crate::wire_id::ExprId, String> {
        let mut t = HashMap::new();
        t.insert(7, "ours/space/temp".to_string());
        t
    }

    /// R311y739 THE DISCRIMINATOR. With both spaces supplied, each mapping bit
    /// reaches its OWN table — and the id is present in both, so a swapped
    /// lookup returns the sibling's literal rather than `None`.
    #[test]
    fn each_mapping_bit_resolves_in_its_own_space() {
        let (peer, own) = (peer_space(), own_space());
        let spaces = MappingSpaces::with_own(&peer, &own);
        assert_eq!(
            resolve_wireexpr_in(&sender_mapped(7, None), spaces).as_deref(),
            Some("peers/space/temp"),
            "M=1 names the peer's space",
        );
        assert_eq!(
            resolve_wireexpr_in(&receiver_mapped(7, None), spaces).as_deref(),
            Some("ours/space/temp"),
            "M=0 names OUR space -- reading the peer's would return \
             `peers/space/temp`, which is the wrong-space read",
        );
    }

    /// A message this node sends reads the spaces the other way round: `M=1` names
    /// the ids we declared, `M=0` the ones the peer did.
    #[test]
    fn a_sent_message_reads_its_mapping_bits_from_the_senders_side() {
        let mut ours =
            crate::declared_keyexprs::DeclaredKeyexprs::<crate::bounded::Heap>::default();
        assert!(ours.record(7, "ours/space/temp").is_ok());
        let mut theirs: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        theirs.insert(7, "theirs/space/temp".to_string());
        let spaces = MappingSpaces::as_sent(&ours, &theirs);
        assert_eq!(
            resolve_wireexpr_in(&sender_mapped(7, None), spaces).as_deref(),
            Some("ours/space/temp")
        );
        assert_eq!(
            resolve_wireexpr_in(&receiver_mapped(7, None), spaces).as_deref(),
            Some("theirs/space/temp")
        );
    }

    /// The suffix composes on BOTH arms once both spaces are known. Before
    /// R311y739 only the `M=1` arm could compose at all.
    #[test]
    fn the_suffix_composes_on_both_arms_when_both_spaces_are_known() {
        let (peer, own) = (peer_space(), own_space());
        let spaces = MappingSpaces::with_own(&peer, &own);
        assert_eq!(
            resolve_wireexpr_in(&sender_mapped(7, Some("/in")), spaces).as_deref(),
            Some("peers/space/temp/in"),
        );
        assert_eq!(
            resolve_wireexpr_in(&receiver_mapped(7, Some("/in")), spaces).as_deref(),
            Some("ours/space/temp/in"),
        );
    }

    /// [`MappingSpaces::peer`] hands back the SAME table it was built over, on
    /// both constructors. Pinned because it is the pair's only accessor with no
    /// production caller yet, and an untested zero-caller accessor is exactly the
    /// shape that gets to be quietly wrong: it could return the own space, or a
    /// copy, and nothing else in the crate would notice.
    #[test]
    fn the_peer_half_is_the_table_it_was_built_over() {
        let (peer, own) = (peer_space(), own_space());
        // `peer()` lends the plain map on the growable backing and a view on the
        // fixed one; both answer a keyexpr text, read the same way here.
        fn text<S: AsRef<str>>(s: S) -> String {
            s.as_ref().to_string()
        }
        assert_eq!(
            MappingSpaces::peer_only(&peer).peer().get(&7).map(text),
            Some("peers/space/temp".to_string()),
        );
        assert_eq!(
            MappingSpaces::with_own(&peer, &own)
                .peer()
                .get(&7)
                .map(text),
            Some("peers/space/temp".to_string()),
            "installing an own space must not change which table `peer()` names",
        );
    }

    /// Two senders' declarations of one id in one table are two keys: a pair reading one sender's
    /// ids finds that sender's literal and no other's.
    #[test]
    fn each_sender_reads_its_own_declaration_of_an_id() {
        use crate::wire_id::sender_peer_key;
        let mut table = HashMap::new();
        table.insert(sender_peer_key(0, 7), "link/peer".to_string());
        table.insert(sender_peer_key(5, 7), "member/five".to_string());
        table.insert(sender_peer_key(6, 7), "member/six".to_string());
        let spaces = MappingSpaces::peer_only(&table);
        let read = |spaces| resolve_wireexpr_in(&sender_mapped(7, None), spaces);
        assert_eq!(
            read(spaces).as_deref(),
            Some("link/peer"),
            "a pair as it is built reads sender 0, the one peer of a link"
        );
        assert_eq!(read(spaces.from_sender(5)).as_deref(), Some("member/five"));
        assert_eq!(read(spaces.from_sender(6)).as_deref(), Some("member/six"));
        assert_eq!(
            read(spaces.from_sender(9)),
            None,
            "a sender that declared nothing reads no other sender's id"
        );
    }

    /// What a member of a group declares by its key alone is the member's at whichever of its addresses,
    /// and a `0` a build holds as any other id is the address's, as its other ids are, so what is looked for
    /// under it as a word comes is where it is held.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_zero_is_of_the_address_only_where_it_is_an_id() {
        use crate::declare::remote::{said_by_key, DeclKind};
        use crate::wire_id::{at_address, sender_entity_id};
        let table: HashMap<u64, String> = HashMap::new();
        let sender = at_address(5, 2, false);
        let spaces = MappingSpaces::peer_only(&table).from_sender(sender);
        for kind in [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token] {
            let of = if said_by_key(kind, 0) { 5 } else { sender };
            assert_eq!(spaces.sourced(kind, 0), sender_entity_id(of, 0), "{kind:?}");
            assert_eq!(spaces.sourced(kind, 7), 7, "{kind:?}");
        }
        assert_ne!(
            sender_entity_id(5, 0),
            sender_entity_id(sender, 0),
            "CONTROL: the two differ"
        );
    }

    /// ANTI-VACUITY. The peer-only form must keep REFUSING `M=0` — otherwise
    /// the test above proves nothing about the space, only that some table was
    /// consulted. This pairs the two directions: with an own space the alias
    /// resolves, without one it does not, and the same `resolve_wireexpr_in`
    /// answers both.
    #[test]
    fn without_an_own_space_the_same_resolver_still_refuses_m0() {
        let peer = peer_space();
        let spaces = MappingSpaces::peer_only(&peer);
        assert!(!spaces.has_own());
        assert_eq!(resolve_wireexpr_in(&receiver_mapped(7, None), spaces), None);
        assert_eq!(
            resolve_wireexpr_in(&sender_mapped(7, None), spaces).as_deref(),
            Some("peers/space/temp"),
            "the M=1 arm is unaffected by the absence of the other space",
        );
    }

    /// An id WE never declared refuses on the `M=0` arm even with an own space
    /// installed — "no such mapping" and "no such space" both answer `None`,
    /// and neither falls back to the peer's table.
    #[test]
    fn an_id_we_never_declared_refuses_without_falling_back_to_the_peer() {
        let (peer, mut own) = (peer_space(), own_space());
        own.remove(&7);
        let spaces = MappingSpaces::with_own(&peer, &own);
        assert_eq!(
            resolve_wireexpr_in(&receiver_mapped(7, None), spaces),
            None,
            "id 7 IS in the peer's table; falling back to it is the defect",
        );
    }

    /// A literal (`id == 0`) still consults no table on either arm, with or
    /// without an own space. The overwhelming majority of wire keyexprs take
    /// this path, so it is the regression guard on the whole change.
    #[test]
    fn a_literal_keyexpr_consults_no_space_at_all() {
        let (peer, own) = (peer_space(), own_space());
        for spaces in [
            MappingSpaces::peer_only(&peer),
            MappingSpaces::with_own(&peer, &own),
        ] {
            assert_eq!(
                resolve_wireexpr_in(&sender_mapped(0, Some("home/temp")), spaces).as_deref(),
                Some("home/temp"),
            );
            assert_eq!(
                resolve_wireexpr_in(&receiver_mapped(0, Some("home/temp")), spaces).as_deref(),
                Some("home/temp"),
            );
        }
    }

    // ── R2385 — the DECLARED keyexpr, whose scope names a space the wire does
    // not say (`resolve_declared_keyexpr`).

    /// THE DISCRIMINATOR for the whole change: a scope only OUR space knows.
    ///
    /// This is the shape a zenoh peer would send — `register_expr` resolves a
    /// D_KEXPR scope through `Mapping::DEFAULT`, which is `Receiver`, i.e. the
    /// ids the RECEIVER declared. wz's decoder pins the `WireexprLocal` arm on
    /// this message because the header has no bit 6 to read, so
    /// [`resolve_wireexpr_in`] sends the lookup to the PEER's table and answers
    /// `None`. Asserted here as the BEFORE state, in the same test, so the new
    /// rule cannot be mistaken for a table that merely happened to be populated.
    #[test]
    fn a_declared_scope_only_our_space_knows_resolves_there() {
        let mut peer = peer_space();
        peer.remove(&7);
        let own = own_space();
        let spaces = MappingSpaces::with_own(&peer, &own);

        assert_eq!(
            resolve_wireexpr_in(&sender_mapped(7, Some("/inner")), spaces),
            None,
            "the arm-driven resolver reads the peer's table, which has no 7",
        );
        assert_eq!(
            resolve_declared_keyexpr(&sender_mapped(7, Some("/inner")), spaces).as_deref(),
            Some("ours/space/temp/inner"),
            "a D_KEXPR scope is not the arm's to name; our space knows 7",
        );
    }

    /// The pico-shaped scope — one only the PEER's space knows — keeps
    /// resolving exactly as before. ANTI-VACUITY for the test above: if the new
    /// rule had simply swapped which table it reads, this would break.
    #[test]
    fn a_declared_scope_only_the_peers_space_knows_still_resolves_there() {
        let peer = peer_space();
        let mut own = own_space();
        own.remove(&7);
        let spaces = MappingSpaces::with_own(&peer, &own);
        assert_eq!(
            resolve_declared_keyexpr(&sender_mapped(7, Some("/inner")), spaces).as_deref(),
            Some("peers/space/temp/inner"),
        );
        assert_eq!(
            resolve_declared_keyexpr(&receiver_mapped(7, None), spaces).as_deref(),
            Some("peers/space/temp"),
            "the ARM must not change the answer on this message",
        );
    }

    /// Two spaces claiming the same id under DIFFERENT literals bind nothing.
    ///
    /// zenoh would take ours and pico the peer's; the wire carries no bit to
    /// settle it. Today's code answers `peers/space/temp` here with total
    /// confidence, and a wrong base mis-routes every later reference to the id
    /// this declaration mints — so the refusal is the change's second half, not
    /// a side effect of the first.
    #[test]
    fn a_declared_scope_both_spaces_claim_differently_binds_nothing() {
        let (peer, own) = (peer_space(), own_space());
        assert_ne!(peer.get(&7), own.get(&7), "the premise: they disagree");
        let spaces = MappingSpaces::with_own(&peer, &own);
        assert_eq!(
            resolve_declared_keyexpr(&sender_mapped(7, None), spaces),
            None,
        );
    }

    /// Two spaces AGREEING is not the ambiguous case — the refusal is about the
    /// answer differing, not about both tables being populated.
    #[test]
    fn a_declared_scope_both_spaces_agree_on_resolves() {
        let peer = peer_space();
        let mut own = own_space();
        own.insert(7, "peers/space/temp".to_string());
        let spaces = MappingSpaces::with_own(&peer, &own);
        assert_eq!(
            resolve_declared_keyexpr(&sender_mapped(7, Some("/x")), spaces).as_deref(),
            Some("peers/space/temp/x"),
        );
    }

    /// With only the peer's space the new rule IS the old one: nothing can
    /// disagree, so a forwarder face — which absorbs the peer's declarations
    /// and emits none of its own — is unchanged by this round.
    #[test]
    fn with_only_the_peers_space_the_declared_rule_is_the_one_space_lookup() {
        let peer = peer_space();
        let spaces = MappingSpaces::peer_only(&peer);
        for arm in [sender_mapped(7, None), receiver_mapped(7, None)] {
            assert_eq!(
                resolve_declared_keyexpr(&arm, spaces).as_deref(),
                Some("peers/space/temp"),
            );
        }
        assert_eq!(
            resolve_declared_keyexpr(&sender_mapped(9, None), spaces),
            None
        );
        assert_eq!(
            resolve_declared_keyexpr(&sender_mapped(0, Some("home/temp")), spaces).as_deref(),
            Some("home/temp"),
            "a literal scope still consults no table",
        );
    }
}
