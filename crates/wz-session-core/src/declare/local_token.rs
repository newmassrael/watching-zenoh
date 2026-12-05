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
//! 2. **Borrowed no-heap response** — [`TokenAnswers::answer_to`] writes
//!    a `DeclToken` per match, then one `Final`, into the writer it is
//!    handed ([`crate::declare_reply_sink::DeclareReplySink`]) where the
//!    Interest is read. No codec, no heap; the caller supplies the
//!    already-resolved Interest pattern.
//! 3. **Owned inbound parse (alloc)** — `TokenAnswers::answer` /
//!    `TokenAnswers::answer_messages` consume an owned `InterestOwned` +
//!    resolve its keyexpr through the peer table (`alloc`), then funnel
//!    through the no-heap borrowed SSOT.
//!
//! The answers are the peer's ([`TokenAnswers`], held in
//! [`crate::peer_tables::PeerTables`]), apart from the tokens: they are
//! written from whichever holder keeps the session's tokens ([`HeldTokens`]).
//!
//! The owned-`DeclareOwned` builders moved to the AP sink
//! (`wz-runtime-tokio::session_glue`), which implements the borrowed
//! [`crate::declare_reply_sink::DeclareReplySink`] emit seam
//! (`send_declare_token_reply` / `send_declare_final_reply`): the registry says
//! WHICH tokens to declare; the sink owns HOW to encode them (a `VecSink`
//! on AP, a `SliceSink` over a stack buffer on MCU — both via SCE's
//! `encode<S: SceSink>`).
//!
//! ## Written where it is made
//!
//! The inbound Interest is answered during the dispatch that reads it, into
//! the writer the dispatch is lent: the host's link, or a list the host sends
//! once it lets go of the observer. Wire ordering is preserved — every
//! `DeclToken` precedes the terminating `DeclFinal`.

use crate::bounded::{BoundedVec, KeyMaker, KeyUnkept, Profile, SeqsGrow, Storage};
use crate::caps;
use crate::declare_reply_sink::DeclareReplySink;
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
use crate::network_message::NetworkMessage;
#[cfg(feature = "alloc")]
use crate::wireexpr_resolve::resolve_wireexpr_in;
#[cfg(feature = "storage-profile")]
use crate::wireexpr_resolve::MappingSpaces;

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
/// peer's answers are written from it (`TokenAnswers::answer_record`), which holds no token
/// itself.
pub trait HeldTokens {
    /// Call `each` with the id and the key of every token held that the face of `to` may be told
    /// of: a token whose links do not admit it is skipped, and tokens that keep no links are told
    /// to every face.
    fn each_token(&self, to: FaceLink, each: &mut dyn FnMut(u64, &str));
}

