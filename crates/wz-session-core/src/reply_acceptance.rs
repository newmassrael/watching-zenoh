// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The requester-side reply-keyexpr contract: which replies a pending z_get
//! is willing to deliver to its caller.
//!
//! zenoh states this as a GUARANTEE of `get()` itself — "Unless explicitly
//! requested via `accept_replies`, replies are guaranteed to have key
//! expressions that match the requested selector"
//! (`zenoh/src/api/session.rs:1181`) — and enforces it in the response
//! dispatcher: `if c && !query.key_expr.intersects(&key_expr) { .. return }`
//! where `c` is `!query.parameters.reply_key_expr_any()`
//! (`zenoh/src/api/session.rs:2845-2854`). zenoh-pico enforces the same rule
//! at the same place, `if (!pen_qry->_anyke && !_z_keyexpr_intersects(
//! &pen_qry->_key, keyexpr))` (`vendor/zenoh-pico/src/session/query.c:121`),
//! and does so BEFORE its consolidation step (`:130`) — which is what pins the
//! ordering wz uses: the acceptance gate runs at the pending-table fan, ahead
//! of the `crate::reply_sink::ConsolidatingSink` decorator, so a reply the
//! caller may not see cannot displace one it may.
//!
//! WHY THE STATE IS THE SELECTOR PARAMETERS AND NOT A SEPARATE FLAG. `_anyke`
//! is not a wire field. Both upstreams carry the opt-out as a bare selector
//! PARAMETER ([`crate::selector_params::ANYKE_PARAM`]) so that ONE value
//! answers both sides of the exchange: the responder learns it by parsing the
//! parameters it received, and the requester's own gate reads the same list
//! back. pico spells the derivation out —
//! `pq->_anyke = _anyke_in_parameters || _anyke_option`
//! (`vendor/zenoh-pico/src/net/primitives.c:598`) — so a caller that wrote
//! `_anyke` into its parameters by hand and one that asked for
//! `ReplyKeyExpr::Any` are the same caller. Deriving the mode from the
//! parameters rather than storing a second flag is what keeps them so.
//!
//! (The two names above are code spans, not intra-doc links, and so are the
//! ones below: a `//!` module doc paired with a `///` doc on the `pub mod`
//! declaration resolves its links in the DECLARATION's scope, where this
//! module's own items are not named — the R311y819 / R311y825 C1bz class.)
//!
//! Err replies are NEVER gated, on either upstream: zenoh's `ResponseBody::Err`
//! arm calls the callback directly and never reaches the intersection check
//! (`session.rs:2790-2825`), and it cannot — an Err result carries no keyexpr
//! of its own to test. See `ReplyAcceptanceStored::admits`.

use core::fmt;

use crate::bounded::{KeyMaker, KeyUnkept, Profile, Storage};
use crate::keyexpr_match;
use crate::reply_sink::{ReplyKind, ReplyView};

/// The kind of reply key expressions a get accepts. Mirrors zenoh's
/// `ReplyKeyExpr` (`zenoh/src/api/query.rs:195-201`) and pico's
/// `z_reply_keyexpr_t` (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h`).
///
/// [`Self::MatchingQuery`] is the default on BOTH upstreams and is the one wz
/// inherits: a caller who asks for nothing gets the guarantee.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum ReplyKeyExpr {
    /// `Z_REPLY_KEYEXPR_ANY` — deliver every reply correlated to the request
    /// id, whatever it is keyed on. The opt-out, and it must be REQUESTED:
    /// it travels as the bare `_anyke` selector parameter so the responder
    /// side stops refusing such replies too.
    Any,
    /// `Z_REPLY_KEYEXPR_MATCHING_QUERY` — deliver only replies whose keyexpr
    /// intersects the queried keyexpr. The default.
    #[default]
    MatchingQuery,
}

impl ReplyKeyExpr {
    /// Read the mode a selector-parameter list expresses. The presence of the
    /// bare [`crate::selector_params::ANYKE_PARAM`] token is the whole
    /// encoding — pico's `_z_parameters_has_anyke`, zenoh's
    /// `Parameters::reply_key_expr_any`.
    pub fn from_parameters(parameters: &str) -> Self {
        if crate::selector_params::has_param(parameters, crate::selector_params::ANYKE_PARAM) {
            Self::Any
        } else {
            Self::MatchingQuery
        }
    }

