// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.21 routing-namespace — the per-participant keyexpr namespace decorator,
//! the wz mirror of zenoh's `net/routing/namespace.rs` `Namespace` (egress) +
//! `ENamespace` (ingress) `Primitives`/`EPrimitives` decorator pair.
//!
//! A session configured with a non-wild `namespace` prefix publishes/declares
//! and receives keyexprs RELATIVE to that prefix: the application names bare
//! keyexprs (`foo/bar`) and the namespace (`myns`) is applied transparently —
//! `myns/foo/bar` on the wire, `foo/bar` to the app. zenoh installs the
//! decorator on the SESSION's own face at open (`api/session.rs:689-696`); wz
//! has no single `Primitives` trait, so the two halves are applied at the
//! participant's local-origin / local-delivery boundaries instead (see
//! [`apply_egress`] / [`NamespaceIngress`]). EGRESS is structurally safe against
//! the router forwarder: a relay is emitted through the shared
//! `SessionLinkActions::send_network_message` floor DIRECTLY, below the
//! per-participant egress seams, so it is never re-namespaced. INGRESS, however,
//! strips BEFORE the drive loop's `on_event` (which feeds the forwarder), so a
//! namespaced FORWARDING face would relay the already-stripped (relative)
//! keyexpr — i.e. the real safety invariant is that a namespaced face is NEVER a
//! forwarder face: a session is made in a namespace only by the client-open
//! helpers (`HalvesMaking::made_in`), and the router/peer face path makes none in one. Wiring the
//! multihat router (a future atom) must re-examine this strip-vs-forward ordering
//! before that invariant can be lifted.
//!
//! ## Egress ([`apply_egress`], the `Namespace` mirror)
//! Prepend the namespace to a LITERAL (`id == 0`) keyexpr, and to a
//! `DeclareKeyExpr` alias DEFINITION (always — the namespace must be baked into
//! the alias). An ALIASED (`id != 0`) non-`DeclareKeyExpr` use passes through:
//! its alias was already namespaced when its `DeclareKeyExpr` was sent. Mirrors
//! `handle_namespace_egress` (`namespace.rs:45-56`) +
//! `handle_declare_egress` (`namespace.rs:58-80`). `ResponseFinal` / undeclare-
//! keyexpr are left untouched, exactly as zenoh.
//!
//! ## Ingress ([`NamespaceIngress`], the `ENamespace` mirror — STATEFUL)
//! Strip the namespace from a literal inbound keyexpr; DROP a message whose
//! keyexpr is not under the namespace. Statefully (per zenoh `ENamespace`):
//! - `blocked_{subscribers,queryables,tokens,interests}` — the id of a DROPPED
//!   `Declare*` is remembered so its later id-only `Undeclare*` (wz undeclare
//!   bodies carry NO keyexpr) is also dropped, instead of leaking a phantom
//!   undeclare for an entity the local registry never saw declared.
//! - `incomplete` — a `DeclareKeyExpr` whose definition does not (yet) match
//!   the namespace is stored by id; a later aliased reference to it is
//!   reconstructed (`head + suffix`) and re-validated, and its `UndeclareKeyExpr`
//!   is correlated. Mirrors `incomplete_ingress_keyexpr_declarations`
//!   (`namespace.rs:127,150-188`).
//!
//! ## Mapping (Local/Nonlocal ↔ Sender/Receiver)
//! wz's wireexpr locality is the wire's `M` bit:
//! `WireexprLocal` (M=1) = rooted in the SENDER's own table = zenoh
//! `Mapping::Sender` (=1); `WireexprNonlocal` (M=0) = rooted in the receiver's
//! table = zenoh `Mapping::Receiver` (=0). The ingress strip-once branch keys
//! off this exactly as zenoh `handle_namespace_ingress` (`namespace.rs:150-188`):
//! a Receiver(Nonlocal)-mapped alias references OUR (already-relative) table and
//! passes through unstripped; only a Sender(Local)-mapped alias consults the
//! `incomplete` reconstruction path.
//!
//! @verbatim is treated as ordinary throughout (the [`crate::keyexpr_prefix`]
//! strip is @-blind, consistent with the rest of the wz keyexpr stack).

use alloc::string::{String, ToString as _};

use sce_forge_runtime::codec::{CodecError, Maybe, Text};

use crate::entropy::{EntropySource, EntropyUnavailable};
use crate::interest_build::{interest_body, interest_body_mut};
use crate::keyexpr_prefix::{strip_nonwild_prefix, OwnedNonWildKeyExpr};
use crate::limit_binding::Quota;
use crate::limits::SessionLimits;
use crate::network_message::NetworkMessage;
use crate::table_hasher::{TableHasher, TableMap, TableSet};
use wz_codecs::wireexpr::{WireexprFrom, WireexprOwned, WireexprOwnedVariant, WireexprStorage};
#[cfg(feature = "codec-frame")]
use wz_codecs::wireexpr::{WireexprView, WireexprViewVariant};
use wz_codecs::wireexpr_local::WireexprLocalSuffixField;
use wz_codecs::wireexpr_nonlocal::WireexprNonlocalSuffixField;

/// The Interest outer-header `C` (Current) / `F` (Future) mode bits
/// (`interest_build.rs:43-44`). `Final` is `C == 0 && F == 0` — no enum exists,
/// so the mode is read off these bits.
const INTEREST_C: u8 = 0x20;
const INTEREST_F: u8 = 0x40;

/// R2220 — the interest BODY header's `M` bit: the wireexpr mapping the sender
/// used, `1` = Local (Sender-mapped). `interest_body.scxml` declares it
/// (`<sce:flag name="M" bit="6"/>`) and zenoh-pico's `_z_interest_encode` sets
/// it from `_z_wireexpr_is_local`; it is read here because the generated decoder
/// does not dispatch the wireexpr variant on it — see
/// [`NamespaceIngress::strip_mapped`].
///
/// Distinct byte from [`INTEREST_C`] / [`INTEREST_F`], which are the OUTER
/// interest header's mode bits. Same numeric value as `INTEREST_F` and a
/// different field: naming it separately is what stops the two being confused.
const INTEREST_BODY_M: u8 = 0x40;

/// Read `(id, suffix)` from a wireexpr regardless of Local/Nonlocal arm.
///
/// Generic over the storage profile (R3011): a namespace decorates messages of
/// both planes, and a `Declare`'s key expression is on the default profile while
/// a `Push`'s is on [`WireStorage`](crate::wire::WireStorage).
fn id_suffix<S: WireexprStorage>(we: &WireexprOwned<S>) -> (crate::wire_id::ExprId, Option<&str>) {
    match &we.body {
        WireexprOwnedVariant::WireexprLocal(a) => (
            a.id,
            a.suffix
                .as_option()
                .map(|s| s.as_text().into_inner().as_str()),
        ),
        WireexprOwnedVariant::WireexprNonlocal(a) => (
            a.id,
            a.suffix
                .as_option()
                .map(|s| s.as_text().into_inner().as_str()),
        ),
    }
}

/// `true` iff the wireexpr is Sender-mapped (Local arm, M=1). Receiver-mapped
/// (Nonlocal, M=0) references the receiver's own already-relative table.
fn is_sender_mapped<S: WireexprStorage>(we: &WireexprOwned<S>) -> bool {
    matches!(&we.body, WireexprOwnedVariant::WireexprLocal(_))
}

/// Overwrite a wireexpr to the LITERAL `suffix` (id forced to 0), keeping its
/// Local/Nonlocal arm. The keyexpr's suffix was already PRESENT (we only ever
/// rewrite a keyexpr that carried a literal suffix), so no owning-message
/// suffix-presence flag needs touching.
///
/// `LengthOutOfRange` for a suffix past the `u16` length the protocol bounds a
/// key expression's suffix at, and `CapacityExceeded` past what the message's
/// storage profile holds of one.
fn set_literal_suffix<S: for<'x> WireexprFrom<'x>>(
    we: &mut WireexprOwned<S>,
    suffix: String,
) -> Result<(), CodecError> {
    let text = Text::try_from(suffix.as_str())?;
    let len = suffix.len() as u64;
    match &mut we.body {
        WireexprOwnedVariant::WireexprLocal(a) => {
            a.suffix = Maybe::some(text.store::<S, WireexprLocalSuffixField>()?);
            a.id = 0;
            a.suffix_len = Maybe::some(len);
        }
        WireexprOwnedVariant::WireexprNonlocal(a) => {
            a.suffix = Maybe::some(text.store::<S, WireexprNonlocalSuffixField>()?);
            a.id = 0;
            a.suffix_len = Maybe::some(len);
        }
    }
    Ok(())
}

// ─────────────────────────── Egress (Namespace) ───────────────────────────

/// Apply the namespace prefix to an OUTBOUND message originated by this
/// participant — the `Namespace` egress decorator. Idempotent-safe: only a
/// literal (`id == 0`) keyexpr or a `DeclareKeyExpr` definition is rewritten;
/// an aliased use passes through unchanged.
pub fn apply_egress(ns: &OwnedNonWildKeyExpr, msg: &mut NetworkMessage) -> Result<(), CodecError> {
    match msg {
        #[cfg(feature = "codec-push")]
        NetworkMessage::Push(p) => apply_egress_push(ns, p)?,
        #[cfg(feature = "codec-request")]
        NetworkMessage::Request(r) => apply_egress_request(ns, r)?,
        #[cfg(feature = "codec-response")]
        NetworkMessage::Response(r) => apply_egress_response(ns, r)?,
        NetworkMessage::Interest(i) => apply_egress_interest(ns, i)?,
        #[cfg(feature = "codec-declare")]
        NetworkMessage::Declare(d) => apply_egress_declare(ns, d)?,
        // R2220 — the no-keyexpr messages, named rather than caught. `Oam` is a
        // control envelope upstream's `Primitives` has no method for at all;
        // `ResponseFinal` is a bare request-id and upstream leaves it
        // undecorated on purpose (`send_response_final` forwards untouched,
        // zenoh `net/routing/namespace.rs:111-113`); `Unknown` is a MID this
        // build cannot decode, so it holds bytes and no field to reach. Written
        // out so a new `NetworkMessage` variant is a COMPILE ERROR here rather
        // than a message that quietly leaves undecorated.
        #[cfg(feature = "codec-response-final")]
        NetworkMessage::ResponseFinal(_) => {}
        NetworkMessage::Oam(_) => {}
        NetworkMessage::Unknown { .. } => {}
    }
    Ok(())
}