impl<P: Storage> HeldTokens for LocalTokenRegistry<P> {
    fn each_token(&self, to: FaceLink, each: &mut dyn FnMut(u64, &str)) {
        for token in self.tokens.iter().filter(|token| token.links.admits(to)) {
            each(token.token_id, &token.keyexpr);
        }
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
    pub fn register(&mut self, token_id: u64, keyexpr: &str) -> Result<bool, RegisterError>
    where
        P: SeqsGrow,
    {
        self.register_linked(token_id, keyexpr, RowLinks::ANY)
    }

    /// [`Self::register`] of a token a peer's interest is told of only through the links `links`
    /// admits: what a half several faces share keeps for a token restricted to some links.
    pub fn register_linked(
        &mut self,
        token_id: u64,
        keyexpr: &str,
        links: RowLinks,
    ) -> Result<bool, RegisterError>
    where
        P: SeqsGrow,
    {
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

    /// The literal keyexpr of held token `token_id`, `None` for one not held.
    pub fn keyexpr_for(&self, token_id: u64) -> Option<&str> {
        self.tokens
            .iter()
            .find(|t| t.token_id == token_id)
            .map(|t| &*t.keyexpr)
    }
}

/// The answers to a peer's liveliness interests, each written into the writer it is handed where
/// the Interest is read: a `DeclToken` for each matching token and the terminating `Final`.
///
/// It is one peer's ([`crate::peer_tables::PeerTables`]), and holds neither a token nor an answer:
/// the tokens are handed to each answer ([`HeldTokens`]), the session's registry of them
/// ([`LocalTokenRegistry`]) or its one table set, whichever keeps them, and the answer leaves
/// through the writer, so nothing of it is refused or kept between two Interests.
#[derive(Debug, Default)]
pub struct TokenAnswers {
    /// The link of the face whose peer's interests are answered, which a held token's links must
    /// admit for it to be told ([`Self::set_face_link`]). Zero-sized without
    /// `shared-application-half`.
    face: FaceLink,
}

// SAFETY: the face's link is unnamed at all zero bytes (`FaceLink`'s zero byte).
unsafe impl crate::bounded::ZeroEmpty for TokenAnswers {}

impl TokenAnswers {
    /// Answers to a face not named yet. `const`, so a session slot that holds them can be a
    /// `static`.
    pub const fn new() -> Self {
        Self {
            face: FaceLink::UNNAMED,
        }
    }

    /// Say which link the face whose peer's interests this answers came in on: a held token is
    /// told only through a face its links admit ([`RowLinks::admits`]).
    #[cfg(feature = "link-sets")]
    pub fn set_face_link(&mut self, face: FaceLink) {
        self.face = face;
    }

    /// The link of the face answered, [`FaceLink::UNNAMED`] until it is said.
    pub const fn face_link(&self) -> FaceLink {
        self.face
    }

    /// For the already-resolved Interest `pattern` (`None` = match-all, the `ke`-bit-clear tokens
    /// Interest), write into `answers` one `DeclToken` per token of `held` whose keyexpr
    /// intersects the pattern, then the terminating `Final`, written even when no token matched.
    /// Returns the number of tokens written (the `Final` is not counted). The one answer every
    /// form of an Interest funnels into, and the no-heap one: the caller resolves the pattern.
    pub fn answer_to(
        &self,
        held: &dyn HeldTokens,
        pattern: Option<&str>,
        interest_id: u64,
        answers: &dyn DeclareReplySink,
    ) -> usize {
        let mut written = 0usize;
        held.each_token(self.face, &mut |token_id, keyexpr| {
            if token_matches(keyexpr, pattern) {
                answers.send_declare_token_reply(token_id, keyexpr, interest_id);
                written = written.saturating_add(1);
            }
        });
        answers.send_declare_final_reply(interest_id);
        written
    }

    /// The inbound-parse path: read an owned `InterestOwned`, resolve its keyexpr against the peer
    /// table, and write the answer from the tokens of `held` into `answers` ([`Self::answer_to`]).
    ///
    /// Answers nothing unless the Interest has the CURRENT bit and is a TOKENS-target Interest with
    /// a body. A tokens Interest that carries no keyexpr (ke bit clear) is treated as match-all;
    /// an Interest whose keyexpr references an undeclared peer mapping drops silently (same policy
    /// as the peer-side registries).
    #[cfg(feature = "alloc")]
    pub fn answer<'a, PS: Storage, OS: Storage>(
        &self,
        held: &dyn HeldTokens,
        interest: &InterestOwned,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        answers: &dyn DeclareReplySink,
    ) {
        self.answer_in(held, interest, peer_keyexpr_table.into(), answers);
    }

    /// [`Self::answer`] with the peer's spaces resolved.
    #[cfg(feature = "alloc")]
    fn answer_in<PS: Storage, OS: Storage>(
        &self,
        held: &dyn HeldTokens,
        interest: &InterestOwned,
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
        answers: &dyn DeclareReplySink,
    ) {
        if !interest.c() {
            // No CURRENT bit (read via the generated `<sce:flags>` `c()`
            // accessor -- the SSOT for that bit, not a hand-rolled mask):
            // a FUTURE-only interest (live updates come from the declarer's
            // proactive Declare(DeclToken)) or a FINAL terminator. Neither
            // solicits a current-token replay -- zenoh gates the enumeration
            // on `mode.current()` (hat/client/token.rs).
            return;
        }
        let Some(body) = crate::interest_build::interest_body(&interest.header_c_or_f) else {
            // A non-final Interest with no body targets nothing
            // resolvable; the declarer has nothing to reply with.
            return;
        };
        if !body.to() {
            // Not a tokens Interest (subscriber / queryable interest) —
            // out of scope for the liveliness-token declarer.
            return;
        }
        let pattern: Option<String> = match body.keyexpr.as_option() {
            Some(w) => match resolve_wireexpr_in(&w.body, peer_keyexpr_table) {
                Some(p) => Some(p),
                // Unresolvable mapping id — drop silently.
                None => return,
            },
            None => None,
        };
        self.answer_to(held, pattern.as_deref(), interest.interest_id, answers);
    }

    /// [`Self::answer`] for an `Interest` the in-place receive path lends
    /// ([`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)): the same reading (a CURRENT bit, a tokens body, an optional
    /// keyexpr, an unresolvable one dropping silently) over the interest as it is decoded where its
    /// frame lies, then the one answer both forms funnel into. The keyexpr is resolved by
    /// `resolve_wireexpr_viewed` into a bounded buffer; one past it can match no held token (a held
    /// token's keyexpr fits the same bound), so it is answered with the terminating `Final` alone,
    /// as the subscriber side answers it.
    #[cfg(feature = "storage-profile")]
    fn answer_view<PS: Storage, OS: Storage>(
        &self,
        held: &dyn HeldTokens,
        interest: &wz_codecs::interest::InterestView<'_>,
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
        answers: &dyn DeclareReplySink,
    ) {
        if !interest.c() {
            return;
        }
        let Some(body) = crate::interest_build::interest_body(&interest.header_c_or_f) else {
            return;
        };
        if !body.to() {
            return;
        }
        let mut composed = crate::wireexpr_resolve::KeyexprBuf::new();
        let pattern: Option<&str> = match body.keyexpr.as_option() {
            Some(w) => match crate::wireexpr_resolve::resolve_wireexpr_viewed(
                &w.body,
                peer_keyexpr_table,
                &mut composed,
            ) {
                Ok(Some(p)) => Some(p),
                // Unresolvable mapping id — drop silently.
                Ok(None) => return,
                Err(crate::wireexpr_resolve::KeyexprPastBound) => {
                    answers.send_declare_final_reply(interest.interest_id);
                    return;
                }
            },
            None => None,
        };
        self.answer_to(held, pattern, interest.interest_id, answers);
    }

    /// Answer each inbound `Interest` of `messages` into `answers`, from the tokens of `held`.
    #[cfg(feature = "alloc")]
    pub fn answer_messages<'a, PS: Storage, OS: Storage>(
        &self,
        held: &dyn HeldTokens,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        answers: &dyn DeclareReplySink,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        for message in messages {
            if let NetworkMessage::Interest(interest) = message {
                self.answer_in(held, interest, peer_keyexpr_table, answers);
            }
        }
    }

