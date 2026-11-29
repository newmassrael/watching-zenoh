// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `LocalTokenRegistry` — DECLARER-side registry of wz's own held
//! `LivelinessToken`s, and the R283 inbound-Interest responder.
//!
//! The sibling liveliness registries
//! ([`crate::declare::liveliness::LivelinessRegistry`] /
//! [`crate::declare::liveliness_subscriber::LivelinessSubscriberRegistry`])
//! track the PEER's declared tokens. This registry is their mirror on
//! the declarer side: it tracks the tokens wz itself has declared
//! (`token_id -> resolved literal keyexpr`), so that when a peer sends a
//! non-final liveliness Interest ("tell me your current tokens") wz can
//! reply with each matching token.
//!
//! R283 — before this registry the declarer emitted `Declare(DeclToken)`
//! proactively at declare time only, and silently dropped inbound
//! non-final Interests (see the pre-R283 arm in
//! [`crate::declare::liveliness_subscriber`]). That made wz a fragile
//! declarer: a foreign subscriber that connects + sends its CURRENT
//! Interest AFTER the proactive declare never learns the token. zenoh
//! resolves a CURRENT liveliness Interest by replying with an
//! `interest_id`-tagged `Declare(DeclToken)` per matching token,
//! terminated by an `interest_id`-tagged `Declare(DeclFinal)`
//! (zenoh-pico `_z_liveliness_process_token_declare` /
//! `_z_liveliness_process_declare_final`,
//! `vendor/zenoh-pico/src/session/liveliness.c:218-256`).
//!
//! ## R311hn (Track 2, Decision 2 no-heap emit) — no-heap rewrite
//!
//! This registry was the last one still gated `all(liveliness-token,
//! alloc)`: its storage was an unbounded `HashMap<u64, String>` and its
//! responder staged owned `DeclareOwned` records (heap `String`
//! keyexpr). That correctly placed it on the alloc half — outbound wire
//! *construction* is alloc-gated everywhere (Decision 2). R311hn opens a
//! no-heap *emit* route so the registry composes on the MCU no-alloc
//! profile, following the 3-layer split of every other registry:
//!
//! 1. **Storage (no-heap)** — the token table is a
//!    [`crate::bounded::BoundedVec`] of `(token_id, keyexpr)` rows, each
//!    keyexpr a [`crate::bounded::BoundedString`]; scanned linearly
//!    (`caps::MAX_LOCAL_TOKENS` is small). Mirror of
//!    [`crate::declare::liveliness_subscriber`]'s slot table.
//! 2. **Borrowed no-heap response** — [`TokenAnswers::stage`] stages
//!    [`DeclResponseItem`] records (a `Token` per match, id-only — the
//!    keyexpr stays with the holder of the tokens and is resolved at drain
//!    via [`HeldTokens::keyexpr_for`] — then one `Final`) into the peer's
//!    bounded staging. No codec, no heap; the caller supplies the
//!    already-resolved Interest pattern.
//! 3. **Owned inbound parse (alloc)** — `TokenAnswers::answer` /
//!    `TokenAnswers::answer_messages` consume an owned `InterestOwned` +
//!    resolve its keyexpr through the peer table (`alloc`), then funnel
//!    through the no-heap borrowed SSOT.
//!
//! The staging and its bound are the peer's ([`TokenAnswers`], held in
//! [`crate::peer_tables::PeerTables`]), apart from the tokens: the answers are
//! staged from whichever holder keeps the session's tokens ([`HeldTokens`]).
//!
//! The owned-`DeclareOwned` builders moved to the AP sink
//! (`wz-runtime-tokio::session_glue`), which implements the borrowed
//! [`crate::response_sink::ResponseSink`] emit seam
//! (`send_declare_token_reply` / `send_declare_final_reply`): the registry says
//! WHICH tokens to declare; the sink owns HOW to encode them (a `VecSink`
//! on AP, a `SliceSink` over a stack buffer on MCU — both via SCE's
//! `encode<S: SceSink>`).
//!
//! ## Two-phase contract (mirror of the queryable registry)
//!
//! The inbound Interest is processed during the fan phase (no actions
//! handle available), staging [`DeclResponseItem`] records; the
//! observer's drain phase ([`crate::observer::ApplicationLayerObserver::flush_pending`])
//! emits them through the sink. Wire ordering is preserved — every
//! `DeclToken` precedes the terminating `DeclFinal`.

use crate::bounded::{
    Arena, BoundedVec, CapacityFull, KeyMaker, KeyUnkept, LendRefused, Lent, Profile, Storage,
};
use crate::caps;
use crate::key_arena::{KeySpace, LentKeys};
use crate::keyexpr_match::keyexpr_intersects;
use crate::link_restriction::{FaceLink, RowLinks};
use crate::registry_error::RegisterError;

// R311ho — borrowed codec types for the single-source reply builders
// ([`build_token_reply`] / [`build_final_reply`]). These are the no-heap
// (`encode<S: SceSink>`) borrowed projections; `liveliness-token` (this
// module's gate) implies `codec-declare`, so they are always available
// here without `alloc`.
use wz_codecs::lent::{
    DeclFinal, DeclToken, Declare, DeclareVariant, Wireexpr, WireexprLocal, WireexprVariant,
};
use wz_codecs::wire_const;

#[cfg(feature = "alloc")]
use alloc::string::String;
// R311y739 -- the wire-dispatch params take `impl Into<MappingSpaces>` now,
// so this file's own code no longer names `HashMap`; the suites below import
// it themselves to stand in for the peer's id space.

#[cfg(feature = "alloc")]
use crate::transport_profile::owned::InterestOwned;

#[cfg(feature = "alloc")]
use crate::driver_loop::DriverLoopOutcome;
#[cfg(feature = "storage-profile")]
use crate::driver_loop::IterationEvent;
#[cfg(feature = "alloc")]
use crate::network_message::NetworkMessage;
#[cfg(feature = "alloc")]
use crate::wireexpr_resolve::resolve_wireexpr_in;
#[cfg(feature = "storage-profile")]
use crate::wireexpr_resolve::MappingSpaces;

/// One staged declarer-side interest-response record. The no-heap
/// replacement for the prior owned `DeclareOwned` staging: it carries
/// exactly the *identity* the [`crate::response_sink::ResponseSink`]
/// borrowed emit seam needs, so no codec type is constructed during the
/// fan phase. The observer drains a `BoundedVec<DeclResponseItem>` through
/// `send_declare_token_reply` / `send_declare_final_reply`.
///
/// SSOT note: the matched token's keyexpr is **not** copied into the
/// staged item — it lives once with the holder of the tokens and is
/// resolved by `token_id` at drain via [`HeldTokens::keyexpr_for`].
/// Keeping the item id-only (two `u64`s) avoids duplicating the keyexpr
/// and keeps the staging buffer small: a `BoundedVec<DeclResponseItem, N>`
/// is an inline array sized to the largest variant, so a `BoundedString`
/// per slot would have ballooned the buffer past a small MCU's stack
/// (the microbit/M0 overflow that surfaced this).
pub enum DeclResponseItem {
    /// One matching held token: emit an `interest_id`-tagged
    /// `Declare(DeclToken)` for the held token `token_id` (the keyexpr is
    /// resolved from the registry at drain).
    Token {
        /// The held token's unique id (the `DeclToken.id` wire field, and
        /// the registry lookup key for the keyexpr).
        token_id: u64,
        /// The peer's `interest_id`, echoed so zenoh-pico routes the
        /// reply to the matching pending query.
        interest_id: u64,
    },
    /// The terminating `Declare(DeclFinal)` for one interest-response
    /// chain. Emitted once after the chain's `Token` items (even when no
    /// token matched, so the peer's pending CURRENT query resolves).
    Final {
        /// The peer's `interest_id`, echoed on the terminator.
        interest_id: u64,
    },
}