/// The Push (`z_put` / `z_del`) egress rule — the SSOT for the
/// `NetworkMessage::Push` arm of [`apply_egress`], which a group's outbound
/// chokepoint applies to the owned message it sends as a link's does. Prefixes a LITERAL push
/// keyexpr; an aliased one (already namespaced at its declaration) passes
/// through. zenoh decorates `send_push` (`net/routing/namespace.rs:96`).
#[cfg(feature = "codec-push")]
pub fn apply_egress_push(
    ns: &OwnedNonWildKeyExpr,
    p: &mut crate::wire::PushOwned,
) -> Result<(), CodecError> {
    if let Some(new) = literal_prefix(ns, &p.keyexpr) {
        crate::push_build::set_push_keyexpr_literal(p, &new)?;
    }
    Ok(())
}

/// The Request (query) egress rule — the SSOT for the `NetworkMessage::Request`
/// arm of [`apply_egress`], a group's query among them since a multicast session issues
/// them (open-debt item 913). Prefixes a LITERAL
/// selector; an aliased one passes through. zenoh decorates the query
/// (`zenoh/src/net/routing/namespace.rs` @ `fn send_request(&self, msg: &mut Request) {`).
#[cfg(feature = "codec-request")]
pub fn apply_egress_request(
    ns: &OwnedNonWildKeyExpr,
    r: &mut crate::wire::RequestOwned,
) -> Result<(), CodecError> {
    if let Some(new) = literal_prefix(ns, &r.keyexpr) {
        crate::request_build::set_request_keyexpr_literal(r, &new)?;
    }
    Ok(())
}

/// The Response (query-reply) egress rule — the single SSOT for the
/// `NetworkMessage::Response` arm of [`apply_egress`] AND the dedicated reply
/// emit path ([`crate::session_actions`]'s `send_response`). Query replies do
/// NOT traverse the `send_network_message` floor (they flush through a separate
/// `dispatch_response` seam), so the decorator must hook there too; factoring
/// the rule here keeps both call sites byte-identical. zenoh decorates
/// `send_response` (`net/routing/namespace.rs:106-109`).
///
/// An error that names no key goes as it is: the namespace alone would be a key it does not name.
#[cfg(feature = "codec-response")]
pub fn apply_egress_response(
    ns: &OwnedNonWildKeyExpr,
    r: &mut crate::wire::ResponseOwned,
) -> Result<(), CodecError> {
    if names_no_key(r) {
        return Ok(());
    }
    if let Some(new) = literal_prefix(ns, &r.keyexpr) {
        crate::response_build::set_response_keyexpr_literal(r, &new)?;
    }
    Ok(())
}

/// Whether `response` is an error that names no key, as the one that tells a query's timeout is
/// (`build_response_timeout_err`). It is about the query its request id names and no key of any
/// namespace, so no namespace is put on it, and none drops it. A reply without a key is malformed,
/// and dropped as any key outside the namespace is. Upstream's session under a namespace drops the
/// error too (`zenoh/src/net/routing/namespace.rs` @
/// `self.handle_namespace_ingress(&mut msg.wire_expr, None)`), and its query ends with nothing
/// told where a node said why.
#[cfg(feature = "codec-response")]
fn names_no_key(response: &crate::wire::ResponseOwned) -> bool {
    matches!(
        response.body,
        crate::wire::ResponseOwnedVariant::CodecZenohErr(_)
    ) && matches!(id_suffix(&response.keyexpr), (0, None | Some("")))
}

/// The Interest egress rule — the SSOT for the `NetworkMessage::Interest` arm of
/// [`apply_egress`] AND the reconnect declaration replay
/// ([`crate::session_actions`]'s `replay_*`), which re-emits cached liveliness
/// interests via a direct `dispatch_interest` that bypasses the
/// `send_network_message` egress arm. Prefixes a LITERAL interest keyexpr; an
/// aliased one (already namespaced at its declaration) or a keyexpr-less
/// interest is left untouched.
pub fn apply_egress_interest(
    ns: &OwnedNonWildKeyExpr,
    i: &mut crate::transport_profile::owned::InterestOwned,
) -> Result<(), CodecError> {
    if let Some(we) =
        interest_body_mut(&mut i.header_c_or_f).and_then(|b| b.keyexpr.as_option_mut())
    {
        if let Some(new) = literal_prefix(ns, we) {
            set_literal_suffix(we, new)?;
        }
    }
    Ok(())
}

/// The literal-prefix egress rule: `Some(<ns>/<suffix>)` when the keyexpr is a
/// literal (`id == 0`), else `None` (an aliased use already carries the
/// namespace from its declaration). zenoh `handle_namespace_egress(.., false)`.
fn literal_prefix<S: WireexprStorage>(
    ns: &OwnedNonWildKeyExpr,
    we: &WireexprOwned<S>,
) -> Option<String> {
    let (id, suffix) = id_suffix(we);
    if id == 0 {
        Some(ns.prepend(suffix.unwrap_or("")))
    } else {
        None
    }
}

/// The Declare egress rule — the SSOT for the `NetworkMessage::Declare` arm of
/// [`apply_egress`] AND the reconnect declaration replay
/// ([`crate::session_actions`]'s `replay_*`), which re-emits cached declares via
/// a direct `dispatch_declare` that bypasses the `send_network_message` egress
/// arm (the cache holds the BARE keyexpr, so the replayed declare must be
/// re-decorated here). zenoh `handle_declare_egress`.
#[cfg(feature = "codec-declare")]
pub fn apply_egress_declare(
    ns: &OwnedNonWildKeyExpr,
    d: &mut crate::transport_profile::owned::DeclareOwned,
) -> Result<(), CodecError> {
    use crate::transport_profile::owned::DeclareOwnedVariant as DV;
    match &mut d.body {
        // DeclareKeyExpr definition: ALWAYS prepend (new_keyexpr_declare=true) —
        // the namespace must be baked into the alias so every later aliased use
        // is already relative. wz's DeclKexpr definition is a literal (id==0), so
        // forcing id=0 in set_literal_suffix is a no-op on the real shape.
        DV::CodecZenohDeclKexpr(m) => {
            let (_id, suffix) = id_suffix(&m.keyexpr);
            let new = ns.prepend(suffix.unwrap_or(""));
            set_literal_suffix(&mut m.keyexpr, new)?;
        }
        DV::CodecZenohDeclSubscriber(m) => {
            if let Some(new) = literal_prefix(ns, &m.keyexpr) {
                set_literal_suffix(&mut m.keyexpr, new)?;
            }
        }
        DV::CodecZenohDeclQueryable(m) => {
            if let Some(new) = literal_prefix(ns, &m.keyexpr) {
                set_literal_suffix(&mut m.keyexpr, new)?;
            }
        }
        DV::CodecZenohDeclToken(m) => {
            if let Some(new) = literal_prefix(ns, &m.keyexpr) {
                set_literal_suffix(&mut m.keyexpr, new)?;
            }
        }
        // R2220 — THE ONE ARM UPSTREAM HAS THAT THIS MATCH DID NOT. zenoh
        // decorates the retracted keyexpr a SOURCED `UndeclareQueryable` carries
        // in its `ext_wire_expr`
        // (`handle_namespace_egress(&mut m.ext_wire_expr.wire_expr, false)`,
        // zenoh `net/routing/namespace.rs:71-73`), and this match reached it
        // through a `_ => {}` whose comment said "Undeclares carry only an id
        // (no keyexpr)". That sentence is FALSE of this tree: a relay's retraction
        // puts a LITERAL keyexpr in exactly this extension
        // (`lent_control::LiteralKeyexpr`).
        DV::CodecZenohUndeclQueryable(m) => {
            // Read then write: `read_ext_keyexpr` borrows out of the extension
            // it is about to be replaced in.
            let literal = crate::declare_ext_keyexpr::read_ext_keyexpr(
                crate::held_list::HeldList::entries(&m.extensions),
            )
            .map(String::from);
            if let Some(literal) = literal {
                let prefixed = ns.prepend(&literal);
                crate::held_list::edit_chain(&mut m.extensions, |chain| match chain {
                    Some(exts) => {
                        crate::declare_ext_keyexpr::set_ext_keyexpr_literal(exts, &prefixed)
                    }
                    None => Ok(false),
                })??;
            }
        }
        // ⚠ THE ASYMMETRY IS UPSTREAM'S, and these arms are written out rather
        // than folded into a catch-all so that reading it is unavoidable.
        // `UndeclareSubscriber` and `UndeclareToken` carry the same
        // `ext_wire_expr` field upstream does, and upstream decorates NEITHER —
        // `DeclareBody::UndeclareSubscriber(_) => {}` and
        // `DeclareBody::UndeclareToken(_) => {}` (`namespace.rs:67, 79`), beside
        // the queryable arm that does. Matching it is not an endorsement: a
        // drop-in replacement is judged on the bytes it puts on the wire, and
        // decorating here would hand a stock zenoh peer a keyexpr its own
        // `ENamespace` does not strip (that ingress reads no extension at all).
        DV::CodecZenohUndeclSubscriber(_) | DV::CodecZenohUndeclToken(_) => {}
        // No keyexpr anywhere in the body: `UndeclareKeyExpr` is an id
        // (`namespace.rs:65`), `DeclareFinal` is empty (`:80`), and `Default` is
        // a MID this build does not name, which by definition has no field this
        // decorator could reach.
        DV::CodecZenohUndeclKexpr(_) | DV::CodecZenohDeclFinal(_) | DV::Default { .. } => {}
    }
    Ok(())
}

// ───────────────────────── Ingress (ENamespace) ──────────────────────────

/// A session's routing namespace: the prefix its keys carry on the wire, and the keys the tables
/// of its ingress ([`NamespaceIngress`]) hash the ids a remote chooses under, drawn once of the
/// session's entropy source, so that a remote cannot choose ids that share a hash and no table of
/// the session is seeded by anything but that source.
#[derive(Debug, Clone)]
pub struct Namespace {
    prefix: OwnedNonWildKeyExpr,
    keys: TableHasher,
}

impl Namespace {
    /// `prefix` with keys drawn of `entropy`, the session's source: a source that gives nothing
    /// makes no namespace, so a session that states one does not open without it.
    pub fn draw<E: EntropySource + ?Sized>(
        prefix: OwnedNonWildKeyExpr,
        entropy: &mut E,
    ) -> Result<Self, EntropyUnavailable> {
        Ok(Self::with_keys(prefix, TableHasher::draw(entropy)?))
    }

    /// `prefix` with `keys` a caller drew already.
    pub fn with_keys(prefix: OwnedNonWildKeyExpr, keys: TableHasher) -> Self {
        Self { prefix, keys }
    }