    /// The mode an inbound query's raw selector parameters express: the one
    /// reading every responder builds its gate from.
    ///
    /// Parameters that are not UTF-8 read as [`Self::MatchingQuery`] whatever
    /// bytes they hold. zenoh's selector parameters are a `String`, so a peer
    /// following it cannot send them, and the opt-out is something a querier
    /// must say plainly; a byte list that merely contains the token is not
    /// read as saying it.
    pub fn from_parameter_bytes(parameters: Option<&[u8]>) -> Self {
        parameters
            .and_then(|bytes| core::str::from_utf8(bytes).ok())
            .map_or(Self::MatchingQuery, Self::from_parameters)
    }

    /// The mode an inbound query's raw selector parameters express in `dialect`: zenoh's reading
    /// ([`Self::from_parameter_bytes`]) or zenoh-pico's, which takes only the bare token, bounded
    /// by the list's ends or its separator, in the list's bytes
    /// ([`crate::selector_params::has_bare_flag`]).
    pub fn from_parameter_bytes_in(dialect: ReplyKeyDialect, parameters: Option<&[u8]>) -> Self {
        match dialect {
            ReplyKeyDialect::Zenoh => Self::from_parameter_bytes(parameters),
            ReplyKeyDialect::Pico => {
                if parameters.is_some_and(|bytes| {
                    crate::selector_params::has_bare_flag(
                        bytes,
                        crate::selector_params::ANYKE_PARAM,
                    )
                }) {
                    Self::Any
                } else {
                    Self::MatchingQuery
                }
            }
        }
    }
}

/// How a session reads which reply keys a query accepts: a fact of the API a program asks
/// through, stated by that API's open and moved by no configuration, so the session's own gates
/// judge as the API promises and no door judges again.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum ReplyKeyDialect {
    /// zenoh's, the zenoh-c ABI's and the Rust API's: `_anyke` present in a list that is text,
    /// with or without a value (`zenoh/src/api/selector.rs` @
    /// `self.contains_key(REPLY_KEY_EXPR_ANY_SEL_PARAM)`), and a liveliness get's replies handed
    /// on with no key judged (`zenoh/src/api/session.rs` @
    /// `if let Some(query) = state.liveliness_queries.get(&interest_id) {`).
    #[default]
    Zenoh = 0,
    /// zenoh-pico's, the pico ABI's: the bare token alone in the list's bytes
    /// (`vendor/zenoh-pico/src/utils/query_params.c` @ `bool _z_parameters_has_anyke(`), and each
    /// token a liveliness get receives judged against the get's key
    /// (`vendor/zenoh-pico/src/session/liveliness.c` @
    /// `if (!_z_keyexpr_intersects(&pq->_key, &ke)) {`).
    Pico,
}

impl ReplyKeyDialect {
    /// The replies a liveliness get accepts: every token, where zenoh hands each on unjudged, and
    /// only those under the asked key, where zenoh-pico judges each one.
    pub const fn snapshot_accepts(self) -> ReplyKeyExpr {
        match self {
            Self::Zenoh => ReplyKeyExpr::Any,
            Self::Pico => ReplyKeyExpr::MatchingQuery,
        }
    }
}

/// What a pending registration is told about the query it belongs to, borrowed
/// at the call. The owned counterpart lives inside the pending entry
/// (`ReplyAcceptanceStored`, private); the borrowed/owned split is the R311y808 shape
/// — the caller states a policy, the table decides how to keep it.
///
/// Registration takes this by value and REQUIRES it: there is no shorter
/// overload that skips the gate. A caller that genuinely accepts anything says
/// [`Self::Any`], and that reads as the decision it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplyAcceptance<'a> {
    /// No keyexpr gate — [`ReplyKeyExpr::Any`].
    Any,
    /// Gate every Put / Del reply on intersection with this keyexpr —
    /// [`ReplyKeyExpr::MatchingQuery`], the upstream default.
    Matching(&'a str),
}