/// One held-token row. Private to this module; the `BoundedVec` of these
/// is the no-alloc backing for the token table (was a `HashMap` key/value
/// pair before R311hn).
struct LocalToken<P: Storage = Profile> {
    /// The token's unique id (was the `HashMap` key; carried in-row now
    /// the table is a linear `BoundedVec`).
    token_id: u64,
    /// The token's resolved literal keyexpr, kept as the policy keeps a row's key
    /// ([`Storage::Key`]): inline in the row on the static policy, a block of the session's key
    /// arena on the lent one.
    keyexpr: P::Key,
    /// The links a peer's interest may be told of the token through: zero-sized, and every link,
    /// without `shared-application-half`.
    links: RowLinks,
}

/// The tokens a session holds, which a peer's liveliness Interest is answered from: the registry
/// of them ([`LocalTokenRegistry`]) the tables of the storage policies keep, or the session's one
/// table set, whose tokens are rows of it (`crate::session_tables::SessionTables`). The
/// application's tables answer which (`crate::slot_observer::ObserverTables::held_tokens`); the
/// peer's staging stages the answer from it (`TokenAnswers::answer_iteration_event`), holding
/// no token itself.
pub trait HeldTokens {
    /// Call `each` with the id and the key of every token held that the face of `to` may be told
    /// of: a token whose links do not admit it is skipped, and tokens that keep no links are told
    /// to every face.
    fn each_token(&self, to: FaceLink, each: &mut dyn FnMut(u64, &str));

    /// The key of the token `token_id`, when it is held: `None` for one let go of between the
    /// staging of an answer and its drain, whose `DeclToken` is then skipped.
    fn keyexpr_for(&self, token_id: u64) -> Option<&str>;
}

impl<P: Storage> HeldTokens for LocalTokenRegistry<P> {
    fn each_token(&self, to: FaceLink, each: &mut dyn FnMut(u64, &str)) {
        for token in self.tokens.iter().filter(|token| token.links.admits(to)) {
            each(token.token_id, &token.keyexpr);
        }
    }

    fn keyexpr_for(&self, token_id: u64) -> Option<&str> {
        LocalTokenRegistry::keyexpr_for(self, token_id)
    }
}

/// DECLARER-side registry of wz's own held `LivelinessToken`s.
///
/// Populated by `Session::declare_token` (one entry per held
/// `LivelinessToken`, keyed by the token's unique id) and emptied by the
/// token handle's `Drop`. The membership is consulted only when an
/// inbound non-final liveliness Interest arrives, to decide which held
/// tokens to reply with.
///
/// The storage policy `P` is the one the build's profile picks unless a caller
/// names another: the algorithm is written once over [`Storage`].
pub struct LocalTokenRegistry<P: Storage = Profile> {
    /// R311hn (Track 2) — bounded token table (was an unbounded
    /// `HashMap<u64, String>`; now a linear `BoundedVec` with the id
    /// carried in-row, scanned on register / unregister / response —
    /// `caps::MAX_LOCAL_TOKENS` is small so the linear scan is cheaper
    /// than a no-alloc map).
    tokens: BoundedVec<LocalToken<P>, { caps::MAX_LOCAL_TOKENS }, P>,
    /// The most tokens the registry holds (`MAX_LOCAL_TOKENS`): what the creator of the registry
    /// resolved ([`Self::limit_to`]), the build's value until it does. A growable table refuses
    /// nothing by its storage, so this is what bounds it; where the build fixes the bound to the
    /// storage's capacity it is held in no byte and the storage refuses alone.
    quota: crate::limits::MaxLocalTokensHeld,
    /// The longest keyexpr a token row holds (`MAX_KEYEXPR_BYTES`): what the creator of the
    /// registry resolved ([`Self::limit_keys_to`]), the build's value until it does. Where the
    /// build fixes the bound to the rows' capacity it is held in no byte and the rows refuse
    /// alone.
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// Where the tokens keep their keys ([`Storage::Keys`]): the session's key arena on the lent
    /// policy, joined by the registry's description ([`Self::places`]). A key with no room there
    /// is refused as a full table refuses the token ([`RegisterError::TableFull`]).
    keys: P::Keys,
}

impl<P: Storage> Default for LocalTokenRegistry<P> {
    fn default() -> Self {
        Self {
            tokens: BoundedVec::default(),
            quota: Default::default(),
            key_quota: Default::default(),
            keys: Default::default(),
        }
    }
}

impl LocalTokenRegistry<Profile> {
    /// New empty registry. An empty registry still replies to an inbound
    /// Interest — with zero `DeclToken`s and a single terminating
    /// `DeclFinal` — so the peer's CURRENT query resolves cleanly even
    /// when wz holds no matching token.
    pub fn new() -> Self {
        Self::default()
    }
}

impl LocalTokenRegistry<Lent> {
    /// An empty registry whose tokens are `rows` rows lent from `arena`, at most
    /// `MAX_LOCAL_TOKENS`, their keys kept in `keys`, the session's key arena: a session's, at
    /// its open. Refused, taking nothing, past that ceiling or past what the arena has left.
    pub fn lent(arena: &mut Arena, keys: KeySpace, rows: usize) -> Result<Self, LendRefused> {
        Ok(Self {
            tokens: arena.lend(rows)?,
            keys: LentKeys::from(keys),
            ..Self::default()
        })
    }
}

impl<P: Storage> LocalTokenRegistry<P> {
    /// The bytes one held token takes in the table's storage: its key's text with it where the
    /// storage policy keeps the text in the row.
    pub const ROW_BYTES: usize = core::mem::size_of::<LocalToken<P>>();

    /// Hold the registry to the `MAX_LOCAL_TOKENS` its creator resolved: a registration that
    /// would leave more tokens than `quota` admits is refused ([`RegisterError::TableFull`]), and
    /// the tokens already held are kept, as a lowered soft limit keeps what it holds.
    pub fn limit_to(&mut self, quota: crate::limits::MaxLocalTokensHeld) {
        self.quota = quota;
    }