    /// The prefix the session's keys carry on the wire.
    pub fn prefix(&self) -> &OwnedNonWildKeyExpr {
        &self.prefix
    }

    /// The keys the ingress's tables hash a remote's ids under.
    pub fn keys(&self) -> &TableHasher {
        &self.keys
    }

    /// The prefix, the keys let go of.
    pub fn into_prefix(self) -> OwnedNonWildKeyExpr {
        self.prefix
    }
}

/// Stateful per-participant namespace INGRESS decorator — the `ENamespace`
/// mirror. Strips the namespace from inbound keyexprs and drops messages not
/// under the namespace, correlating id-only undeclares against the declares it
/// dropped. One instance per session (the same lifetime as the session's
/// `peer_keyexpr_table`); not `Clone` (it owns mutation-correlation state).
#[derive(Debug)]
pub struct NamespaceIngress {
    namespace: OwnedNonWildKeyExpr,
    // The Declare* blocked-id sets are consumed only by `declare_ingress`, so
    // they are `codec-declare`-gated — a namespace build without the declare
    // plane (e.g. a pure-pubsub data path) carries no dead correlation state.
    #[cfg(feature = "codec-declare")]
    blocked_subscribers: TableSet<u64>,
    #[cfg(feature = "codec-declare")]
    blocked_queryables: TableSet<u64>,
    #[cfg(feature = "codec-declare")]
    blocked_tokens: TableSet<u64>,
    // Interest correlation is always compiled (Interest is the unconditional
    // `NetworkMessage` variant).
    blocked_interests: TableSet<u64>,
    /// keyexpr-id → the unmatched literal of a `DeclareKeyExpr` whose definition
    /// did not match the namespace (zenoh `incomplete_ingress_keyexpr_declarations`).
    /// Read by the aliased-reference reconstruction path in [`Self::strip`]
    /// (always compiled); populated only by a `DeclareKeyExpr` definition
    /// (`codec-declare`).
    incomplete: TableMap<crate::wire_id::ExprId, String>,
    /// `MAX_REMOTE_DECLS` as the session's creator stated it: how many dropped declarations
    /// each `blocked_*` set of a declaration kind remembers, as many as the peer may hold open of
    /// one kind.
    #[cfg(feature = "codec-declare")]
    remote_decls: Quota,
    /// `MAX_INBOUND_SUB_INTERESTS` as stated: the dropped interests `blocked_interests` remembers.
    remote_interests: Quota,
    /// `MAX_PEER_KEYEXPR_ALIASES` as stated: the definitions `incomplete` parks.
    aliases: Quota,
}

/// Remember `id` in `set` where `quota` leaves room for one more, or where it is held already.
///
/// The sets grow on the heap, so the quota is compared whatever the build fixes. An id not
/// remembered leaves its message dropped all the same; its id-only withdrawal then reaches the
/// session's tables, which hold nothing under the id because its declaration never reached them,
/// as a declaration the session's own table refuses at its quota is withdrawn into nothing.
/// zenoh keeps these sets with no bound (`net/routing/namespace.rs`), and zenoh-pico has no
/// namespace to compare with.
fn remember(set: &mut TableSet<u64>, id: u64, quota: Quota) {
    if set.contains(&id) || quota.admits(set.len().saturating_add(1)) {
        set.insert(id);
    }
}

impl NamespaceIngress {
    /// Build the ingress decorator for `namespace`, its correlation held to the build's limits.
    pub fn new(namespace: Namespace) -> Self {
        Self::with_limits(namespace, &SessionLimits::BUILD)
    }

    /// Build the ingress decorator for `namespace`, its correlation held to `limits`: the
    /// `blocked_*` sets of declarations to `MAX_REMOTE_DECLS` each, `blocked_interests` to
    /// `MAX_INBOUND_SUB_INTERESTS` and `incomplete` to `MAX_PEER_KEYEXPR_ALIASES`.
    /// The sets and the map hash the ids a remote chooses under the namespace's keys.
    pub fn with_limits(namespace: Namespace, limits: &SessionLimits) -> Self {
        let Namespace { prefix, keys } = namespace;
        Self {
            #[cfg(feature = "codec-declare")]
            remote_decls: limits.max_remote_decls(),
            remote_interests: limits.max_inbound_sub_interests(),
            aliases: limits.max_peer_keyexpr_aliases(),
            namespace: prefix,
            #[cfg(feature = "codec-declare")]
            blocked_subscribers: TableSet::with_hasher(keys.clone()),
            #[cfg(feature = "codec-declare")]
            blocked_queryables: TableSet::with_hasher(keys.clone()),
            #[cfg(feature = "codec-declare")]
            blocked_tokens: TableSet::with_hasher(keys.clone()),
            blocked_interests: TableSet::with_hasher(keys.clone()),
            incomplete: TableMap::with_hasher(keys),
        }
    }

    /// Clear the per-peer CORRELATION state (the `blocked_*` id sets + the
    /// `incomplete` alias map) while KEEPING the namespace prefix. Called on a
    /// peer-IDENTITY reset that is NOT a full teardown: a unicast transport
    /// reopen ([`crate::session_actions`]'s `reset_for_reopen`) or a multicast
    /// re-JOIN to a known address with a NEW zid. After such a reset the remote
    /// re-handshakes with EMPTY declaration tables + a RESTARTED id space
    /// (handshake-scoped, exactly like the RX SN gate), so a stale `blocked_*`
    /// entry must not survive to swallow a re-declared entity's id-only
    /// `Undeclare*` (the multicast re-JOIN / unicast reopen twin of the
    /// `evict()` reset — the lifecycle gap the R311y107 session review found).
    /// The namespace itself is THIS node's config and is preserved.
    pub fn reset(&mut self) {
        #[cfg(feature = "codec-declare")]
        {
            self.blocked_subscribers.clear();
            self.blocked_queryables.clear();
            self.blocked_tokens.clear();
        }
        self.blocked_interests.clear();
        self.incomplete.clear();
    }

    /// Apply the ingress transform to an INBOUND message destined for this
    /// participant's local registries. Returns `false` when the message must be
    /// DROPPED (its keyexpr is not under the namespace, or it undeclares a
    /// previously-dropped declaration); the caller then skips local dispatch.
    pub fn apply(&mut self, msg: &mut NetworkMessage) -> bool {
        match msg {
            #[cfg(feature = "codec-push")]
            NetworkMessage::Push(p) => self.strip(&mut p.keyexpr, None),
            #[cfg(feature = "codec-request")]
            NetworkMessage::Request(r) => self.strip(&mut r.keyexpr, None),
            #[cfg(feature = "codec-response")]
            NetworkMessage::Response(r) => names_no_key(r) || self.strip(&mut r.keyexpr, None),
            NetworkMessage::Interest(i) => self.interest_ingress(i),
            #[cfg(feature = "codec-declare")]
            NetworkMessage::Declare(d) => self.declare_ingress(d),
            // R2220 — named, not caught, for [`apply_egress`]'s reason. Upstream
            // forwards `send_response_final` unstripped (zenoh
            // `net/routing/namespace.rs:279-281`), has no `EPrimitives` method
            // for `Oam` at all, and cannot see an `Unknown` MID. A new
            // `NetworkMessage` variant must be adjudicated here rather than
            // admitted by default — an admitted message is one this decorator
            // let past the namespace.
            #[cfg(feature = "codec-response-final")]
            NetworkMessage::ResponseFinal(_) => true,
            NetworkMessage::Oam(_) => true,
            NetworkMessage::Unknown { .. } => true,
        }
    }

    /// The core `handle_namespace_ingress` (`namespace.rs:150-188`): strip the
    /// namespace from one keyexpr in place, returning whether the message is
    /// kept. `decl_id` is `Some` only for a `DeclareKeyExpr` DEFINITION (so a
    /// non-matching definition is parked in `incomplete` by that id).
    fn strip<S: for<'x> WireexprFrom<'x>>(
        &mut self,
        we: &mut WireexprOwned<S>,
        decl_id: Option<crate::wire_id::ExprId>,
    ) -> bool {
        let sender = is_sender_mapped(we);
        self.strip_mapped(we, decl_id, sender)
    }

    /// [`Self::strip`] with the MAPPING supplied by the caller instead of read
    /// off the decoded variant.
    ///
    /// R2220 — this parameter exists because for ONE message the variant is not
    /// the truth. `out/wz-codecs/interest_body.rs:66` decodes the interest
    /// keyexpr as `Wireexpr::decode(cursor, .., 0x1u8)` — the variant tag is a
    /// LITERAL `Local`, where the six sibling codecs pass `(header >> 6) & 0x1`,
    /// their `M` bit. So every inbound interest keyexpr read back as
    /// Sender-mapped whatever the wire said, and upstream's first ingress rule —
    /// `if scope != EMPTY_EXPR_ID && mapping == Mapping::Receiver { return true }`
    /// (zenoh `net/routing/namespace.rs:149-151`) — was UNREACHABLE for
    /// interests.
    ///
    /// The bit is not lost, only unread: `M` is bit 6 of the interest body's own
    /// header, and [`WireexprLocal`](wz_codecs::wireexpr_local::WireexprLocalOwned)
    /// and its Nonlocal twin decode the SAME three fields from the SAME bytes
    /// (`out/wz-codecs/wireexpr_local.rs:45-70` against
    /// `wireexpr_nonlocal.rs`), so the mis-tagged variant corrupts no value — it
    /// only forgets which table the id belongs to. Reading `M` here recovers
    /// exactly that, with no change to the pinned codegen.
    fn strip_mapped<S: for<'x> WireexprFrom<'x>>(
        &mut self,
        we: &mut WireexprOwned<S>,
        decl_id: Option<crate::wire_id::ExprId>,
        sender: bool,
    ) -> bool {
        let (id, suffix_opt) = id_suffix(we);
        // id != 0, Receiver(Nonlocal): an alias in OUR own table, already in
        // relative (stripped) form — pass through without re-stripping.
        if id != 0 && !sender {
            return true;
        }
        if id != 0 {
            // id != 0, Sender(Local): an optimized reference into the peer's
            // table. If the peer's defining DeclareKeyExpr was parked
            // (non-matching), reconstruct head+suffix and re-validate; otherwise
            // it was stripped at its definition, so the relative form passes.
            let suffix = suffix_opt.unwrap_or("");
            let Some(head) = self.incomplete.get(&id) else {
                return true;
            };
            if suffix.is_empty() {
                return false;
            }
            let mut combined = head.clone();
            combined.push_str(suffix);
            if set_literal_suffix(we, combined).is_err() {
                return false;
            }
            return self.strip(we, None);
        }
        // id == 0: a literal keyexpr — strip the namespace prefix.
        let key = suffix_opt.unwrap_or("");
        match strip_nonwild_prefix(key, self.namespace.as_nonwild()) {
            // A non-empty stripped tail is the relative keyexpr to deliver.
            Some(tail) if !tail.is_empty() => {
                let tail = tail.to_string();
                set_literal_suffix(we, tail).is_ok()
            }
            // An empty tail means the inbound keyexpr was the namespace plus a
            // trailing '/' (non-canonical) — drop rather than write back an
            // invalid empty keyexpr. wz does not validate inbound keyexpr
            // canonicity at decode (zenoh does, so its `ENamespace` never reaches
            // here); this is the wz robustness backstop. It is a malformed match,
            // not a namespace MISS, so it is never parked in `incomplete`.
            Some(_) => false,
            None => {
                // Not under the namespace. A non-matching DeclareKeyExpr
                // definition (Sender-mapped) is parked so later references to it
                // can be reconstructed; everything else is simply dropped.
                // Past MAX_PEER_KEYEXPR_ALIASES the definition is dropped unparked: a later
                // reference to its id names an alias the session's table never held, which
                // resolves to no key.
                if let (Some(mid), true) = (decl_id, sender) {
                    if self.incomplete.contains_key(&mid)
                        || self.aliases.admits(self.incomplete.len().saturating_add(1))
                    {
                        self.incomplete.insert(mid, key.to_string());
                    }
                }
                false
            }
        }
    }

