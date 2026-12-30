// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which keyexpr a §5.16 enforcer governs for a given message — the resolver
//! every [`InterceptorContext::full_keyexpr`](super::InterceptorContext::full_keyexpr)
//! implementation delegates to, and the readers that find a `Declare`'s keyexpr
//! in whichever field its body carries it.
//!
//! R2702 — these lived in the routing module until this round, and the move
//! is the point rather than tidying. The §5.16 module was gated
//! `#[cfg(feature = "routing-peer")]`, and this was the ONLY thing making that
//! gate true: nothing else under `interceptor/` names a routing type, but the
//! enforcer's own keyexpr resolver sat inside a routing module, so the seam
//! could not compile without one. `access-acl`'s residual has said for many
//! rounds that wz "gates the whole engine behind a routing build" while upstream
//! installs its interceptors with no mode branch
//! (`zenoh/src/net/routing/dispatcher/tables.rs` @ `interceptors: interceptor_factories(config)?`);
//! this file is where that stopped being true.
//!
//! The dependency direction is the one that was wrong before, not a new one. A
//! forwarder is a CONSUMER of the §5.16 seam — it holds the chains, builds them
//! and implements [`InterceptorSink`](super::InterceptorSink) — so a forwarder
//! importing the seam's resolver adds no edge, while the seam importing the
//! forwarder's was an edge from a thing to one of its own consumers.

use alloc::string::String;

use hashbrown::HashMap;

#[cfg(feature = "routing-peer")]
use wz_codecs::wireexpr::WireexprOwned;
use wz_session_core::judged::{JudgedFacts, JudgedKind};
#[cfg(feature = "routing-peer")]
use wz_session_core::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant};
use wz_session_core::wireexpr_resolve::MappingSpaces;

/// Resolve the GOVERNED keyexpr a §5.16 ACL enforcer gates for the message of `facts`,
/// alias-aware against `keyexpr_table` — the SSOT every
/// `InterceptorContext::full_keyexpr` delegates to. The key is the one the facts hold
/// ([`JudgedFacts::key`]): Push / Request / Response carry it inline; a declaration of a
/// subscriber, a queryable or a token carries it inline and its retraction in the optional
/// `ext_wire_expr`; an `Interest` carries it in its (mode != Final) body; any other kind — an
/// alias declaration, the keyless `ResponseFinal`, an `Oam` — carries no governed keyexpr and
/// answers `None`.
///
/// `None` is NOT an admit verdict: an ungoverned kind admits because
/// `acl_action` (`access_control`) returns no action for it,
/// BEFORE the enforcer asks for a keyexpr at all — a governed kind that lands
/// here on `None` (an undeclared expr-id, or the empty wireexpr of a synthesized
/// timeout `Err`) is DENIED, as in every governed zenoh arm. The ONE exception is
/// an INGRESS undeclare, which zenoh deliberately admits when its `ext_wire_expr`
/// is unset; the enforcer owns that asymmetry, not this resolver, because it
/// depends on the flow. A retraction whose peer omitted the extension holds no key, which is that
/// absent field (zenoh's `access_control.rs:472-485` admits it on ingress, `:762-776` denies it
/// on egress).
///
/// The peer-only form: what the routing forwarders call, each holding one face's table. A
/// session that holds both spaces calls [`resolve_governed_keyexpr_in`].
pub fn resolve_governed_keyexpr(
    facts: &JudgedFacts<'_>,
    keyexpr_table: &HashMap<u64, String>,
) -> Option<String> {
    resolve_governed_keyexpr_in(facts, MappingSpaces::peer_only(keyexpr_table))
}

/// [`resolve_governed_keyexpr`] against BOTH id spaces, for a session that holds both.
///
/// The mapping bit of a wire expression names a space RELATIVE TO THE SENDER: `M=1`
/// (`WireexprLocal`) is the sender's, `M=0` (`WireexprNonlocal`) the receiver's.
/// [`MappingSpaces`] is laid out from the receiver's point of view (`peer` answers `M=1`), so
/// the caller of an EGRESS verdict, where the sender is this node, hands over its own table in
/// the `peer` slot and the peer's in the `own` one. Getting that backwards is not a missed
/// match, it is a denial: a governed message whose key cannot be resolved is refused (see
/// above), so an egress policy that read our aliases out of the peer's table refused every put
/// on a declared key, the key the policy names or not.
pub fn resolve_governed_keyexpr_in<
    PS: wz_session_core::bounded::Storage,
    OS: wz_session_core::bounded::Storage,
>(
    facts: &JudgedFacts<'_>,
    spaces: MappingSpaces<'_, PS, OS>,
) -> Option<String> {
    // An Interest carries its keyexpr in the body zenoh writes only when the mode is not Final
    // (`zenoh-codec network/interest.rs:69-73`), so a Final Interest holds no key, and is
    // ungoverned at the action arm, the same place zenoh leaves it unfiltered.
    let spaces = match facts.kind() {
        JudgedKind::Push(_) | JudgedKind::Request(_) | JudgedKind::Response(_) => spaces,
        _ => spaces.in_declarations(),
    };
    facts.key()?.resolve_in(spaces)
}

/// The keyexpr `Wireexpr` a `DeclareSubscriber` declares interest in — `None` for
/// a non-subscriber Declare body. Returns the raw `Wireexpr` (literal OR aliased)
/// so the caller resolves it against the inbound face's alias table (B1b), rather
/// than a pre-resolved literal string.
#[cfg(feature = "routing-peer")]
pub fn declare_subscriber_wireexpr(declare: &DeclareOwned) -> Option<&WireexprOwned> {
    match &declare.body {
        DeclareOwnedVariant::CodecZenohDeclSubscriber(sub) => Some(&sub.keyexpr),
        _ => None,
    }
}

/// The keyexpr `Wireexpr` a `DeclareQueryable` declares interest in — `None` for
/// a non-queryable Declare body. The query-plane twin of
/// [`declare_subscriber_wireexpr`]; returns the raw `Wireexpr` (literal OR
/// aliased) so the caller resolves it against the inbound face's alias table
/// (B1b), exactly as the subscriber side.
#[cfg(feature = "routing-peer")]
pub fn declare_queryable_wireexpr(declare: &DeclareOwned) -> Option<&WireexprOwned> {
    match &declare.body {
        DeclareOwnedVariant::CodecZenohDeclQueryable(q) => Some(&q.keyexpr),
        _ => None,
    }
}