    /// Hold the registry to the `MAX_KEYEXPR_BYTES` its creator resolved: a token whose keyexpr
    /// is longer than `quota` admits is refused ([`RegisterError::KeyexprTooLong`]), as a fixed
    /// row that cannot hold it refuses it, and the tokens already held are kept.
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.key_quota = quota;
    }

    /// Record a locally-declared token. Called by
    /// `Session::declare_token` after the proactive `Declare(DeclToken)`
    /// emit.
    ///
    /// R311hn (Track 2) — fallible on the no-alloc backing:
    /// `Ok(true)` = newly registered, `Ok(false)` = duplicate `token_id`
    /// (no-op; matches the same-id-replaces intent — in practice each
    /// `LivelinessToken` gets a fresh monotonic id),
    /// `Err(TableFull)` = token table at [`caps::MAX_LOCAL_TOKENS`],
    /// `Err(KeyexprTooLong)` = keyexpr exceeds [`caps::MAX_KEYEXPR_BYTES`].
    /// On every backing a registration past the quota the creator stated
    /// ([`Self::limit_to`]) is `Err(TableFull)`, and a keyexpr past the key bound
    /// it stated ([`Self::limit_keys_to`]) is `Err(KeyexprTooLong)`.
    pub fn register(&mut self, token_id: u64, keyexpr: &str) -> Result<bool, RegisterError> {
        self.register_linked(token_id, keyexpr, RowLinks::ANY)
    }

    /// [`Self::register`] of a token a peer's interest is told of only through the links `links`
    /// admits: what a half several faces share keeps for a token restricted to some links.
    pub fn register_linked(
        &mut self,
        token_id: u64,
        keyexpr: &str,
        links: RowLinks,
    ) -> Result<bool, RegisterError> {
        if self.tokens.iter().any(|t| t.token_id == token_id) {
            return Ok(false);
        }
        if !self.quota.admits(self.tokens.len().saturating_add(1)) {
            return Err(RegisterError::TableFull);
        }
        if !self.key_quota.admits(keyexpr.len()) {
            return Err(RegisterError::KeyexprTooLong);
        }
        let ke = self.keys.key(keyexpr).map_err(|unkept| match unkept {
            KeyUnkept::TooLong => RegisterError::KeyexprTooLong,
            KeyUnkept::NoRoom => RegisterError::TableFull,
        })?;
        self.tokens
            .push(LocalToken {
                token_id,
                keyexpr: ke,
                links,
            })
            .map_err(|_| RegisterError::TableFull)?;
        Ok(true)
    }

    /// Drop a locally-declared token. Called by `LivelinessToken::Drop`
    /// alongside the proactive `Declare(UndeclToken)` emit. Returns
    /// `true` when a token was removed, `false` when no token matched
    /// (idempotent on a double-unregister).
    pub fn unregister(&mut self, token_id: u64) -> bool {
        let before = self.tokens.len();
        self.tokens.retain(|t| t.token_id != token_id);
        before != self.tokens.len()
    }

    /// Number of tokens currently held. Diagnostic / test surface.
    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    /// Whether the registry holds no tokens. Diagnostic / test surface.
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// Resolve a staged [`DeclResponseItem::Token`]'s `token_id` back to
    /// the held token's literal keyexpr, for the drain phase's borrowed
    /// emit (`ResponseSink::send_declare_token_reply`). Returns `None` if
    /// the token was unregistered between staging and drain (a `DeclToken`
    /// for a vanished token is silently skipped — the chain's `DeclFinal`
    /// still resolves the peer's query).
    pub fn keyexpr_for(&self, token_id: u64) -> Option<&str> {
        self.tokens
            .iter()
            .find(|t| t.token_id == token_id)
            .map(|t| &*t.keyexpr)
    }
}

/// The answers to a peer's liveliness interests, staged until the next drain: whole chains or
/// none, each a [`DeclResponseItem::Token`] per matching token and the terminating
/// [`DeclResponseItem::Final`], up to [`caps::MAX_PENDING_DECLARES`] items on a policy that
/// enforces the capacity and up to the quota its creator stated ([`Self::limit_to`]) on every
/// policy. A chain that does not fit whole is refused and counted ([`Self::refusals`]).
///
/// It is one peer's ([`crate::peer_tables::PeerTables`]), and holds no token: the tokens a chain
/// is staged from are handed to each answer ([`HeldTokens`]), the session's registry of them
/// ([`LocalTokenRegistry`]) or its one table set, whichever keeps them.
pub struct TokenAnswers<P: Storage = Profile> {
    staged: BoundedVec<DeclResponseItem, { caps::MAX_PENDING_DECLARES }, P>,
    refused_chains: u32,
    /// The most items staged between two drains (`MAX_PENDING_DECLARES`): what the creator of
    /// the session resolved ([`Self::limit_to`]), the build's value until it does. A growable
    /// staging refuses nothing by its storage, so this is what bounds it; where the build fixes the
    /// bound to the storage's capacity it is held in no byte and the storage refuses alone.
    quota: crate::limits::MaxPendingDeclaresHeld,
    /// The link of the face whose peer's interests are answered, which a held token's links must
    /// admit for it to be told ([`Self::set_face_link`]). Zero-sized without
    /// `shared-application-half`.
    face: FaceLink,
}

impl<P: Storage> Default for TokenAnswers<P> {
    fn default() -> Self {
        Self {
            staged: BoundedVec::default(),
            refused_chains: 0,
            quota: crate::limits::MaxPendingDeclaresHeld::build_default(),
            face: FaceLink::UNNAMED,
        }
    }
}

impl TokenAnswers<crate::bounded::Static> {
    /// An empty staging of the static policy. `const`, so a session slot that holds one can be a
    /// `static` whatever the build's profile is.
    pub const fn new_static() -> Self {
        Self {
            staged: BoundedVec::new_static(),
            refused_chains: 0,
            quota: crate::limits::MaxPendingDeclaresHeld::build_default(),
            face: FaceLink::UNNAMED,
        }
    }
}

#[cfg(feature = "alloc")]
impl TokenAnswers<crate::bounded::OnUse> {
    /// Stage into at most `rows` rows, under the build's bound, taken at the first answer, in place
    /// of the rows held so far, which are emptied; the quota and the count of refused chains are
    /// kept.
    pub fn count_rows(&mut self, rows: usize) {
        self.staged = BoundedVec::counted(rows);
    }

    /// Whether the staging took its rows.
    pub fn holds_rows(&self) -> bool {
        self.staged.holds_rows()
    }
}

// SAFETY: the staging is a sequence of a policy whose sequences are empty at all zero bytes
// (`ZeroSeqs`); no refusal is a zero count; the quota is `Limited` (`ZeroEmpty`), a quota of nothing
// until the session states it (`Self::limit_to`); the face's link is unnamed (`FaceLink`'s zero
// byte).
unsafe impl<P: crate::bounded::ZeroSeqs> crate::bounded::ZeroEmpty for TokenAnswers<P> {}

impl<P: crate::bounded::LaidOut> TokenAnswers<P> {
    /// The line of a description that places this staging's rows, the staging at `at` and, in a
    /// region, its `MAX_PENDING_DECLARES` rows of [`DeclResponseItem`] at `rows`.
    pub const fn place(at: usize, rows: usize) -> crate::bounded::SeqPlace {
        crate::bounded::SeqPlace::of_room::<DeclResponseItem, { caps::MAX_PENDING_DECLARES }>(
            at.wrapping_add(core::mem::offset_of!(Self, staged)),
            rows,
        )
    }
}

impl<P: Storage> core::ops::Deref for TokenAnswers<P> {
    type Target = [DeclResponseItem];

    fn deref(&self) -> &[DeclResponseItem] {
        &self.staged
    }
}

impl<P: Storage> TokenAnswers<P> {
    /// Say which link the face whose peer's interests this stages answers to came in on: a held
    /// token is told only through a face its links admit ([`RowLinks::admits`]).
    #[cfg(feature = "shared-application-half")]
    pub fn set_face_link(&mut self, face: FaceLink) {
        self.face = face;
    }

    /// The link of the face answered, [`FaceLink::UNNAMED`] until it is said.
    pub const fn face_link(&self) -> FaceLink {
        self.face
    }

    /// Hold the staging to the `MAX_PENDING_DECLARES` its creator resolved: a chain that would leave
    /// more items staged between two drains than `quota` admits is refused whole, as a full fixed
    /// buffer refuses it, and what is staged is kept.
    ///
    /// A quota under the tokens a match-all interest is answered with, plus its `Final`, refuses
    /// that interest's chain every time it is asked. The build holds its own capacities clear of
    /// that (`caps.rs`); a stage that states a lower quota states that refusal.
    pub fn limit_to(&mut self, quota: crate::limits::MaxPendingDeclaresHeld) {
        self.quota = quota;
    }

    /// How many interests' chains were refused whole since the staging was made: kept across
    /// drains and a forgotten peer, as it says what was asked of the staging over its life.
    pub fn refusals(&self) -> u32 {
        self.refused_chains
    }

    /// Drop every staged answer; the count of refused chains is kept.
    pub fn clear(&mut self) {
        self.staged.clear();
    }