    /// `handle_declare_ingress` (`namespace.rs:190-226`). A `Declare*` whose
    /// keyexpr is out of namespace is dropped AND its id recorded in the
    /// matching blocked set, so the later id-only `Undeclare*` (wz undeclare
    /// bodies carry no keyexpr) is correlated and dropped too.
    #[cfg(feature = "codec-declare")]
    fn declare_ingress(&mut self, d: &mut crate::transport_profile::owned::DeclareOwned) -> bool {
        use crate::transport_profile::owned::DeclareOwnedVariant as DV;
        match &mut d.body {
            DV::CodecZenohDeclKexpr(m) => {
                self.strip(&mut m.keyexpr, Some(crate::wire_id::declared_expr_id(m.id)))
            }
            // A parked (non-matching) DeclareKeyExpr's undeclare is dropped; one
            // that was stripped (not in `incomplete`) forwards. zenoh:
            // `remove(&id).is_none()`.
            DV::CodecZenohUndeclKexpr(m) => self
                .incomplete
                .remove(&crate::wire_id::declared_expr_id(m.id))
                .is_none(),
            DV::CodecZenohDeclSubscriber(m) => {
                let id = m.id;
                if self.strip(&mut m.keyexpr, None) {
                    true
                } else {
                    remember(&mut self.blocked_subscribers, id, self.remote_decls);
                    false
                }
            }
            DV::CodecZenohUndeclSubscriber(m) => !self.blocked_subscribers.remove(&m.id),
            DV::CodecZenohDeclQueryable(m) => {
                let id = m.id;
                if self.strip(&mut m.keyexpr, None) {
                    true
                } else {
                    remember(&mut self.blocked_queryables, id, self.remote_decls);
                    false
                }
            }
            DV::CodecZenohUndeclQueryable(m) => !self.blocked_queryables.remove(&m.id),
            DV::CodecZenohDeclToken(m) => {
                let id = m.id;
                if self.strip(&mut m.keyexpr, None) {
                    true
                } else {
                    remember(&mut self.blocked_tokens, id, self.remote_decls);
                    false
                }
            }
            DV::CodecZenohUndeclToken(m) => !self.blocked_tokens.remove(&m.id),
            // No keyexpr and no correlation: upstream admits both
            // (`DeclareBody::DeclareFinal(_) => true`, zenoh
            // `net/routing/namespace.rs:225`). `Default` is a MID this build
            // cannot name, so there is nothing to strip and nothing to block —
            // it is admitted for the same reason, and written out rather than
            // caught so a new sub-MID has to be adjudicated here.
            DV::CodecZenohDeclFinal(_) | DV::Default { .. } => true,
        }
    }

    /// `handle_interest_ingress` (`namespace.rs:228-242`). `Final` (C=0 && F=0,
    /// no keyexpr) correlates against `blocked_interests`; a non-final interest
    /// with a keyexpr strips+blocks; one without a keyexpr passes.
    ///
    /// R2220 — THE MAPPING IS READ FROM THE BODY HEADER, and the clause that
    /// used to stand here recorded why it could not be. That clause called this
    /// a "CODEC LIMITATION (not a logic gap)": the interest-keyexpr decoder
    /// hardcodes the wireexpr variant tag to Local, so every inbound interest
    /// keyexpr read back Sender-mapped and upstream's Receiver pass-through was
    /// unreachable. It also said closing it "needs the interest_body codegen to
    /// decode `M` (a separate codec atom)". That last part is FALSE, and the
    /// measurement is one line: `M` is bit 6 of the body's OWN header
    /// (`interest_body.scxml` declares `<sce:flag name="M" bit="6"/>`, and the
    /// generated `InterestBodyOwned` keeps that byte), so the bit the decoder
    /// declined to dispatch on is still in the struct this method holds. The
    /// two wireexpr arms decode identical fields from identical bytes, so the
    /// mis-tagged variant loses the mapping and nothing else. Reading it here
    /// makes [`Self::strip_mapped`]'s Receiver arm reachable for interests, with
    /// no change to the pinned `out/**` codegen.
    fn interest_ingress(&mut self, i: &mut crate::transport_profile::owned::InterestOwned) -> bool {
        let is_final = (i.header & INTEREST_C) == 0 && (i.header & INTEREST_F) == 0;
        if is_final {
            return !self.blocked_interests.remove(&i.interest_id);
        }
        let id = i.interest_id;
        // Read before the mutable borrow of the same body below. No body means no
        // keyexpr, so the mapping is never consulted; `true` is the value the decoded
        // variant would have reported anyway.
        let sender =
            interest_body(&i.header_c_or_f).is_none_or(|b| (b.header & INTEREST_BODY_M) != 0);
        match interest_body_mut(&mut i.header_c_or_f).and_then(|b| b.keyexpr.as_option_mut()) {
            Some(we) => {
                if self.strip_mapped(we, None, sender) {
                    true
                } else {
                    remember(&mut self.blocked_interests, id, self.remote_interests);
                    false
                }
            }
            None => true,
        }
    }
}

// The question the walk asks of each record lives with the walk, which asks it of a group
// member's declarations as well as of a namespace; a namespace answers it here.
#[cfg(feature = "codec-frame")]
pub use crate::lent_ingress::LentIngress;

/// [`NamespaceIngress::apply`] for a record read where its frame lies: a kept key expression
/// under the namespace is the range of the frame past the namespace and its `/`, which the view
/// is changed in place to name.
#[cfg(feature = "codec-frame")]
impl LentIngress for NamespaceIngress {
    fn push(&mut self, key: &mut WireexprView<'_>) -> bool {
        let sender = view_is_sender_mapped(key);
        self.strip_view(key, None, sender)
    }

    fn keyed(&mut self, key: &mut WireexprView<'_>) -> bool {
        let sender = view_is_sender_mapped(key);
        self.strip_view(key, None, sender)
    }

    #[cfg(feature = "codec-declare")]
    fn declare(&mut self, declare: &mut wz_codecs::declare::DeclareView<'_>) -> bool {
        self.declare_view_ingress(declare)
    }

    fn interest(&mut self, interest: &mut wz_codecs::interest::InterestView<'_>) -> bool {
        self.interest_view_ingress(interest)
    }
}

#[cfg(feature = "codec-frame")]
impl NamespaceIngress {
    /// [`Self::strip_mapped`] over a key expression read where its frame lies. A reference to a
    /// parked definition is put back together as the owned form does, and kept when the whole is
    /// under the namespace; its relative part then lies in the reference's own suffix, since a
    /// parked head never begins with the namespace and its `/`. One whose relative part would
    /// begin inside the parked head (a head with a wildcard that the namespace matches) has no
    /// range of the frame to name, and is dropped.
    fn strip_view<'f>(
        &mut self,
        we: &mut WireexprView<'f>,
        decl_id: Option<crate::wire_id::ExprId>,
        sender: bool,
    ) -> bool {
        let (id, suffix) = view_id_suffix(we);
        if id != 0 && !sender {
            return true;
        }
        if id != 0 {
            let suffix = suffix.unwrap_or("");
            let Some(head) = self.incomplete.get(&id) else {
                return true;
            };
            if suffix.is_empty() {
                return false;
            }
            let mut combined = head.clone();
            combined.push_str(suffix);
            let Some(tail) = strip_nonwild_prefix(&combined, self.namespace.as_nonwild()) else {
                return false;
            };
            // Where the relative part begins in the suffix: past the namespace in the combined key,
            // less the parked head; one that begins inside the head is no range of the suffix.
            let Some(at) = combined
                .len()
                .checked_sub(tail.len())
                .and_then(|stripped| stripped.checked_sub(head.len()))
            else {
                return false;
            };
            return match suffix.get(at..) {
                Some(rest) if !rest.is_empty() => set_view_suffix(we, rest),
                _ => false,
            };
        }
        let key = suffix.unwrap_or("");
        match strip_nonwild_prefix(key, self.namespace.as_nonwild()) {
            Some(tail) if !tail.is_empty() => set_view_suffix(we, tail),
            Some(_) => false,
            None => {
                if let (Some(mid), true) = (decl_id, sender) {
                    if self.incomplete.contains_key(&mid)
                        || self.aliases.admits(self.incomplete.len().saturating_add(1))
                    {
                        self.incomplete.insert(mid, key.to_string());
                    }
                }
                false
            }
        }
    }

    /// [`Self::declare_ingress`] over a Declare read where its frame lies.
    #[cfg(feature = "codec-declare")]
    fn declare_view_ingress(&mut self, d: &mut wz_codecs::declare::DeclareView<'_>) -> bool {
        use wz_codecs::declare::DeclareViewVariant as DV;
        match &mut d.body {
            DV::CodecZenohDeclKexpr(m) => {
                let sender = view_is_sender_mapped(&m.keyexpr);
                let id = crate::wire_id::declared_expr_id(m.id);
                self.strip_view(&mut m.keyexpr, Some(id), sender)
            }
            DV::CodecZenohUndeclKexpr(m) => self
                .incomplete
                .remove(&crate::wire_id::declared_expr_id(m.id))
                .is_none(),
            DV::CodecZenohDeclSubscriber(m) => {
                let sender = view_is_sender_mapped(&m.keyexpr);
                if self.strip_view(&mut m.keyexpr, None, sender) {
                    true
                } else {
                    remember(&mut self.blocked_subscribers, m.id, self.remote_decls);
                    false
                }
            }
            DV::CodecZenohUndeclSubscriber(m) => !self.blocked_subscribers.remove(&m.id),
            DV::CodecZenohDeclQueryable(m) => {
                let sender = view_is_sender_mapped(&m.keyexpr);
                if self.strip_view(&mut m.keyexpr, None, sender) {
                    true
                } else {
                    remember(&mut self.blocked_queryables, m.id, self.remote_decls);
                    false
                }
            }
            DV::CodecZenohUndeclQueryable(m) => !self.blocked_queryables.remove(&m.id),
            DV::CodecZenohDeclToken(m) => {
                let sender = view_is_sender_mapped(&m.keyexpr);
                if self.strip_view(&mut m.keyexpr, None, sender) {
                    true
                } else {
                    remember(&mut self.blocked_tokens, m.id, self.remote_decls);
                    false
                }
            }
            DV::CodecZenohUndeclToken(m) => !self.blocked_tokens.remove(&m.id),
            DV::CodecZenohDeclFinal(_) | DV::Default { .. } => true,
        }
    }

    /// [`Self::interest_ingress`] over an Interest read where its frame lies: the mapping is read
    /// off the body's own header, as there.
    fn interest_view_ingress(&mut self, i: &mut wz_codecs::interest::InterestView<'_>) -> bool {
        let is_final = (i.header & INTEREST_C) == 0 && (i.header & INTEREST_F) == 0;
        if is_final {
            return !self.blocked_interests.remove(&i.interest_id);
        }
        let id = i.interest_id;
        let sender =
            interest_body(&i.header_c_or_f).is_none_or(|b| (b.header & INTEREST_BODY_M) != 0);
        match interest_body_mut(&mut i.header_c_or_f).and_then(|b| b.keyexpr.as_option_mut()) {
            Some(we) => {
                if self.strip_view(we, None, sender) {
                    true
                } else {
                    remember(&mut self.blocked_interests, id, self.remote_interests);
                    false
                }
            }
            None => true,
        }
    }
}