impl<'a> ReplyAcceptance<'a> {
    /// Resolve `(queried keyexpr, mode)` into the policy the pending table
    /// stores. The one place the two axes meet, so a caller cannot pair
    /// [`ReplyKeyExpr::Any`] with a keyexpr and expect the keyexpr to matter.
    pub fn for_query(keyexpr: &'a str, mode: ReplyKeyExpr) -> Self {
        match mode {
            ReplyKeyExpr::Any => Self::Any,
            ReplyKeyExpr::MatchingQuery => Self::Matching(keyexpr),
        }
    }

    /// The stored form, its keyexpr made in `keys` ([`Storage::Keys`]), or
    /// [`crate::registry_error::RegisterError::KeyexprTooLong`] when the queried keyexpr is
    /// longer than `key_quota` admits, the session's `MAX_KEYEXPR_BYTES`, or than
    /// [`crate::caps::MAX_KEYEXPR_BYTES`] on a no-alloc backing, and
    /// [`crate::registry_error::RegisterError::TableFull`] when `keys` has no room for it.
    ///
    /// Refusing is the only sound answer there: a truncated keyexpr would gate
    /// on a DIFFERENT expression than the one queried, and would do it in the
    /// dropping direction — silently withholding replies the caller is owed.
    /// The subscriber / queryable registries already refuse an over-long
    /// pattern at register time for the same reason.
    pub(crate) fn store<P: Storage>(
        self,
        keys: &P::Keys,
        key_quota: crate::limits::MaxKeyexprBytesHeld,
    ) -> Result<ReplyAcceptanceStored<P>, crate::registry_error::RegisterError> {
        let keyexpr = match self {
            Self::Any => None,
            Self::Matching(keyexpr) => {
                if !key_quota.admits(keyexpr.len()) {
                    return Err(crate::registry_error::RegisterError::KeyexprTooLong);
                }
                Some(keys.key(keyexpr).map_err(|unkept| match unkept {
                    KeyUnkept::TooLong => crate::registry_error::RegisterError::KeyexprTooLong,
                    KeyUnkept::NoRoom => crate::registry_error::RegisterError::TableFull,
                })?)
            }
        };
        Ok(ReplyAcceptanceStored { keyexpr })
    }
}

/// The owned policy a [`crate::reply::ReplyRegistry`] pending entry keeps —
/// pico's `_z_pending_query_t::{_key, _anyke}` pair: the expression the query was
/// asked under, or none for `_anyke`.
///
/// The key is the one the storage policy keeps ([`Storage::Key`]): on the lent
/// policy the place of a block of the session's key arena, so a pending get takes
/// the bytes of its key and not a buffer of the longest one. `Any` takes no key at
/// all, which is also why this is not the `enum { Any, Matching(..) }` the first cut
/// was: with a key inline in the row that enum's variants differed by a whole buffer
/// (`clippy::large_enum_variant` on the build without `alloc`).
pub(crate) struct ReplyAcceptanceStored<P: Storage = Profile> {
    /// pico's `_key` — the expression the query was asked under; `None` is pico's
    /// `_anyke`, [`ReplyKeyExpr::Any`].
    keyexpr: Option<P::Key>,
}

impl<P: Storage> fmt::Debug for ReplyAcceptanceStored<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplyAcceptanceStored")
            .field("keyexpr", &self.keyexpr)
            .finish()
    }
}

impl<P: Storage> ReplyAcceptanceStored<P> {
    /// Whether this pending registration may deliver `reply` to its caller.
    ///
    /// Three arms, and the Err one is not an afterthought: an Err reply is
    /// admitted unconditionally because upstream admits it unconditionally.
    /// zenoh reaches its callback from a disjoint `ResponseBody::Err` arm that
    /// never runs the intersection test, and an Err result has no keyexpr to
    /// test against in the first place — gating it would invent a refusal
    /// neither upstream performs and would swallow the error a caller is
    /// waiting on.
    pub(crate) fn admits(&self, reply: &dyn ReplyView) -> bool {
        admits_reply(self.keyexpr.as_deref(), reply)
    }
}