    /// Take the first staged answer out, in the order it was staged: what the drain sends next.
    /// The rows stay the staging's, as they are the ones its maker lent it.
    pub fn next_answer(&mut self) -> Option<DeclResponseItem> {
        if self.staged.is_empty() {
            None
        } else {
            Some(self.staged.remove(0))
        }
    }

    /// Whether the staging takes `count` more items: its storage has the slots, and the quota admits
    /// the items they would leave staged. Inlined so that a build whose quota is its storage's
    /// capacity, where `admits` compares nothing, compiles each caller to the storage's check alone.
    #[inline(always)]
    fn has_room(&self, count: usize) -> bool {
        self.staged.free_slots() >= count
            && self.quota.admits(self.staged.len().saturating_add(count))
    }

    /// A chain refused whole: counted, and nothing of it staged.
    fn refuse(&mut self) -> CapacityFull<()> {
        self.refused_chains = self.refused_chains.saturating_add(1);
        CapacityFull(())
    }

    /// For the already-resolved Interest `pattern` (`None` = match-all, the `ke`-bit-clear tokens
    /// Interest), stage one [`DeclResponseItem::Token`] per token of `held` whose keyexpr intersects
    /// the pattern, then one [`DeclResponseItem::Final`] terminator, staged even when no token
    /// matched. Returns the number of `Token` items staged (the `Final` is not counted). The one
    /// staging every form of an Interest funnels into, and the no-heap one: the caller resolves the
    /// pattern.
    ///
    /// The chain is staged WHOLE or not at all. `Err(CapacityFull(()))` means the staging could not
    /// take every matching `Token` plus the terminating `Final`, NOTHING was staged, and the
    /// refusal is counted ([`Self::refusals`]): a chain truncated under its `Final` would tell the
    /// peer that the tokens it lacks do not exist, and a chain without its `Final` would leave the
    /// peer's CURRENT Interest open. The room is the storage's and the quota's
    /// ([`Self::limit_to`]); on the growable backing with no quota stated it is unbounded and this
    /// never refuses.
    pub fn stage(
        &mut self,
        held: &dyn HeldTokens,
        pattern: Option<&str>,
        interest_id: u64,
    ) -> Result<usize, CapacityFull<()>> {
        let to = self.face;
        let mut matching = 0usize;
        held.each_token(to, &mut |_, keyexpr| {
            if token_matches(keyexpr, pattern) {
                matching = matching.saturating_add(1);
            }
        });
        if !self.has_room(matching.saturating_add(1)) {
            return Err(self.refuse());
        }
        // The room was checked above; a push refused all the same takes back what this chain
        // staged, so the chain is staged whole or not at all whatever the staging answers.
        let start = self.staged.len();
        let staged = &mut self.staged;
        let mut refused = false;
        held.each_token(to, &mut |token_id, keyexpr| {
            if !refused && token_matches(keyexpr, pattern) {
                // Staged by id only: the keyexpr stays with the holder and is read at the drain
                // (`HeldTokens::keyexpr_for`).
                refused = staged
                    .push(DeclResponseItem::Token {
                        token_id,
                        interest_id,
                    })
                    .is_err();
            }
        });
        if refused
            || staged
                .push(DeclResponseItem::Final { interest_id })
                .is_err()
        {
            // Take back what this chain staged; `truncate` is the byte list's alone.
            while staged.len() > start && staged.pop().is_some() {}
            return Err(self.refuse());
        }
        Ok(matching)
    }

    /// The terminating `Final` alone, for an Interest no held token can match: a chain of one
    /// item, refused and counted as [`Self::stage`] refuses one.
    #[cfg(all(feature = "storage-profile", feature = "rx-lent-control"))]
    fn stage_final(&mut self, interest_id: u64) -> Result<(), CapacityFull<()>> {
        if !self.has_room(1)
            || self
                .staged
                .push(DeclResponseItem::Final { interest_id })
                .is_err()
        {
            return Err(self.refuse());
        }
        Ok(())
    }

    /// The inbound-parse path: read an owned `InterestOwned`, resolve its keyexpr against the peer
    /// table, and stage the answer from the tokens of `held` ([`Self::stage`]).
    ///
    /// No-op unless the Interest has the CURRENT bit and is a TOKENS-target Interest with a body.
    /// A tokens Interest that carries no keyexpr (ke bit clear) is treated as match-all; an
    /// Interest whose keyexpr references an undeclared peer mapping drops silently (same policy as
    /// the peer-side registries).
    ///
    /// `Err` only when the staging refused the whole chain; see [`Self::stage`]. Every no-op above
    /// is `Ok`.
    #[cfg(feature = "alloc")]
    pub fn answer<'a, PS: Storage, OS: Storage>(
        &mut self,
        held: &dyn HeldTokens,
        interest: &InterestOwned,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) -> Result<(), CapacityFull<()>> {
        self.answer_in(held, interest, peer_keyexpr_table.into())
    }

    /// [`Self::answer`] with the peer's spaces resolved.
    #[cfg(feature = "alloc")]
    fn answer_in<PS: Storage, OS: Storage>(
        &mut self,
        held: &dyn HeldTokens,
        interest: &InterestOwned,
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
    ) -> Result<(), CapacityFull<()>> {
        if !interest.c() {
            // No CURRENT bit (read via the generated `<sce:flags>` `c()`
            // accessor -- the SSOT for that bit, not a hand-rolled mask):
            // a FUTURE-only interest (live updates come from the declarer's
            // proactive Declare(DeclToken)) or a FINAL terminator. Neither
            // solicits a current-token replay -- zenoh gates the enumeration
            // on `mode.current()` (hat/client/token.rs).
            return Ok(());
        }
        let body = match crate::interest_build::interest_body(&interest.header_c_or_f) {
            Some(b) => b,
            // A non-final Interest with no body targets nothing
            // resolvable; the declarer has nothing to reply with.
            None => return Ok(()),
        };
        if !body.to() {
            // Not a tokens Interest (subscriber / queryable interest) —
            // out of scope for the liveliness-token declarer.
            return Ok(());
        }
        let pattern: Option<String> = match &body.keyexpr {
            Some(w) => match resolve_wireexpr_in(&w.body, peer_keyexpr_table) {
                Some(p) => Some(p),
                // Unresolvable mapping id — drop silently.
                None => return Ok(()),
            },
            None => None,
        };
        self.stage(held, pattern.as_deref(), interest.interest_id)
            .map(|_staged| ())
    }

    /// [`Self::answer`] for an `Interest` the in-place receive path lends
    /// ([`IterationEvent::InPlace`]): the same reading (a CURRENT bit, a tokens body, an optional
    /// keyexpr, an unresolvable one dropping silently) over the interest as it is decoded where its
    /// frame lies, then the one staging both forms funnel into. The keyexpr is resolved by
    /// `resolve_wireexpr_viewed` into a bounded buffer; one past it can match no held token (a held
    /// token's keyexpr fits the same bound), so it is answered with the terminating `Final` alone,
    /// as the subscriber side answers it.
    #[cfg(all(feature = "storage-profile", feature = "rx-lent-control"))]
    fn answer_view<PS: Storage, OS: Storage>(
        &mut self,
        held: &dyn HeldTokens,
        interest: &wz_codecs::interest::InterestView<'_>,
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
    ) -> Result<(), CapacityFull<()>> {
        if !interest.c() {
            return Ok(());
        }
        let Some(body) = crate::interest_build::interest_body(&interest.header_c_or_f) else {
            return Ok(());
        };
        if !body.to() {
            return Ok(());
        }
        let mut composed = crate::wireexpr_resolve::KeyexprBuf::new();
        let pattern: Option<&str> = match &body.keyexpr {
            Some(w) => match crate::wireexpr_resolve::resolve_wireexpr_viewed(
                &w.body,
                peer_keyexpr_table,
                &mut composed,
            ) {
                Ok(Some(p)) => Some(p),
                // Unresolvable mapping id — drop silently.
                Ok(None) => return Ok(()),
                Err(crate::wireexpr_resolve::KeyexprPastBound) => {
                    return self.stage_final(interest.interest_id);
                }
            },
            None => None,
        };
        self.stage(held, pattern, interest.interest_id)
            .map(|_staged| ())
    }

    /// Stage an answer for each inbound `Interest` of `messages`, from the tokens of `held`.
    ///
    /// Each chain the staging refuses is counted ([`Self::refusals`]). This is the path that
    /// threads ONE staging across a frame's Interests, so it is where the fixed backing's bound
    /// meets the batching; a refused chain does not stop the frame, because the next Interest may
    /// need fewer slots.
    #[cfg(feature = "alloc")]
    pub fn answer_messages<'a, PS: Storage, OS: Storage>(
        &mut self,
        held: &dyn HeldTokens,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.answer_messages_in(held, messages, peer_keyexpr_table.into());
    }

    /// [`Self::answer_messages`] with the peer's spaces resolved.
    #[cfg(feature = "alloc")]
    fn answer_messages_in<PS: Storage, OS: Storage>(
        &mut self,
        held: &dyn HeldTokens,
        messages: &[NetworkMessage],
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
    ) {
        for message in messages {
            if let NetworkMessage::Interest(interest) = message {
                // A refused chain is counted by the staging; the next Interest may still fit.
                let _ = self.answer_in(held, interest, peer_keyexpr_table);
            }
        }
    }

    /// `IterationEvent` adapter, mirror of the sibling registries: each Interest answered with the
    /// tokens of `held`, the session's registry of them or its one table set's ([`HeldTokens`]).
    /// Non-`FramePayload` events (Lease branch, non-poll outcomes) are no-ops. Each chain refused
    /// is counted ([`Self::refusals`]).
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    #[cfg(feature = "storage-profile")]
    pub fn answer_iteration_event<'a, PS: Storage, OS: Storage>(
        &mut self,
        held: &dyn HeldTokens,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        #[cfg(feature = "alloc")]
        if let IterationEvent::Poll(DriverLoopOutcome::FramePayload { messages, .. }) = event {
            if let Some(messages) = crate::driver_loop::owned_records(messages) {
                self.answer_messages_in(held, messages, peer_keyexpr_table);
            }
        }
        #[cfg(feature = "rx-lent-control")]
        if let IterationEvent::InPlace(record) = event {
            self.answer_record(held, &record, peer_keyexpr_table);
        }
    }

    /// One record lent where its frame lies: an Interest answered with the tokens of `held`, as
    /// [`Self::answer_iteration_event`] answers an owned one, a refused chain counted by the
    /// staging; a record of any other kind is another plane's. What a dispatch that tells the
    /// record's kind hands an Interest to.
    // Out of line, for the stack, as `Self::answer_iteration_event` is.
    #[inline(never)]
    #[cfg(all(feature = "storage-profile", feature = "rx-lent-control"))]
    pub fn answer_record<'a, PS: Storage, OS: Storage>(
        &mut self,
        held: &dyn HeldTokens,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        if let Some(interest) = record.interest() {
            let _ = self.answer_view(
                held,
                interest,
                MappingSpaces::from_sender(peer_keyexpr_table.into(), record.sender()),
            );
        }
    }
}