/// `(id, suffix)` of a key expression read where its frame lies, whichever its arm.
#[cfg(feature = "codec-frame")]
fn view_id_suffix<'f>(we: &WireexprView<'f>) -> (crate::wire_id::ExprId, Option<&'f str>) {
    match &we.body {
        WireexprViewVariant::WireexprLocal(a) => {
            (a.id, a.suffix.as_option().map(|s| s.inner().as_str()))
        }
        WireexprViewVariant::WireexprNonlocal(a) => {
            (a.id, a.suffix.as_option().map(|s| s.inner().as_str()))
        }
    }
}

/// Whether a key expression read where its frame lies is Sender-mapped (the Local arm).
#[cfg(feature = "codec-frame")]
fn view_is_sender_mapped(we: &WireexprView<'_>) -> bool {
    matches!(&we.body, WireexprViewVariant::WireexprLocal(_))
}

/// Name `suffix`, a range of the frame the key expression lies in, as its literal: the id goes to
/// 0 and the arm stays. `false` for a suffix past the protocol's bound, which a range of a decoded
/// suffix never is.
#[cfg(feature = "codec-frame")]
fn set_view_suffix<'f>(we: &mut WireexprView<'f>, suffix: &'f str) -> bool {
    let Ok(text) = Text::try_from(suffix) else {
        return false;
    };
    let len = suffix.len() as u64;
    match &mut we.body {
        WireexprViewVariant::WireexprLocal(a) => {
            a.id = 0;
            a.suffix = Maybe::some(text);
            a.suffix_len = Maybe::some(len);
        }
        WireexprViewVariant::WireexprNonlocal(a) => {
            a.id = 0;
            a.suffix = Maybe::some(text);
            a.suffix_len = Maybe::some(len);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interest_build::interest_body_arm;
    use crate::wireexpr_build::literal_wireexpr;
    use alloc::format;
    use wz_codecs::wireexpr_local::WireexprLocalOwned;
    use wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned;

    fn ns(s: &str) -> OwnedNonWildKeyExpr {
        OwnedNonWildKeyExpr::new(s).unwrap()
    }

    /// The namespace `s` under keys of the tests' own, as a session's source would draw them.
    fn keyed(s: &str) -> Namespace {
        Namespace::with_keys(ns(s), TableHasher::from_seeds(0x6e5_0001, 0x6e5_0002))
    }

    /// A namespace's keys are two words of the session's source, and the ingress built of it
    /// hashes the ids a remote chooses under them, in every table it keeps: two ingresses of one
    /// namespace hash an id alike, whatever the process. Turned red by a set or the map made with
    /// a hasher of its own (`TableSet::default`), or a draw that asks other than two words.
    #[test]
    fn a_namespace_is_keyed_by_the_sessions_source_and_its_ingress_hashes_under_it() {
        use core::hash::BuildHasher as _;
        struct Counting(usize);
        impl EntropySource for Counting {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                self.0 += buf.len();
                buf.fill(0x5a);
                Ok(())
            }
        }
        let mut source = Counting(0);
        let drawn = Namespace::draw(ns("myns"), &mut source).expect("the source gives");
        assert_eq!(source.0, 16, "two words of the source");
        assert_eq!(drawn.prefix(), &ns("myns"));
        let words = TableHasher::from_seeds(0x5a5a_5a5a_5a5a_5a5a, 0x5a5a_5a5a_5a5a_5a5a);
        assert_eq!(drawn.keys().hash_one(7u64), words.hash_one(7u64));

        let namespace = keyed("myns");
        let keys = TableHasher::from_seeds(0x6e5_0001, 0x6e5_0002);
        let ing = NamespaceIngress::new(namespace.clone());
        let id = 0x1234_u64;
        assert_eq!(
            ing.blocked_interests.hasher().hash_one(id),
            keys.hash_one(id)
        );
        #[cfg(feature = "codec-declare")]
        {
            assert_eq!(
                ing.blocked_subscribers.hasher().hash_one(id),
                keys.hash_one(id)
            );
            assert_eq!(
                ing.blocked_queryables.hasher().hash_one(id),
                keys.hash_one(id)
            );
            assert_eq!(ing.blocked_tokens.hasher().hash_one(id), keys.hash_one(id));
        }
        let expr: crate::wire_id::ExprId = 7;
        assert_eq!(ing.incomplete.hasher().hash_one(expr), keys.hash_one(expr));
        assert_eq!(namespace.into_prefix(), ns("myns"));
    }

    /// A source that gives nothing makes no namespace, so a session that states one is refused
    /// rather than run on a hasher it did not draw. Turned red by a draw that falls back to keys
    /// of its own.
    #[test]
    fn a_source_that_gives_nothing_makes_no_namespace() {
        struct Dry;
        impl EntropySource for Dry {
            fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                Err(EntropyUnavailable)
            }
        }
        assert!(Namespace::draw(ns("myns"), &mut Dry).is_err());
    }

    fn literal(s: &str) -> WireexprOwned {
        literal_wireexpr(s).unwrap()
    }

    /// Sender(Local)-mapped aliased wireexpr: id != 0, M=1.
    fn aliased_sender(id: crate::wire_id::ExprId, suffix: Option<&str>) -> WireexprOwned {
        WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id,
                suffix_len: suffix.map(|s| s.len() as u64).into(),
                suffix: suffix
                    .map(|s| crate::codec_owned::owned_string(s).unwrap())
                    .into(),
            }),
        }
    }

    /// Receiver(Nonlocal)-mapped aliased wireexpr: id != 0, M=0.
    fn aliased_receiver(id: crate::wire_id::ExprId, suffix: Option<&str>) -> WireexprOwned {
        WireexprOwned {
            body: WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
                id,
                suffix_len: suffix.map(|s| s.len() as u64).into(),
                suffix: suffix
                    .map(|s| crate::codec_owned::owned_string(s).unwrap())
                    .into(),
            }),
        }
    }

    fn suffix_of<S: WireexprStorage>(we: &WireexprOwned<S>) -> Option<String> {
        id_suffix(we).1.map(str::to_string)
    }

    #[test]
    fn egress_literal_prefix() {
        let n = ns("myns");
        let we = literal("foo/bar");
        assert_eq!(literal_prefix(&n, &we), Some("myns/foo/bar".to_string()));
        // aliased (id!=0) -> not prefixed on egress.
        assert_eq!(literal_prefix(&n, &aliased_sender(5, Some("x"))), None);
    }

    /// An error that names no key keeps to its query both ways: it goes out with no key put on it
    /// and is kept as it came. The CONTROL is an error on a key, which takes the namespace on and
    /// off and is dropped outside it, and a reply that names no key, which is dropped. Turned red
    /// by an error decorated with the namespace alone, or dropped for the key it does not name.
    #[cfg(feature = "codec-response")]
    #[test]
    fn an_error_that_names_no_key_passes_a_namespace_both_ways() {
        use crate::response_build::{
            build_response_err, build_response_reply, build_response_timeout_err,
        };
        use crate::wire_key::WireKey;
        use alloc::boxed::Box;

        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut kept = |response: &crate::wire::ResponseOwned| {
            let mut msg = NetworkMessage::Response(Box::new(response.clone()));
            ing.apply(&mut msg).then(|| match msg {
                NetworkMessage::Response(r) => suffix_of(&r.keyexpr),
                _ => unreachable!("a Response stays one"),
            })
        };

        let mut timeout = build_response_timeout_err(7, &[0x11]).expect("a timeout");
        let as_built = timeout.clone();
        apply_egress_response(&ns("myns"), &mut timeout).expect("nothing to write");
        assert_eq!(timeout, as_built, "sent as it was built");
        assert_eq!(kept(&timeout), Some(None), "and kept, with no key");

        let on = |key| WireKey::literal(key).expect("a literal key");
        let mut named = build_response_err(7, on("demo/a"), b"no").expect("an error on a key");
        apply_egress_response(&ns("myns"), &mut named).expect("a short key");
        assert_eq!(suffix_of(&named.keyexpr), Some("myns/demo/a".to_string()));
        assert_eq!(kept(&named), Some(Some("demo/a".to_string())), "CONTROL");
        let outside = build_response_err(7, on("other/a"), b"no").expect("an error on a key");
        assert_eq!(kept(&outside), None, "CONTROL: a key outside");

        let mut keyless = build_response_reply(7, on("demo/a"), b"v").expect("a reply");
        keyless.keyexpr = timeout.keyexpr.clone();
        assert_eq!(kept(&keyless), None, "CONTROL: a reply with no key");
    }

    #[test]
    fn ingress_strip_literal() {
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut we = literal("myns/foo/bar");
        assert!(ing.strip(&mut we, None));
        assert_eq!(suffix_of(&we), Some("foo/bar".to_string()));
    }

    #[test]
    fn ingress_drop_out_of_namespace() {
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut we = literal("other/foo");
        assert!(!ing.strip(&mut we, None)); // dropped
    }

    #[test]
    fn ingress_strip_wild_target() {
        // A peer's wild subscription declaration under the namespace.
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut we = literal("myns/**");
        assert!(ing.strip(&mut we, None));
        assert_eq!(suffix_of(&we), Some("**".to_string()));
    }

    #[test]
    fn ingress_receiver_alias_passes_through() {
        // id!=0 Receiver(Nonlocal): our own already-relative alias -> untouched.
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut we = aliased_receiver(7, Some("x"));
        assert!(ing.strip(&mut we, None));
        assert_eq!(id_suffix(&we), (7, Some("x")));
    }

    #[test]
    fn ingress_sender_alias_not_parked_passes() {
        // id!=0 Sender(Local) with no incomplete entry: it was stripped at its
        // (matching) DeclareKeyExpr definition, so the relative form passes.
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut we = aliased_sender(9, Some("x"));
        assert!(ing.strip(&mut we, None));
    }

    #[cfg(feature = "codec-declare")]
    #[test]
    fn ingress_blocked_undeclare_correlation() {
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let decl_sub = |id, ke| {
            NetworkMessage::Declare(Box::new(DeclareOwned {
                header: 0,
                interest_id: Default::default(),
                extensions: Default::default(),
                body: DV::CodecZenohDeclSubscriber(
                    wz_codecs::decl_subscriber::DeclSubscriberOwned {
                        header: 0,
                        id,
                        keyexpr: literal(ke),
                        extensions: Default::default(),
                    },
                ),
            }))
        };
        // DeclareSubscriber id=3 out-of-namespace -> dropped + id blocked.
        assert!(!ing.apply(&mut decl_sub(3, "other/foo")));
        assert!(ing.blocked_subscribers.contains(&3));
        // The id-only UndeclareSubscriber(id=3) must ALSO be dropped (no phantom
        // undeclare leaked to a registry that never saw the declare).
        let mut undecl = NetworkMessage::Declare(Box::new(DeclareOwned {
            header: 0,
            interest_id: Default::default(),
            extensions: Default::default(),
            body: DV::CodecZenohUndeclSubscriber(
                wz_codecs::undecl_subscriber::UndeclSubscriberOwned {
                    header: 0,
                    id: 3,
                    extensions: Default::default(),
                },
            ),
        }));
        assert!(!ing.apply(&mut undecl));
        assert!(!ing.blocked_subscribers.contains(&3)); // consumed
                                                        // A matching DeclareSubscriber id=4 strips + passes (not blocked).
        assert!(ing.apply(&mut decl_sub(4, "myns/foo")));
        assert!(!ing.blocked_subscribers.contains(&4));
    }

    /// R311y107b — `reset()` clears the blocked-id / incomplete CORRELATION while
    /// keeping the namespace: a blocked id is forgotten (so its later undeclare
    /// SURVIVES rather than being consumed), yet an in-namespace declare still
    /// strips. The kernel proof behind the unicast `reset_for_reopen` + multicast
    /// re-JOIN identity-reset paths (the session-review lifecycle-gap fix).
    #[cfg(feature = "codec-declare")]
    #[test]
    fn reset_clears_blocked_ids_keeps_namespace() {
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let decl_sub = |id, ke| {
            NetworkMessage::Declare(Box::new(DeclareOwned {
                header: 0,
                interest_id: Default::default(),
                extensions: Default::default(),
                body: DV::CodecZenohDeclSubscriber(
                    wz_codecs::decl_subscriber::DeclSubscriberOwned {
                        header: 0,
                        id,
                        keyexpr: literal(ke),
                        extensions: Default::default(),
                    },
                ),
            }))
        };
        // Block id=3 (out-of-namespace declare dropped + id remembered).
        assert!(!ing.apply(&mut decl_sub(3, "other/foo")));
        assert!(ing.blocked_subscribers.contains(&3));
        // reset() forgets the correlation (identity reset, namespace preserved).
        ing.reset();
        assert!(ing.blocked_subscribers.is_empty());
        assert!(ing.incomplete.is_empty());
        // The id-3 undeclare now SURVIVES (no stale block to consume it) — the
        // re-handshaked peer's re-declared id is not swallowed.
        let mut undecl = NetworkMessage::Declare(Box::new(DeclareOwned {
            header: 0,
            interest_id: Default::default(),
            extensions: Default::default(),
            body: DV::CodecZenohUndeclSubscriber(
                wz_codecs::undecl_subscriber::UndeclSubscriberOwned {
                    header: 0,
                    id: 3,
                    extensions: Default::default(),
                },
            ),
        }));
        assert!(ing.apply(&mut undecl));
        // The namespace PREFIX survives: an in-namespace declare still strips+passes.
        assert!(ing.apply(&mut decl_sub(4, "myns/foo")));
    }

    /// The limits a test states, or `None` where the build's domain of one of them is one value
    /// and no other can be stated.
    fn one_of_each() -> Option<SessionLimits> {
        use crate::limit_binding::LimitSpec;
        use crate::limits::{MaxInboundSubInterests, MaxPeerKeyexprAliases, MaxRemoteDecls};

        if MaxRemoteDecls::DOMAIN.is_singleton()
            || MaxInboundSubInterests::DOMAIN.is_singleton()
            || MaxPeerKeyexprAliases::DOMAIN.is_singleton()
        {
            return None;
        }
        let mut limits = SessionLimits::defaults();
        limits
            .select_max_remote_decls(Quota::at_most(1))
            .expect("one is inside the domain");
        limits
            .select_max_inbound_sub_interests(Quota::at_most(1))
            .expect("one is inside the domain");
        limits
            .select_max_peer_keyexpr_aliases(Quota::at_most(1))
            .expect("one is inside the domain");
        Some(limits)
    }

    /// The dropped interests are remembered up to the stated `MAX_INBOUND_SUB_INTERESTS` and the
    /// parked definitions up to `MAX_PEER_KEYEXPR_ALIASES`: past either the message is dropped
    /// all the same and nothing more is held, a correlation consumed makes room, and an id held
    /// already needs none. Turned red by an insert that does not ask its quota, or by
    /// `with_limits` not keeping the stated one.
    #[test]
    fn ingress_interests_and_aliases_are_held_to_the_stated_bounds() {
        let Some(limits) = one_of_each() else {
            return;
        };
        let mut ing = NamespaceIngress::with_limits(keyed("myns"), &limits);
        assert!(!ing.apply(&mut interest(INTEREST_C, 8, Some("other/x"))));
        assert!(
            !ing.apply(&mut interest(INTEREST_C, 9, Some("other/y"))),
            "an interest past the bound is still dropped"
        );
        assert!(ing.blocked_interests.contains(&8));
        assert!(!ing.blocked_interests.contains(&9), "nothing more is held");
        assert!(
            ing.apply(&mut interest(0, 9, None)),
            "the Final of an interest not held reaches the session"
        );
        assert!(!ing.apply(&mut interest(0, 8, None)));
        assert!(!ing.apply(&mut interest(INTEREST_C, 9, Some("other/y"))));
        assert!(
            ing.blocked_interests.contains(&9),
            "a correlation consumed makes room"
        );

        let mut first = literal("my");
        assert!(!ing.strip(&mut first, Some(5)));
        let mut second = literal("yo");
        assert!(
            !ing.strip(&mut second, Some(6)),
            "a definition past the bound is still dropped"
        );
        assert_eq!(ing.incomplete.len(), 1);
        assert!(ing.incomplete.contains_key(&5));
        let mut again = literal("m");
        assert!(!ing.strip(&mut again, Some(5)));
        assert_eq!(
            ing.incomplete.get(&5).map(String::as_str),
            Some("m"),
            "a definition parked again under its id takes no new room"
        );
    }

    /// The dropped declarations of one kind are remembered up to the stated `MAX_REMOTE_DECLS`:
    /// past it the declaration is dropped and its withdrawal reaches the session, which holds
    /// nothing under its id, while each kind keeps its own room. Turned red by a blocked set that
    /// does not ask the quota, or by the kinds sharing one count.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn ingress_blocked_declarations_are_held_to_the_stated_bound() {
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;

        let Some(limits) = one_of_each() else {
            return;
        };
        let declare = |body| {
            NetworkMessage::Declare(Box::new(DeclareOwned {
                header: 0,
                interest_id: Default::default(),
                extensions: Default::default(),
                body,
            }))
        };
        let decl_sub = |id, ke| {
            declare(DV::CodecZenohDeclSubscriber(
                wz_codecs::decl_subscriber::DeclSubscriberOwned {
                    header: 0,
                    id,
                    keyexpr: literal(ke),
                    extensions: Default::default(),
                },
            ))
        };
        let undecl_sub = |id| {
            declare(DV::CodecZenohUndeclSubscriber(
                wz_codecs::undecl_subscriber::UndeclSubscriberOwned {
                    header: 0,
                    id,
                    extensions: Default::default(),
                },
            ))
        };
        let mut ing = NamespaceIngress::with_limits(keyed("myns"), &limits);
        assert!(!ing.apply(&mut decl_sub(3, "other/a")));
        assert!(
            !ing.apply(&mut decl_sub(4, "other/b")),
            "a declaration past the bound is still dropped"
        );
        assert_eq!(ing.blocked_subscribers.len(), 1);
        assert!(ing.blocked_subscribers.contains(&3));
        assert!(
            ing.apply(&mut undecl_sub(4)),
            "the withdrawal of a declaration not held reaches the session"
        );
        assert!(!ing.apply(&mut undecl_sub(3)));
        assert!(ing.blocked_subscribers.is_empty());

        assert!(!ing.apply(&mut interest(INTEREST_C, 8, Some("other/x"))));
        assert!(!ing.apply(&mut decl_sub(5, "other/c")));
        assert!(
            ing.blocked_subscribers.contains(&5),
            "an interest held takes no room of the subscribers"
        );
    }

    #[test]
    fn ingress_incomplete_reconstruct() {
        // DeclareKeyExpr id=5 defines alias "my" (shorter than namespace "myns")
        // -> parked. A later Sender alias (id=5, suffix="ns/zenoh/pub")
        // reconstructs "my"+"ns/zenoh/pub" = "myns/zenoh/pub" -> strip ->
        // "zenoh/pub".
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut defn = literal("my");
        assert!(!ing.strip(&mut defn, Some(5))); // parked (doesn't match yet)
        assert_eq!(ing.incomplete.get(&5).map(String::as_str), Some("my"));
        let mut us = aliased_sender(5, Some("ns/zenoh/pub"));
        assert!(ing.strip(&mut us, None));
        assert_eq!(suffix_of(&us), Some("zenoh/pub".to_string()));
    }

    #[test]
    fn egress_ingress_roundtrip() {
        let n = ns("myns");
        let mut ing = NamespaceIngress::new(keyed("myns"));
        for ke in ["foo/bar", "a/b/c"] {
            let mut we = literal(ke);
            let new = literal_prefix(&n, &we).unwrap();
            set_literal_suffix(&mut we, new).unwrap();
            assert_eq!(suffix_of(&we), Some(format!("myns/{ke}")));
            assert!(ing.strip(&mut we, None));
            assert_eq!(suffix_of(&we), Some(ke.to_string()));
        }
    }

    fn interest(header: u8, id: u64, ke: Option<&str>) -> NetworkMessage {
        NetworkMessage::Interest(crate::transport_profile::owned::InterestOwned {
            header,
            interest_id: id,
            header_c_or_f: interest_body_arm(
                (header & INTEREST_C) != 0,
                (header & INTEREST_F) != 0,
                wz_codecs::interest_body::InterestBodyOwned {
                    header: 0,
                    keyexpr: ke.map(literal).into(),
                },
            ),
            extensions: Default::default(),
        })
    }

    fn interest_ke(msg: &NetworkMessage) -> Option<String> {
        match msg {
            NetworkMessage::Interest(i) => interest_body(&i.header_c_or_f)
                .and_then(|b| b.keyexpr.as_option())
                .map(|w| id_suffix(w).1.unwrap_or("").to_string()),
            _ => None,
        }
    }

    // ─── apply_egress dispatch ───

    #[test]
    fn egress_interest_prepends_keyexpr() {
        // non-final interest (C set) with a literal keyexpr -> prefixed.
        let mut msg = interest(INTEREST_C, 1, Some("foo/bar"));
        apply_egress(&ns("myns"), &mut msg).unwrap();
        assert_eq!(interest_ke(&msg), Some("myns/foo/bar".to_string()));
    }

    #[cfg(feature = "codec-push")]
    #[test]
    fn egress_push_prepends_keyexpr() {
        let mut msg = NetworkMessage::Push(alloc::boxed::Box::new(
            crate::push_build::build_push_literal("foo/bar", b"v").unwrap(),
        ));
        apply_egress(&ns("myns"), &mut msg).unwrap();
        let NetworkMessage::Push(p) = &msg else {
            panic!("not a push")
        };
        assert_eq!(suffix_of(&p.keyexpr), Some("myns/foo/bar".to_string()));
    }

    // ─── multicast egress item dispatch ───

    #[cfg(feature = "codec-declare")]
    #[test]
    fn egress_declare_kexpr_subscriber_and_aliased() {
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        let n = ns("myns");
        let wrap = |body| {
            NetworkMessage::Declare(Box::new(DeclareOwned {
                header: 0,
                interest_id: Default::default(),
                extensions: Default::default(),
                body,
            }))
        };
        let body_ke = |msg: &NetworkMessage| -> WireexprOwned {
            let NetworkMessage::Declare(d) = msg else {
                panic!()
            };
            match &d.body {
                DV::CodecZenohDeclKexpr(m) => m.keyexpr.clone(),
                DV::CodecZenohDeclSubscriber(m) => m.keyexpr.clone(),
                _ => panic!(),
            }
        };
        // DeclareKeyExpr definition: ALWAYS prefixed.
        let mut k = wrap(DV::CodecZenohDeclKexpr(
            wz_codecs::decl_kexpr::DeclKexprOwned {
                header: 0,
                id: 9,
                keyexpr: literal("foo"),
                extensions: Default::default(),
            },
        ));
        apply_egress(&n, &mut k).unwrap();
        assert_eq!(suffix_of(&body_ke(&k)), Some("myns/foo".to_string()));
        // DeclareSubscriber literal (id==0): prefixed.
        let mut s = wrap(DV::CodecZenohDeclSubscriber(
            wz_codecs::decl_subscriber::DeclSubscriberOwned {
                header: 0,
                id: 1,
                keyexpr: literal("bar"),
                extensions: Default::default(),
            },
        ));
        apply_egress(&n, &mut s).unwrap();
        assert_eq!(suffix_of(&body_ke(&s)), Some("myns/bar".to_string()));
        // Aliased DeclareSubscriber (id!=0): NOT prefixed (alias already namespaced).
        let mut a = wrap(DV::CodecZenohDeclSubscriber(
            wz_codecs::decl_subscriber::DeclSubscriberOwned {
                header: 0,
                id: 2,
                keyexpr: aliased_sender(7, Some("baz")),
                extensions: Default::default(),
            },
        ));
        apply_egress(&n, &mut a).unwrap();
        assert_eq!(id_suffix(&body_ke(&a)), (7, Some("baz")));
    }

    // ─── interest ingress ───

    #[test]
    fn ingress_interest_final_correlates_blocked() {
        let mut ing = NamespaceIngress::new(keyed("myns"));
        // non-final interest with an out-of-namespace keyexpr -> drop + block id.
        assert!(!ing.apply(&mut interest(INTEREST_C, 8, Some("other/x"))));
        assert!(ing.blocked_interests.contains(&8));
        // Final (C=0,F=0) for id 8 -> dropped (was blocked) + consumed.
        assert!(!ing.apply(&mut interest(0, 8, None)));
        assert!(!ing.blocked_interests.contains(&8));
    }

    #[test]
    fn ingress_interest_nonfinal_strip_and_passthrough() {
        let mut ing = NamespaceIngress::new(keyed("myns"));
        // non-final with in-namespace keyexpr -> strip + pass.
        let mut ok = interest(INTEREST_C, 1, Some("myns/foo"));
        assert!(ing.apply(&mut ok));
        assert_eq!(interest_ke(&ok), Some("foo".to_string()));
        // non-final with NO keyexpr -> pass untouched.
        assert!(ing.apply(&mut interest(INTEREST_C, 2, None)));
        // Final id never blocked -> pass (remove() = false -> !false = true).
        assert!(ing.apply(&mut interest(0, 99, None)));
    }

    // ─── ingress drop edges ───

    #[test]
    fn ingress_empty_tail_dropped_not_parked() {
        // "myns/" (trailing slash, non-canonical) strips to "" -> dropped, and
        // because it is a malformed match (not a namespace MISS) it is NOT parked.
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut we = literal("myns/");
        assert!(!ing.strip(&mut we, Some(5)));
        assert!(ing.incomplete.is_empty());
    }

    #[test]
    fn ingress_empty_suffix_aliased_drop() {
        // A parked alias referenced with an EMPTY suffix cannot be reconstructed
        // -> drop (zenoh namespace.rs:160).
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut defn = literal("my");
        assert!(!ing.strip(&mut defn, Some(5))); // parked
        assert!(!ing.strip(&mut aliased_sender(5, None), None));
    }

    #[cfg(feature = "codec-declare")]
    #[test]
    fn ingress_undecl_kexpr_correlation() {
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        let mut ing = NamespaceIngress::new(keyed("myns"));
        // park id=5 via a non-matching DeclareKeyExpr definition ("my" < "myns").
        assert!(!ing.strip(&mut literal("my"), Some(5)));
        let undecl = |id| {
            NetworkMessage::Declare(Box::new(DeclareOwned {
                header: 0,
                interest_id: Default::default(),
                extensions: Default::default(),
                body: DV::CodecZenohUndeclKexpr(wz_codecs::undecl_kexpr::UndeclKexprOwned {
                    header: 0,
                    id,
                    extensions: Default::default(),
                }),
            }))
        };
        // UndeclareKeyExpr id=5 was parked -> dropped (remove = Some -> is_none() false).
        assert!(!ing.apply(&mut undecl(5)));
        assert!(ing.incomplete.is_empty());
        // UndeclareKeyExpr id=99 never parked -> forwarded.
        assert!(ing.apply(&mut undecl(99)));
    }

    #[cfg(feature = "codec-declare")]
    #[test]
    fn ingress_queryable_token_block_correlation() {
        use crate::transport_profile::owned::{DeclareOwned, DeclareOwnedVariant as DV};
        use alloc::boxed::Box;
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let wrap = |body| {
            NetworkMessage::Declare(Box::new(DeclareOwned {
                header: 0,
                interest_id: Default::default(),
                extensions: Default::default(),
                body,
            }))
        };
        // DeclareQueryable out-of-namespace -> drop + block; its undeclare -> drop.
        assert!(!ing.apply(&mut wrap(DV::CodecZenohDeclQueryable(
            wz_codecs::decl_queryable::DeclQueryableOwned {
                header: 0,
                id: 1,
                keyexpr: literal("other/q"),
                extensions: Default::default(),
            },
        ))));
        assert!(ing.blocked_queryables.contains(&1));
        assert!(!ing.apply(&mut wrap(DV::CodecZenohUndeclQueryable(
            wz_codecs::undecl_queryable::UndeclQueryableOwned {
                header: 0,
                id: 1,
                extensions: Default::default(),
            },
        ))));
        assert!(!ing.blocked_queryables.contains(&1));
        // DeclareToken out-of-namespace -> drop + block; its undeclare -> drop.
        assert!(!ing.apply(&mut wrap(DV::CodecZenohDeclToken(
            wz_codecs::decl_token::DeclTokenOwned {
                header: 0,
                id: 2,
                keyexpr: literal("other/t"),
                extensions: Default::default(),
            },
        ))));
        assert!(ing.blocked_tokens.contains(&2));
        assert!(!ing.apply(&mut wrap(DV::CodecZenohUndeclToken(
            wz_codecs::undecl_token::UndeclTokenOwned {
                header: 0,
                id: 2,
                extensions: Default::default(),
            },
        ))));
        assert!(!ing.blocked_tokens.contains(&2));
        // A matching DeclareQueryable strips + passes (not blocked).
        assert!(ing.apply(&mut wrap(DV::CodecZenohDeclQueryable(
            wz_codecs::decl_queryable::DeclQueryableOwned {
                header: 0,
                id: 3,
                keyexpr: literal("myns/q"),
                extensions: Default::default(),
            },
        ))));
        assert!(!ing.blocked_queryables.contains(&3));
    }

    // ─── R2220: the per-message-type diff's two findings ───

    /// Upstream's ONE `handle_declare_egress` arm this decorator did not have:
    /// the keyexpr a SOURCED `UndeclareQueryable` retracts rides an extension,
    /// and zenoh prefixes it
    /// (`handle_namespace_egress(&mut m.ext_wire_expr.wire_expr, false)`,
    /// `net/routing/namespace.rs:71-73`).
    #[cfg(feature = "codec-declare")]
    #[test]
    fn a_sourced_undeclare_queryables_ext_keyexpr_is_decorated() {
        use crate::declare_ext_keyexpr::read_ext_keyexpr;
        use crate::transport_profile::owned::DeclareOwnedVariant as DV;
        let n = ns("myns");
        let mut d = fx::stamped(fx::declare(fx::undecl_queryable_naming(0, 0, "demo/q")));
        apply_egress_declare(&n, &mut d).expect("egress");
        let DV::CodecZenohUndeclQueryable(m) = &d.body else {
            panic!("the fixture is of another variant");
        };
        assert_eq!(
            read_ext_keyexpr(crate::held_list::HeldList::entries(&m.extensions)),
            Some("myns/demo/q"),
            "the retracted keyexpr must leave under the namespace, as upstream's does"
        );
    }

    /// THE CONTROL, and it pins an asymmetry rather than a symmetry. Upstream
    /// carries the same `ext_wire_expr` field on `UndeclareSubscriber` and
    /// `UndeclareToken` and decorates NEITHER (`namespace.rs:67, 79`), so wz
    /// must not either — the wire is what a drop-in is judged on. Without this
    /// arm, "decorate every ext" would pass the test above and put a keyexpr on
    /// the wire that a stock zenoh peer's `ENamespace` never strips.
    ///
    /// It also names what it did NOT vary: the same namespace, the same fixture
    /// shape, the same literal — only the retracted ENTITY differs.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn the_subscriber_and_token_ext_keyexprs_are_left_alone_as_upstream_leaves_them() {
        use crate::declare_ext_keyexpr::read_ext_keyexpr;
        use crate::transport_profile::owned::DeclareOwnedVariant as DV;
        let n = ns("myns");

        let mut sub = fx::stamped(fx::declare(fx::undecl_subscriber_naming(0, 0, "demo/s")));
        apply_egress_declare(&n, &mut sub).expect("egress");
        let DV::CodecZenohUndeclSubscriber(m) = &sub.body else {
            panic!("the fixture is of another variant");
        };
        assert_eq!(
            read_ext_keyexpr(crate::held_list::HeldList::entries(&m.extensions)),
            Some("demo/s")
        );

        let mut token = fx::stamped(fx::declare(fx::undecl_token_naming(0, 0, "demo/t")));
        apply_egress_declare(&n, &mut token).expect("egress");
        let DV::CodecZenohUndeclToken(m) = &token.body else {
            panic!("the fixture is of another variant");
        };
        assert_eq!(
            read_ext_keyexpr(crate::held_list::HeldList::entries(&m.extensions)),
            Some("demo/t")
        );
    }

    /// An interest whose keyexpr is an alias in OUR OWN table (`M = 0`,
    /// Receiver-mapped) is passed through untouched — upstream's first ingress
    /// rule, `if scope != EMPTY_EXPR_ID && mapping == Mapping::Receiver { return
    /// true }` (`net/routing/namespace.rs:149-151`).
    ///
    /// THE DISCRIMINATOR is the second arm: the SAME alias id, the same suffix,
    /// the same parked declaration — only `M` differs — must take the
    /// `incomplete` reconstruction instead and come out rewritten. Before R2220
    /// both arms took the second path, because the generated decoder tags every
    /// interest keyexpr `Local`; a run that only checked the first arm would
    /// have passed then too, since a parked-id MISS also returns `true`. The
    /// collision is therefore the whole point of parking id 7 first.
    #[test]
    fn an_interest_alias_is_read_by_its_own_mapping_bit_not_by_the_decoded_variant() {
        fn interest_with(body_header: u8, we: WireexprOwned) -> NetworkMessage {
            NetworkMessage::Interest(crate::transport_profile::owned::InterestOwned {
                header: INTEREST_C,
                interest_id: 1,
                header_c_or_f: Some(wz_codecs::interest::InterestHeaderCOrF::C {
                    body: wz_codecs::interest_body::InterestBodyOwned {
                        header: body_header,
                        keyexpr: Some(we).into(),
                    },
                }),
                extensions: Default::default(),
            })
        }

        // Receiver-mapped (M = 0): passed through, and the keyexpr is UNCHANGED.
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut defn = literal("my");
        assert!(!ing.strip(&mut defn, Some(7)), "the definition is parked");
        let mut recv = interest_with(0, aliased_receiver(7, Some("ns/x")));
        assert!(
            ing.apply(&mut recv),
            "a Receiver alias is upstream's early true"
        );
        assert_eq!(
            interest_ke(&recv),
            Some("ns/x".to_string()),
            "an alias in our own table is not rewritten"
        );

        // Sender-mapped (M = 1): the parked head is prepended and stripped, so
        // the SAME id on the SAME parked declaration comes out as "x".
        let mut ing = NamespaceIngress::new(keyed("myns"));
        let mut defn = literal("my");
        assert!(!ing.strip(&mut defn, Some(7)));
        let mut send = interest_with(INTEREST_BODY_M, aliased_sender(7, Some("ns/x")));
        assert!(ing.apply(&mut send));
        assert_eq!(
            interest_ke(&send),
            Some("x".to_string()),
            "a Sender alias resolves through `incomplete` and is stripped"
        );
    }

    /// The INGRESS decorator over records read where their frame lies ([`LentIngress`]): a key
    /// kept under the namespace names the range of the same bytes past the namespace and its `/`,
    /// and nothing is copied.
    #[cfg(feature = "codec-frame")]
    mod lent {
        use super::*;
        use wz_codecs::wireexpr_local::WireexprLocalView;
        use wz_codecs::wireexpr_nonlocal::WireexprNonlocalView;

        /// A key expression read where `suffix` lies, Sender-mapped (`sender`) or not.
        fn lent_key(id: u16, suffix: Option<&str>, sender: bool) -> WireexprView<'_> {
            let suffix_len = suffix.map(|s| s.len() as u64);
            let suffix = suffix.map(|s| Text::try_from(s).expect("a suffix within the bound"));
            WireexprView {
                body: if sender {
                    WireexprViewVariant::WireexprLocal(WireexprLocalView {
                        id,
                        suffix_len: suffix_len.into(),
                        suffix: suffix.into(),
                    })
                } else {
                    WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView {
                        id,
                        suffix_len: suffix_len.into(),
                        suffix: suffix.into(),
                    })
                },
            }
        }

        /// Red on a strip that writes the tail anywhere but into the key's own bytes, or that
        /// leaves the namespace on it.
        #[test]
        fn a_key_under_the_namespace_names_the_range_of_its_bytes_past_it() {
            let mut ing = NamespaceIngress::new(keyed("myns"));
            let wire = String::from("myns/foo/bar");
            let mut key = lent_key(0, Some(&wire), true);
            assert!(ing.push(&mut key), "kept");
            let (id, tail) = view_id_suffix(&key);
            assert_eq!((id, tail), (0, Some("foo/bar")));
            assert_eq!(
                tail.map(str::as_ptr),
                Some(wire[5..].as_ptr()),
                "the tail lies in the key's own bytes"
            );
        }

        /// Red on a strip that keeps a key out of the namespace.
        #[test]
        fn a_key_out_of_the_namespace_is_dropped_and_a_receiver_alias_passes() {
            let mut ing = NamespaceIngress::new(keyed("myns"));
            let wire = String::from("other/foo");
            assert!(!ing.keyed(&mut lent_key(0, Some(&wire), true)), "dropped");
            let mut ours = lent_key(7, Some("x"), false);
            assert!(ing.keyed(&mut ours), "our own alias is already relative");
            assert_eq!(view_id_suffix(&ours), (7, Some("x")));
        }

        /// A definition out of the namespace is parked, and a reference to it whose suffix brings
        /// the whole under the namespace names the range of the suffix past it. Red on a reference
        /// that is dropped, or one that copies the parked head into the key.
        #[cfg(feature = "codec-declare")]
        #[test]
        fn a_reference_to_a_parked_definition_names_the_range_of_its_suffix() {
            use wz_codecs::decl_kexpr::DeclKexprView;
            use wz_codecs::declare::{DeclareView, DeclareViewVariant};
            let mut ing = NamespaceIngress::new(keyed("myns"));
            let head = String::from("my");
            let mut define = DeclareView {
                body: DeclareViewVariant::CodecZenohDeclKexpr(DeclKexprView {
                    id: 3,
                    keyexpr: lent_key(0, Some(&head), true),
                    ..Default::default()
                }),
                ..Default::default()
            };
            assert!(
                !ing.declare(&mut define),
                "the definition is out of the namespace"
            );
            let suffix = String::from("ns/a");
            let mut reference = lent_key(3, Some(&suffix), true);
            assert!(
                ing.push(&mut reference),
                "head and suffix are under the namespace"
            );
            let (id, tail) = view_id_suffix(&reference);
            assert_eq!((id, tail), (0, Some("a")));
            assert_eq!(tail.map(str::as_ptr), Some(suffix[3..].as_ptr()));
        }

        /// A declaration dropped for its key leaves its id-only withdrawal dropped too, and
        /// another's withdrawal passes. Red on a withdrawal correlated by nothing.
        #[cfg(feature = "codec-declare")]
        #[test]
        fn a_withdrawal_of_a_dropped_declaration_is_dropped_too() {
            use wz_codecs::decl_subscriber::DeclSubscriberView;
            use wz_codecs::declare::{DeclareView, DeclareViewVariant};
            use wz_codecs::undecl_subscriber::UndeclSubscriberView;
            let mut ing = NamespaceIngress::new(keyed("myns"));
            let wire = String::from("other/x");
            let mut declare = DeclareView {
                body: DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
                    id: 5,
                    keyexpr: lent_key(0, Some(&wire), true),
                    ..Default::default()
                }),
                ..Default::default()
            };
            assert!(!ing.declare(&mut declare));
            let withdraw = |id| DeclareView {
                body: DeclareViewVariant::CodecZenohUndeclSubscriber(UndeclSubscriberView {
                    id,
                    ..Default::default()
                }),
                ..Default::default()
            };
            assert!(
                ing.declare(&mut withdraw(6)),
                "CONTROL: another's withdrawal passes"
            );
            assert!(
                !ing.declare(&mut withdraw(5)),
                "the dropped one's withdrawal is dropped"
            );
        }
    }
}