/// Whether a get whose replies must intersect `gate` admits `reply`, `None` being pico's
/// `_anyke`: the rule of [`ReplyAcceptanceStored::admits`], over a key however the get keeps it.
pub fn admits_reply(gate: Option<&str>, reply: &dyn ReplyView) -> bool {
    let Some(keyexpr) = gate else {
        return true;
    };
    if reply.kind() == ReplyKind::Err {
        return true;
    }
    reply_key_admitted(keyexpr, reply.keyexpr())
}

/// Whether a reply keyed `reply` belongs to a get asked under `gate`: a reply keyed with the
/// get's own text is covered with nothing split, as zenoh-pico compares the two texts before it
/// walks them (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `if ((left_len == right_len) && (strncmp(left_start, right_start, left_len) == 0)) {`): the
/// get's key was judged canon where it was asked, and a key in canon form intersects itself. Any
/// other is walked as [`reply_keyexpr_intersects`] walks it.
fn reply_key_admitted(gate: &str, reply: &str) -> bool {
    reply == gate || reply_keyexpr_intersects(gate, reply)
}

/// Does a reply keyed `reply` belong to a query asked under `query_keyexpr`?
///
/// INTERSECTION, never string equality. The keyexpr a query is asked under is
/// routinely a PATTERN (`a/**`) while its replies carry CONCRETE keys, so
/// equality would reject the ordinary wildcard case rather than an edge one.
/// Routed through the one matching SSOT ([`keyexpr_match`]) so this cannot
/// drift from the subscriber and queryable planes.
///
/// This is the SSOT `wz-capi-pico`'s C-ABI responder gate delegates to. Before
/// R311y833 that gate was a `pub(crate)` copy inside `wz-capi-pico`, which left
/// one codebase with two getters and opposite default behaviour: the C ABI
/// enforced the contract and the native Rust `Session::query` did not.
/// A query and a reply with no wildcard are compared as text and nothing is
/// split. Otherwise the query side is split into a STACK buffer rather than a
/// heap `Vec<&str>` so the gate stays `no_alloc`: this runs once per pending
/// entry per inbound reply, and a per-message allocation is not available on
/// the MCU profile at all. A query deeper than [`keyexpr_match::MAX_KEYEXPR_CHUNKS`] is
/// conservatively a non-match on that backing, the same rule every other scan
/// in [`keyexpr_match`] takes; the alloc backing grows past the bound.
pub fn reply_keyexpr_intersects(query_keyexpr: &str, reply: &str) -> bool {
    keyexpr_match::keyexpr_intersects_text(reply, query_keyexpr)
}