/// Whether a held token's concrete `keyexpr` intersects the inbound
/// Interest `pattern` (`None` = match-all), matched as text (no heap). On
/// the fixed backing a keyexpr deeper than
/// [`MAX_KEYEXPR_CHUNKS`](crate::keyexpr_match::MAX_KEYEXPR_CHUNKS) chunks
/// (cannot happen for a registered keyexpr) is treated as non-matching
/// rather than matched truncated; the matcher applies that bound itself.
fn token_matches(token_keyexpr: &str, pattern: Option<&str>) -> bool {
    match pattern {
        Some(p) => keyexpr_intersects(token_keyexpr, p),
        None => true,
    }
}

/// R311ho — build the borrowed `Declare(DeclToken)` interest-response for
/// one matching held token: the `I`-flagged outer `Declare` carrying the
/// peer's `interest_id`, wrapping a `DeclToken` whose keyexpr is inline
/// (mapping_id 0 / `WireexprLocal`).
///
/// This is the **single source** of the interest-response wire shape (the
/// MID/flag bits + the inline-keyexpr `WireexprLocal` form). Both emit
/// profiles funnel through it: the AP sink derives its owned form via
/// `Declare::into_owned`; an MCU sink encodes this borrowed value
/// directly through a `SliceSink` (`encode<S: SceSink>`, no heap). The
/// returned `Declare` borrows `keyexpr` for its lifetime. `LengthOutOfRange`
/// for a keyexpr past the protocol's `u16` length, which is not answered.
pub fn build_token_reply(
    token_id: u64,
    keyexpr: &str,
    interest_id: u64,
) -> Result<Declare<'_>, sce_forge_runtime::codec::CodecError> {
    Ok(Declare {
        header: wire_const::N_MID_DECLARE | wire_const::FLAG_N_DECLARE_I,
        interest_id: Some(interest_id),
        extensions: None,
        body: DeclareVariant::CodecZenohDeclToken(DeclToken {
            header: wire_const::D_MID_TOKEN | wire_const::FLAG_D_N,
            id: token_id,
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 0,
                    suffix_len: Some(keyexpr.len() as u64),
                    suffix: Some(crate::codec_owned::sent_suffix(keyexpr)?),
                }),
            },
            // R311y804: Z=0 — the reply's bytes are unchanged; the body's ext
            // chain exists so an INBOUND Z-flagged DeclToken is consumed.
            extensions: None,
        }),
    })
}