    /// One record lent where its frame lies: an Interest answered into `answers` with the tokens
    /// of `held`; a record of any other kind is another plane's. What a dispatch that tells the
    /// record's kind hands an Interest to.
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    #[cfg(feature = "storage-profile")]
    pub fn answer_record<'a, PS: Storage, OS: Storage>(
        &self,
        held: &dyn HeldTokens,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        answers: &dyn DeclareReplySink,
    ) {
        if let Some(interest) = record.interest() {
            self.answer_view(
                held,
                interest,
                MappingSpaces::from_sender(peer_keyexpr_table.into(), record.sender()),
                answers,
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
        interest_id: Some(interest_id).into(),
        extensions: Default::default(),
        body: DeclareVariant::CodecZenohDeclToken(DeclToken {
            header: wire_const::D_MID_TOKEN | wire_const::FLAG_D_N,
            id: token_id,
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 0,
                    suffix_len: Some(keyexpr.len() as u64).into(),
                    suffix: Some(crate::codec_owned::sent_suffix(keyexpr)?).into(),
                }),
            },
            // R311y804: Z=0 — the reply's bytes are unchanged; the body's ext
            // chain exists so an INBOUND Z-flagged DeclToken is consumed.
            extensions: Default::default(),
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
        interest_id: Some(interest_id).into(),
        extensions: Default::default(),
        body: DeclareVariant::CodecZenohDeclFinal(DeclFinal {
            header: wire_const::D_MID_FINAL,
            // R311y804: Z=0 — the bare one-byte Final both upstreams write.
            extensions: Default::default(),
        }),
    }
}