/// [`reply_keyexpr_intersects`] for a reply whose key was judged canon: a reply keyed with its
/// query's own text is covered with nothing split, since a key in canon form intersects itself;
/// any other is walked as [`reply_keyexpr_intersects`] walks it. A responder answers with the
/// query's own key more often than with any other.
pub fn canon_reply_intersects(
    query_keyexpr: &str,
    reply: crate::keyexpr_canon::CanonKey<'_>,
) -> bool {
    reply_key_admitted(query_keyexpr, reply.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selector_params::ANYKE_PARAM;

    /// A reply keyed with its query's own canon text is covered with no walk of either key, and
    /// any other reply is judged as [`reply_keyexpr_intersects`] judges it. Turned red by a
    /// shortcut that walks the equal text, or that answers another text as the walk does not.
    #[test]
    fn a_reply_keyed_as_its_query_is_covered_with_nothing_split() {
        use crate::keyexpr_canon::{CanonKey, KeyexprDialect};
        use crate::keyexpr_match::INTERSECT_WALKS;
        fn key(text: &str) -> CanonKey<'_> {
            CanonKey::judge(text, KeyexprDialect::Pico).expect("canon")
        }
        let walks = || INTERSECT_WALKS.with(|count| count.get());
        let before = walks();
        assert!(canon_reply_intersects("thr", key("thr")));
        assert!(canon_reply_intersects("demo/**", key("demo/**")));
        assert_eq!(walks(), before, "the query's own key is not walked");
        for (query, reply) in [
            ("demo/**", "demo/a/b"),
            ("demo/*", "demo/a"),
            ("demo/a", "demo/b"),
            ("demo/**", "other/a"),
        ] {
            assert_eq!(
                canon_reply_intersects(query, key(reply)),
                reply_keyexpr_intersects(query, reply),
                "{query} {reply}"
            );
        }
        assert!(walks() > before, "a reply keyed otherwise is walked");
    }

    /// A get admits a reply keyed with its own text before any walk, and refuses a key one chunk
    /// shorter or longer than the get's, or with another last chunk, in every dialect. Turned red
    /// by the shortcut left out (the get's own `**` text is walked), or by one that compares the
    /// shorter length only.
    #[test]
    fn a_get_admits_a_reply_keyed_with_its_own_text_before_the_walk() {
        use crate::keyexpr_match::INTERSECT_WALKS;
        let walks = || INTERSECT_WALKS.with(|count| count.get());
        let before = walks();
        assert!(reply_key_admitted("a/b", "a/b"));
        assert!(reply_key_admitted("demo/**", "demo/**"));
        assert_eq!(walks(), before, "the get's own text is not walked");
        assert!(!reply_key_admitted("a/b", "a/c"));
        assert!(!reply_key_admitted("a/b", "a"));
        assert!(!reply_key_admitted("a/b", "a/b/c"));
    }

    /// A key the get's text does not equal goes on to the walk, so a wildcard get admits a key
    /// it covers and refuses one it does not. Gated on the single wildcard: without it `*` is a
    /// literal chunk, a literal get intersects no key but its own text, and no build without a
    /// wildcard can tell the walk from the text comparison alone. Turned red by a gate that
    /// stops at the text comparison.
    #[cfg(feature = "keyexpr-wildcard-single")]
    #[test]
    fn a_reply_keyed_otherwise_goes_on_to_the_walk() {
        assert!(reply_key_admitted("a/*", "a/b"));
        assert!(!reply_key_admitted("a/*", "b/b"));
    }

    #[test]
    fn the_default_mode_is_the_guarantee_not_the_opt_out() {
        assert_eq!(ReplyKeyExpr::default(), ReplyKeyExpr::MatchingQuery);
    }

    /// Raw parameters read as their text does, an absent list keeps the
    /// guarantee, and a list that is not UTF-8 keeps it even when the token
    /// sits in it as a whole segment.
    #[test]
    fn raw_parameters_select_any_only_when_they_are_text_that_says_so() {
        assert_eq!(
            ReplyKeyExpr::from_parameter_bytes(Some(b"_max=5;_anyke".as_slice())),
            ReplyKeyExpr::Any
        );
        assert_eq!(
            ReplyKeyExpr::from_parameter_bytes(Some(b"_max=5".as_slice())),
            ReplyKeyExpr::MatchingQuery
        );
        assert_eq!(
            ReplyKeyExpr::from_parameter_bytes(None),
            ReplyKeyExpr::MatchingQuery
        );
        assert_eq!(
            ReplyKeyExpr::from_parameter_bytes(Some(b"\xff;_anyke".as_slice())),
            ReplyKeyExpr::MatchingQuery
        );
    }

    /// Each dialect reads the token as its API does: zenoh's takes `_anyke` with a value and
    /// refuses a list that is not text; zenoh-pico's takes only the bare token, in any bytes. Turned
    /// red by `from_parameter_bytes_in` reading one dialect for the other.
    #[test]
    fn each_dialect_reads_the_token_as_its_api_does() {
        use ReplyKeyDialect::{Pico, Zenoh};
        let read =
            |dialect, bytes: &[u8]| ReplyKeyExpr::from_parameter_bytes_in(dialect, Some(bytes));
        assert_eq!(read(Zenoh, b"_anyke=1"), ReplyKeyExpr::Any);
        assert_eq!(read(Pico, b"_anyke=1"), ReplyKeyExpr::MatchingQuery);
        assert_eq!(read(Zenoh, b"\xff;_anyke"), ReplyKeyExpr::MatchingQuery);
        assert_eq!(read(Pico, b"\xff;_anyke"), ReplyKeyExpr::Any);
        for dialect in [Zenoh, Pico] {
            assert_eq!(read(dialect, b"_max=5;_anyke"), ReplyKeyExpr::Any);
            assert_eq!(read(dialect, b"no_anyke"), ReplyKeyExpr::MatchingQuery);
            assert_eq!(read(dialect, b"_anykey=1"), ReplyKeyExpr::MatchingQuery);
            assert_eq!(
                ReplyKeyExpr::from_parameter_bytes_in(dialect, None),
                ReplyKeyExpr::MatchingQuery
            );
        }
        assert_eq!(ReplyKeyDialect::default(), Zenoh);
        assert_eq!(Pico.snapshot_accepts(), ReplyKeyExpr::MatchingQuery);
        assert_eq!(Zenoh.snapshot_accepts(), ReplyKeyExpr::Any);
    }

    /// zenoh-pico's scan for a bare `_anyke` as its source spells it
    /// (`vendor/zenoh-pico/src/utils/query_params.c` @ `bool _z_parameters_has_anyke(`): each
    /// occurrence of the token whose left is the list's start or a `;` and whose right is its end
    /// or a `;`, the search going on past the token and one byte more.
    fn pico_reads_anyke(list: &[u8]) -> bool {
        let token = ANYKE_PARAM.as_bytes();
        let mut start = 0usize;
        while let Some(found) = list[start..]
            .windows(token.len())
            .position(|window| window == token)
        {
            let at = start + found;
            let left = at == 0 || list[at - 1] == b';';
            let right = at + token.len() == list.len() || list[at + token.len()] == b';';
            if left && right {
                return true;
            }
            start = at + token.len() + 1;
            if start > list.len() {
                break;
            }
        }
        false
    }

    /// zenoh's reading: a list that is text, one of whose `;`-separated parameters has the key
    /// `_anyke`, with a value or none (`zenoh/src/api/selector.rs` @
    /// `self.contains_key(REPLY_KEY_EXPR_ANY_SEL_PARAM)`).
    fn zenoh_reads_anyke(list: &[u8]) -> bool {
        core::str::from_utf8(list).is_ok_and(|text| {
            text.split(';').any(|parameter| {
                parameter.split_once('=').map_or(parameter, |(key, _)| key) == ANYKE_PARAM
            })
        })
    }

    /// Each dialect accepts any key for exactly the lists its API does: over every list of up to
    /// five pieces drawn from the token, the separator, `=`, a letter and a byte that is not text,
    /// zenoh-pico's dialect reads `_anyke` where zenoh-pico's own scan finds it and zenoh's where
    /// zenoh's parameters hold the key, and the corpus holds lists where the two part. Turned red
    /// by a dialect that reads the other's rule, or a pico reading that takes a valued or embedded
    /// token.
    #[test]
    fn each_dialect_accepts_exactly_the_lists_its_api_does() {
        use ReplyKeyDialect::{Pico, Zenoh};
        const PIECES: [&[u8]; 5] = [b"_anyke", b";", b"=", b"x", b"\xff"];
        let mut list = [0u8; 30];
        let (mut pico_any, mut zenoh_any, mut parted) = (0u32, 0u32, 0u32);
        for pieces in 0..=5u32 {
            for mut code in 0..5u32.pow(pieces) {
                let mut len = 0usize;
                for _ in 0..pieces {
                    let piece = PIECES[(code % 5) as usize];
                    list[len..len + piece.len()].copy_from_slice(piece);
                    len += piece.len();
                    code /= 5;
                }
                let list = &list[..len];
                let (pico, zenoh) = (pico_reads_anyke(list), zenoh_reads_anyke(list));
                let read = |dialect| {
                    ReplyKeyExpr::from_parameter_bytes_in(dialect, Some(list)) == ReplyKeyExpr::Any
                };
                assert_eq!(read(Pico), pico, "zenoh-pico's reading of {list:?}");
                assert_eq!(read(Zenoh), zenoh, "zenoh's reading of {list:?}");
                pico_any += u32::from(pico);
                zenoh_any += u32::from(zenoh);
                parted += u32::from(pico != zenoh);
            }
        }
        assert!(pico_any > 0 && zenoh_any > 0 && parted > 0);
    }

    #[test]
    fn anyke_in_the_parameters_is_what_selects_any() {
        assert_eq!(
            ReplyKeyExpr::from_parameters(ANYKE_PARAM),
            ReplyKeyExpr::Any
        );
        assert_eq!(
            ReplyKeyExpr::from_parameters("_max=5;_anyke"),
            ReplyKeyExpr::Any
        );
        assert_eq!(
            ReplyKeyExpr::from_parameters("_max=5"),
            ReplyKeyExpr::MatchingQuery
        );
        assert_eq!(
            ReplyKeyExpr::from_parameters(""),
            ReplyKeyExpr::MatchingQuery
        );
        // The boundary rules are load-bearing: a parameter that merely
        // CONTAINS the token is not the flag.
        assert_eq!(
            ReplyKeyExpr::from_parameters("no_anyke"),
            ReplyKeyExpr::MatchingQuery
        );
        assert_eq!(
            ReplyKeyExpr::from_parameters("_anykey=1"),
            ReplyKeyExpr::MatchingQuery
        );
    }

    /// The literal case, true on EVERY subset: this is what the gate reduces to
    /// on a build that composes no wildcard atom at all.
    #[test]
    fn a_literal_query_intersects_only_its_own_key() {
        assert!(reply_keyexpr_intersects("demo/a", "demo/a"));
        assert!(!reply_keyexpr_intersects("demo/a", "demo/b"));
        assert!(!reply_keyexpr_intersects("demo/a", "other/a"));
    }

    /// The pattern case, and it is gated on the atoms that make a pattern a
    /// pattern — because on a build without them, it is NOT one.
    #[cfg(all(
        feature = "keyexpr-wildcard-double",
        feature = "keyexpr-wildcard-single"
    ))]
    #[test]
    fn a_pattern_query_intersects_a_concrete_reply() {
        assert!(reply_keyexpr_intersects("demo/**", "demo/a/b"));
        assert!(reply_keyexpr_intersects("demo/*", "demo/a"));
        assert!(!reply_keyexpr_intersects("demo/**", "other/a"));
    }

    /// R311y833 — THE COMPOSITION CONSEQUENCE, PINNED RATHER THAN LEFT SILENT.
    ///
    /// This gate judges a reply by THIS BUILD's matching rules, and a build that
    /// composes no `keyexpr-wildcard-double` has no `**` arm at all
    /// (`keyexpr_match.rs:161`) — the token is an ordinary chunk. So a node
    /// configured without that atom, which nevertheless asks a peer for
    /// `demo/**`, will REFUSE the peer's perfectly correct `demo/a/b` reply.
    ///
    /// That is deliberate and consistent rather than an oversight: the same
    /// narrowing already governs every other plane in such a build — its own
    /// subscribers on `demo/**` do not fire either, and its queryable table does
    /// not match. A gate that used wider rules than the rest of the build would
    /// admit replies that build considers unrelated, and would link the very
    /// matcher the atom exists to leave out. It IS a real divergence from
    /// upstream, which has no such axis, and it is named here rather than in
    /// prose so a future round finds it as a failing assertion if the semantics
    /// move.
    #[cfg(not(feature = "keyexpr-wildcard-double"))]
    #[test]
    fn without_the_wildcard_atom_a_double_star_query_is_a_literal_key() {
        assert!(!reply_keyexpr_intersects("demo/**", "demo/a/b"));
        assert!(reply_keyexpr_intersects("demo/**", "demo/**"));
    }

    #[test]
    fn for_query_drops_the_keyexpr_when_the_mode_is_any() {
        assert_eq!(
            ReplyAcceptance::for_query("demo/**", ReplyKeyExpr::Any),
            ReplyAcceptance::Any
        );
        assert_eq!(
            ReplyAcceptance::for_query("demo/**", ReplyKeyExpr::MatchingQuery),
            ReplyAcceptance::Matching("demo/**")
        );
    }
}