/// R311ho — build the borrowed `Declare(DeclFinal)` that terminates the
/// interest-response chain for `interest_id`. Single source shared by the
/// AP (`into_owned`) and MCU (`SliceSink` encode) emit paths. The value
/// borrows nothing — R311y804 gave `DeclFinal` a lifetime parameter for its
/// inbound ext chain, but this builder leaves the chain absent, so the
/// parameter is free and the result is still `'static`.
pub fn build_final_reply(interest_id: u64) -> Declare<'static> {
    Declare {
        header: wire_const::N_MID_DECLARE | wire_const::FLAG_N_DECLARE_I,
        interest_id: Some(interest_id),
        extensions: None,
        body: DeclareVariant::CodecZenohDeclFinal(DeclFinal {
            header: wire_const::D_MID_FINAL,
            // R311y804: Z=0 — the bare one-byte Final both upstreams write.
            extensions: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    //! `std` is available under `#[cfg(test)]` per the wz-codecs sibling
    //! convention; production stays no_std + (optionally) alloc. The
    //! no-heap `TokenAnswers::stage` is exercised directly; the `alloc`
    //! inbound-parse path is exercised through `InterestOwned`, and its
    //! tests carry its gate: the slot profile without `alloc` compiles
    //! neither the owned Interest nor the peer map they hand it.
    //!
    //! A pattern a test expects to match is a literal key or match-all: `*`
    //! and `**` are the matcher's optional dialect (`keyexpr-wildcard-*`,
    //! tested in `keyexpr_match`), and a build without it reads them as
    //! literal chunks. What these tests hold is the staging, in every build.

    use super::*;
    #[cfg(feature = "alloc")]
    use hashbrown::HashMap;

    /// Count `(tokens, finals)` staged in `answers`.
    fn count(staged: &[DeclResponseItem]) -> (usize, usize) {
        let t = staged
            .iter()
            .filter(|i| matches!(i, DeclResponseItem::Token { .. }))
            .count();
        let f = staged
            .iter()
            .filter(|i| matches!(i, DeclResponseItem::Final { .. }))
            .count();
        (t, f)
    }

    fn new_answers() -> TokenAnswers {
        TokenAnswers::default()
    }

    /// A peer's interest is answered with the held tokens its face may be told of: a token
    /// restricted to slot 1 is staged for the face of slot 1 and not for the face of slot 2 or an
    /// unnamed one, while the unrestricted token beside it is staged for each, every chain ended by
    /// its `Final`. Red on the `token.links.admits(to)` filter dropped from
    /// `LocalTokenRegistry::each_token`, or on `stage` reading a face other than its own.
    #[cfg(feature = "shared-application-half")]
    #[test]
    fn an_interest_is_answered_with_the_tokens_its_face_may_be_told_of() {
        use crate::link_restriction::{LinkRestriction, LinkSlot};
        let mut reg = LocalTokenRegistry::new();
        let only_one = RowLinks::of(LinkRestriction::only([1]).expect("one slot"));
        assert_eq!(reg.register_linked(1, "t/a", only_one), Ok(true));
        assert_eq!(reg.register(2, "t/b"), Ok(true));
        let near = FaceLink::of(LinkSlot::new(1));
        let far = FaceLink::of(LinkSlot::new(2));
        for (face, expected) in [
            (near, [Some(1), Some(2), None].as_slice()),
            (far, [Some(2), None].as_slice()),
            (FaceLink::UNNAMED, [Some(2), None].as_slice()),
        ] {
            let mut answers = new_answers();
            answers.set_face_link(face);
            assert_eq!(answers.face_link(), face);
            answers
                .stage(&reg, None, 3)
                .expect("an empty buffer takes the chain");
            let staged: alloc::vec::Vec<Option<u64>> = answers
                .iter()
                .map(|item| match item {
                    DeclResponseItem::Token { token_id, .. } => Some(*token_id),
                    DeclResponseItem::Final { .. } => None,
                })
                .collect();
            assert_eq!(staged, expected, "{face:?}");
        }
    }

    #[test]
    fn empty_registry_stages_only_a_final() {
        let reg = LocalTokenRegistry::new();
        let mut answers = new_answers();
        let staged = answers
            .stage(&reg, Some("group1/**"), 7)
            .expect("an empty buffer takes the chain");
        assert_eq!(staged, 0);
        assert_eq!(count(&answers), (0, 1));
        assert!(matches!(
            answers.iter().next(),
            Some(DeclResponseItem::Final { interest_id: 7 })
        ));
    }

    #[test]
    fn matching_token_stages_token_then_final() {
        let mut reg = LocalTokenRegistry::new();
        assert!(reg.register(1, "group1/zenoh-pico").unwrap());
        let mut answers = new_answers();
        let staged = answers
            .stage(&reg, Some("group1/zenoh-pico"), 42)
            .expect("an empty buffer takes the chain");
        assert_eq!(staged, 1);
        assert_eq!(count(&answers), (1, 1));
        // Wire ordering: the Token precedes the terminating Final.
        match answers.iter().next() {
            Some(DeclResponseItem::Token {
                token_id,
                interest_id,
            }) => {
                assert_eq!(*token_id, 1);
                assert_eq!(*interest_id, 42);
                // keyexpr is resolved from the registry (SSOT), not staged.
                assert_eq!(reg.keyexpr_for(*token_id), Some("group1/zenoh-pico"));
            }
            other => panic!("expected Token first, got {:?}", other.is_some()),
        }
        assert!(matches!(
            answers.iter().last(),
            Some(DeclResponseItem::Final { interest_id: 42 })
        ));
    }

    /// R2290 (open-debt item 626) — the NEGATIVE twin of the assertion just
    /// above, and the reason it is worth writing separately: the population
    /// this round derived is "every staged interest-reply arm that ANNOUNCES a
    /// declaration", and each such arm has to resolve to `None` once what it
    /// announces is gone. The subscriber plane's AGGREGATE arm did not, and
    /// re-announced a subscription after its `UndeclSubscriber` had already
    /// gone out. This arm resolves through the token table, so it does — but
    /// only the positive half was ever asserted, and "resolves correctly while
    /// the token lives" is exactly the half a broken arm also passes.
    #[test]
    fn a_token_unregistered_between_stage_and_drain_resolves_to_none() {
        let mut reg = LocalTokenRegistry::new();
        assert!(reg.register(1, "group1/zenoh-pico").unwrap());
        let mut answers = new_answers();
        assert_eq!(
            answers.stage(&reg, Some("group1/zenoh-pico"), 42).ok(),
            Some(1),
            "a matching token must stage exactly one reply — a fixture that \
             stages none would make the assertion below vacuous"
        );

        // The application drops the token inside the stage/drain window.
        assert!(reg.unregister(1));

        match answers.iter().next() {
            Some(DeclResponseItem::Token { token_id, .. }) => {
                assert_eq!(
                    reg.keyexpr_for(*token_id),
                    None,
                    "a staged DeclToken must not announce a token this session \
                     no longer holds"
                );
            }
            other => panic!("expected Token first, got {:?}", other.is_some()),
        }
        assert!(
            matches!(
                answers.iter().last(),
                Some(DeclResponseItem::Final { interest_id: 42 })
            ),
            "the chain's Final still terminates the peer's solicitation"
        );
    }

    #[test]
    fn match_all_pattern_stages_every_token() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "a/b").unwrap();
        reg.register(2, "c/d").unwrap();
        let mut answers = new_answers();
        // `None` pattern = the ke-bit-clear tokens Interest (match-all).
        let staged = answers
            .stage(&reg, None, 5)
            .expect("an empty buffer takes the chain");
        assert_eq!(staged, 2);
        assert_eq!(count(&answers), (2, 1));
    }

    #[test]
    fn non_matching_token_stages_only_final() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "home/temp").unwrap();
        let mut answers = new_answers();
        let staged = answers
            .stage(&reg, Some("group1/**"), 9)
            .expect("an empty buffer takes the chain");
        assert_eq!(staged, 0);
        assert_eq!(count(&answers), (0, 1));
    }

    #[test]
    fn unregister_removes_token_from_responses() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/zenoh-pico").unwrap();
        assert_eq!(reg.len(), 1);
        assert!(reg.unregister(1));
        assert!(reg.is_empty());
        assert!(!reg.unregister(1), "double-unregister is idempotent");
        let mut answers = new_answers();
        answers
            .stage(&reg, Some("group1/zenoh-pico"), 5)
            .expect("an empty buffer takes the chain");
        assert_eq!(count(&answers), (0, 1));
    }

    /// Two tokens held on one key are two tokens, each answered with its own
    /// `DeclToken`; the token on another key is not.
    #[test]
    fn multiple_matching_tokens_each_stage_a_token() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/a").unwrap();
        reg.register(2, "group1/a").unwrap();
        reg.register(3, "other/c").unwrap();
        let mut answers = new_answers();
        let staged = answers
            .stage(&reg, Some("group1/a"), 11)
            .expect("an empty buffer takes the chain");
        assert_eq!(staged, 2);
        assert_eq!(count(&answers), (2, 1));
        let ids = answers.iter().filter_map(|item| match item {
            DeclResponseItem::Token { token_id, .. } => Some(*token_id),
            DeclResponseItem::Final { .. } => None,
        });
        assert!(ids.eq([1, 2]), "each matching token once, in table order");
        // The Final is last (terminates the batch).
        assert!(matches!(
            answers.iter().last(),
            Some(DeclResponseItem::Final { .. })
        ));
    }

    /// A chain is staged whole or not at all. Before `bounded-heapless` this
    /// was unreachable "by a cfg accident" (see `TokenAnswers::stage`),
    /// and the code it replaced pushed tokens until the buffer filled and then
    /// swallowed the `Final`: here that would have staged both tokens and no
    /// terminator, leaving the peer's CURRENT Interest open on a dump it was
    /// told nothing about. Fixed backing only: the growable one never refuses.
    #[cfg(any(not(feature = "alloc"), feature = "bounded-heapless"))]
    #[test]
    fn a_chain_that_does_not_fit_whole_is_refused_and_stages_nothing() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/a").unwrap();
        reg.register(2, "group1/b").unwrap();
        let mut answers = new_answers();
        // Leave exactly two free slots; the chain needs three (two tokens and
        // the terminating Final).
        let none = LocalTokenRegistry::new();
        while caps::MAX_PENDING_DECLARES - answers.len() > 2 {
            answers.stage(&none, None, 0).expect("below capacity");
        }
        let before = answers.len();
        // Match-all: both tokens, so the chain is three items.
        assert!(
            answers.stage(&reg, None, 9).is_err(),
            "a chain that does not fit whole is refused"
        );
        assert_eq!(
            answers.len(),
            before,
            "nothing of the refused chain is staged"
        );
        // A chain that fits the same room is still staged whole.
        assert_eq!(answers.stage(&reg, Some("group1/a"), 10).ok(), Some(1));
        assert_eq!(answers.len(), caps::MAX_PENDING_DECLARES);
        assert_eq!(answers.refusals(), 1, "the refused chain is counted");
        assert!(matches!(
            answers.iter().last(),
            Some(DeclResponseItem::Final { interest_id: 10 })
        ));
    }

    #[test]
    fn duplicate_register_is_noop() {
        let mut reg = LocalTokenRegistry::new();
        assert!(reg.register(1, "a").unwrap());
        assert!(
            !reg.register(1, "b").unwrap(),
            "second register on same token_id must report no-op"
        );
        assert_eq!(reg.len(), 1);
    }

    /// `alloc` inbound-parse path: an InterestFinal (C/F both clear) is
    /// the subscriber's own terminator, not a request — the declarer
    /// stages nothing.
    #[cfg(feature = "alloc")]
    #[test]
    fn final_interest_is_noop() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/zenoh-pico").unwrap();
        let interest = InterestOwned {
            header: 0x19, // C/F cleared → final
            interest_id: 3,
            header_c_or_f: None,
            extensions: None,
        };
        let mut answers = new_answers();
        answers
            .answer(&reg, &interest, &HashMap::new())
            .expect("an empty buffer takes the chain");
        assert!(answers.is_empty());
    }

    /// `alloc` inbound-parse path: a non-final Interest whose body does
    /// NOT target tokens is out of scope for the liveliness-token
    /// declarer.
    #[cfg(feature = "alloc")]
    #[test]
    fn non_tokens_interest_is_noop() {
        use wz_codecs::interest_body::InterestBodyOwned;

        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/zenoh-pico").unwrap();
        let interest = InterestOwned {
            header: 0x19 | 0x20, // CURRENT
            interest_id: 4,
            header_c_or_f: crate::interest_build::interest_body_arm(
                true,
                false,
                InterestBodyOwned {
                    header: 0x00, // tokens bit clear
                    keyexpr: None,
                },
            ),
            extensions: None,
        };
        let mut answers = new_answers();
        answers
            .answer(&reg, &interest, &HashMap::new())
            .expect("an empty buffer takes the chain");
        assert!(answers.is_empty());
    }

    /// R311xx (diagnose-first) — a FUTURE-only tokens Interest (the
    /// history=false subscriber's declare) must NOT trigger a
    /// current-token replay. zenoh gates the replay on `mode.current()`
    /// (`zenoh/src/net/routing/hat/client/token.rs` @ `fn propagate_token`);
    /// the FUTURE path is covered by the
    /// declarer's proactive `Declare(DeclToken)` at token-declare time,
    /// not by replaying current state to a future-only subscriber. The
    /// pre-fix gate was "non-final" (C|F), which wrongly replied to a
    /// FUTURE-only (C-clear) interest; this pins the corrected
    /// CURRENT-only gate.
    #[cfg(feature = "alloc")]
    #[test]
    fn future_only_interest_stages_nothing() {
        use wz_codecs::interest_body::InterestBodyOwned;
        use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
        use wz_codecs::wireexpr_local::WireexprLocalOwned;

        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/zenoh-pico").unwrap();
        let interest = InterestOwned {
            header: 0x19 | 0x40, // FUTURE only — no CURRENT bit
            interest_id: 7,
            header_c_or_f: crate::interest_build::interest_body_arm(
                false,
                true,
                InterestBodyOwned {
                    header: 0x08, // tokens bit
                    keyexpr: Some(WireexprOwned {
                        body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                            id: 0,
                            suffix_len: Some(17),
                            suffix: Some(
                                crate::codec_owned::owned_string("group1/zenoh-pico").unwrap(),
                            ),
                        }),
                    }),
                },
            ),
            extensions: None,
        };
        let mut answers = new_answers();
        answers
            .answer(&reg, &interest, &HashMap::new())
            .expect("an empty buffer takes the chain");
        assert!(
            answers.is_empty(),
            "FUTURE-only interest must not stage a current-token replay",
        );
    }

    /// `alloc` inbound-parse path: a non-final TOKENS Interest funnels
    /// through to the no-heap staging SSOT.
    #[cfg(feature = "alloc")]
    #[test]
    fn tokens_interest_stages_matching_response() {
        use wz_codecs::interest_body::InterestBodyOwned;
        use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
        use wz_codecs::wireexpr_local::WireexprLocalOwned;

        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/zenoh-pico").unwrap();
        let interest = InterestOwned {
            header: 0x19 | 0x20, // CURRENT
            interest_id: 42,
            header_c_or_f: crate::interest_build::interest_body_arm(
                true,
                false,
                InterestBodyOwned {
                    header: 0x08, // tokens bit
                    keyexpr: Some(WireexprOwned {
                        body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                            id: 0,
                            suffix_len: Some(17),
                            suffix: Some(
                                crate::codec_owned::owned_string("group1/zenoh-pico").unwrap(),
                            ),
                        }),
                    }),
                },
            ),
            extensions: None,
        };
        let mut answers = new_answers();
        answers
            .answer(&reg, &interest, &HashMap::new())
            .expect("an empty buffer takes the chain");
        assert_eq!(count(&answers), (1, 1));
    }

    /// Tokens kept elsewhere than this registry (the session's one table set) are answered through
    /// it: an Interest is answered with the tokens of the holder the registry is handed, and a
    /// token the registry alone holds is not staged. Turned red by an answer read from the
    /// registry's own rows whatever holder it is handed.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_interest_is_answered_with_the_tokens_of_the_holder_it_is_handed() {
        use wz_codecs::interest_body::InterestBodyOwned;

        /// Tokens a test holds apart from the registry.
        struct Rows(&'static [(u64, &'static str)]);

        impl HeldTokens for Rows {
            fn each_token(&self, _to: FaceLink, each: &mut dyn FnMut(u64, &str)) {
                for (id, key) in self.0 {
                    each(*id, key);
                }
            }

            fn keyexpr_for(&self, token_id: u64) -> Option<&str> {
                self.0
                    .iter()
                    .find(|(id, _)| *id == token_id)
                    .map(|(_, key)| *key)
            }
        }

        let mut reg = LocalTokenRegistry::new();
        reg.register(9, "own/only").unwrap();
        let held = Rows(&[(3, "t/a"), (4, "t/b")]);
        let frame = [NetworkMessage::Interest(InterestOwned {
            header: 0x19 | 0x20, // CURRENT
            interest_id: 5,
            header_c_or_f: crate::interest_build::interest_body_arm(
                true,
                false,
                InterestBodyOwned {
                    header: 0x08, // tokens bit; no keyexpr = match-all
                    keyexpr: None,
                },
            ),
            extensions: None,
        })];
        let peers: HashMap<u64, String> = HashMap::new();
        let mut answers = new_answers();
        answers.answer_messages(&held, &frame, &peers);
        assert_eq!(answers.refusals(), 0, "the chain fits");
        let staged: alloc::vec::Vec<Option<u64>> = answers
            .iter()
            .map(|item| match item {
                DeclResponseItem::Token { token_id, .. } => Some(*token_id),
                DeclResponseItem::Final { .. } => None,
            })
            .collect();
        assert_eq!(
            staged,
            [Some(3), Some(4), None],
            "the holder's tokens, then the Final"
        );
        assert_eq!(
            held.keyexpr_for(4),
            Some("t/b"),
            "drained from the same holder"
        );
    }

    /// The BATCHING path on the fixed backing: the combination `caps.rs`'s
    /// `MAX_PENDING_DECLARES` note said would lose a chain's `Final`, and the
    /// one `bounded-heapless` creates. A full token table makes each chain
    /// `MAX_LOCAL_TOKENS + 1` items; one frame carries one interest more than the
    /// buffer holds chains of, under the build's own bounds. The chains that fit
    /// are staged whole, the last is refused whole and reported, and every staged
    /// chain still ends in its own `Final`.
    #[cfg(all(feature = "alloc", feature = "bounded-heapless"))]
    #[test]
    fn a_frame_of_interests_past_the_buffer_refuses_the_chain_that_does_not_fit() {
        use crate::bounded::BoundedString;
        use wz_codecs::interest_body::InterestBodyOwned;

        let mut reg = LocalTokenRegistry::new();
        for id in 0..caps::MAX_LOCAL_TOKENS as u64 {
            let mut keyexpr: BoundedString<16> = BoundedString::new();
            core::fmt::Write::write_fmt(&mut keyexpr, format_args!("t/{id}")).unwrap();
            assert_eq!(reg.register(id, keyexpr.as_str()), Ok(true));
        }
        let interest = |interest_id: u64| {
            NetworkMessage::Interest(InterestOwned {
                header: 0x19 | 0x20, // CURRENT
                interest_id,
                header_c_or_f: crate::interest_build::interest_body_arm(
                    true,
                    false,
                    InterestBodyOwned {
                        header: 0x08, // tokens bit; no keyexpr = match-all
                        keyexpr: None,
                    },
                ),
                extensions: None,
            })
        };
        let chain = caps::MAX_LOCAL_TOKENS + 1;
        let fits = caps::MAX_PENDING_DECLARES / chain;
        let frame: alloc::vec::Vec<NetworkMessage> = (1..=fits as u64 + 1).map(interest).collect();
        let mut answers = new_answers();
        answers.answer_messages(&reg, &frame, &HashMap::new());
        assert_eq!(
            (answers.refusals(), count(&answers)),
            (1, (fits * caps::MAX_LOCAL_TOKENS, fits)),
            "(chains refused, (tokens staged, finals staged))"
        );
        for (n, staged) in answers.chunks(chain).enumerate() {
            let id = n as u64 + 1;
            assert!(
                matches!(staged.last(), Some(DeclResponseItem::Final { interest_id }) if *interest_id == id),
                "chain {id} ends in its own Final"
            );
        }
    }

    /// R311y740 (N37) — the own-space WITNESS for the local-token INTEREST
    /// plane. This is the declarer-side responder: it resolves the inbound
    /// Interest's keyexpr and replays the LOCAL tokens that match it, so a
    /// wrong-space read changes which of our own tokens we hand back.
    ///
    /// THE DISCRIMINATOR is the collision plus two disjoint held tokens: id 7
    /// resolves `ours/tok` in our space and `theirs/tok` in the peer's, and one
    /// token is registered under each key. Reading the wrong space replays
    /// the OTHER token — a confident wrong answer, not silence.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_own_space_alias_resolves_in_our_space_on_the_local_token_interest_plane() {
        use alloc::string::ToString;
        use wz_codecs::interest_body::InterestBodyOwned;
        use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
        use wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned;

        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "ours/tok").unwrap();
        reg.register(2, "theirs/tok").unwrap();

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/tok".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/tok".to_string());

        // M=0 (`WireexprNonlocal`) with no inline suffix: the id alone.
        let interest = InterestOwned {
            header: 0x19 | 0x20, // CURRENT
            interest_id: 42,
            header_c_or_f: crate::interest_build::interest_body_arm(
                true,
                false,
                InterestBodyOwned {
                    header: 0x08, // tokens bit
                    keyexpr: Some(WireexprOwned {
                        body: WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
                            id: 7,
                            suffix_len: None,
                            suffix: None,
                        }),
                    }),
                },
            ),
            extensions: None,
        };

        let mut answers = new_answers();
        answers
            .answer(
                &reg,
                &interest,
                crate::wireexpr_resolve::MappingSpaces::with_own(&peer, &own),
            )
            .expect("an empty buffer takes the chain");

        assert_eq!(
            count(&answers),
            (1, 1),
            "exactly one token matches `ours/tok` -- the interest resolved in \
             OUR space",
        );
        assert!(
            answers
                .iter()
                .any(|i| matches!(i, DeclResponseItem::Token { token_id: 1, .. })),
            "token 1 is the `ours/tok` one; staging token 2 would mean the \
             interest was resolved out of the peer's space",
        );
    }

    /// ANTI-VACUITY twin: with only the peer's space the same Interest
    /// resolves nothing, so NO token is replayed (the bare `Final` still
    /// terminates the chain — an unresolvable interest is not a hang).
    #[cfg(feature = "alloc")]
    #[test]
    fn without_an_own_space_the_local_token_interest_plane_refuses_the_same_alias() {
        use alloc::string::ToString;
        use wz_codecs::interest_body::InterestBodyOwned;
        use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
        use wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned;

        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "ours/tok").unwrap();
        reg.register(2, "theirs/tok").unwrap();

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/tok".to_string());

        let interest = InterestOwned {
            header: 0x19 | 0x20,
            interest_id: 42,
            header_c_or_f: crate::interest_build::interest_body_arm(
                true,
                false,
                InterestBodyOwned {
                    header: 0x08,
                    keyexpr: Some(WireexprOwned {
                        body: WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
                            id: 7,
                            suffix_len: None,
                            suffix: None,
                        }),
                    }),
                },
            ),
            extensions: None,
        };

        let mut answers = new_answers();
        answers
            .answer(&reg, &interest, &peer)
            .expect("an empty buffer takes the chain");

        assert_eq!(
            count(&answers),
            (0, 0),
            "with no own space an M=0 alias must refuse -- never fall back to \
             the peer's table (which would have replayed `theirs/tok`)",
        );
    }

    /// A token reply whose keyexpr is past the protocol's `u16` length is refused
    /// with `LengthOutOfRange`, and one at the bound is built.
    #[test]
    fn a_token_reply_past_the_keyexpr_bound_is_refused() {
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let at = "k".repeat(usize::from(u16::MAX));
        assert_eq!(
            build_token_reply(1, &past, 2).err(),
            Some(sce_forge_runtime::codec::CodecError::LengthOutOfRange)
        );
        assert!(build_token_reply(1, &at, 2).is_ok());
    }
}