#[cfg(test)]
mod tests {
    //! `std` is available under `#[cfg(test)]` per the wz-codecs sibling
    //! convention; production stays no_std + (optionally) alloc. The
    //! no-heap `TokenAnswers::answer_to` is exercised directly; the `alloc`
    //! inbound-parse path is exercised through `InterestOwned`, and its
    //! tests carry its gate: the slot profile without `alloc` compiles
    //! neither the owned Interest nor the peer map they hand it.
    //!
    //! A pattern a test expects to match is a literal key or match-all: `*`
    //! and `**` are the matcher's optional dialect (`keyexpr-wildcard-*`,
    //! tested in `keyexpr_match`), and a build without it reads them as
    //! literal chunks. What these tests hold is what is written, in every build.

    use super::*;
    use crate::declare_reply_sink::Recorder;
    use alloc::string::String;
    #[cfg(feature = "alloc")]
    use hashbrown::HashMap;

    /// Answer `pattern` of interest `interest_id` from `held` through `answers`: how many tokens
    /// it wrote, and the lines written.
    fn answered(
        answers: &TokenAnswers,
        held: &dyn HeldTokens,
        pattern: Option<&str>,
        interest_id: u64,
    ) -> (usize, alloc::vec::Vec<String>) {
        let written = Recorder::default();
        let count = answers.answer_to(held, pattern, interest_id, &written);
        (count, written.take())
    }

    /// A peer's interest is answered with the held tokens its face may be told of: a token
    /// restricted to slot 1 is written for the face of slot 1 and not for the face of slot 2 or an
    /// unnamed one, while the unrestricted token beside it is written for each, every chain ended
    /// by its `Final`. Red on the `token.links.admits(to)` filter dropped from
    /// `LocalTokenRegistry::each_token`, or on `answer_to` reading a face other than its own.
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
            (
                near,
                ["token 1 t/a 3", "token 2 t/b 3", "final 3"].as_slice(),
            ),
            (far, ["token 2 t/b 3", "final 3"].as_slice()),
            (FaceLink::UNNAMED, ["token 2 t/b 3", "final 3"].as_slice()),
        ] {
            let mut answers = TokenAnswers::new();
            answers.set_face_link(face);
            assert_eq!(answers.face_link(), face);
            assert_eq!(answered(&answers, &reg, None, 3).1, expected, "{face:?}");
        }
    }

    #[test]
    fn empty_registry_writes_only_a_final() {
        let reg = LocalTokenRegistry::new();
        assert_eq!(
            answered(&TokenAnswers::new(), &reg, Some("group1/**"), 7),
            (0, std::vec![String::from("final 7")])
        );
    }

    /// The token precedes the terminating `Final`, under the key the registry holds it by.
    #[test]
    fn matching_token_writes_token_then_final() {
        let mut reg = LocalTokenRegistry::new();
        assert!(reg.register(1, "group1/zenoh-pico").unwrap());
        assert_eq!(
            answered(&TokenAnswers::new(), &reg, Some("group1/zenoh-pico"), 42),
            (
                1,
                std::vec![
                    String::from("token 1 group1/zenoh-pico 42"),
                    String::from("final 42")
                ]
            )
        );
    }

    /// A token the application dropped before the Interest is read is not announced: the answer
    /// is read from the tokens held where it is written, so nothing lies between a read and a
    /// write for the token to go in. Turned red by an answer read from anything but the held
    /// tokens at the moment it is written.
    #[test]
    fn a_token_unregistered_before_the_interest_is_not_announced() {
        let mut reg = LocalTokenRegistry::new();
        assert!(reg.register(1, "group1/zenoh-pico").unwrap());
        assert_eq!(
            answered(&TokenAnswers::new(), &reg, Some("group1/zenoh-pico"), 41).0,
            1,
            "CONTROL: the held token is announced"
        );
        assert!(reg.unregister(1));
        assert_eq!(
            answered(&TokenAnswers::new(), &reg, Some("group1/zenoh-pico"), 42),
            (0, std::vec![String::from("final 42")]),
            "the chain's Final still terminates the peer's solicitation"
        );
    }

    #[test]
    fn match_all_pattern_writes_every_token() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "a/b").unwrap();
        reg.register(2, "c/d").unwrap();
        // `None` pattern = the ke-bit-clear tokens Interest (match-all).
        assert_eq!(
            answered(&TokenAnswers::new(), &reg, None, 5),
            (
                2,
                std::vec![
                    String::from("token 1 a/b 5"),
                    String::from("token 2 c/d 5"),
                    String::from("final 5")
                ]
            )
        );
    }

    #[test]
    fn non_matching_token_writes_only_final() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "home/temp").unwrap();
        assert_eq!(
            answered(&TokenAnswers::new(), &reg, Some("group1/**"), 9),
            (0, std::vec![String::from("final 9")])
        );
    }

    #[test]
    fn unregister_removes_token_from_responses() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/zenoh-pico").unwrap();
        assert_eq!(reg.len(), 1);
        assert!(reg.unregister(1));
        assert!(reg.is_empty());
        assert!(!reg.unregister(1), "double-unregister is idempotent");
        assert_eq!(
            answered(&TokenAnswers::new(), &reg, Some("group1/zenoh-pico"), 5),
            (0, std::vec![String::from("final 5")])
        );
    }

    /// Two tokens held on one key are two tokens, each answered with its own
    /// `DeclToken`, in table order; the token on another key is not.
    #[test]
    fn multiple_matching_tokens_each_write_a_token() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/a").unwrap();
        reg.register(2, "group1/a").unwrap();
        reg.register(3, "other/c").unwrap();
        assert_eq!(
            answered(&TokenAnswers::new(), &reg, Some("group1/a"), 11),
            (
                2,
                std::vec![
                    String::from("token 1 group1/a 11"),
                    String::from("token 2 group1/a 11"),
                    String::from("final 11")
                ]
            )
        );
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
    /// writes nothing.
    #[cfg(feature = "alloc")]
    #[test]
    fn final_interest_is_noop() {
        let mut reg = LocalTokenRegistry::new();
        reg.register(1, "group1/zenoh-pico").unwrap();
        let interest = InterestOwned {
            header: 0x19, // C/F cleared → final
            interest_id: 3,
            header_c_or_f: None,
            extensions: Default::default(),
        };
        let written = Recorder::default();
        TokenAnswers::new().answer(&reg, &interest, &HashMap::new(), &written);
        assert!(written.take().is_empty());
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
                    keyexpr: Default::default(),
                },
            ),
            extensions: Default::default(),
        };
        let written = Recorder::default();
        TokenAnswers::new().answer(&reg, &interest, &HashMap::new(), &written);
        assert!(written.take().is_empty());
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
    fn future_only_interest_writes_nothing() {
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
                            suffix_len: Some(17).into(),
                            suffix: Some(
                                crate::codec_owned::owned_string("group1/zenoh-pico").unwrap(),
                            )
                            .into(),
                        }),
                    })
                    .into(),
                },
            ),
            extensions: Default::default(),
        };
        let written = Recorder::default();
        TokenAnswers::new().answer(&reg, &interest, &HashMap::new(), &written);
        assert!(
            written.take().is_empty(),
            "FUTURE-only interest must not write a current-token replay",
        );
    }

    /// `alloc` inbound-parse path: a non-final TOKENS Interest funnels
    /// through to the no-heap answer.
    #[cfg(feature = "alloc")]
    #[test]
    fn tokens_interest_writes_matching_response() {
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
                            suffix_len: Some(17).into(),
                            suffix: Some(
                                crate::codec_owned::owned_string("group1/zenoh-pico").unwrap(),
                            )
                            .into(),
                        }),
                    })
                    .into(),
                },
            ),
            extensions: Default::default(),
        };
        let written = Recorder::default();
        TokenAnswers::new().answer(&reg, &interest, &HashMap::new(), &written);
        assert_eq!(written.take(), ["token 1 group1/zenoh-pico 42", "final 42"]);
    }

    /// Tokens kept elsewhere than this registry (the session's one table set) are answered through
    /// it: an Interest is answered with the tokens of the holder it is handed, and a token the
    /// registry alone holds is not written. Turned red by an answer read from the registry's own
    /// rows whatever holder it is handed.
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
                    keyexpr: Default::default(),
                },
            ),
            extensions: Default::default(),
        })];
        let peers: HashMap<u64, String> = HashMap::new();
        let written = Recorder::default();
        TokenAnswers::new().answer_messages(&held, &frame, &peers, &written);
        assert_eq!(
            written.take(),
            ["token 3 t/a 5", "token 4 t/b 5", "final 5"],
            "the holder's tokens, then the Final"
        );
    }

    /// Every Interest of a frame is answered whole, however many: with a full token table each
    /// chain is `MAX_LOCAL_TOKENS + 1` answers, and a frame of more Interests than any stage of
    /// the build's bounds would hold chains of still ends every chain in its own `Final`. Turned
    /// red by an answer held to a bound of its own between the read and the write.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_frame_of_interests_is_answered_whole() {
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
                        keyexpr: Default::default(),
                    },
                ),
                extensions: Default::default(),
            })
        };
        let chain = caps::MAX_LOCAL_TOKENS + 1;
        let interests = 4u64;
        let frame: alloc::vec::Vec<NetworkMessage> = (1..=interests).map(interest).collect();
        let written = Recorder::default();
        TokenAnswers::new().answer_messages(&reg, &frame, &HashMap::new(), &written);
        let lines = written.take();
        assert_eq!(lines.len(), chain * interests as usize);
        for (n, answered) in lines.chunks(chain).enumerate() {
            let id = n as u64 + 1;
            assert_eq!(
                answered.last().map(String::as_str),
                Some(std::format!("final {id}").as_str()),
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
                            suffix_len: Default::default(),
                            suffix: Default::default(),
                        }),
                    })
                    .into(),
                },
            ),
            extensions: Default::default(),
        };

        let written = Recorder::default();
        TokenAnswers::new().answer(
            &reg,
            &interest,
            crate::wireexpr_resolve::MappingSpaces::with_own(&peer, &own),
            &written,
        );

        assert_eq!(
            written.take(),
            ["token 1 ours/tok 42", "final 42"],
            "exactly the `ours/tok` token -- the interest resolved in OUR space; \
             token 2 would mean it was resolved out of the peer's space",
        );
    }

    /// ANTI-VACUITY twin: with only the peer's space the same Interest
    /// resolves nothing, so NO token is replayed and nothing is written.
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
                            suffix_len: Default::default(),
                            suffix: Default::default(),
                        }),
                    })
                    .into(),
                },
            ),
            extensions: Default::default(),
        };

        let written = Recorder::default();
        TokenAnswers::new().answer(&reg, &interest, &peer, &written);

        assert!(
            written.take().is_empty(),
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
