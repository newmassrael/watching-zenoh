// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R74 / R311di-11 — Application-layer envelope batch inside a
//! `Frame.payload` carrier.
//!
//! `Frame.payload` models `Vec<NetworkMessage>` per
//! `docs/wire-spec-subset.md` §4 (the Established-session payload
//! carrier; zenoh-pico maps it to `_z_network_message_t`). Each
//! record starts with a header byte where bits 0..4 carry the network
//! MID and bits 5..7 carry per-MID flags + the shared Z bit. The full
//! network-MID set is 7 wide (PUSH 0x1D, REQUEST 0x1C, RESPONSE 0x1B,
//! RESPONSE_FINAL 0x1A, DECLARE 0x1E, INTEREST 0x19, OAM 0x1F per
//! `vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/network.h:33-39`).
//!
//! Each variant body (Request / Push / Response / ResponseFinal /
//! Declare) is cfg-gated on the matching `codec-*` feature so a
//! handshake-only deploy that turns off body codecs elides the unused
//! decode paths from the runtime. `Oam`, `Interest`, and `Unknown`
//! remain unconditional because the underlying codec modules are
//! always present in wz-codecs (no `codec-oam` / `codec-interest`
//! feature exists).

#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-request",
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-declare",
    )
))]
use alloc::boxed::Box;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

// Not every build reads a held chain here: the arms that do are gated on the body codecs.
#[cfg(feature = "storage-profile")]
#[allow(unused_imports)]
use crate::held_list::HeldList;
#[cfg(all(feature = "codec-frame", feature = "alloc"))]
use sce_forge_runtime::codec::CodecError;
// The owned walks (`alloc`) and the walks that lend a record where its payload lies.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "alloc",
        feature = "session-unicast",
        feature = "session-multicast"
    )
))]
use sce_forge_runtime::codec::SceCursor;

// Only the lifetime-free `*Owned` mirrors are imported at module level —
// they are what `NetworkMessage` stores. The borrowed `Foo<'a>` decode
// views are referenced by fully-qualified path inside the codec-frame
// gated `parse_frame_payload` (their only use), so no borrowed import
// needs cfg-gating against the body-codec feature matrix.
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
use crate::transport_profile::owned::DeclareOwned;
#[cfg(feature = "alloc")]
use crate::transport_profile::owned::InterestOwned;
#[cfg(feature = "alloc")]
use crate::transport_profile::owned::OamOwned;
#[cfg(all(feature = "alloc", feature = "codec-response-final"))]
use crate::transport_profile::owned::ResponseFinalOwned;
#[cfg(all(feature = "alloc", feature = "codec-push"))]
use wz_codecs::push::PushOwned;
#[cfg(all(feature = "alloc", feature = "codec-request"))]
use wz_codecs::request::RequestOwned;
#[cfg(all(feature = "alloc", feature = "codec-response"))]
use wz_codecs::response::ResponseOwned;

/// R3011 (open-debt item 850) — the storage profile of the DATA-PLANE messages
/// a receive path hands up: `Push`, `Request` and `Response`.
///
/// On an AP build ([`rx-shared-bytes`](crate::rx_profile)) it is
/// [`RxShared`](crate::rx_profile::RxShared), whose byte fields are ranges of the
/// frame the message was decoded from, so a received payload is the frame's own
/// bytes and a deep clone of the message is a reference count. On another build
/// with an allocator it is the heap, and on a build without one it is the node's
/// deployment ([`wz_codecs::node::Node`]): the MCU profiles are Arc-free by
/// construction and keep the owned form, inline at what the node stores. Never
/// `Inline`, the SCE default without an allocator, which holds each field at the
/// protocol's bound (a payload's is a `u32` length) and so in no array a node
/// can give it.
///
/// The control-plane variants (`Declare`, `Interest`, `Oam`, `ResponseFinal`)
/// are on [`TransportStorage`](crate::transport_profile::TransportStorage), the
/// heap where the build allocates and the node's deployment where it does not
/// ([`crate::transport_profile::owned`]): their byte fields are a few bytes of
/// extension, not a payload, and a second profile there would only make every
/// helper that reads both a generic one.
#[cfg(feature = "rx-shared-bytes")]
pub type WireStorage = crate::rx_profile::RxShared;
/// See the `rx-shared-bytes` form of this alias.
#[cfg(all(feature = "alloc", not(feature = "rx-shared-bytes")))]
pub type WireStorage = sce_forge_runtime::codec::Heap;
/// See the `rx-shared-bytes` form of this alias.
#[cfg(not(feature = "alloc"))]
pub type WireStorage = wz_codecs::node::Node;

/// What a decode projects its messages out of: the frame, when there is one to
/// share, and nothing on a build that has no sharing to do.
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    feature = "rx-shared-bytes"
))]
type Origin<'a> = Option<&'a crate::link::RxBytes>;
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    not(feature = "rx-shared-bytes")
))]
type Origin<'a> = core::marker::PhantomData<&'a ()>;

/// No origin to share: the walk copies, as every walk did before there was one.
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    feature = "rx-shared-bytes"
))]
const NO_ORIGIN: Origin<'static> = None;
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    not(feature = "rx-shared-bytes")
))]
const NO_ORIGIN: Origin<'static> = core::marker::PhantomData;

/// Project a borrowed view into its owned message at [`WireStorage`], sharing
/// `origin` when there is one and copying when there is not.
///
/// A macro, not a function: the projection is a method of each generated codec
/// (`try_into_owned_in_origin` is generic over the profile and takes the
/// profile's own origin type), there are seven of them, and a function would
/// have to be generic over all seven. The `None` arm is a COPY, the behaviour
/// of every caller before the origin existed.
///
/// Defined only where a data codec exists to project: the three call sites are
/// the `Push`, `Request` and `Response` arms, and a build with none of them has
/// no use for the macro (an unused definition is a `-D warnings` error).
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    feature = "rx-shared-bytes",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
macro_rules! own_wire {
    ($view:expr, $origin:expr) => {
        match $origin {
            Some(origin) => $view.try_into_owned_in_origin::<WireStorage>(origin)?,
            None => $view.try_into_owned_in::<WireStorage>()?,
        }
    };
}
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    not(feature = "rx-shared-bytes"),
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
macro_rules! own_wire {
    ($view:expr, $origin:expr) => {{
        let _: Origin<'_> = $origin;
        $view.try_into_owned_in::<WireStorage>()?
    }};
}

/// R311dl — re-export the wire-spec MID constants from the
/// wz-codecs single-source-of-truth home. Callsite references
/// (`wire_const::N_MID_REQUEST` etc.) below keep their existing
/// shape; the constants themselves are defined in
/// [`wz_codecs::wire_const`].
#[cfg(all(feature = "codec-frame", feature = "alloc"))]
use wz_codecs::wire_const;

/// R74 — one application-layer message inside a `Frame.payload` batch.
///
/// See the module docstring for the wire-shape rationale and per-
/// variant cfg gating policy. `#[derive(Debug)]` derives transitively
/// over wz-codecs codec structs — those carry the category-uniform
/// `Debug + Clone + PartialEq` derive set per
/// `sce-build::forge::rust_derive_policy::RustDeriveCategory::CodecStruct`
/// SSOT (SCE 14ff5e36d).
///
/// The heap profile's message: each variant owns its decoded record (boxed, and
/// the unknown record's bytes in a `Vec`). The per-session slot profile has no
/// such value: it reads every record where its frame lies
/// and hands the lent view over.
#[cfg(feature = "alloc")]
#[derive(Clone, Debug)]
pub enum NetworkMessage {
    /// Network MID `_Z_MID_N_REQUEST` (0x1C). Carries a query / put /
    /// del wrapped in a Wireexpr + request-id envelope with response
    /// correlation. Decoded via `wz_codecs::request::Request`. The
    /// `Box` keeps the enum variant size small — `Request` carries
    /// `Wireexpr` + a `RequestVariant` whose arms hold MsgPut / MsgDel
    /// / Query structs, making the inline form much larger than the
    /// `Unknown` variant.
    #[cfg(feature = "codec-request")]
    Request(Box<RequestOwned<WireStorage>>),
    /// R90 — Network MID `_Z_MID_N_PUSH` (0x1D). Pub/sub data
    /// carrier wrapping a put / del inner body — same envelope
    /// shape as `Request` minus the rid field. The `Box` mirrors
    /// the `Request` variant's size-balancing rationale.
    #[cfg(feature = "codec-push")]
    Push(Box<PushOwned<WireStorage>>),
    /// R91 — Network MID `_Z_MID_N_RESPONSE_FINAL` (0x1A). Pure
    /// correlation marker that closes a Request's reply stream;
    /// payload is header + request_id VLE only (no embed, no
    /// inner body). Inlined (no `Box`) because the struct is
    /// small — just three integer fields plus an optional ext
    /// vec.
    #[cfg(feature = "codec-response-final")]
    ResponseFinal(ResponseFinalOwned),
    /// R92 — Network MID `_Z_MID_N_OAM` (0x1F). Diagnostic /
    /// control-plane envelope; header (mid+enc+Z) + VLE id +
    /// optional ext-chain + body variant on `header.enc` (UNIT
    /// / ZINT / ZBUF inner codec). The body variant arms hold
    /// `ExtUnit` / `ExtZint` / `ExtZbuf` — small enough to inline
    /// like `ResponseFinal`.
    Oam(OamOwned),
    /// R93/R94 — Network MID `_Z_MID_N_INTEREST` (0x19).
    /// Declarations discovery / liveliness subscriber registration
    /// envelope; header (mid+C+F+Z) + VLE interest_id + (C||F)-gated
    /// inner body + Z-gated ext-chain. R94 closed the body via the
    /// interest_body sub-codec (body_flags byte + R-gated wireexpr).
    /// Inlined (no `Box`) because the struct is small — header byte
    /// + u64 + optional body + optional ext vec.
    Interest(InterestOwned),
    /// R97 — Network MID `_Z_MID_N_RESPONSE` (0x1B). Query reply
    /// carrier wrapping a reply (0x04) or err (0x05) inner body
    /// dispatched via peek-byte on the inner MID bit-range. Same
    /// envelope shape as `Request` minus the body kind set. The
    /// `Box` keeps the enum variant size small — `Response`
    /// carries `Wireexpr` + `ResponseVariant` whose arms hold
    /// Reply / Err structs, making the inline form larger than
    /// the `Unknown` variant (mirrors the Request sizing
    /// rationale).
    #[cfg(feature = "codec-response")]
    Response(Box<ResponseOwned<WireStorage>>),
    /// R110/R115 — Network MID `_Z_MID_N_DECLARE` (0x1E). Declarations
    /// envelope wrapping one of the nine sub-MID inner bodies
    /// (DECL_KEXPR / DECL_SUBSCRIBER / DECL_QUERYABLE / DECL_TOKEN /
    /// UNDECL_KEXPR / UNDECL_SUBSCRIBER / UNDECL_QUERYABLE /
    /// UNDECL_TOKEN / DECL_FINAL) dispatched via peek-byte on the
    /// inner header MID. R110a-e closed the wz-side authoring chain
    /// and the byte-equiv Layer 3 wire-interop vs zenoh-pico
    /// `_z_declare_encode`; R115 wires the inbound dispatch so a
    /// peer-emitted DECLARE record surfaces here. The `Box` mirrors
    /// the `Request`/`Push`/`Response` sizing rationale — `Declare`
    /// carries an optional interest_id + ext vec + the inner
    /// `DeclareVariant` whose arms hold the nine sub-body structs,
    /// making the inline form much larger than `Unknown`.
    #[cfg(feature = "codec-declare")]
    Declare(Box<DeclareOwned>),
    /// Header byte's MID is one of
    /// {REQUEST, PUSH, RESPONSE_FINAL, OAM, INTEREST, RESPONSE, DECLARE}
    /// whose envelope this build has no decoder for; a MID of no message
    /// is absorbed by the best-effort parse alone. `body`
    /// carries the rest of the payload bytes (header byte included)
    /// verbatim so a future per-MID decoder can re-parse without
    /// losing data; the parse stops here to avoid mis-cursor-advancing
    /// across an unknown body length.
    Unknown { mid: u8, body: Vec<u8> },
}

#[cfg(feature = "alloc")]
impl NetworkMessage {
    /// The message's wire bytes as a frame's payload carries them: what a host that holds an
    /// owned message hands a walk that lends its records (`driver_loop::lend_batch`), as a peer
    /// would have sent it. `None` for a message whose owned form no view of the wire represents
    /// (a value past the bounds of its borrowed view).
    pub fn encode_to_vec(&self) -> Option<alloc::vec::Vec<u8>> {
        Some(match self {
            #[cfg(feature = "codec-request")]
            NetworkMessage::Request(request) => request.try_as_borrowed().ok()?.encode_to_vec(),
            #[cfg(feature = "codec-push")]
            NetworkMessage::Push(push) => push.try_as_borrowed().ok()?.encode_to_vec(),
            #[cfg(feature = "codec-response-final")]
            NetworkMessage::ResponseFinal(done) => done.try_as_borrowed().ok()?.encode_to_vec(),
            NetworkMessage::Oam(oam) => oam.try_as_borrowed().ok()?.encode_to_vec(),
            NetworkMessage::Interest(interest) => interest.try_as_borrowed().ok()?.encode_to_vec(),
            #[cfg(feature = "codec-response")]
            NetworkMessage::Response(response) => response.try_as_borrowed().ok()?.encode_to_vec(),
            #[cfg(feature = "codec-declare")]
            NetworkMessage::Declare(declare) => declare.try_as_borrowed().ok()?.encode_to_vec(),
            NetworkMessage::Unknown { body, .. } => body.clone(),
        })
    }
}

#[cfg(feature = "alloc")]
impl NetworkMessage {
    /// Whether the message answers what a peer asked, read off the message itself: a reply and
    /// the final of a query's replies, and a declaration carrying the id of the interest it
    /// answers. What a transport admits under a quota of answers reads this; a message a session
    /// originates (a publication, a query, an announced declaration, an interest) is none.
    pub fn is_reply(&self) -> bool {
        #[cfg(feature = "codec-response")]
        if let Self::Response(_) = self {
            return true;
        }
        #[cfg(feature = "codec-response-final")]
        if let Self::ResponseFinal(_) = self {
            return true;
        }
        #[cfg(feature = "codec-declare")]
        if let Self::Declare(declare) = self {
            return declare.interest_id.is_some();
        }
        false
    }
}

#[cfg(feature = "alloc")]
impl NetworkMessage {
    /// The word the documents print for this message: the dissection's
    /// `MessageName` word for each decoded arm, and `Unknown` for a MID this
    /// build has no envelope for, which is the word the transport walker gives
    /// a transport MID it does not know. Exhaustive, so an arm added later
    /// names itself or fails to compile.
    pub const fn name(&self) -> &'static str {
        match self {
            #[cfg(feature = "codec-request")]
            Self::Request(_) => "Request",
            #[cfg(feature = "codec-push")]
            Self::Push(_) => "Push",
            #[cfg(feature = "codec-response-final")]
            Self::ResponseFinal(_) => "ResponseFinal",
            Self::Oam(_) => "Oam",
            Self::Interest(_) => "Interest",
            #[cfg(feature = "codec-response")]
            Self::Response(_) => "Response",
            #[cfg(feature = "codec-declare")]
            Self::Declare(_) => "Declare",
            Self::Unknown { .. } => "Unknown",
        }
    }
}

#[cfg(feature = "alloc")]
impl NetworkMessage {
    /// What a conforming PARTICIPANT must do with this message's extension
    /// chains:
    /// [`ExtAdmission::UnknownMandatory`](crate::ext_admit::ExtAdmission::UnknownMandatory)
    /// means the message, or the body
    /// it carries, has an extension with the M bit set that the message does not
    /// define, and upstream refuses the whole message for it
    /// (`commons/zenoh-codec/src/common/extension.rs` @ `if u.is_mandatory() {`);
    /// [`ExtAdmission::MalformedExt`](crate::ext_admit::ExtAdmission::MalformedExt)
    /// means one of them carries an extension the message declares whose body that
    /// extension's reader refuses, which upstream's decoder refuses the whole message
    /// for as well ([`crate::ext_admit::judge_ext_entries`]).
    ///
    /// The network and zenoh-body counterpart of
    /// [`crate::inbound::InboundFrame::ext_admission`], and for the same reason a
    /// predicate beside the decode and not a refusal inside it: a capture must
    /// still SEE a message that carries an extension nobody here implements. The
    /// participant seam is `drive`'s dispatch, which turns it into a framing
    /// error. `Unknown` answers
    /// [`ExtAdmission::Unjudged`](crate::ext_admit::ExtAdmission::Unjudged): this
    /// build cannot
    /// name the message, so it has no space to judge it against.
    pub fn ext_admission(
        &self,
        rules: crate::ext_admit::ChainRules,
    ) -> crate::ext_admit::ExtAdmission {
        // Which of these a build uses depends on the codecs it selects.
        #[allow(unused_imports)]
        use crate::ext_admit::{
            ExtAdmission, ExtCarrier as C, NetworkEnvelope as N, ZenohBody as Z,
        };
        match self {
            #[cfg(feature = "codec-request")]
            Self::Request(request) => {
                use wz_codecs::request::RequestOwnedVariant as B;
                let body = match &request.body {
                    #[cfg(feature = "request-put-del")]
                    B::CodecZenohMsgPut(put) => RequestBodyChain::Put(judge_put_chain(rules, put)),
                    #[cfg(feature = "request-put-del")]
                    B::CodecZenohMsgDel(del) => RequestBodyChain::Del(del.extensions.entries()),
                    #[cfg(feature = "request-query")]
                    B::CodecZenohQuery(query) | B::Default { body: query, .. } => {
                        RequestBodyChain::Query(crate::ext_admit::judge_chain(
                            rules,
                            C::Zenoh(Z::Query),
                            query.extensions.entries(),
                        ))
                    }
                    B::Crossed(_) => RequestBodyChain::Crossed(core::marker::PhantomData),
                    // This build does not name a Put or a Del body, so it has no space to judge
                    // one against. The codec may still build the arms (another crate of the
                    // graph asked for `wz-codecs/request-put-del`); without them this is
                    // unreachable.
                    #[cfg(not(feature = "request-put-del"))]
                    #[allow(unreachable_patterns)]
                    _ => return ExtAdmission::Unjudged,
                };
                judge_request_chains(rules, request.extensions.entries(), body)
            }
            #[cfg(feature = "codec-push")]
            Self::Push(push) => {
                use wz_codecs::push::PushOwnedVariant as B;
                judge_push_chains(rules, push.extensions.entries(), || match &push.body {
                    B::CodecZenohMsgPut(put) | B::Default { body: put, .. } => {
                        judge_put_chain(rules, put)
                    }
                    B::CodecZenohMsgDel(del) => crate::ext_admit::judge_chain(
                        rules,
                        C::Zenoh(Z::Del),
                        del.extensions.entries(),
                    ),
                })
            }
            #[cfg(feature = "codec-response")]
            Self::Response(response) => {
                use wz_codecs::reply::ReplyOwnedVariant as R;
                use wz_codecs::response::ResponseOwnedVariant as B;
                let body = match &response.body {
                    B::CodecZenohReply(reply) | B::Default { body: reply, .. } => {
                        let data = match &reply.body {
                            R::CodecZenohMsgPut(put) | R::Default { body: put, .. } => {
                                judge_put_chain(rules, put)
                            }
                            R::CodecZenohMsgDel(del) => crate::ext_admit::judge_chain(
                                rules,
                                C::Zenoh(Z::Del),
                                del.extensions.entries(),
                            ),
                        };
                        ResponseBodyChain::Reply {
                            reply: reply.extensions.entries(),
                            data,
                        }
                    }
                    B::CodecZenohErr(err) => ResponseBodyChain::Err(err.extensions.entries()),
                };
                judge_response_chains(rules, response.extensions.entries(), body)
            }
            #[cfg(feature = "codec-response-final")]
            Self::ResponseFinal(done) => crate::ext_admit::judge_chain(
                rules,
                C::Network(N::ResponseFinal),
                done.extensions.entries(),
            ),
            Self::Oam(oam) => {
                crate::ext_admit::judge_chain(rules, C::Network(N::Oam), oam.extensions.entries())
            }
            Self::Interest(interest) => crate::ext_admit::judge_chain(
                rules,
                C::Network(N::Interest),
                interest.extensions.entries(),
            ),
            #[cfg(feature = "codec-declare")]
            Self::Declare(declare) => {
                use crate::ext_admit::DeclarationKind as K;
                use wz_codecs::declare::DeclareOwnedVariant as B;
                let (kind, chain) = match &declare.body {
                    B::CodecZenohDeclKexpr(d) => (K::KeyExpr, d.extensions.entries()),
                    B::CodecZenohUndeclKexpr(d) => (K::UndeclKeyExpr, d.extensions.entries()),
                    B::CodecZenohDeclSubscriber(d) => (K::Subscriber, d.extensions.entries()),
                    B::CodecZenohUndeclSubscriber(d) => {
                        (K::UndeclSubscriber, d.extensions.entries())
                    }
                    B::CodecZenohDeclQueryable(d) => (K::Queryable, d.extensions.entries()),
                    B::CodecZenohUndeclQueryable(d) => (K::UndeclQueryable, d.extensions.entries()),
                    B::CodecZenohDeclToken(d) => (K::Token, d.extensions.entries()),
                    B::CodecZenohUndeclToken(d) => (K::UndeclToken, d.extensions.entries()),
                    B::CodecZenohDeclFinal(d) | B::Default { body: d, .. } => {
                        (K::Final, d.extensions.entries())
                    }
                };
                crate::ext_admit::judge_declare_chains(
                    rules,
                    declare.extensions.entries(),
                    kind,
                    chain,
                )
            }
            Self::Unknown { .. } => ExtAdmission::Unjudged,
        }
    }
}

/// The verdict on a Push: its own chain, then the chain of the body it carries
/// (`body`). The owned message's ([`NetworkMessage::ext_admission`]); the Push read
/// where its frame lies keeps the same rule over the chains it reads (`push_read`), so the
/// receive path that delivers a Push without copying it refuses exactly what the one that
/// copies it does.
#[cfg(all(feature = "codec-push", feature = "alloc"))]
fn judge_push_chains<E: crate::ext_view::ExtEntryView>(
    rules: crate::ext_admit::ChainRules,
    outer: Option<&[E]>,
    body: impl FnOnce() -> crate::ext_admit::ExtAdmission,
) -> crate::ext_admit::ExtAdmission {
    use crate::ext_admit::{ExtCarrier as C, NetworkEnvelope as N};
    crate::ext_admit::then_judge(
        crate::ext_admit::judge_chain(rules, C::Network(N::Push), outer),
        body,
    )
}

/// The verdict on the chain of a Put body, its shared-memory marker included at the
/// place it stands: a Put holds the marker as a place among its entries and not as
/// one of them, so the chain is judged by the entries it writes, the marker among them
/// ([`crate::put_payload::chain_entries`]). The Push, the Reply and the Request
/// that carry a Put all judge it here.
// The union of its callers: the owned message's Push, Response and (with `request-put-del`)
// Request. A Put read where its frame lies is judged by `judge_put_view`.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        all(feature = "codec-request", feature = "request-put-del")
    )
))]
fn judge_put_chain<S: wz_codecs::msg_put::MsgPutStorage>(
    rules: crate::ext_admit::ChainRules,
    put: &wz_codecs::msg_put::MsgPutOwned<S>,
) -> crate::ext_admit::ExtAdmission {
    use crate::ext_admit::{ExtCarrier as C, ZenohBody as Z};
    crate::ext_admit::judge_entries(
        rules,
        C::Zenoh(Z::Put),
        crate::put_payload::chain_entries(put),
    )
}

/// The verdict on the chain of a Put read as its view, its shared-memory marker included at the
/// place it stands: the rule of `judge_put_chain` over the chain walked where the frame lies. The
/// readers of a Push, a Request and a Response judge the chain of the Put they carry as the read
/// shows it (`ext_admit::ChainAdmission`); this is the verdict their tests hold that one to.
#[cfg(all(
    test,
    feature = "codec-frame",
    any(
        all(feature = "codec-request", feature = "request-put-del"),
        all(feature = "codec-push", any(feature = "alloc", feature = "rx-push"))
    )
))]
fn judge_put_view(
    rules: crate::ext_admit::ChainRules,
    put: &wz_codecs::msg_put::MsgPutView<'_>,
) -> crate::ext_admit::ExtAdmission {
    use crate::ext_admit::{ExtCarrier as C, ZenohBody as Z};
    // A Put holds its shared-memory marker as a place among its entries, so the walk yields the
    // marker at that place, as `judge_put_chain` reads a held Put.
    crate::ext_admit::judge_entries(
        rules,
        C::Zenoh(Z::Put),
        crate::put_payload::view_chain(put).map(|(rest, place)| {
            use crate::put_payload::ChainEntry;
            let entries = sce_forge_runtime::codec::Entries::entries(rest);
            let at = place.unwrap_or(usize::MAX);
            entries
                .clone()
                .take(at)
                .map(ChainEntry::Entry)
                .chain(place.map(|_| ChainEntry::Marker))
                .chain(entries.skip(at).map(ChainEntry::Entry))
        }),
    )
}

/// The chain a Request's body carries, for [`judge_request_chains`]: a Put's or a Query's, already
/// judged ([`judge_put_chain`] reads a Put's shared-memory marker at its place), or a Del's
/// (generic entries, `E`). The owned message's; the Request read where its frame lies judges its
/// chains as it reads them (`request_read`).
///
/// The Put and Del are the arms of the `request-put-del` feature (zenoh takes only a Query as a
/// request body, zenoh-pico all three), the Query the arm of `request-query`. A build without the
/// Query's arm reads a Query body past by its framing (`Crossed`), so its chain is read by no
/// one and judged by no rule, as the generated crossing judges nothing it reads past.
#[cfg(all(feature = "alloc", feature = "codec-request"))]
enum RequestBodyChain<'c, E> {
    #[cfg(feature = "request-put-del")]
    Put(crate::ext_admit::ExtAdmission),
    #[cfg(feature = "request-put-del")]
    Del(Option<&'c [E]>),
    #[cfg(feature = "request-query")]
    Query(crate::ext_admit::ExtAdmission),
    Crossed(core::marker::PhantomData<&'c [E]>),
}

/// The verdict on a Request: its own chain, then its body's. The same order
/// the reader of a Request read where its frame lies (`request_read`) judges it in, over chains
/// it reads and does not hold.
#[cfg(all(feature = "alloc", feature = "codec-request"))]
fn judge_request_chains<E: crate::ext_view::ExtEntryView>(
    rules: crate::ext_admit::ChainRules,
    outer: Option<&[E]>,
    body: RequestBodyChain<'_, E>,
) -> crate::ext_admit::ExtAdmission {
    #[cfg(feature = "request-put-del")]
    use crate::ext_admit::ZenohBody as Z;
    use crate::ext_admit::{ExtCarrier as C, NetworkEnvelope as N};
    crate::ext_admit::then_judge(
        crate::ext_admit::judge_chain(rules, C::Network(N::Request), outer),
        || match body {
            #[cfg(feature = "request-put-del")]
            RequestBodyChain::Put(verdict) => verdict,
            #[cfg(feature = "request-put-del")]
            RequestBodyChain::Del(chain) => {
                crate::ext_admit::judge_chain(rules, C::Zenoh(Z::Del), chain)
            }
            #[cfg(feature = "request-query")]
            RequestBodyChain::Query(verdict) => verdict,
            RequestBodyChain::Crossed(_) => crate::ext_admit::ExtAdmission::Unjudged,
        },
    )
}

/// The chains a Response's body carries, for [`judge_response_chains`]: a
/// Reply's own and its data body's (a Put's or a Del's), or an Err's.
///
/// The owned message's only: a Response read where its frame lies judges its chains as it reads
/// them (`response_read`) and holds none.
#[cfg(all(feature = "alloc", feature = "codec-response"))]
enum ResponseBodyChain<'c, E> {
    /// A Reply's own chain, and the verdict on its data body's: a Put's is judged by
    /// [`judge_put_chain`], which reads its shared-memory marker at its place.
    Reply {
        reply: Option<&'c [E]>,
        data: crate::ext_admit::ExtAdmission,
    },
    Err(Option<&'c [E]>),
}

/// The verdict on a Response: its own chain, then its body's, a Reply's own
/// before its data's. The rule of the owned message, which the Response read
/// where its frame lies keeps over the chains it reads (`response_read`).
#[cfg(all(feature = "alloc", feature = "codec-response"))]
fn judge_response_chains<E: crate::ext_view::ExtEntryView>(
    rules: crate::ext_admit::ChainRules,
    outer: Option<&[E]>,
    body: ResponseBodyChain<'_, E>,
) -> crate::ext_admit::ExtAdmission {
    use crate::ext_admit::{ExtCarrier as C, NetworkEnvelope as N, ZenohBody as Z};
    crate::ext_admit::then_judge(
        crate::ext_admit::judge_chain(rules, C::Network(N::Response), outer),
        || match body {
            ResponseBodyChain::Reply { reply, data } => crate::ext_admit::then_judge(
                crate::ext_admit::judge_chain(rules, C::Zenoh(Z::Reply), reply),
                || data,
            ),
            ResponseBodyChain::Err(chain) => {
                crate::ext_admit::judge_chain(rules, C::Zenoh(Z::Err), chain)
            }
        },
    )
}

/// [`NetworkMessage::ext_admission`] for a Request read where its frame lies: the reference the
/// tests hold the reader of a Request to (`request_read`), which judges each chain as the read
/// shows it.
#[cfg(all(
    test,
    feature = "codec-frame",
    feature = "codec-request",
    feature = "rx-request",
    any(feature = "alloc", feature = "session-unicast", wz_group_frames)
))]
fn request_view_admission(
    rules: crate::ext_admit::ChainRules,
    request: &wz_codecs::request::RequestView<'_>,
) -> crate::ext_admit::ExtAdmission {
    #[cfg(any(feature = "request-query", feature = "request-put-del"))]
    use crate::ext_admit::ZenohBody as Z;
    use crate::ext_admit::{ExtCarrier as C, NetworkEnvelope as N};
    use crate::ext_view::walked;
    use wz_codecs::request::RequestViewVariant as B;
    // The rule of [`judge_request_chains`] -- the envelope's chain, then the body's -- over chains
    // that are walked where the frame lies and not held, so no entry is decoded into a slot.
    crate::ext_admit::then_judge(
        crate::ext_admit::judge_entries(
            rules,
            C::Network(N::Request),
            request
                .extensions
                .as_option()
                .map(|chain| walked(Some(chain))),
        ),
        || match &request.body {
            #[cfg(feature = "request-put-del")]
            B::CodecZenohMsgPut(put) => judge_put_view(rules, put),
            #[cfg(feature = "request-put-del")]
            B::CodecZenohMsgDel(del) => crate::ext_admit::judge_entries(
                rules,
                C::Zenoh(Z::Del),
                del.extensions.as_option().map(|chain| walked(Some(chain))),
            ),
            #[cfg(feature = "request-query")]
            B::CodecZenohQuery(query) | B::Default { body: query, .. } => {
                crate::ext_admit::judge_entries(
                    rules,
                    C::Zenoh(Z::Query),
                    query
                        .extensions
                        .as_option()
                        .map(|chain| walked(Some(chain))),
                )
            }
            // A body read past by its framing: its chain is not read.
            B::Crossed(_) => crate::ext_admit::ExtAdmission::Unjudged,
            // As in `ext_admission`: a Put or Del body this build does not name is not judged.
            #[cfg(not(feature = "request-put-del"))]
            #[allow(unreachable_patterns)]
            _ => crate::ext_admit::ExtAdmission::Unjudged,
        },
    )
}

/// [`NetworkMessage::ext_admission`] for a Response read where its frame lies: the reference the
/// tests hold the reader of a Response to (`response_read`), which judges each chain as it
/// reads it.
#[cfg(all(
    test,
    feature = "codec-frame",
    feature = "codec-response",
    feature = "rx-response",
    any(test, feature = "session-unicast", wz_group_frames)
))]
fn response_view_admission(
    rules: crate::ext_admit::ChainRules,
    response: &wz_codecs::response::ResponseView<'_>,
) -> crate::ext_admit::ExtAdmission {
    use crate::ext_admit::{ExtCarrier as C, NetworkEnvelope as N, ZenohBody as Z};
    use crate::ext_view::walked;
    use wz_codecs::reply::ReplyViewVariant as R;
    use wz_codecs::response::ResponseViewVariant as B;
    // The rule of [`judge_response_chains`] -- the envelope's chain, then a Reply's own before
    // its data's, or an Err's -- over chains that are walked where the frame lies and not held,
    // so no entry is decoded into a slot.
    crate::ext_admit::then_judge(
        crate::ext_admit::judge_entries(
            rules,
            C::Network(N::Response),
            response
                .extensions
                .as_option()
                .map(|chain| walked(Some(chain))),
        ),
        || match &response.body {
            B::CodecZenohReply(reply) | B::Default { body: reply, .. } => {
                crate::ext_admit::then_judge(
                    crate::ext_admit::judge_entries(
                        rules,
                        C::Zenoh(Z::Reply),
                        reply
                            .extensions
                            .as_option()
                            .map(|chain| walked(Some(chain))),
                    ),
                    || match &reply.body {
                        // A Put holds its shared-memory marker as a place among its entries, so the
                        // walk yields the marker at that place, as `judge_put_chain` reads a held
                        // Put.
                        R::CodecZenohMsgPut(put) | R::Default { body: put, .. } => {
                            crate::ext_admit::judge_entries(
                                rules,
                                C::Zenoh(Z::Put),
                                crate::put_payload::view_chain(put).map(|(rest, place)| {
                                    use crate::put_payload::ChainEntry;
                                    let entries = sce_forge_runtime::codec::Entries::entries(rest);
                                    let at = place.unwrap_or(usize::MAX);
                                    entries
                                        .clone()
                                        .take(at)
                                        .map(ChainEntry::Entry)
                                        .chain(place.map(|_| ChainEntry::Marker))
                                        .chain(entries.skip(at).map(ChainEntry::Entry))
                                }),
                            )
                        }
                        R::CodecZenohMsgDel(del) => crate::ext_admit::judge_entries(
                            rules,
                            C::Zenoh(Z::Del),
                            del.extensions.as_option().map(|chain| walked(Some(chain))),
                        ),
                    },
                )
            }
            B::CodecZenohErr(err) => crate::ext_admit::judge_entries(
                rules,
                C::Zenoh(Z::Err),
                err.extensions.as_option().map(|chain| walked(Some(chain))),
            ),
        },
    )
}

/// What upstream sends on of `message` when it routes it: the message its decoder made, which
/// holds exactly the extensions the message (or a body it carries) declares, each once, with the
/// value of the last entry the chain carried of it, and the entries a zenoh body carries of an
/// extension it does not declare. `None` when the router sends `message` on as it came, which is
/// nearly every message.
///
/// Upstream's decoders assign each entry an extension's arm meets to the one field that extension
/// has, so a repeated extension is held as its last entry
/// ([`crate::ext_view::last_by_eid`]), and its encoders write each field once
/// (`commons/zenoh-codec/src/network/push.rs` @ `if let Some(ts) = ext_tstamp.as_ref() {`): a
/// router that forwards a chain carrying an extension twice sends the extension once. An entry of
/// an extension the network envelope or a declaration does not declare is read and let go
/// (`commons/zenoh-codec/src/common/extension.rs` @
/// `let (_, has_ext): (ZExtUnknown, bool) = read_inner(&mut *reader, s, header)?;`, reached from
/// each envelope's reader as `commons/zenoh-codec/src/network/push.rs` @
/// `has_ext = extension::skip(reader, "Push", ext)?;`), so upstream's router forwards none of it.
/// A zenoh body keeps each such entry instead
/// (`commons/zenoh-codec/src/zenoh/put.rs` @ `ext_unknown.push(u);`), and upstream forwards it
/// as it came, a repeated one as often as it came.
///
/// A wz router forwards what upstream's does. A relay that copies bytes it cannot interpret
/// forwards claims it never judged, and the preset's routers do not carry them, so a mesh that
/// mixes the two behaves the same whichever router a message crosses. A mandatory extension the
/// message does not declare is not a case here: the participant refuses the whole message before
/// it is routed ([`crate::ext_admit::ExtAdmission::UnknownMandatory`]). An extension wz itself
/// declares on a kind, the mesh hop limit of a Push, is routed as a declared one. wz holds a
/// chain as it came and its egress writes what it holds, so the router makes this message of the
/// one it received before it routes it, and every way a routed message leaves (a mesh face, a
/// client's carrier, a group) sends it. Which entries go is one rule, `routing_drops_at`.
///
/// A Query's value is one extension upstream reads from two entries, the shared-memory marker and
/// the value after it (`commons/zenoh-codec/src/zenoh/query.rs` @
/// `ext::QueryBodyType::SID | ext::QueryBodyType::VID => {`): the last value is kept with the
/// marker before it, when it has one, and every other value and marker is dropped.
#[cfg(feature = "alloc")]
pub fn as_routed(message: &NetworkMessage) -> Option<NetworkMessage> {
    // Which of these a build uses depends on the codecs it selects.
    #[allow(unused_imports)]
    use crate::ext_admit::{
        DeclarationKind as K, ExtCarrier as C, NetworkEnvelope as N, ZenohBody as Z,
    };
    use crate::held_list::HeldList;
    match message {
        #[cfg(feature = "codec-request")]
        NetworkMessage::Request(request) => {
            request_as_routed(request).map(|r| NetworkMessage::Request(Box::new(r)))
        }
        #[cfg(feature = "codec-push")]
        NetworkMessage::Push(push) => {
            push_as_routed(push).map(|p| NetworkMessage::Push(Box::new(p)))
        }
        #[cfg(feature = "codec-response")]
        NetworkMessage::Response(response) => {
            use wz_codecs::reply::ReplyOwnedVariant as R;
            use wz_codecs::response::ResponseOwnedVariant as B;
            let body = match &response.body {
                B::CodecZenohReply(reply) | B::Default { body: reply, .. } => {
                    routing_drops(C::Zenoh(Z::Reply), reply.extensions.entries())
                        || match &reply.body {
                            R::CodecZenohMsgPut(put) | R::Default { body: put, .. } => {
                                put_routing_drops(put)
                            }
                            R::CodecZenohMsgDel(del) => {
                                routing_drops(C::Zenoh(Z::Del), del.extensions.entries())
                            }
                        }
                }
                B::CodecZenohErr(err) => routing_drops(C::Zenoh(Z::Err), err.extensions.entries()),
            };
            if !body && !routing_drops(C::Network(N::Response), response.extensions.entries()) {
                return None;
            }
            let mut response = response.clone();
            drop_for_routing(
                C::Network(N::Response),
                &mut response.header,
                &mut response.extensions,
            )
            .ok()?;
            match &mut response.body {
                B::CodecZenohReply(reply) | B::Default { body: reply, .. } => {
                    drop_for_routing(C::Zenoh(Z::Reply), &mut reply.header, &mut reply.extensions)
                        .ok()?;
                    match &mut reply.body {
                        R::CodecZenohMsgPut(put) | R::Default { body: put, .. } => {
                            drop_for_routing_put(put).ok()?
                        }
                        R::CodecZenohMsgDel(del) => {
                            drop_for_routing(C::Zenoh(Z::Del), &mut del.header, &mut del.extensions)
                                .ok()?
                        }
                    }
                }
                B::CodecZenohErr(err) => {
                    drop_for_routing(C::Zenoh(Z::Err), &mut err.header, &mut err.extensions).ok()?
                }
            }
            Some(NetworkMessage::Response(response))
        }
        #[cfg(feature = "codec-response-final")]
        NetworkMessage::ResponseFinal(done) => {
            if !routing_drops(C::Network(N::ResponseFinal), done.extensions.entries()) {
                return None;
            }
            let mut done = done.clone();
            drop_for_routing(
                C::Network(N::ResponseFinal),
                &mut done.header,
                &mut done.extensions,
            )
            .ok()?;
            Some(NetworkMessage::ResponseFinal(done))
        }
        NetworkMessage::Oam(oam) => {
            if !routing_drops(C::Network(N::Oam), oam.extensions.entries()) {
                return None;
            }
            let mut oam = oam.clone();
            drop_for_routing(C::Network(N::Oam), &mut oam.header, &mut oam.extensions).ok()?;
            Some(NetworkMessage::Oam(oam))
        }
        NetworkMessage::Interest(interest) => {
            if !routing_drops(C::Network(N::Interest), interest.extensions.entries()) {
                return None;
            }
            let mut interest = interest.clone();
            drop_for_routing(
                C::Network(N::Interest),
                &mut interest.header,
                &mut interest.extensions,
            )
            .ok()?;
            Some(NetworkMessage::Interest(interest))
        }
        #[cfg(feature = "codec-declare")]
        NetworkMessage::Declare(declare) => {
            use wz_codecs::declare::DeclareOwnedVariant as B;
            let body = match &declare.body {
                B::CodecZenohDeclKexpr(d) => {
                    routing_drops(C::Declaration(K::KeyExpr), d.extensions.entries())
                }
                B::CodecZenohUndeclKexpr(d) => {
                    routing_drops(C::Declaration(K::UndeclKeyExpr), d.extensions.entries())
                }
                B::CodecZenohDeclSubscriber(d) => {
                    routing_drops(C::Declaration(K::Subscriber), d.extensions.entries())
                }
                B::CodecZenohUndeclSubscriber(d) => {
                    routing_drops(C::Declaration(K::UndeclSubscriber), d.extensions.entries())
                }
                B::CodecZenohDeclQueryable(d) => {
                    routing_drops(C::Declaration(K::Queryable), d.extensions.entries())
                }
                B::CodecZenohUndeclQueryable(d) => {
                    routing_drops(C::Declaration(K::UndeclQueryable), d.extensions.entries())
                }
                B::CodecZenohDeclToken(d) => {
                    routing_drops(C::Declaration(K::Token), d.extensions.entries())
                }
                B::CodecZenohUndeclToken(d) => {
                    routing_drops(C::Declaration(K::UndeclToken), d.extensions.entries())
                }
                B::CodecZenohDeclFinal(d) | B::Default { body: d, .. } => {
                    routing_drops(C::Declaration(K::Final), d.extensions.entries())
                }
            };
            if !body && !routing_drops(C::Network(N::Declare), declare.extensions.entries()) {
                return None;
            }
            let mut declare = declare.clone();
            drop_for_routing(
                C::Network(N::Declare),
                &mut declare.header,
                &mut declare.extensions,
            )
            .ok()?;
            match &mut declare.body {
                B::CodecZenohDeclKexpr(d) => {
                    drop_for_routing(C::Declaration(K::KeyExpr), &mut d.header, &mut d.extensions)
                        .ok()?
                }
                B::CodecZenohUndeclKexpr(d) => drop_for_routing(
                    C::Declaration(K::UndeclKeyExpr),
                    &mut d.header,
                    &mut d.extensions,
                )
                .ok()?,
                B::CodecZenohDeclSubscriber(d) => drop_for_routing(
                    C::Declaration(K::Subscriber),
                    &mut d.header,
                    &mut d.extensions,
                )
                .ok()?,
                B::CodecZenohUndeclSubscriber(d) => drop_for_routing(
                    C::Declaration(K::UndeclSubscriber),
                    &mut d.header,
                    &mut d.extensions,
                )
                .ok()?,
                B::CodecZenohDeclQueryable(d) => drop_for_routing(
                    C::Declaration(K::Queryable),
                    &mut d.header,
                    &mut d.extensions,
                )
                .ok()?,
                B::CodecZenohUndeclQueryable(d) => drop_for_routing(
                    C::Declaration(K::UndeclQueryable),
                    &mut d.header,
                    &mut d.extensions,
                )
                .ok()?,
                B::CodecZenohDeclToken(d) => {
                    drop_for_routing(C::Declaration(K::Token), &mut d.header, &mut d.extensions)
                        .ok()?
                }
                B::CodecZenohUndeclToken(d) => drop_for_routing(
                    C::Declaration(K::UndeclToken),
                    &mut d.header,
                    &mut d.extensions,
                )
                .ok()?,
                B::CodecZenohDeclFinal(d) | B::Default { body: d, .. } => {
                    drop_for_routing(C::Declaration(K::Final), &mut d.header, &mut d.extensions)
                        .ok()?
                }
            }
            Some(NetworkMessage::Declare(declare))
        }
        NetworkMessage::Unknown { .. } => None,
    }
}

/// [`as_routed`] for a Request: the message a router routes of the one it received, or `None`
/// when the router sends it on as it came. Its own function for the router's multicast ingress,
/// which is handed a Request and not a [`NetworkMessage`].
#[cfg(all(feature = "alloc", feature = "codec-request"))]
pub fn request_as_routed(request: &RequestOwned<WireStorage>) -> Option<RequestOwned<WireStorage>> {
    #[cfg(any(feature = "request-query", feature = "request-put-del"))]
    use crate::ext_admit::ZenohBody as Z;
    use crate::ext_admit::{ExtCarrier as C, NetworkEnvelope as N};
    use crate::held_list::HeldList;
    use wz_codecs::request::RequestOwnedVariant as B;
    let body = match &request.body {
        #[cfg(feature = "request-put-del")]
        B::CodecZenohMsgPut(put) => put_routing_drops(put),
        #[cfg(feature = "request-put-del")]
        B::CodecZenohMsgDel(del) => routing_drops(C::Zenoh(Z::Del), del.extensions.entries()),
        #[cfg(feature = "request-query")]
        B::CodecZenohQuery(query) | B::Default { body: query, .. } => {
            routing_drops(C::Zenoh(Z::Query), query.extensions.entries())
        }
        // A body read past by its framing is held as its bytes: nothing of it is read to drop.
        B::Crossed(_) => false,
        #[cfg(not(feature = "request-put-del"))]
        #[allow(unreachable_patterns)]
        _ => false,
    };
    if !body && !routing_drops(C::Network(N::Request), request.extensions.entries()) {
        return None;
    }
    let mut request = request.clone();
    drop_for_routing(
        C::Network(N::Request),
        &mut request.header,
        &mut request.extensions,
    )
    .ok()?;
    match &mut request.body {
        #[cfg(feature = "request-put-del")]
        B::CodecZenohMsgPut(put) => drop_for_routing_put(put).ok()?,
        #[cfg(feature = "request-put-del")]
        B::CodecZenohMsgDel(del) => {
            drop_for_routing(C::Zenoh(Z::Del), &mut del.header, &mut del.extensions).ok()?
        }
        #[cfg(feature = "request-query")]
        B::CodecZenohQuery(query) | B::Default { body: query, .. } => {
            drop_for_routing_query(query).ok()?
        }
        B::Crossed(_) => {}
        #[cfg(not(feature = "request-put-del"))]
        #[allow(unreachable_patterns)]
        _ => {}
    }
    Some(request)
}

/// [`as_routed`] for a Push, for the router's multicast ingress as `request_as_routed` (with
/// `codec-request`) is for a Request.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn push_as_routed(push: &PushOwned<WireStorage>) -> Option<PushOwned<WireStorage>> {
    use crate::ext_admit::{ExtCarrier as C, NetworkEnvelope as N, ZenohBody as Z};
    use crate::held_list::HeldList;
    use wz_codecs::push::PushOwnedVariant as B;
    let body = match &push.body {
        B::CodecZenohMsgPut(put) | B::Default { body: put, .. } => put_routing_drops(put),
        B::CodecZenohMsgDel(del) => routing_drops(C::Zenoh(Z::Del), del.extensions.entries()),
    };
    if !body && !routing_drops(C::Network(N::Push), push.extensions.entries()) {
        return None;
    }
    let mut push = push.clone();
    drop_for_routing(C::Network(N::Push), &mut push.header, &mut push.extensions).ok()?;
    match &mut push.body {
        B::CodecZenohMsgPut(put) | B::Default { body: put, .. } => {
            drop_for_routing_put(put).ok()?
        }
        B::CodecZenohMsgDel(del) => {
            drop_for_routing(C::Zenoh(Z::Del), &mut del.header, &mut del.extensions).ok()?
        }
    }
    Some(push)
}

/// Whether a Push read where its frame lies is routed as it came: none of its chains carries an
/// entry a router drops ([`as_routed`]), so the record needs no owned form to be routed. Read
/// in one walk of each chain, by the rule `routing_drops_at` applies to a held one.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn push_view_is_as_routed(push: &wz_codecs::push::PushView<'_>) -> bool {
    use crate::ext_admit::{ExtCarrier as C, NetworkEnvelope as N, ZenohBody as Z};
    use wz_codecs::push::PushViewVariant as B;
    let body = match &push.body {
        B::CodecZenohMsgPut(put) | B::Default { body: put, .. } => routing_drops_in(
            C::Zenoh(Z::Put),
            crate::put_payload::view_chain(put)
                .map(|(rest, _)| sce_forge_runtime::codec::Entries::entries(rest))
                .into_iter()
                .flatten(),
        ),
        B::CodecZenohMsgDel(del) => routing_drops_in(
            C::Zenoh(Z::Del),
            crate::ext_view::walked(del.extensions.as_option()),
        ),
    };
    !body
        && !routing_drops_in(
            C::Network(N::Push),
            crate::ext_view::walked(push.extensions.as_option()),
        )
}

/// [`routing_drops`] over the entries a chain yields, in one walk: an extension the carrier
/// declares carried twice, or one it does not declare on a carrier whose readers skip it. That is
/// whether [`routing_drops_at`] drops any entry, read without a slice to look ahead in.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
fn routing_drops_in<E: crate::ext_view::ExtEntryView>(
    carrier: crate::ext_admit::ExtCarrier,
    chain: impl IntoIterator<Item = E>,
) -> bool {
    let Some(declared) = crate::ext_admit::declared_identities(carrier) else {
        return false;
    };
    // The identities met so far, one bit each.
    let mut seen = [0u64; 4];
    for entry in chain {
        let eid = entry.eid();
        if declared.contains(&eid) || wz_declared(carrier).contains(&eid) {
            let bit = 1u64 << (eid & 63);
            let Some(word) = seen.get_mut(usize::from(eid >> 6)) else {
                continue;
            };
            if *word & bit != 0 {
                return true;
            }
            *word |= bit;
        } else if !matches!(carrier, crate::ext_admit::ExtCarrier::Zenoh(_)) {
            return true;
        }
    }
    false
}

/// Whether a router drops an entry of `chain`, a chain of the message `carrier` names
/// ([`routing_drops_at`]).
#[cfg(feature = "alloc")]
fn routing_drops<E: crate::ext_view::ExtEntryView>(
    carrier: crate::ext_admit::ExtCarrier,
    chain: Option<&[E]>,
) -> bool {
    let (Some(chain), Some(declared)) = (chain, crate::ext_admit::declared_identities(carrier))
    else {
        return false;
    };
    (0..chain.len()).any(|at| routing_drops_at(carrier, chain, at, declared))
}

/// Whether a router drops the entry at `at` of `chain`, a chain of the message `carrier` names,
/// whose reader declares `declared`: the one rule [`as_routed`] makes every routed chain by.
///
/// An entry of a declared extension, upstream's or wz's own ([`wz_declared`]), is dropped when a
/// later entry carries the extension again, since upstream's decoder holds the later one in its
/// place. An entry of an extension the carrier does not declare is dropped from a network
/// envelope and from a declaration, whose readers skip it, and kept on a zenoh body, whose
/// readers hold it (`commons/zenoh-codec/src/zenoh/put.rs` @ `ext_unknown.push(u);`).
#[cfg(feature = "alloc")]
fn routing_drops_at<E: crate::ext_view::ExtEntryView>(
    carrier: crate::ext_admit::ExtCarrier,
    chain: &[E],
    at: usize,
    declared: &[u8],
) -> bool {
    chain.get(at).is_some_and(|entry| {
        let eid = entry.eid();
        if declared.contains(&eid) || wz_declared(carrier).contains(&eid) {
            chain
                .iter()
                .skip(at.saturating_add(1))
                .any(|later| later.eid() == eid)
        } else {
            !matches!(carrier, crate::ext_admit::ExtCarrier::Zenoh(_))
        }
    })
}

/// The extensions wz declares on the message `carrier` names beyond upstream's: the mesh hop
/// limit of a Push ([`crate::push_routing_context::HOPLIMIT_EXT_HEADER`]), which each node of a
/// wz mesh reads and counts down, so a router that dropped it would hand the next hop a fresh
/// budget and lift the bound it keeps on a loop.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
fn wz_declared(carrier: crate::ext_admit::ExtCarrier) -> &'static [u8] {
    use crate::ext_admit::{ExtCarrier as C, NetworkEnvelope as N};
    if carrier == C::Network(N::Push) {
        &[crate::push_routing_context::HOPLIMIT_EXT_HEADER]
    } else {
        &[]
    }
}

/// The extensions wz declares on the message `carrier` names beyond upstream's: none in a build
/// that carries no Push.
#[cfg(all(feature = "alloc", not(feature = "codec-push")))]
fn wz_declared(_carrier: crate::ext_admit::ExtCarrier) -> &'static [u8] {
    &[]
}

/// Drop from `list` each entry a router drops ([`routing_drops_at`]), keeping the order of the
/// rest.
#[cfg(feature = "alloc")]
fn retain_routed<E: crate::ext_view::ExtEntryView>(
    carrier: crate::ext_admit::ExtCarrier,
    list: &mut Vec<E>,
    declared: &[u8],
) {
    let entries: &[E] = list;
    let dropped: Vec<bool> = (0..entries.len())
        .map(|at| routing_drops_at(carrier, entries, at, declared))
        .collect();
    let mut dropped = dropped.into_iter();
    list.retain(|_| !dropped.next().unwrap_or(false));
}

/// [`retain_routed`] on the chain a message holds of the generic entry, its chain flags set again
/// for the entries that are left and the message's `header` flag set to whether any is. A chain
/// of extensions the carrier does not declare alone is left empty, and the message is routed with
/// none.
#[cfg(feature = "alloc")]
fn drop_for_routing<
    S: wz_codecs::ext_entry::ExtEntryStorage,
    L: crate::held_list::GrowableList<wz_codecs::ext_entry::ExtEntryOwned<S>>,
    const MAX: usize,
    const MIN: usize,
>(
    carrier: crate::ext_admit::ExtCarrier,
    header: &mut u8,
    chain: &mut sce_forge_runtime::codec::Maybe<sce_forge_runtime::codec::Bounded<L, MAX, MIN>>,
) -> Result<(), sce_forge_runtime::codec::CodecError> {
    let Some(declared) = crate::ext_admit::declared_identities(carrier) else {
        return Ok(());
    };
    crate::held_list::edit_chain(chain, |list| {
        if let Some(list) = list {
            retain_routed(carrier, list, declared);
            crate::ext_nodeid::apply_chain_z_bits(list);
        }
    })?;
    crate::ext_nodeid::sync_header_z(header, chain.is_some());
    Ok(())
}

/// Whether a router drops an entry of a Put's chain ([`routing_drops_at`]). The shared-memory
/// marker is a place of the chain and cannot be repeated.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        all(feature = "codec-request", feature = "request-put-del")
    )
))]
fn put_routing_drops<S: wz_codecs::msg_put::MsgPutStorage>(
    put: &wz_codecs::msg_put::MsgPutOwned<S>,
) -> bool {
    use crate::ext_admit::{ExtCarrier as C, ZenohBody as Z};
    routing_drops(C::Zenoh(Z::Put), Some(crate::put_payload::chain(put)))
}

/// [`drop_for_routing`] for a Put's chain, the shared-memory marker kept at its place.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        all(feature = "codec-request", feature = "request-put-del")
    )
))]
fn drop_for_routing_put<S: wz_codecs::msg_put::MsgPutStorage>(
    put: &mut wz_codecs::msg_put::MsgPutOwned<S>,
) -> Result<(), sce_forge_runtime::codec::CodecError> {
    use crate::ext_admit::{ExtCarrier as C, ZenohBody as Z};
    use crate::put_payload::ChainEntry;
    use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
    let Some(declared) = crate::ext_admit::declared_identities(C::Zenoh(Z::Put)) else {
        return Ok(());
    };
    // The whole chain, the marker an entry at its place, as `set_chain` takes it back.
    let mut entries: Vec<ExtEntryOwned<S>> = crate::put_payload::chain_entries(put)
        .map(|walk| {
            walk.map(|entry| match entry {
                ChainEntry::Marker => ExtEntryOwned {
                    header: crate::put_payload::marker_header(),
                    body: ExtEntryOwnedVariant::CodecZenohExtUnit(
                        wz_codecs::ext_unit::ExtUnit::default(),
                    ),
                },
                ChainEntry::Entry(entry) => entry.clone(),
            })
            .collect()
        })
        .unwrap_or_default();
    retain_routed(C::Zenoh(Z::Put), &mut entries, declared);
    crate::ext_nodeid::apply_chain_z_bits(&mut entries);
    crate::put_payload::set_chain(put, entries)
}

/// [`drop_for_routing`] for a Query's chain, whose value is the marker and the entry after it.
#[cfg(all(feature = "alloc", feature = "request-query"))]
fn drop_for_routing_query(
    query: &mut crate::wire::parts::QueryOwned,
) -> Result<(), sce_forge_runtime::codec::CodecError> {
    use crate::ext_admit::{ExtCarrier as C, ZenohBody as Z};
    use crate::ext_header::body_eid::{QUERY_SHM, QUERY_VALUE};
    use crate::ext_header::EXT_FLAG_Z;
    use crate::ext_view::ExtEntryView;
    let Some(declared) = crate::ext_admit::declared_identities(C::Zenoh(Z::Query)) else {
        return Ok(());
    };
    let Some(lawful) = query.extensions.take() else {
        return Ok(());
    };
    let mut chain = crate::held_list::GrowableList::into_vec(lawful.into_parts().1.into_inner());
    let value = crate::ext_view::last_index_by_eid(&chain, QUERY_VALUE);
    let marker = value
        .and_then(|at| at.checked_sub(1))
        .filter(|at| chain.get(*at).is_some_and(|entry| entry.eid() == QUERY_SHM));
    let dropped: Vec<bool> = (0..chain.len())
        .map(|at| match chain.get(at).map(ExtEntryView::eid) {
            Some(QUERY_VALUE) => Some(at) != value,
            Some(QUERY_SHM) => Some(at) != marker,
            _ => routing_drops_at(C::Zenoh(Z::Query), &chain, at, declared),
        })
        .collect();
    let mut dropped = dropped.into_iter();
    chain.retain(|_| !dropped.next().unwrap_or(false));
    let last = chain.len().saturating_sub(1);
    for (at, entry) in chain.iter_mut().enumerate() {
        entry.header = if at == last {
            entry.header & !EXT_FLAG_Z
        } else {
            entry.header | EXT_FLAG_Z
        };
    }
    query.extensions = Some(crate::held_list::lawful(crate::held_list::held(chain)?)?).into();
    Ok(())
}

/// R74 — decode a `Frame.payload` byte slice into the in-order batch
/// of network messages it carries.
///
/// Loop shape: peek the cursor's next byte, mask to `mid = byte & 0x1F`,
/// dispatch to the matching envelope decoder. On `N_MID_REQUEST` calls
/// `Request::decode` which re-reads the header byte itself (peek-byte
/// primitive per RFC §5.B Y3 atomic 2b-ii) so no double-consumption.
/// On a network MID this build has no decoder for, absorbs the remaining
/// bytes as `Unknown { mid, body }` and terminates the batch loop — see
/// [`NetworkMessage::Unknown`] for the rationale. A MID of neither space
/// (`0x08` to `0x18`) fails the batch, as one that does not decode.
///
/// An empty `bytes` slice returns `Ok(vec![])` (an empty batch is a
/// valid Frame.payload — the transport envelope is fine, no
/// application-layer records).
///
/// Codec errors propagate as `CodecError`. The caller is responsible
/// for deciding whether to surface them as a transport-FSM
/// `FramingError` (current `poll_and_dispatch_one` behavior, since the
/// transport envelope already parsed but the application-layer batch
/// is malformed) or to log and continue with the partially-decoded
/// batch.
///
/// R311g — gated on `codec-frame`. The only caller is the
/// `InboundFrame::Frame` arm in `poll_and_dispatch_one` (also
/// codec-frame-gated), so a codec-frame-OFF build never reaches a
/// caller; cfg-gating the definition itself elides ~80 lines of
/// dispatch + the `NetworkMessage` decoders for every body codec
/// without leaving an orphan public symbol. Individual match arms
/// inside this function carry their own per-body cfg
/// (`N_MID_PUSH` under `codec-push`, etc.).
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub fn parse_frame_payload(bytes: &[u8]) -> Result<Vec<NetworkMessage>, CodecError> {
    parse_batch(bytes, NO_ORIGIN, None).map(|(messages, _)| messages)
}

/// [`parse_frame_payload`] over a frame that can be shared: each decoded
/// message's byte fields are ranges of `origin` (on an AP build) rather than
/// copies out of it. The decode runs over `origin`'s own bytes, which is what
/// makes a slice of them recognisable as part of `origin`; handing in a copy of
/// the frame would decode correctly and share nothing.
///
/// Off `rx-shared-bytes` there is nothing to share, and this is
/// [`parse_frame_payload`] over the same bytes.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub fn parse_frame_payload_in(
    origin: &crate::link::RxBytes,
) -> Result<Vec<NetworkMessage>, CodecError> {
    #[cfg(feature = "rx-shared-bytes")]
    let parsed = parse_batch(origin.as_slice(), Some(origin), None);
    #[cfg(not(feature = "rx-shared-bytes"))]
    let parsed = parse_batch(origin.as_slice(), NO_ORIGIN, None);
    parsed.map(|(messages, _)| messages)
}

/// [`parse_frame_payload`] for a batch that exists only as a BORROWED slice,
/// which is the one shape a completed reassembly chain has: its bytes are a slot
/// of the reassembler, reused the moment the completion returns, so nothing
/// decoded out of it may keep pointing there.
///
/// On an AP build the batch is copied ONCE into a buffer that can be shared
/// (see [`RxBytes::lend`](crate::link::RxBytes::lend)) and walked from there, so
/// each message holds a range of that one copy; the per-message copies the walk
/// used to make are the same bytes, so the total moved is unchanged. That is
/// also why this is not a policy of [`parse_frame_payload`] itself: a caller
/// whose bytes are already a frame has a copy to save and should call
/// [`parse_frame_payload_in`] instead. Off `rx-shared-bytes` there is nothing to
/// share, a lent copy would be a second copy for nothing, and this is
/// [`parse_frame_payload`] over the same bytes.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub fn parse_frame_payload_lending(bytes: &[u8]) -> Result<Vec<NetworkMessage>, CodecError> {
    #[cfg(feature = "rx-shared-bytes")]
    {
        parse_frame_payload_in(&crate::link::RxBytes::lend(bytes.to_vec()))
    }
    #[cfg(not(feature = "rx-shared-bytes"))]
    {
        parse_frame_payload(bytes)
    }
}

/// The batch a participant may act on: what [`parse_frame_payload_in`] decodes, or the refusal of
/// the first message whose chains a conforming participant must refuse the whole batch for, judged
/// in the same pass as the decode. A Push is judged as its chains are read; any other message by
/// its own verdict ([`NetworkMessage::ext_admission`]). A batch that does not decode is refused
/// with its codec error, ahead of any refusal of the rule.
///
/// The decode itself reads such a batch, so a capture sees it; this is the one place a
/// participant stops it, by the rules its link reads chains by (`rules`).
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub fn admit_frame_payload_in(
    rules: crate::ext_admit::ChainRules,
    origin: &crate::link::RxBytes,
) -> Result<Vec<NetworkMessage>, crate::parse_error::InboundParseError> {
    #[cfg(feature = "rx-shared-bytes")]
    let parsed = parse_batch(origin.as_slice(), Some(origin), Some(rules));
    #[cfg(not(feature = "rx-shared-bytes"))]
    let parsed = parse_batch(origin.as_slice(), NO_ORIGIN, Some(rules));
    admitted(parsed)
}

/// [`admit_frame_payload_in`] for a batch that exists only as a borrowed slice, as
/// [`parse_frame_payload_lending`] is [`parse_frame_payload_in`] for one.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub fn admit_frame_payload_lending(
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
) -> Result<Vec<NetworkMessage>, crate::parse_error::InboundParseError> {
    #[cfg(feature = "rx-shared-bytes")]
    {
        admit_frame_payload_in(rules, &crate::link::RxBytes::lend(bytes.to_vec()))
    }
    #[cfg(not(feature = "rx-shared-bytes"))]
    {
        admitted(parse_batch(bytes, NO_ORIGIN, Some(rules)))
    }
}

/// What a participant acts on of a judged batch ([`parse_batch`]): the codec's error first, then
/// the rule's refusal, then the messages.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn admitted(
    parsed: Result<
        (
            Vec<NetworkMessage>,
            Option<crate::parse_error::InboundParseError>,
        ),
        CodecError,
    >,
) -> Result<Vec<NetworkMessage>, crate::parse_error::InboundParseError> {
    match parsed {
        Ok((messages, None)) => Ok(messages),
        Ok((_, Some(refusal))) => Err(refusal),
        Err(error) => Err(crate::parse_error::InboundParseError::Codec(error)),
    }
}

/// The messages of a batch, and, judged by the rules `judge` names, the refusal of the
/// mandatory-extension rule of the first of them a participant must refuse, by the verdict each
/// decode returns. A capture names none: it judges nothing.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn parse_batch(
    bytes: &[u8],
    origin: Origin<'_>,
    judge: Option<crate::ext_admit::ChainRules>,
) -> Result<
    (
        Vec<NetworkMessage>,
        Option<crate::parse_error::InboundParseError>,
    ),
    CodecError,
> {
    let mut messages = Vec::new();
    let mut refusal = None;
    // The read's hook refuses no entry, so the rules it is shown with change only the verdict,
    // which a walk that judges nothing does not read.
    let rules = judge.unwrap_or(crate::ext_admit::ChainRules::BUILD);
    let mut cursor = SceCursor::new(bytes);
    while cursor.remaining() > 0 {
        // R311y578 — the per-MID dispatch moved to `decode_one_record`, the
        // SSOT this strict walk and the best-effort walk share. Behaviour
        // here is unchanged: `Ok(None)` (no envelope decoder for the MID)
        // absorbs the tail as `Unknown` and terminates, or fails the batch
        // where the MID is of neither space; a codec error
        // propagates and fails the whole batch.
        let decoded = decode_one_record(rules, &mut cursor, &mut messages, origin)?;
        if decoded == Decoded::Unknown {
            absorb_unknown(&mut cursor, &mut messages)?;
            break;
        }
        if let (Some(rules), None) = (judge, &refusal) {
            refusal = decoded.refusal(rules, messages.last());
        }
    }
    Ok((messages, refusal))
}

/// The record at the cursor has a MID this build has no envelope decoder for,
/// so its length is unknowable: take the rest of the payload, header byte
/// included, as one [`NetworkMessage::Unknown`]. The caller stops walking. An
/// id of neither space, which no build decodes, is an error instead.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn absorb_unknown(cursor: &mut SceCursor<'_>, out: &mut impl RecordOut) -> Result<(), CodecError> {
    let mid = cursor
        .peek_slice(1)?
        .first()
        .copied()
        .ok_or(CodecError::NeedMoreBytes)?
        & 0x1F;
    if !wire_const::is_wire_front(mid) {
        return Err(CodecError::UndeclaredEnumValue);
    }
    let rem = cursor.remaining();
    let body = cursor.peek_slice(rem)?.to_vec();
    cursor.advance(rem)?;
    out.put(NetworkMessage::Unknown { mid, body })
}

/// Where a decode puts the message it has projected: the batch decode's `Vec`.
/// A full output is a refusal the decoder returns, never a drop.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
trait RecordOut {
    fn put(&mut self, message: NetworkMessage) -> Result<(), CodecError>;
}

#[cfg(all(feature = "alloc", feature = "codec-frame"))]
impl RecordOut for Vec<NetworkMessage> {
    // Inline: this is `Vec::push` as it was written at each call site, and the
    // decoder's code size is a measured quantity (see `decode_one_record`).
    #[inline(always)]
    fn put(&mut self, message: NetworkMessage) -> Result<(), CodecError> {
        self.push(message);
        Ok(())
    }
}

/// A Push as the receive path's reader read it where its frame lies: the codec's view, which keeps
/// the entries the delivery reads of its chains as the read decodes them (the Push's `qos` and
/// `ts_stack`, its Put's or Del's `attachment` and `source_info`), so the delivery reads no
/// chain of it again.
// Built by the walks that lend a Push and read by the delivery of a lent Push (`pubsub`'s
// `in_place`); a build without both reads nothing of it.
#[cfg(feature = "codec-push")]
#[cfg_attr(
    not(all(
        feature = "rx-push",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "storage-profile",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    )),
    allow(dead_code)
)]
#[derive(Debug, Default)]
pub(crate) struct PushRead<'f> {
    /// The record as the codec's view: its key, its body and its chains as the bytes they occupy.
    pub(crate) view: wz_codecs::push::PushView<'f>,
    /// The bytes after the key expression as they arrived: the Push's extensions, then its body.
    /// Read before any namespace is stripped off the view's key, so they are the sender's.
    #[cfg(wz_relay_wire)]
    pub(crate) tail: &'f [u8],
}

/// A publication as the delivery of a Push reads it, borrowed where its reader left it: a Push, or
/// the Put or the Del a Request carries (`request_publication`). Each source is read through its
/// own fields, so neither is copied into the other's shape; where a build reads no publication in
/// a Request, this is the Push's reference alone.
#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
#[cfg_attr(not(feature = "rx-push"), allow(dead_code))]
#[derive(Clone, Copy, Debug)]
pub(crate) enum Publication<'a, 'f> {
    /// A Push record.
    Push(&'a PushRead<'f>),
    /// A Request whose body is a Put or a Del.
    #[cfg(wz_request_publication)]
    Request(&'a RequestRead<'f>),
}

/// The body of a [`Publication`] or of a Reply, borrowed: its Put or its Del, or `Other` for a
/// body its delivery hands no one (an unknown tag, or a kind this build does not deliver).
#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "query-reply"
    )
))]
#[cfg_attr(
    not(any(feature = "rx-push", feature = "rx-response")),
    allow(dead_code)
)]
#[derive(Clone, Copy)]
pub(crate) enum PublicationBody<'a, 'f> {
    #[cfg(any(feature = "pubsub-put", feature = "query-reply"))]
    Put(&'a wz_codecs::msg_put::MsgPutView<'f>),
    #[cfg(any(feature = "pubsub-delete", feature = "query-reply"))]
    Del(&'a wz_codecs::msg_del::MsgDelView<'f>),
    Other,
}

/// The fields of a Put or a Del read where its frame lies, before its key is known: what the
/// delivery of a Push, of a Request that carries one, and of a Reply hands of its body, and what a
/// reply left past its read holds. Each is a value of its own or a range of the frame, so the view
/// may go once this is read. The attachment and the source info are the entries the body's view
/// kept as its read decoded the chain, so no chain is walked again; the source info is handed by
/// its delivery, under the feature that delivery reads it under.
#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "query-reply",
        feature = "codec-response"
    )
))]
#[cfg_attr(
    not(any(feature = "rx-push", feature = "rx-response")),
    allow(dead_code)
)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct LentBody<'f> {
    /// The payload of a Put; `None` for a Del, which has none ([`Self::kind`]).
    payload: Option<&'f [u8]>,
    /// The time of the timestamp, by halves: a word of eight bytes would have a body, and the reply
    /// a link's row holds, aligned to eight on a target of 32 bits.
    time: [u32; 2],
    /// The identity of the timestamp's clock; `None` for no timestamp.
    clock: Option<&'f [u8]>,
    /// The encoding's id word, [`Self::NO_ENCODING`] beside no schema for no encoding.
    encoding: u32,
    /// The encoding's schema.
    schema: Option<&'f [u8]>,
    pub(crate) attachment: Option<&'f [u8]>,
    /// The source, as the body's view judged it.
    #[cfg(wz_lent_source_info)]
    pub(crate) source_info: Option<crate::sample::SourceRef<'f>>,
}

#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "query-reply",
        feature = "codec-response"
    )
))]
#[cfg_attr(
    not(any(feature = "rx-push", feature = "rx-response")),
    allow(dead_code)
)]
impl<'f> LentBody<'f> {
    /// The id word that says a schema follows (`Encoding::has_schema`), which no encoding read
    /// carries without one: an encoding's absence takes no word of its own.
    const NO_ENCODING: u32 = 1;

    /// A body of `payload`, its timestamp and its encoding, with no entry of a chain.
    const fn new(
        payload: Option<&'f [u8]>,
        timestamp: Option<crate::reply_stage::TimestampParts<'f>>,
        encoding: Option<(u32, Option<&'f [u8]>)>,
    ) -> Self {
        let (time, clock) = match timestamp {
            Some(stamp) => (stamp.time, Some(stamp.zid)),
            None => (0, None),
        };
        let (encoding, schema) = match encoding {
            Some(parts) => parts,
            None => (Self::NO_ENCODING, None),
        };
        Self {
            payload,
            time: [(time >> 32) as u32, time as u32],
            clock,
            encoding,
            schema,
            attachment: None,
            #[cfg(wz_lent_source_info)]
            source_info: None,
        }
    }

    /// A body of a payload and its encoding alone, as an error reply's is.
    #[cfg(feature = "codec-response")]
    pub(crate) const fn plain(
        payload: &'f [u8],
        encoding: Option<(u32, Option<&'f [u8]>)>,
    ) -> Self {
        Self::new(Some(payload), None, encoding)
    }

    /// The timestamp.
    pub(crate) fn timestamp(&self) -> Option<crate::reply_stage::TimestampParts<'f>> {
        let [high, low] = self.time;
        let time = u64::from(high) << 32 | u64::from(low);
        self.clock
            .map(|zid| crate::reply_stage::TimestampParts { time, zid })
    }

    /// The encoding's id word and its schema's bytes.
    pub(crate) fn encoding(&self) -> Option<(u32, Option<&'f [u8]>)> {
        (self.schema.is_some() || self.encoding != Self::NO_ENCODING)
            .then_some((self.encoding, self.schema))
    }

    /// Whether it is a Put's or a Del's.
    pub(crate) fn kind(&self) -> crate::sample_kind::SampleKind {
        match self.payload {
            Some(_) => crate::sample_kind::SampleKind::Put,
            None => crate::sample_kind::SampleKind::Del,
        }
    }

    /// The payload, empty for a Del.
    pub(crate) fn payload(&self) -> &'f [u8] {
        self.payload.unwrap_or_default()
    }
}

/// An encoding read where its frame lies, as the id word and the schema bytes a lent body carries.
// Of a Put's encoding, and of an error reply's.
#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "codec-response",
        all(feature = "pubsub-encoding", feature = "pubsub-put")
    )
))]
#[cfg_attr(
    not(any(feature = "rx-push", feature = "rx-response")),
    allow(dead_code)
)]
pub(crate) fn encoding_parts<'f>(
    encoding: &wz_codecs::encoding::Encoding<'f>,
) -> (u32, Option<&'f [u8]>) {
    (
        encoding.packed_id,
        encoding
            .schema
            .as_option()
            .map(|schema| schema.into_inner().as_slice()),
    )
}

/// A timestamp read where its frame lies, as its parts.
#[cfg(all(
    feature = "storage-profile",
    feature = "pubsub-timestamp",
    any(
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "query-reply"
    )
))]
#[cfg_attr(
    not(any(feature = "rx-push", feature = "rx-response")),
    allow(dead_code)
)]
fn timestamp_parts<'f>(
    timestamp: &wz_codecs::timestamp::Timestamp<'f>,
) -> crate::reply_stage::TimestampParts<'f> {
    crate::reply_stage::TimestampParts {
        time: timestamp.time,
        zid: timestamp.zid.into_inner().as_slice(),
    }
}

#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "query-reply"
    )
))]
#[cfg_attr(
    not(any(feature = "rx-push", feature = "rx-response")),
    allow(dead_code)
)]
impl<'a, 'f> PublicationBody<'a, 'f> {
    /// Read the body into `said` as its delivery hands it, and answer it there: `Ok(None)` for one
    /// it drops (`Other`), and `Err` for a Put whose payload is a list of slices, which only the
    /// owned projection delivers, `said` being as it was for both.
    // Out of line where a reply's delivery reads a body too, so both share one; with a
    // publication's alone the compiler places it, as it did that delivery's own reading.
    #[cfg_attr(feature = "codec-response", inline(never))]
    pub(crate) fn lent<'s>(
        self,
        said: &'s mut core::mem::MaybeUninit<LentBody<'f>>,
    ) -> Result<Option<&'s mut LentBody<'f>>, ()> {
        // What the two say apart, and then what each says alike, read once for both.
        let (payload, encoding, timestamp, attachment, source_info) = match self {
            #[cfg(any(feature = "pubsub-put", feature = "query-reply"))]
            Self::Put(put) => {
                let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } =
                    &put.extensions_has_0x12
                else {
                    return Err(());
                };
                #[cfg(feature = "pubsub-encoding")]
                let encoding = put.encoding.as_option().map(encoding_parts);
                #[cfg(not(feature = "pubsub-encoding"))]
                let encoding = None;
                (
                    Some(payload.into_inner().as_slice()),
                    encoding,
                    put.timestamp.as_option(),
                    (
                        put.attachment.as_option(),
                        crate::ext_header::body_ext_id::PUT_ATTACHMENT,
                    ),
                    put.source_info.as_option(),
                )
            }
            // Encoding is Put-only on the wire.
            #[cfg(any(feature = "pubsub-delete", feature = "query-reply"))]
            Self::Del(del) => (
                None,
                None,
                del.timestamp.as_option(),
                (
                    del.attachment.as_option(),
                    crate::ext_header::body_ext_id::DEL_ATTACHMENT,
                ),
                del.source_info.as_option(),
            ),
            Self::Other => return Ok(None),
        };
        #[cfg(feature = "pubsub-timestamp")]
        let timestamp = timestamp.map(timestamp_parts);
        #[cfg(not(feature = "pubsub-timestamp"))]
        let timestamp = {
            let _ = timestamp;
            None
        };
        #[cfg(feature = "pubsub-attachment")]
        let attachment = {
            let (entry, id) = attachment;
            crate::ext_view::kept_zbuf(entry, crate::attachment::attachment_eid(id))
        };
        #[cfg(not(feature = "pubsub-attachment"))]
        let attachment = {
            let _ = attachment;
            None
        };
        #[cfg(not(wz_lent_source_info))]
        let _ = source_info;
        Ok(Some(said.write(LentBody {
            attachment,
            #[cfg(wz_lent_source_info)]
            source_info: crate::sample::kept_source_info(source_info),
            ..LentBody::new(payload, timestamp, encoding)
        })))
    }
}

#[cfg(all(
    feature = "storage-profile",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
#[cfg_attr(not(feature = "rx-push"), allow(dead_code))]
impl<'a, 'f> Publication<'a, 'f> {
    /// The key the publication is sent on.
    pub(crate) fn keyexpr(self) -> &'a wz_codecs::wireexpr::WireexprView<'f> {
        match self {
            Self::Push(push) => &push.view.keyexpr,
            #[cfg(wz_request_publication)]
            Self::Request(request) => &request.view.keyexpr,
        }
    }

    /// Its Put or its Del.
    pub(crate) fn body(self) -> PublicationBody<'a, 'f> {
        match self {
            Self::Push(push) => match &push.view.body {
                #[cfg(feature = "pubsub-put")]
                wz_codecs::push::PushViewVariant::CodecZenohMsgPut(put) => {
                    PublicationBody::Put(put)
                }
                #[cfg(feature = "pubsub-delete")]
                wz_codecs::push::PushViewVariant::CodecZenohMsgDel(del) => {
                    PublicationBody::Del(del)
                }
                _ => PublicationBody::Other,
            },
            #[cfg(wz_request_publication)]
            Self::Request(request) => match &request.view.body {
                #[cfg(feature = "pubsub-put")]
                wz_codecs::request::RequestViewVariant::CodecZenohMsgPut(put) => {
                    PublicationBody::Put(put)
                }
                #[cfg(feature = "pubsub-delete")]
                wz_codecs::request::RequestViewVariant::CodecZenohMsgDel(del) => {
                    PublicationBody::Del(del)
                }
                _ => PublicationBody::Other,
            },
        }
    }

    /// The QoS entry of its own chain.
    #[cfg(feature = "pubsub-qos")]
    pub(crate) fn qos(self) -> Option<&'a wz_codecs::ext_entry::ExtEntryView<'f>> {
        match self {
            Self::Push(push) => push.view.qos.as_option(),
            #[cfg(wz_request_publication)]
            Self::Request(request) => request.view.qos.as_option(),
        }
    }

    /// Whether its own chain carries a timestamp stack.
    #[cfg(feature = "pubsub-ts-stack")]
    pub(crate) fn ts_stack(self) -> bool {
        match self {
            Self::Push(push) => push.view.ts_stack.is_some(),
            #[cfg(wz_request_publication)]
            Self::Request(request) => request.view.ts_stack.is_some(),
        }
    }

    /// The owned Push of the publication, as the copying receive delivers it: what a delivery
    /// hands for one the lent form does not represent. `None` for one the projection refuses.
    #[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
    pub(crate) fn owned(self) -> Option<crate::wire::PushOwned> {
        match self {
            Self::Push(push) => crate::wire::push_of_view(&push.view).ok(),
            #[cfg(wz_request_publication)]
            Self::Request(request) => crate::wire::request_of_view(&request.view)
                .ok()
                .and_then(|request| request_publication::publication_of(&request)),
        }
    }
}

/// A Response as its reader read it: the codec's view, which keeps the entries its delivery reads
/// of its chains as the read decodes them (the Response's `responder`, `qos` and `ts_stack`, a
/// Reply's Put's or Del's `attachment` and `source_info`), so the delivery walks no chain again.
#[cfg(feature = "codec-response")]
#[derive(Debug, Default)]
pub struct ResponseRead<'f> {
    /// The record as the codec's view: its key, its body and its chains as the bytes they occupy.
    pub(crate) view: wz_codecs::response::ResponseView<'f>,
}

/// What a test compares of the entries a Response's delivery reads: the responder, the QoS and
/// whether a timestamp stack is carried, of the Response's own chain; the attachment (of the
/// identity of the body that carries it) and the source info, of a Reply's Put or Del.
#[cfg(all(
    test,
    feature = "codec-response",
    feature = "storage-profile",
    feature = "rx-response"
))]
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ResponseExts<'f> {
    pub(crate) responder: Option<(&'f [u8], u32)>,
    pub(crate) qos: Option<wz_codecs::ext_entry::ExtEntryView<'f>>,
    pub(crate) ts_stack: bool,
    pub(crate) attachment: Option<wz_codecs::ext_entry::ExtEntryView<'f>>,
    pub(crate) source_info: Option<crate::sample::SourceRef<'f>>,
}

#[cfg(all(
    test,
    feature = "codec-response",
    feature = "storage-profile",
    feature = "rx-response"
))]
impl<'f> ResponseExts<'f> {
    /// What `view` kept of its chains as its read decoded each entry.
    pub(crate) fn kept(view: &wz_codecs::response::ResponseView<'f>) -> Self {
        use wz_codecs::reply::ReplyViewVariant;
        use wz_codecs::response::ResponseViewVariant;
        let body = match &view.body {
            ResponseViewVariant::CodecZenohReply(reply)
            | ResponseViewVariant::Default { body: reply, .. } => match &reply.body {
                ReplyViewVariant::CodecZenohMsgPut(put)
                | ReplyViewVariant::Default { body: put, .. } => {
                    Some((&put.attachment, &put.source_info))
                }
                ReplyViewVariant::CodecZenohMsgDel(del) => {
                    Some((&del.attachment, &del.source_info))
                }
            },
            ResponseViewVariant::CodecZenohErr(_) => None,
        };
        Self {
            responder: crate::reply::kept_responder(view.responder.as_option()),
            qos: view.qos.as_option().cloned(),
            ts_stack: view.ts_stack.is_some(),
            attachment: body.and_then(|(attachment, _)| attachment.as_option().cloned()),
            source_info: body.and_then(|(_, source_info)| {
                crate::sample::kept_source_info(source_info.as_option())
            }),
        }
    }

    /// The extensions walks of `view`'s chains find after its reading, each the last entry of its
    /// identity: what the view keeps, for a test that holds the read to it.
    pub(crate) fn walked(view: &wz_codecs::response::ResponseView<'f>) -> Self {
        use crate::ext_header::network_eid;
        use crate::ext_view::{last_by_eid_in, walked};
        let own = || walked(view.extensions.as_option());
        let (attachment, source_info) = response_body_entries(view);
        Self {
            responder: crate::reply::response_responder(own()),
            qos: last_by_eid_in(own(), network_eid::QOS),
            ts_stack: last_by_eid_in(own(), network_eid::TS_STACK).is_some(),
            attachment,
            source_info: crate::sample::extract_source_info_in(source_info),
        }
    }
}

/// A Request as its reader read it: the codec's view, which keeps the entries its dispatch reads
/// of the Request's own chain (`target`, `qos`, `ts_stack`) and of its Query's (`source_info`,
/// `value`, `attachment`) from the read's one decode, so the dispatch walks no chain again.
#[cfg(feature = "codec-request")]
#[derive(Debug, Default)]
pub struct RequestRead<'f> {
    /// The record as the codec's view: its key, its body and its chains as the bytes they occupy.
    pub(crate) view: wz_codecs::request::RequestView<'f>,
    /// The bytes the record occupies where its frame lies, as its reader read them: what a reader
    /// that dispatches the Request later keeps (`crate::driver_loop::LentWalk::kept`).
    pub(crate) wire: &'f [u8],
}

#[cfg(all(
    feature = "codec-request",
    any(
        wz_asked_requests,
        all(
            feature = "codec-frame",
            feature = "rx-request",
            feature = "session-unicast"
        )
    )
))]
impl<'f> RequestRead<'f> {
    /// Name the Request by `id` and `suffix`, of the space it was sent naming. Whether it was: a
    /// suffix the codec holds no text of is not.
    #[inline(always)]
    pub(crate) fn set_key(&mut self, id: crate::wire_id::ExprId, suffix: Option<&'f str>) -> bool {
        use sce_forge_runtime::codec::{Maybe, Text};
        use wz_codecs::wireexpr::WireexprViewVariant;
        let (text, len) = match suffix {
            Some(suffix) => {
                let Ok(text) = Text::try_from(suffix) else {
                    return false;
                };
                (Maybe::some(text), Maybe::some(suffix.len() as u64))
            }
            None => (Maybe::none(), Maybe::none()),
        };
        match &mut self.view.keyexpr.body {
            WireexprViewVariant::WireexprLocal(arm) => {
                arm.id = id;
                arm.suffix = text;
                arm.suffix_len = len;
            }
            WireexprViewVariant::WireexprNonlocal(arm) => {
                arm.id = id;
                arm.suffix = text;
                arm.suffix_len = len;
            }
        }
        true
    }
}

/// The last attachment entry (of the body's own identity) and the last source-info entry of the
/// chain of the Put or the Del a Response's Reply carries, found by walks of the chain; none for
/// any other body. The entries other than a Put's shared-memory marker are walked, as the read
/// shows them to its hook.
#[cfg(all(
    test,
    feature = "codec-response",
    feature = "storage-profile",
    feature = "rx-response"
))]
fn response_body_entries<'f>(
    view: &wz_codecs::response::ResponseView<'f>,
) -> (
    Option<wz_codecs::ext_entry::ExtEntryView<'f>>,
    Option<wz_codecs::ext_entry::ExtEntryView<'f>>,
) {
    use wz_codecs::response::ResponseViewVariant;
    let (ResponseViewVariant::CodecZenohReply(reply)
    | ResponseViewVariant::Default { body: reply, .. }) = &view.body
    else {
        return (None, None);
    };
    match &reply.body {
        wz_codecs::reply::ReplyViewVariant::CodecZenohMsgPut(put)
        | wz_codecs::reply::ReplyViewVariant::Default { body: put, .. } => {
            use wz_codecs::msg_put::MsgPutExtensionsHas0x12;
            let chain = match &put.extensions_has_0x12 {
                MsgPutExtensionsHas0x12::Has0x12 { extensions, .. } => Some(extensions.rest()),
                MsgPutExtensionsHas0x12::NotHas0x12 { extensions, .. } => {
                    extensions.as_ref().map(|chain| chain.inner())
                }
            };
            let body = || crate::ext_view::walked_from(chain.map(put_entries_of));
            (
                crate::ext_view::last_by_eid_in(
                    body(),
                    crate::ext_header::body_eid::PUT_ATTACHMENT,
                ),
                crate::ext_view::last_by_eid_in(body(), crate::ext_header::body_eid::SOURCE_INFO),
            )
        }
        wz_codecs::reply::ReplyViewVariant::CodecZenohMsgDel(del) => {
            let body = || crate::ext_view::walked(del.extensions.as_option());
            (
                crate::ext_view::last_by_eid_in(
                    body(),
                    crate::ext_header::body_eid::DEL_ATTACHMENT,
                ),
                crate::ext_view::last_by_eid_in(body(), crate::ext_header::body_eid::SOURCE_INFO),
            )
        }
    }
}

/// The entries of a Put's chain other than the shared-memory marker, walked from the frame they
/// lie in, for as long as the frame: a function of its own, as the trait's method handed to
/// `Option::map` by path is asked for every borrow of the list at once.
#[cfg(all(
    test,
    feature = "codec-response",
    feature = "storage-profile",
    feature = "rx-response"
))]
fn put_entries_of<'f>(
    rest: &sce_forge_runtime::codec::Without<
        sce_forge_runtime::codec::ListView<'f, wz_codecs::ext_entry::ExtEntryWalk, 0>,
    >,
) -> impl Iterator<Item = wz_codecs::ext_entry::ExtEntryView<'f>> {
    sce_forge_runtime::codec::Entries::entries(rest)
}

/// One record the walk hands over: a record read where the payload lies, or a record no reader
/// reads further.
///
/// Two lifetimes, because the codec's lent messages are invariant in the bytes
/// they are read from: `'r` is the record's own borrow, the walk's local binding
/// lent for the one call, and `'f` is the frame's, the payload the record's keys,
/// bytes and text lie in. A record is lent for less than its frame lives.
///
/// Read by the unicast receive path; a test build without it reads only the
/// kinds its own tests walk.
#[cfg(all(
    feature = "codec-frame",
    any(
        all(test, feature = "alloc"),
        feature = "session-unicast",
        wz_group_frames
    )
))]
#[cfg_attr(
    not(any(feature = "session-unicast", wz_group_frames)),
    allow(dead_code)
)]
#[derive(Clone, Copy)]
pub(crate) enum WalkedRecord<'r, 'f> {
    /// Never made: it holds the lifetimes in a build that reads no kind of record (a slot profile
    /// with no `rx-*` and no request codec), where no other variant does.
    #[allow(dead_code)]
    Never(
        core::convert::Infallible,
        core::marker::PhantomData<(&'r (), &'f ())>,
    ),
    /// A record read where the payload lies, valid for the call, as the one view every receiver
    /// reads ([`crate::driver_loop::RecordView`]): the walk hands it on as it was read, and the
    /// sink is lent the same view with the frame's place, so no kind is matched to be handed on.
    #[cfg(any(
        all(feature = "codec-push", feature = "rx-push"),
        feature = "codec-request",
        all(feature = "codec-response", feature = "rx-response"),
        feature = "rx-control",
        all(feature = "codec-response-final", feature = "rx-response")
    ))]
    Lent(crate::driver_loop::RecordView<'r, 'f>),
    /// A record the walk read and no consumer reads further: the tail of a payload
    /// that opens with a MID this build has no decoder for (the walk ends there, as
    /// the owned walk's `Unknown` ends it). It carries
    /// nothing: the point of handing it over is that the walk counts it as a record,
    /// as it counts the owned `Unknown` it replaces.
    Skipped,
}

/// Each record is lent where the payload lies, for the call; the payload need only outlive the
/// walk. A lent record is judged by the same rule as an owned one (`judge_push_chains`,
/// `judge_request_chains`, `judge_response_chains`), so an extension a participant must refuse
/// ends the walk at the record the batch decode refuses.
// Read by the walk tests, each of which needs records to lend and a heap to keep what it saw: the
// chain tests where Pushes are read off the wire (`rx-push`), and the record walk's
// (`rx-control`) where it lends a Request and its Response or the control kinds.
#[cfg(all(
    feature = "codec-frame",
    test,
    feature = "alloc",
    any(
        all(feature = "codec-push", feature = "rx-push"),
        all(
            feature = "rx-control",
            feature = "rx-response",
            any(
                all(feature = "codec-request", feature = "codec-response"),
                all(
                    feature = "codec-declare",
                    feature = "declare-final",
                    feature = "codec-response-final"
                )
            )
        )
    )
))]
pub(crate) fn for_each_record<'f>(
    rules: crate::ext_admit::ChainRules,
    payload: &'f [u8],
    mut each: impl FnMut(WalkedRecord<'_, 'f>),
) -> Result<(), crate::parse_error::InboundParseError> {
    try_for_each_record(rules, payload, |one| {
        each(one);
        Ok(())
    })
    .map(|_| ())
}

/// What a network message answers, by the id it names ([`answered_by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answered {
    /// The Request of this id: the message is a Response.
    Request(crate::wire_id::RequestId),
    /// The Interest of this id: the message is a Declare made for one.
    Interest(crate::wire_id::InterestId),
}

/// What the network message that begins with `head` answers, read off its first bytes alone, and
/// whether its key names a declared one, and so is longer written out than on the wire. `None` of a
/// message that answers nothing one by one, and of a `head` that ends before the id.
pub fn answered_by(head: &[u8]) -> Option<(Answered, bool)> {
    let mut cursor = sce_forge_runtime::codec::SceCursor::new(head);
    let header = cursor.peek_u8().ok()?;
    if !answers(header) {
        return None;
    }
    cursor.advance(1).ok()?;
    #[cfg(feature = "codec-response")]
    if header & 0x1F == wz_codecs::wire_const::N_MID_RESPONSE {
        let request = cursor.read_vle_u32().ok()?;
        let named = cursor.read_vle_u64().is_ok_and(|scope| scope != 0);
        return Some((Answered::Request(request), named));
    }
    let interest = crate::wire_id::interest_id_as_read(cursor.read_vle_u64().ok()?);
    Some((Answered::Interest(interest), true))
}

/// What the network message `record`, whole or its first bytes, is a reply to. `None` of one that only
/// ends the answers to an Interest: who asked misses nothing where it is lost.
#[cfg(wz_group_frames)]
pub(crate) fn reply_to(record: &[u8]) -> Option<Answered> {
    let (answered, _) = answered_by(record)?;
    #[cfg(feature = "codec-declare")]
    if matches!(answered, Answered::Interest(_))
        && declared_body(record)
            .and_then(|body| body.peek_u8().ok())
            .is_some_and(|header| header & 0x1F == wz_codecs::wire_const::D_MID_FINAL)
    {
        return None;
    }
    Some(answered)
}

/// What a message that is rejoined answers, read off `staged`, the bytes of it that came so far, or
/// before it was given up past the longest the session rejoins. `None` in a build whose gets are never
/// told that they were cut short, which reads nothing of it.
#[cfg(feature = "reassembly")]
pub(crate) fn answers_in_parts(staged: &[u8]) -> Option<Answered> {
    if !crate::session_tables::MAY_TELL_CUT {
        return None;
    }
    answered_by(staged).map(|(answered, _)| answered)
}

/// Whether a network message of the header `header` answers one that asked: a Response, or a Declare
/// made for an Interest.
#[inline(always)]
pub(crate) fn answers(header: u8) -> bool {
    match header & 0x1F {
        #[cfg(feature = "codec-response")]
        wz_codecs::wire_const::N_MID_RESPONSE => true,
        #[cfg(feature = "codec-declare")]
        wz_codecs::wire_const::N_MID_DECLARE => {
            header & wz_codecs::wire_const::FLAG_N_DECLARE_I != 0
        }
        _ => false,
    }
}

/// Whether the network message that begins with `head` ends the replies of a Request, in a build whose
/// close may ask its peer a question that such a message answers (`CloseQuestion::MAY_ASK`): `false` of
/// every message in one that asks none.
#[inline(always)]
pub fn may_end_a_close(head: &[u8]) -> bool {
    #[cfg(wz_close_asks)]
    if crate::close_confirm::CloseQuestion::MAY_ASK {
        return head
            .first()
            .is_some_and(|header| header & 0x1F == wz_codecs::wire_const::N_MID_RESPONSE_FINAL);
    }
    let _ = head;
    false
}

/// Whether the network message that begins with `head` is a Declare.
#[cfg(feature = "codec-declare")]
#[inline(always)]
pub fn declares(head: &[u8]) -> bool {
    head.first()
        .is_some_and(|header| header & 0x1F == wz_codecs::wire_const::N_MID_DECLARE)
}

/// The body of the Declare `wire` begins with, behind the Interest it answers and its extensions, which
/// are stepped over by their headers and not judged: `None` where the bytes end ahead of it. For a
/// message read whole at another time, asked what kind it is.
#[cfg(feature = "codec-declare")]
#[cold]
#[inline(never)]
pub(crate) fn declared_body(wire: &[u8]) -> Option<sce_forge_runtime::codec::SceCursor<'_>> {
    use crate::ext_header::{EXT_ENC_MASK, EXT_ENC_Z64, EXT_ENC_ZBUF, EXT_FLAG_Z};
    use wz_codecs::wire_const::{FLAG_N_DECLARE_I, FLAG_N_Z};
    let (header, behind) = wire.split_first()?;
    let mut cursor = sce_forge_runtime::codec::SceCursor::new(behind);
    if header & FLAG_N_DECLARE_I != 0 {
        cursor.read_vle_u64().ok()?;
    }
    let mut extended = header & FLAG_N_Z != 0;
    while extended {
        let entry = cursor.peek_u8().ok()?;
        cursor.advance(1).ok()?;
        let encoded = entry & EXT_ENC_MASK;
        if encoded == EXT_ENC_Z64 || encoded == EXT_ENC_ZBUF {
            let value = cursor.read_vle_u64().ok()?;
            if encoded == EXT_ENC_ZBUF {
                cursor.advance(usize::try_from(value).ok()?).ok()?;
            }
        }
        extended = entry & EXT_FLAG_Z != 0;
    }
    Some(cursor)
}

/// Whether a host may leave the network message of the header `header` unread
/// ([`EachRecord::leaves_answer`]): one that answers ([`answers`]), or a Declare of any kind.
// Gated as the walk that asks it is (`pull`); a session's fragments (`drive::leaves_answer`) ask it
// in builds that have the walk.
#[cfg(all(
    feature = "codec-frame",
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
#[inline(always)]
pub(crate) fn may_be_left(header: u8) -> bool {
    #[cfg(feature = "codec-declare")]
    if declares(&[header]) {
        return true;
    }
    answers(header)
}

/// What became of a record read behind a Request its host keeps to hand later
/// ([`EventSink::keep_in_line`](crate::driver_loop::EventSink::keep_in_line)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InLine {
    /// The host keeps it, to hand in its turn.
    Kept,
    /// It stays unread where the link holds it, to be read again by a later walk.
    Left,
    /// The host has no room to keep it, or need of it now: the walk hands it as one that stands behind
    /// nothing.
    Handed,
}

/// Whether `mid` names a TRANSPORT message (OAM, INIT, OPEN, CLOSE, KEEPALIVE, FRAME, FRAGMENT
/// or JOIN) and not a network one. A Frame's records are network messages, and the next
/// transport message of a batch (a second Frame header: the sender puts a message of the other
/// reliability behind one) begins where the last record ends. The walk of a Frame stops there
/// and leaves what follows to the reader of the batch.
// Gated by its readers: the record walk (`pull::hand_records`, a unicast session's or an allocator-free
// group's), and with an allocator the best-effort walk, which the heap profile's frame and the
// dissector reach through it or beside it.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "alloc",
        feature = "session-unicast",
        feature = "session-multicast"
    )
))]
pub(crate) fn is_transport_mid(mid: u8) -> bool {
    mid <= wz_codecs::wire_const::T_MID_JOIN
}

/// [`for_each_record`] whose consumer may END the walk: an `Err` from `each`
/// stops it after that record, and is the walk's answer. What a receive path
/// needs when handing a record over can itself fail (the owned extension chain
/// of the `Frame` it came in, made only when an owned record needs it).
// Its test readers are the heap profile's: the record walk's (`record_walk_tests`, which reads
// control records) and `for_each_record`'s, which reads the walk where Pushes are read off the
// wire (`rx-push`) or where the record walk does.
#[cfg(all(
    feature = "codec-frame",
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
pub(crate) fn try_for_each_record<'f>(
    rules: crate::ext_admit::ChainRules,
    payload: &'f [u8],
    mut each: impl FnMut(WalkedRecord<'_, 'f>) -> Result<(), crate::parse_error::InboundParseError>,
) -> Result<usize, crate::parse_error::InboundParseError> {
    walk_each_record(
        rules,
        payload,
        &mut each,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut |_: &RecordClass<'_>| {},
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        None,
    )
    .map(|(read, _)| read)
}

/// [`try_for_each_record`] into a consumer that is also asked, before a record is read, whether it
/// takes it ([`EachRecord::takes`]): how far the walk read, and whether its consumer ended it, with
/// records of the payload still unread. What a receive path asks whose consumer may have no room
/// for another record.
///
/// A build with the transport counters (`transport-stats`) hands `counted` each record it lends,
/// as the owned message the same bytes decode to: the counters classify a message by reading the
/// owned form, and so a lent record is counted as the same record walked owned is, and how a
/// record is received does not depend on whether the build counts it. An owned record is not
/// handed to `counted`: its consumer counts it from the owned message it is handed.
///
/// `ingress` is the session's namespace, asked of each record before it is lent: none for a walk
/// whose every record is kept as it was sent.
// Its test readers are the heap profile's (`record_walk_tests` and the chain tests), as
// `try_for_each_record`'s are, so a test build with no allocator, or none of the kinds those tests
// walk, has no reader of the walk, and every item the walk alone reads carries the same term.
#[cfg(all(
    feature = "codec-frame",
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
pub(crate) fn walk_each_record<'f>(
    rules: crate::ext_admit::ChainRules,
    payload: &'f [u8],
    each: &mut impl EachRecord<'f>,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))] counted: &mut dyn FnMut(
        &RecordClass<'_>,
    ),
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))] ingress: Option<
        &mut dyn crate::lent_ingress::LentIngress,
    >,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    // The session's namespace is asked of each record before it is lent ([`Admitting`]), which
    // counts what the transport counted, the records the namespace drops among them. A build that
    // reads no kind of record lends none, so it has nothing to ask the namespace of.
    #[cfg(all(
        any(feature = "routing-namespace", feature = "multicast-declarations"),
        any(
            all(feature = "codec-push", feature = "rx-push"),
            feature = "codec-request",
            all(feature = "codec-response", feature = "rx-response"),
            all(feature = "codec-response-final", feature = "rx-response"),
            feature = "rx-control"
        )
    ))]
    {
        let mut admitting = Admitting {
            each,
            ingress,
            over: false,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            rules,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            counted,
        };
        pull::hand_records(rules, payload, &mut admitting)
    }
    // A record the walk lends is counted by its class, read off the record as it was decoded; an
    // owned record is counted by the consumer it is handed to.
    #[cfg(all(
        any(feature = "routing-namespace", feature = "multicast-declarations"),
        not(any(
            all(feature = "codec-push", feature = "rx-push"),
            feature = "codec-request",
            all(feature = "codec-response", feature = "rx-response"),
            all(feature = "codec-response-final", feature = "rx-response"),
            feature = "rx-control"
        ))
    ))]
    let _ = ingress;
    #[cfg(all(
        feature = "transport-stats",
        feature = "alloc",
        not(all(
            any(feature = "routing-namespace", feature = "multicast-declarations"),
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "codec-request",
                all(feature = "codec-response", feature = "rx-response"),
                all(feature = "codec-response-final", feature = "rx-response"),
                feature = "rx-control"
            )
        ))
    ))]
    let each = &mut Counting {
        rules,
        each,
        counted,
        over: false,
    };
    #[cfg(not(all(
        any(feature = "routing-namespace", feature = "multicast-declarations"),
        any(
            all(feature = "codec-push", feature = "rx-push"),
            feature = "codec-request",
            all(feature = "codec-response", feature = "rx-response"),
            all(feature = "codec-response-final", feature = "rx-response"),
            feature = "rx-control"
        )
    )))]
    pull::hand_records(rules, payload, each)
}

/// The consumer of a walk whose records the transport counts, in a build that asks no namespace of
/// them ([`Admitting`] counts them in one that does).
#[cfg(all(
    feature = "codec-frame",
    feature = "transport-stats",
    feature = "alloc",
    any(
        feature = "session-unicast",
        wz_group_frames,
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        )
    ),
    not(all(
        any(feature = "routing-namespace", feature = "multicast-declarations"),
        any(
            all(feature = "codec-push", feature = "rx-push"),
            feature = "codec-request",
            all(feature = "codec-response", feature = "rx-response"),
            all(feature = "codec-response-final", feature = "rx-response"),
            feature = "rx-control"
        )
    ))
))]
struct Counting<'c, E> {
    rules: crate::ext_admit::ChainRules,
    each: &'c mut E,
    counted: &'c mut dyn FnMut(&RecordClass<'_>),
    /// Whether the records are stepped over: each is counted as it is handed, or as it is kept.
    over: bool,
}

#[cfg(all(
    feature = "codec-frame",
    feature = "transport-stats",
    feature = "alloc",
    any(
        feature = "session-unicast",
        wz_group_frames,
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        )
    ),
    not(all(
        any(feature = "routing-namespace", feature = "multicast-declarations"),
        any(
            all(feature = "codec-push", feature = "rx-push"),
            feature = "codec-request",
            all(feature = "codec-response", feature = "rx-response"),
            all(feature = "codec-response-final", feature = "rx-response"),
            feature = "rx-control"
        )
    ))
))]
impl<'f, E: EachRecord<'f>> EachRecord<'f> for Counting<'_, E> {
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast"
    ))]
    fn kept_key(&self) -> Option<&'f str> {
        self.each.kept_key()
    }

    // Inlined into the read of each kind, as the consumer it wraps is (`pull::hand_over`).
    #[inline(always)]
    fn take_record(
        &mut self,
        one: WalkedRecord<'_, 'f>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        let handed = self.each.take_record(one);
        if !self.over {
            count_handed(&one, self.counted);
        }
        handed
    }

    #[cfg(wz_tells_undecoded)]
    fn leave_undecoded(&mut self, undecoded: crate::dropped::Undecoded) {
        self.each.leave_undecoded(undecoded);
    }

    #[cfg(all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[inline(always)]
    fn sender(&self) -> Option<u64> {
        self.each.sender()
    }

    fn takes(&mut self, ahead: &[u8], follows: bool, request: bool) -> bool {
        self.each.takes(ahead, follows, request)
    }

    fn leaves_answer(&mut self, ahead: &[u8]) -> bool {
        self.each.leaves_answer(ahead)
    }

    #[inline(always)]
    fn stands_behind(&mut self) -> bool {
        self.each.stands_behind()
    }

    #[inline(always)]
    fn step_over(&mut self, over: bool) {
        self.over = over;
        self.each.step_over(over);
    }

    #[inline(always)]
    fn keep_in_line(&mut self, wire: &[u8]) -> InLine {
        let kept = self.each.keep_in_line(wire);
        if kept == InLine::Kept {
            count_unlent(self.rules, wire, self.counted);
        }
        kept
    }

    #[inline(always)]
    fn asked_read(&mut self, read: bool, request: bool) -> bool {
        self.each.asked_read(read, request)
    }

    #[cfg(wz_requests_stay)]
    fn stays(&mut self) -> bool {
        self.each.stays()
    }

    fn take_known(&mut self, rest: &[u8]) -> usize {
        let known = self.each.take_known(rest);
        count_unlent(
            self.rules,
            rest.get(..known).unwrap_or_default(),
            self.counted,
        );
        known
    }

    fn asks_known(&mut self) -> bool {
        self.each.asks_known()
    }

    fn read_alone(&mut self, wire: &[u8]) {
        self.each.read_alone(wire);
    }
}

/// The consumer of a walk on a session with a namespace: each record is offered to the namespace
/// (`ingress`) before it is lent, and one it drops is still counted, as the transport counted it.
#[cfg(all(
    feature = "codec-frame",
    any(feature = "routing-namespace", feature = "multicast-declarations"),
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    ),
    any(
        all(feature = "codec-push", feature = "rx-push"),
        feature = "codec-request",
        all(feature = "codec-response", feature = "rx-response"),
        all(feature = "codec-response-final", feature = "rx-response"),
        feature = "rx-control"
    )
))]
struct Admitting<'c, 'i, E> {
    each: &'c mut E,
    ingress: Option<&'i mut dyn crate::lent_ingress::LentIngress>,
    /// Whether the records are stepped over: each is offered to the namespace, whose verdict of one a
    /// declaration before it changes, as it is handed, and counted then or as it is kept.
    over: bool,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    rules: crate::ext_admit::ChainRules,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    counted: &'c mut dyn FnMut(&RecordClass<'_>),
}

#[cfg(all(
    feature = "codec-frame",
    any(feature = "routing-namespace", feature = "multicast-declarations"),
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    ),
    any(
        all(feature = "codec-push", feature = "rx-push"),
        feature = "codec-request",
        all(feature = "codec-response", feature = "rx-response"),
        all(feature = "codec-response-final", feature = "rx-response"),
        feature = "rx-control"
    )
))]
impl<'f, E: EachRecord<'f>> EachRecord<'f> for Admitting<'_, '_, E> {
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast"
    ))]
    fn kept_key(&self) -> Option<&'f str> {
        self.each.kept_key()
    }

    // Inlined into the read of each kind, as the consumer it wraps is (`pull::hand_over`).
    #[inline(always)]
    fn take_record(
        &mut self,
        one: WalkedRecord<'_, 'f>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        let handed = self.each.take_record(one);
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        if !self.over {
            count_handed(&one, self.counted);
        }
        handed
    }

    #[cfg(all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[inline(always)]
    fn sender(&self) -> Option<u64> {
        self.each.sender()
    }

    fn takes(&mut self, ahead: &[u8], follows: bool, request: bool) -> bool {
        self.each.takes(ahead, follows, request)
    }

    fn leaves_answer(&mut self, ahead: &[u8]) -> bool {
        self.each.leaves_answer(ahead)
    }

    #[inline(always)]
    fn stands_behind(&mut self) -> bool {
        self.each.stands_behind()
    }

    #[inline(always)]
    fn step_over(&mut self, over: bool) {
        self.over = over;
        self.each.step_over(over);
    }

    #[inline(always)]
    fn keep_in_line(&mut self, wire: &[u8]) -> InLine {
        let kept = self.each.keep_in_line(wire);
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        if kept == InLine::Kept {
            count_unlent(self.rules, wire, self.counted);
        }
        kept
    }

    #[inline(always)]
    fn asked_read(&mut self, read: bool, request: bool) -> bool {
        self.each.asked_read(read, request)
    }

    #[cfg(wz_requests_stay)]
    fn stays(&mut self) -> bool {
        self.each.stays()
    }

    fn take_known(&mut self, rest: &[u8]) -> usize {
        let known = self.each.take_known(rest);
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        count_unlent(
            self.rules,
            rest.get(..known).unwrap_or_default(),
            self.counted,
        );
        known
    }

    fn asks_known(&mut self) -> bool {
        self.each.asks_known()
    }

    fn read_alone(&mut self, wire: &[u8]) {
        self.each.read_alone(wire);
    }

    #[cfg(wz_tells_undecoded)]
    fn leave_undecoded(&mut self, undecoded: crate::dropped::Undecoded) {
        self.each.leave_undecoded(undecoded);
    }

    // One a gate judges or a counter counts is handed, for it to be seen.
    #[cfg(all(
        feature = "rx-control",
        not(all(feature = "transport-stats", feature = "alloc"))
    ))]
    #[inline(always)]
    fn passes_interest(&mut self) -> bool {
        self.ingress.is_none() && self.each.passes_interest()
    }

    fn admit(
        &mut self,
        ask: impl FnOnce(&mut dyn crate::lent_ingress::LentIngress) -> bool,
    ) -> bool {
        match &mut self.ingress {
            Some(ingress) if !self.over => ask(&mut **ingress),
            _ => true,
        }
    }

    fn refuse_record(&mut self, one: WalkedRecord<'_, 'f>) {
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        if let Some(class) = RecordClass::of_lent(&one) {
            (self.counted)(&class);
        }
        #[cfg(not(all(feature = "transport-stats", feature = "alloc")))]
        let _ = one;
    }
}

/// Count `one`, a record handed, with `counted`, by its class.
#[cfg(all(
    feature = "codec-frame",
    feature = "transport-stats",
    feature = "alloc",
    any(
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
fn count_handed(one: &WalkedRecord<'_, '_>, counted: &mut dyn FnMut(&RecordClass<'_>)) {
    if let Some(class) = RecordClass::of_lent(one) {
        counted(&class);
    }
}

/// Count the records `known` holds, which no walk lent, with `counted`: the Pushes the consumer knew by
/// their bytes and handed itself ([`EachRecord::take_known`]), and one it keeps to hand in its turn
/// ([`EachRecord::keep_in_line`]). Each by the class of its own body, read as the walk reads one it
/// lends.
#[cfg(all(
    feature = "codec-frame",
    feature = "transport-stats",
    feature = "alloc",
    any(
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
fn count_unlent(
    rules: crate::ext_admit::ChainRules,
    known: &[u8],
    counted: &mut dyn FnMut(&RecordClass<'_>),
) {
    struct Counted<'c>(&'c mut dyn FnMut(&RecordClass<'_>));
    impl<'f> EachRecord<'f> for Counted<'_> {
        fn take_record(
            &mut self,
            one: WalkedRecord<'_, 'f>,
        ) -> Result<(), crate::parse_error::InboundParseError> {
            count_handed(&one, self.0);
            Ok(())
        }
    }
    let read = pull::hand_records(rules, known, &mut Counted(counted));
    debug_assert!(
        matches!(read, Ok((end, false)) if end == known.len()),
        "a consumer handed what the walk does not read"
    );
}

/// What a record walk hands each record to, and what ends the walk: a record not taken
/// ([`Self::takes`]), or `Err`, which is the walk's answer.
#[cfg(all(
    feature = "codec-frame",
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
pub(crate) trait EachRecord<'f> {
    /// Take `one`; an `Err` ends the walk after it and is the walk's answer.
    fn take_record(
        &mut self,
        one: WalkedRecord<'_, 'f>,
    ) -> Result<(), crate::parse_error::InboundParseError>;

    /// The key a Request handed is named by in place of the one it was sent with: a Request its
    /// reader kept to dispatch later, its key resolved as it was first read
    /// (`crate::driver_loop::LentWalk::kept`). `None`, each record named as it was sent, unless
    /// the consumer says otherwise.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast"
    ))]
    fn kept_key(&self) -> Option<&'f str> {
        None
    }

    /// The tag of the member of a group that sent the records, which a Declare's id is read under
    /// (`multicast_member_scope::scope`), 0 for a link's one peer; `None` where the ids are handed as
    /// they lie.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn sender(&self) -> Option<u64> {
        None
    }

    /// Whether the consumer takes the record at the front of `ahead`, every byte left of the walk,
    /// which follows one the walk read before it or not (`follows`) and is a Request or not
    /// (`request`): one it does not take stays unread where it lies, for a later walk of the same bytes.
    /// Asked before the record is read, of each that follows another and of each Request: of the first
    /// of any other kind a walk asks nothing.
    fn takes(&mut self, _ahead: &[u8], _follows: bool, _request: bool) -> bool {
        true
    }

    /// Whether the consumer leaves the record at the front of `ahead`, which answers a get
    /// ([`answered_by`]) or is a Declare ([`may_be_left`]), unread where it lies, for a later walk of
    /// the same bytes. Asked of each such record before it is read, the first of a walk too, and of a
    /// first one that may answer a close ([`may_end_a_close`]): one that follows another is asked of by
    /// [`Self::takes`].
    fn leaves_answer(&mut self, _ahead: &[u8]) -> bool {
        false
    }

    /// Whether a record read now stands behind a Request the consumer keeps to hand later, and is kept
    /// with it ([`Self::keep_in_line`]). Asked as a walk begins, and behind each Request.
    fn stands_behind(&mut self) -> bool {
        false
    }

    /// The records read from here on are stepped over (`over`): read and judged, and handed to
    /// nobody; or handed again.
    fn step_over(&mut self, _over: bool) {}

    /// `wire` is a record stepped over behind a Request the consumer keeps: what becomes of it.
    fn keep_in_line(&mut self, _wire: &[u8]) -> InLine {
        InLine::Handed
    }

    /// Whether the consumer does nothing with the Interest the walk reads next: it is read and judged
    /// as any other, and taken by nobody ([`Self::take_record`]). Asked before it is read, of each
    /// Interest. A consumer around another that counts or changes what it hands on answers `false`,
    /// as this defaults to.
    #[cfg(feature = "rx-control")]
    fn passes_interest(&mut self) -> bool {
        false
    }

    /// The read of a record a consumer may keep to hand under none of its view has returned, a
    /// Request (`request`) or, where a build hands replies so (`wz_asked_replies`), a Response or a
    /// ResponseFinal, the record `read` or not: what the consumer kept of it is handed now.
    /// Whether the walk ends here, the record left for the walk's caller, whether or not another
    /// follows it.
    fn asked_read(&mut self, _read: bool, _request: bool) -> bool {
        false
    }

    /// Whether the Request just handed stays unread where it lies, to be handed again by a later
    /// walk of the same bytes: one its consumer had the room to answer in part. Asked behind each
    /// Request, once its read has returned.
    #[cfg(wz_requests_stay)]
    fn stays(&mut self) -> bool {
        false
    }

    /// How many bytes of `rest`, the records not read yet, a Push at their front, the consumer
    /// knows by their bytes and handed itself: none unless it says otherwise.
    fn take_known(&mut self, _rest: &[u8]) -> usize {
        0
    }

    /// Whether the consumer is told where the next Push lies once it is read ([`Self::read_alone`])
    /// and asked again of those after it ([`Self::take_known`]): one that answers `false` is asked
    /// nothing more of the payload.
    fn asks_known(&mut self) -> bool {
        false
    }

    /// The Push just handed is `wire` ([`Self::asks_known`]).
    fn read_alone(&mut self, _wire: &[u8]) {}

    /// The walk found `undecoded`, a message it does not read, and leaves it and the rest of the
    /// payload: one of a kind the build reads nothing of, which it then hands as
    /// [`WalkedRecord::Skipped`], or one that does not decode, which ends it with the error.
    #[cfg(wz_tells_undecoded)]
    fn leave_undecoded(&mut self, _undecoded: crate::dropped::Undecoded) {}

    /// Whether the record is kept: what `ask` answers of the session's namespace, which strips the
    /// record's key in place or drops it, and `true` for a consumer with none. Asked only by the
    /// read of a record of some kind (`pull::lend_view`).
    #[cfg(all(
        any(feature = "routing-namespace", feature = "multicast-declarations"),
        any(
            all(feature = "codec-push", feature = "rx-push"),
            feature = "codec-request",
            all(feature = "codec-response", feature = "rx-response"),
            all(feature = "codec-response-final", feature = "rx-response"),
            feature = "rx-control"
        )
    ))]
    fn admit(
        &mut self,
        _ask: impl FnOnce(&mut dyn crate::lent_ingress::LentIngress) -> bool,
    ) -> bool {
        true
    }

    /// `one`, which the namespace dropped ([`Self::admit`]): read, and handed to no reader.
    #[cfg(all(
        any(feature = "routing-namespace", feature = "multicast-declarations"),
        any(
            all(feature = "codec-push", feature = "rx-push"),
            feature = "codec-request",
            all(feature = "codec-response", feature = "rx-response"),
            all(feature = "codec-response-final", feature = "rx-response"),
            feature = "rx-control"
        )
    ))]
    fn refuse_record(&mut self, _one: WalkedRecord<'_, 'f>) {}
}

#[cfg(all(
    feature = "codec-frame",
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
impl<'f, F> EachRecord<'f> for F
where
    F: FnMut(WalkedRecord<'_, 'f>) -> Result<(), crate::parse_error::InboundParseError>,
{
    fn take_record(
        &mut self,
        one: WalkedRecord<'_, 'f>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        self(one)
    }
}

#[cfg(all(
    feature = "codec-frame",
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
mod pull;
#[cfg(all(
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames)
))]
pub(crate) use pull::ends_an_ask;

#[cfg(all(
    feature = "codec-frame",
    feature = "codec-push",
    any(
        feature = "alloc",
        all(
            feature = "rx-push",
            any(test, feature = "session-unicast", feature = "session-multicast")
        )
    )
))]
pub(crate) mod push_read;

#[cfg(all(
    feature = "codec-frame",
    all(feature = "codec-request", feature = "rx-request"),
    any(
        all(test, feature = "alloc"),
        feature = "session-unicast",
        wz_group_frames
    )
))]
mod request_read;

// A Request whose body is a Put or a Del, handed to the subscribers as the Push of that body.
#[cfg(all(
    feature = "codec-request",
    feature = "request-put-del",
    feature = "codec-push"
))]
pub(crate) mod request_publication;

#[cfg(all(
    feature = "codec-frame",
    feature = "codec-response",
    feature = "rx-response",
    any(test, feature = "session-unicast", wz_group_frames)
))]
mod response_read;

// A Push, a Request and a Response are each read by a function of their own, never inlined, into a
// binding its caller holds: the entries their delivery reads are kept beside the view as the read
// shows them, and kept out of line the decode occupies the stack only while that one record is
// read. Each reader refuses what the owned decode of its kind refuses, with the same error, and
// judges the record by the owned rule. Every other kind is read where it is handed from
// (`pull::lend_where_read`).

#[cfg(all(
    feature = "codec-frame",
    feature = "codec-push",
    feature = "rx-push",
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
#[inline(never)]
fn read_push<'f>(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'f>,
    push: &mut PushRead<'f>,
) -> Result<(), crate::parse_error::InboundParseError> {
    // Read as its view: a few words and the bytes its chains occupy. The lent record held each
    // chain inline at the node's capacity, so it was filled from a template of that size for every
    // record and refused a chain past it, which the protocol bounds by nothing. The reader judges
    // the chains as it reads them, and keeps the entries the delivery reads as it decodes them.
    #[cfg(wz_relay_wire)]
    let record = cursor.peek_slice(cursor.remaining()).unwrap_or_default();
    let PushRead {
        view,
        #[cfg(wz_relay_wire)]
        tail,
    } = push;
    push_read::read_push(rules, cursor, view)?;
    #[cfg(wz_relay_wire)]
    {
        let read = record.len().saturating_sub(cursor.remaining());
        *tail = record
            .get(..read)
            .and_then(|record| crate::routed_push::tail_of(record, view))
            .unwrap_or_default();
    }
    Ok(())
}

#[cfg(all(
    feature = "codec-frame",
    all(feature = "codec-request", feature = "rx-request"),
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
#[inline(never)]
fn read_request<'f>(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'f>,
    request: &mut RequestRead<'f>,
) -> Result<(), crate::parse_error::InboundParseError> {
    // Read as its view, where the eager record is over a kilobyte (its extension vectors are
    // inline, sized for their declared maximum), each chain judged as the read shows it and the
    // entries its dispatch reads kept from that one decode.
    let record = cursor.peek_slice(cursor.remaining()).unwrap_or_default();
    request_read::read_request_view(rules, cursor, request)?;
    let read = record.len().saturating_sub(cursor.remaining());
    request.wire = record.get(..read).unwrap_or_default();
    Ok(())
}

#[cfg(all(
    feature = "codec-frame",
    feature = "codec-response",
    feature = "rx-response",
    any(
        all(
            test,
            feature = "alloc",
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
#[inline(never)]
fn read_response<'f>(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'f>,
    response: &mut ResponseRead<'f>,
) -> Result<(), crate::parse_error::InboundParseError> {
    // Read as its view, each chain judged as the read shows it and the entries its delivery reads
    // kept from that one decode.
    response_read::read_response_view(rules, cursor, response)
}

/// R311y578 — why a batch parse stopped short of the payload's end.
///
/// A batch is a run of self-delimiting records with no per-record length
/// prefix, so the ONLY way to find record N+1 is to have fully decoded
/// record N. Once that fails there is nothing to resynchronise against:
/// halting is correct, and the deliverable is saying WHERE and WHY.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchHalt {
    /// A network MID this build has no envelope decoder for. Its body
    /// length is unknowable, so the remaining bytes were absorbed into a
    /// trailing [`NetworkMessage::Unknown`] and the walk stopped. Not
    /// necessarily corruption: it is also what a peer speaking a MID
    /// outside this build's `codec-*` selection looks like.
    UnknownMid {
        /// The masked MID (`header & 0x1F`).
        mid: u8,
        /// Byte offset of that header within the payload.
        offset: usize,
    },
    /// A record's decoder failed. Everything before `offset` decoded
    /// cleanly and is in [`BatchParse::messages`]; from `offset` on the
    /// payload is unparsed.
    ///
    /// [`sce_forge_runtime::codec::CodecError::NeedMoreBytes`] here is the
    /// ordinary shape of a TRUNCATED capture (a snaplen cut, a flow whose
    /// tail was never captured), which is why the error value is carried
    /// rather than flattened to a bool.
    CodecError {
        /// Byte offset of the failing record's header within the payload.
        offset: usize,
        /// The decoder's own error.
        error: CodecError,
    },
}

#[cfg(all(feature = "alloc", feature = "codec-frame"))]
impl BatchHalt {
    /// Where in the payload the walk stopped: the byte everything from on is
    /// unparsed.
    pub const fn offset(&self) -> usize {
        match self {
            Self::UnknownMid { offset, .. } | Self::CodecError { offset, .. } => *offset,
        }
    }
}

/// R311y578 — the outcome of a BEST-EFFORT batch parse.
///
/// [`parse_frame_payload`] is the PARTICIPANT contract: a record it cannot
/// decode is a framing error on a session it owns, so the whole batch
/// fails and the transport tears down. That is the right answer when an
/// unparsable frame means the two ends have lost sync.
///
/// An OBSERVER owns nothing. Its batch may contain a MID this build was
/// not compiled with, a record from a protocol revision it predates, or a
/// tail the capture truncated — and in every one of those cases the
/// records it COULD read are still real, still in order, and still worth
/// more than the `Err` that discards them.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
#[derive(Debug)]
pub struct BatchParse {
    /// Every record decoded before the walk stopped, in wire order.
    pub messages: Vec<NetworkMessage>,
    /// R311y641 (§1.1n) — `(offset, len)` within this payload for each entry of
    /// [`Self::messages`], same index, same order.
    ///
    /// THE WALK ALREADY COMPUTED THIS AND KEPT IT ONLY FOR FAILURES. `offset`
    /// is recomputed from the cursor on every iteration and, until this round,
    /// was carried into [`BatchHalt`] and discarded for every record that
    /// SUCCEEDED. So a batch reported where it stopped and never where anything
    /// in it was, and a consumer holding a record could not point at the bytes
    /// it came from.
    ///
    /// A parallel `Vec` rather than a field on `NetworkMessage`, because the
    /// span is a fact about this PARSE and not about the message: the same
    /// message re-encoded elsewhere sits at a different offset, and putting it
    /// on the value would let a copy carry a coordinate that no longer refers to
    /// anything. Pushed in lockstep in the ONE loop below, with
    /// [`Self::span_of`] as the sanctioned paired read.
    pub spans: Vec<(usize, usize)>,
    /// `None` when the whole payload decoded; otherwise where and why the
    /// walk stopped.
    pub halt: Option<BatchHalt>,
    /// Bytes from the halt offset to the end of the payload — `0` when
    /// the walk consumed everything. Carried separately from `offset`
    /// because a consumer reporting "N bytes unparsed" should not have to
    /// hold the payload to compute it.
    pub unparsed_bytes: usize,
    /// Where the next transport message of the batch begins in the payload,
    /// when the walk of a `Frame`'s payload ended at one; `None` when its
    /// records reach the end of the payload, or the walk halted.
    ///
    /// A `Frame` is read as the tail of its unit, and a sender puts a message
    /// of the other reliability into an open batch behind a second `Frame`
    /// header. The records of this `Frame` end before that header, and the
    /// bytes from it on are the next transport message, which the reader of the
    /// batch reads: they are neither records of this `Frame` nor unparsed, so
    /// the batch is complete and [`Self::unparsed_bytes`] does not count them.
    pub next_message_at: Option<usize>,
}

#[cfg(all(feature = "alloc", feature = "codec-frame"))]
impl BatchParse {
    /// `true` when the entire payload decoded with no halt — the shape a
    /// participant's strict parse also accepts.
    pub fn is_complete(&self) -> bool {
        self.halt.is_none()
    }

    /// Whether upstream's batch reader fails the batch these records of a
    /// `Frame` were read from ([`parse_frame_payload_best_effort`]).
    ///
    /// Upstream's `Frame` reader rewinds to a record that does not decode as a
    /// network message and ends the `Frame` there
    /// (`commons/zenoh-codec/src/transport/frame.rs` @ `reader.rewind(mark);`),
    /// and the batch's loop reads the bytes from that record on as a transport
    /// message, failing the whole batch when they are not one
    /// (`io/zenoh-transport/src/unicast/universal/rx.rs` @
    /// `.map_err(|_| zerror!("{}: decoding error", link.link))?;`). A transport
    /// id ends this walk before it halts ([`Self::next_message_at`]), so every
    /// halt stands at a byte no transport message begins with:
    ///
    /// - a record that failed to decode fails the batch;
    /// - an id in neither the transport nor the network space (`0x08` to
    ///   `0x18`) is refused by both of upstream's dispatches
    ///   (`commons/zenoh-codec/src/network/mod.rs` @
    ///   `_ => return Err(DidntRead),`) and fails the batch;
    /// - a network id this build has no decoder for is a limit of the build's
    ///   `codec-*` selection and not of the bytes, which upstream decodes, so
    ///   it does not.
    pub fn fails_the_frames_batch(&self) -> bool {
        match &self.halt {
            None => false,
            Some(BatchHalt::CodecError { .. }) => true,
            Some(BatchHalt::UnknownMid { mid, .. }) => !wz_codecs::wire_const::is_wire_front(*mid),
        }
    }

    /// R311y641 (§1.1n) — `(offset, len)` of the `i`th message within the
    /// payload this batch was parsed from.
    ///
    /// `None` only when `i` is out of range. The two vectors are pushed
    /// together in `parse_frame_payload_best_effort` and a lookup that fell
    /// through would mean they had desynced, which is the one failure a
    /// parallel vector can have — so it answers `None` rather than indexing.
    pub fn span_of(&self, i: usize) -> Option<(usize, usize)> {
        self.spans.get(i).copied()
    }

    /// Say that the last record goes on for `unread` bytes past the payload
    /// this batch was parsed from.
    #[cfg(feature = "dissect")]
    pub(crate) fn ends_later(&mut self, unread: usize) {
        if let Some((_, len)) = self.spans.last_mut() {
            *len = len.saturating_add(unread);
        }
    }

    /// Every record with the bytes it came from, in wire order.
    pub fn records(&self) -> impl Iterator<Item = (&NetworkMessage, Option<(usize, usize)>)> {
        self.messages
            .iter()
            .enumerate()
            .map(|(i, m)| (m, self.span_of(i)))
    }
}

/// R311y578 — decode a `Frame.payload` BEST-EFFORT: keep every record that
/// decodes and report where the walk stopped, instead of failing the whole
/// batch.
///
/// The record loop is [`parse_frame_payload`]'s, deliberately: the two
/// contracts differ only in what they do at the seam where a record cannot
/// be decoded, and duplicating the seven-arm MID dispatch to express that
/// would put the codec selection in two places that could drift. This
/// function owns the loop and the halt bookkeeping; the strict entry point
/// stays byte-for-byte the caller-visible contract it always was.
///
/// Never returns `Err`. An empty payload is `messages = []`, `halt = None`
/// — a valid empty batch, exactly as in the strict parse.
///
/// `bytes` is the `Frame`'s payload as the tail of its unit, so the walk ends
/// before a transport message ([`BatchParse::next_message_at`]), as the record
/// walk of a participant does: upstream's `Frame` reader rewinds the message it
/// cannot read as a network one and the batch's loop reads it as a transport
/// message (`commons/zenoh-codec/src/transport/frame.rs` @ `reader.rewind(mark);`,
/// `io/zenoh-transport/src/unicast/universal/rx.rs` @ `while !batch.is_empty() {`).
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub fn parse_frame_payload_best_effort(bytes: &[u8]) -> BatchParse {
    parse_payload_best_effort(bytes, usize::MAX, RecordsEnd::AtTransportMessage)
}

/// Decode, best-effort, the bytes a completed fragment chain joined. They are
/// network messages and nothing else (upstream decodes a network message out of
/// them, `io/zenoh-transport/src/common/defragmentation.rs` @
/// `pub(crate) fn defragment`), so a transport MID among them is a record this
/// walk cannot read, and halts it as any unknown MID does.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub fn parse_reassembled_payload_best_effort(bytes: &[u8]) -> BatchParse {
    parse_payload_best_effort(bytes, usize::MAX, RecordsEnd::AtPayloadEnd)
}

/// Decode the single network record carried by a lowlatency framing unit.
/// Trailing bytes are reported, never treated as another batched message.
///
/// The unit is a KeepAlive, a Close or one network message
/// (`commons/zenoh-codec/src/transport/mod.rs` @
/// `id::KEEP_ALIVE => TransportBodyLowLatency::KeepAlive(codec.read(&mut *reader)?),`),
/// told apart by the masked id; its document would be a variant whose default
/// arm is the network message dispatch, which stays by hand until a document
/// can refuse an unknown id (SCE ADR 0100, not yet in the pinned language).
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub fn parse_lowlatency_payload_best_effort(bytes: &[u8]) -> BatchParse {
    parse_payload_best_effort(bytes, 1, RecordsEnd::AtPayloadEnd)
}

/// Where a best-effort walk's records may end before a halt.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum RecordsEnd {
    /// At the payload's end only: the bytes are network messages and nothing else.
    AtPayloadEnd,
    /// At a transport message too: the bytes are a `Frame`'s payload read as the tail of its
    /// unit, which ends where the batch's next transport message begins.
    AtTransportMessage,
}

#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn parse_payload_best_effort(bytes: &[u8], max_records: usize, end: RecordsEnd) -> BatchParse {
    let total = bytes.len();
    let mut messages = Vec::new();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut cursor = SceCursor::new(bytes);
    let mut halt = None;
    let mut next_message_at = None;
    while cursor.remaining() > 0 {
        // The offset is recomputed per record rather than tracked, so it
        // cannot drift from the cursor the decoders actually advance.
        // The cursor runs over `bytes`, so what it has left is at most their length.
        let offset = total.saturating_sub(cursor.remaining());
        let rest = bytes.get(offset..).unwrap_or_default();
        let header = rest.first().copied().unwrap_or_default();
        if end == RecordsEnd::AtTransportMessage && is_transport_mid(header & 0x1F) {
            next_message_at = Some(offset);
            break;
        }
        if messages.len() == max_records {
            halt = Some(BatchHalt::CodecError {
                offset,
                error: CodecError::TooManyElements,
            });
            break;
        }
        // R311y641 — how many records this step appends is the decoder's
        // business, not this loop's, so the spans are filled by DELTA rather
        // than by assuming one. A step that pushed two would otherwise leave the
        // vectors one apart for the rest of the walk.
        let before = messages.len();
        // A capture judges nothing: a Push a chain of it refuses is decoded whole, so the rules
        // shown its read change only the verdict this walk does not read.
        match decode_one_record(
            crate::ext_admit::ChainRules::BUILD,
            &mut cursor,
            &mut messages,
            NO_ORIGIN,
        ) {
            Ok(Decoded::Unknown) => {
                // An unknown MID: absorb the rest verbatim (the strict
                // parse's own behaviour) and stop, since the record's
                // length is unknowable and there is nothing to resync on.
                let mid = header & 0x1F;
                let rem = cursor.remaining();
                let body = rest.to_vec();
                // `advance` past a slice the cursor already reports as
                // remaining cannot fail; the outcome is checked anyway so
                // a future cursor change cannot silently desync the walk.
                if cursor.advance(rem).is_err() {
                    halt = Some(BatchHalt::CodecError {
                        offset,
                        error: CodecError::NeedMoreBytes,
                    });
                    break;
                }
                messages.push(NetworkMessage::Unknown { mid, body });
                // The absorbed remainder IS this record's extent: the strict
                // parse treats an unknown MID as consuming the rest, so the
                // span says so rather than leaving the one record a reader most
                // wants to locate without a coordinate.
                spans.push((offset, rem));
                halt = Some(BatchHalt::UnknownMid { mid, offset });
                break;
            }
            // A message, judged or not: a capture judges nothing.
            Ok(_) => {
                let len = total
                    .saturating_sub(cursor.remaining())
                    .saturating_sub(offset);
                spans.resize(before, (0, 0));
                for _ in before..messages.len() {
                    spans.push((offset, len));
                }
            }
            Err(error) => {
                halt = Some(BatchHalt::CodecError { offset, error });
                break;
            }
        }
    }
    let unparsed_bytes = match halt {
        Some(BatchHalt::UnknownMid { offset, .. }) | Some(BatchHalt::CodecError { offset, .. }) => {
            total.saturating_sub(offset)
        }
        None => 0,
    };
    // Every path that appends a message appends its span, so this holds by
    // construction; it is asserted because a parallel vector's one failure mode
    // is silent and a later arm could reintroduce it.
    debug_assert_eq!(messages.len(), spans.len());
    BatchParse {
        messages,
        spans,
        halt,
        unparsed_bytes,
        next_message_at,
    }
}

/// The lent form of a record at the heap's capacity: its lists grow, and its bytes are the
/// frame's. The owned parse reads each record in it (`wz_codecs::lent` holds the lists inline at
/// the deployment's capacity, which a node with no allocator must).
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
type LentHeap<'f> = sce_forge_runtime::codec::Lent<'f, WireStorage>;

/// What [`decode_one_record`] made of the record at the cursor.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decoded {
    /// A MID this build has no envelope decoder for: nothing was read or put.
    Unknown,
    /// One message, put, whose chains the decode judged as it read them: the verdict the
    /// mandatory-extension rule gives it, which a participant uses rather than walking the
    /// chains of the owned message again.
    #[cfg(feature = "codec-push")]
    Judged(crate::ext_admit::ExtAdmission),
    /// One message, put, whose decode judged nothing: its verdict is its own
    /// ([`NetworkMessage::ext_admission`]).
    Unjudged,
}

#[cfg(all(feature = "alloc", feature = "codec-frame"))]
impl Decoded {
    /// The refusal the rule makes, by `rules`, of the message the decode put, `put`, or `None`
    /// when a participant may act on it.
    fn refusal(
        self,
        rules: crate::ext_admit::ChainRules,
        put: Option<&NetworkMessage>,
    ) -> Option<crate::parse_error::InboundParseError> {
        match self {
            Self::Unknown => None,
            #[cfg(feature = "codec-push")]
            Self::Judged(verdict) => verdict.refusal(),
            Self::Unjudged => put.and_then(|message| message.ext_admission(rules).refusal()),
        }
    }
}

/// Decode ONE record at the cursor and PUSH it onto `out`, and say what it was
/// ([`Decoded`]). `Decoded::Unknown` means the MID has no envelope decoder in this
/// build — the caller decides whether that is a terminating `Unknown` absorb (both
/// parsers) or something else.
///
/// The single MID-dispatch SSOT: adding a `codec-*` feature adds an arm
/// here and both the strict and the best-effort walk gain it together.
///
/// R311y580 — pushes through `out` rather than returning
/// `Option<NetworkMessage>` by value, and that is a FOOTPRINT decision with a
/// measured number behind it. `NetworkMessage` is a wide enum (its largest
/// variants are boxed precisely because of that); returning one through an
/// extra `Option` layer, out of a function, and into a `Vec::push` gave the
/// thumbv7m multicast artifact +748 B in `parse_frame_payload` alone at
/// `opt-level=s` — the whole of Layer Q's +868 regression, per-symbol ELF
/// diff of `e8af0d92` against `8fd6c25c`. The SSOT the extraction bought is
/// worth keeping; the extra move was not, and the out-param keeps both.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn decode_one_record(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'_>,
    out: &mut impl RecordOut,
    origin: Origin<'_>,
) -> Result<Decoded, CodecError> {
    let header = cursor
        .peek_slice(1)?
        .first()
        .copied()
        .ok_or(CodecError::NeedMoreBytes)?;
    let mid = header & 0x1F;
    // The dispatch by the masked id stays here and not in a document: upstream
    // refuses an id it does not know (`commons/zenoh-codec/src/network/mod.rs` @
    // `impl<W> WCodec<&NetworkMessage, &mut W> for Zenoh080`), which a variant
    // that reaches an arm for every tag cannot state. Masked dispatch with that
    // refusal is what SCE ADR 0100 proposes, not yet in the pinned language.
    //
    // Only the three data-plane arms project through the origin; on a build with
    // none of them this is the one parameter nothing reads.
    #[cfg(not(any(
        feature = "codec-request",
        feature = "codec-push",
        feature = "codec-response"
    )))]
    let _ = origin;
    // Only the Push arm judges as it reads.
    #[cfg(not(feature = "codec-push"))]
    let _ = rules;
    match mid {
        // Each record is read in the lent form at the HEAP's capacity (`LentHeap`: its lists grow,
        // its bytes are the frame's), and not at the node's (`wz_codecs::lent`, the lists inline at
        // the deployment's capacity, eight extensions to a chain): the protocol bounds a chain by
        // nothing, so a participant with an allocator reads any length, as upstream does.
        #[cfg(feature = "codec-request")]
        wire_const::N_MID_REQUEST => {
            let req = wz_codecs::request::RequestIn::<LentHeap<'_>>::decode(cursor)?;
            out.put(NetworkMessage::Request(Box::new(own_wire!(req, origin))))?;
        }
        // A Push is read by the one reader every walk reads it with (`push_read`), which judges
        // its chains as it reads them and builds the view it read into the record at the heap's
        // capacity; the owned message is projected from that record. The verdict goes back with
        // it.
        #[cfg(feature = "codec-push")]
        wire_const::N_MID_PUSH => {
            let mut push = wz_codecs::push::PushIn::<LentHeap<'_>>::default();
            let verdict = push_read::read_push_owned(rules, cursor, &mut push)?;
            out.put(NetworkMessage::Push(Box::new(own_wire!(push, origin))))?;
            return Ok(Decoded::Judged(verdict));
        }
        #[cfg(feature = "codec-response-final")]
        wire_const::N_MID_RESPONSE_FINAL => {
            let rf = wz_codecs::response_final::ResponseFinalIn::<LentHeap<'_>>::decode(cursor)?;
            out.put(NetworkMessage::ResponseFinal(
                rf.try_into_owned_in::<crate::transport_profile::TransportStorage>()?,
            ))?;
        }
        wire_const::N_MID_OAM => {
            let oam = wz_codecs::oam::OamIn::<LentHeap<'_>>::decode(cursor)?;
            out.put(NetworkMessage::Oam(
                oam.try_into_owned_in::<crate::transport_profile::TransportStorage>()?,
            ))?;
        }
        wire_const::N_MID_INTEREST => {
            let interest = wz_codecs::interest::InterestIn::<LentHeap<'_>>::decode(cursor)?;
            out.put(NetworkMessage::Interest(
                interest.try_into_owned_in::<crate::transport_profile::TransportStorage>()?,
            ))?;
        }
        #[cfg(feature = "codec-response")]
        wire_const::N_MID_RESPONSE => {
            let resp = wz_codecs::response::ResponseIn::<LentHeap<'_>>::decode(cursor)?;
            out.put(NetworkMessage::Response(Box::new(own_wire!(resp, origin))))?;
        }
        #[cfg(feature = "codec-declare")]
        wire_const::N_MID_DECLARE => {
            let decl = wz_codecs::declare::DeclareIn::<LentHeap<'_>>::decode(cursor)?;
            out.put(NetworkMessage::Declare(Box::new(
                decl.try_into_owned_in::<crate::transport_profile::TransportStorage>()?,
            )))?;
        }
        _ => return Ok(Decoded::Unknown),
    }
    Ok(Decoded::Unjudged)
}

/// The owned message of a control record lent where its frame lies (a Declare, an Interest, a
/// ResponseFinal, an Oam), projected as the owned walk projects the same record
/// ([`decode_one_record`]): what [`crate::driver_loop::InPlaceRecord::to_message`] hands a host
/// that needs one record's owned form. `None` for a record of another kind.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub(crate) fn control_message_of(
    record: &crate::driver_loop::InPlaceRecord<'_, '_>,
) -> Option<NetworkMessage> {
    use crate::transport_profile::TransportStorage;
    #[cfg(feature = "codec-declare")]
    if let Some(declare) = record.declare() {
        let mut lent = wz_codecs::declare::DeclareIn::<LentHeap<'_>>::default();
        declare.into_builder(&mut lent).ok()?;
        let owned = lent.try_into_owned_in::<TransportStorage>().ok()?;
        return Some(NetworkMessage::Declare(Box::new(owned)));
    }
    if let Some(interest) = record.interest() {
        let mut lent = wz_codecs::interest::InterestIn::<LentHeap<'_>>::default();
        interest.into_builder(&mut lent).ok()?;
        let owned = lent.try_into_owned_in::<TransportStorage>().ok()?;
        return Some(NetworkMessage::Interest(owned));
    }
    #[cfg(feature = "codec-response-final")]
    if let Some(response_final) = record.response_final() {
        let mut lent = wz_codecs::response_final::ResponseFinalIn::<LentHeap<'_>>::default();
        response_final.into_builder(&mut lent).ok()?;
        let owned = lent.try_into_owned_in::<TransportStorage>().ok()?;
        return Some(NetworkMessage::ResponseFinal(owned));
    }
    if let Some(oam) = record.oam() {
        let mut lent = wz_codecs::oam::OamIn::<LentHeap<'_>>::default();
        oam.into_builder(&mut lent).ok()?;
        let owned = lent.try_into_owned_in::<TransportStorage>().ok()?;
        return Some(NetworkMessage::Oam(owned));
    }
    None
}

// ── R311y582 — A1: a chain that never terminated must not reach a consumer.
//    A rule that is merely PRESENT proves nothing, so each leg damages one
//    thing and is paired with the control that leaves it green.
//
//    R311y589 — the check no longer lives in `crate::ext_chain`: SCE landed
//    `on-overflow="reject"` on the entry-flag path (`ec3b032984`) and the
//    GENERATED decode refuses now, so wz's compensating seam was deleted. These
//    tests were deliberately NOT deleted with it. They assert the CONTRACT —
//    what a wz participant must never act on — and the contract outlives
//    whichever layer enforces it; that they still pass with the seam gone is
//    the measurement that the codec took the work over, rather than an
//    inspection of the emit. ──
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-push"
))]
mod chain_saturation_tests {
    use super::*;

    /// A `Push` whose keyexpr is a bare id and whose body is a `MsgPut`
    /// carrying `ext_count` unit extensions and a three-byte payload.
    ///
    /// The terminating extension's id is 3 on purpose: its header byte is
    /// then `0x03`, a plausible VLE that the codec will read as `payload_len`
    /// if the chain saturates — so an unguarded parse SUCCEEDS with the wrong
    /// answer instead of failing. A fixture whose overflow byte was
    /// implausible would prove only that the codec noticed a truncated read.
    ///
    /// The leading extensions' ids start at 5, not 1. Id 2 is the shared-memory
    /// marker, and a Put whose chain carries it lays its payload out as slices,
    /// so a chain of ids 1, 2, 3 reads the payload as a slice count and the
    /// fixture would fail for a reason that is not the one under test. The
    /// terminating id stays 3: it is the plausible byte the control relies on.
    fn push_with_put_exts(ext_count: usize) -> Vec<u8> {
        let mut wire = alloc::vec![wire_const::N_MID_PUSH, 0x01];
        // MsgPut header: MID 0x01 plus Z, since the chain is present.
        wire.push(0x01 | 0x80);
        for i in 1..ext_count {
            // An id in 4 to 11, whatever the count: the encoding and mandatory bits stay clear.
            wire.push(0x80 | (4 + (i % 8) as u8));
        }
        wire.push(0x03);
        wire.extend_from_slice(&[0x03, 0xAA, 0xBB, 0xCC]);
        wire
    }

    /// THE CONTROL. Four extensions is exactly the cap, and the chain
    /// terminates on its own, so nothing is refused and the payload is the
    /// one on the wire. Without this leg the reject below could be produced
    /// by a check that fires on every chain.
    #[test]
    fn a_chain_that_terminates_at_the_cap_is_accepted_with_the_right_payload() {
        let wire = push_with_put_exts(crate::ext_chain::NETWORK_EXT_CHAIN_DEPTH);
        let msgs = parse_frame_payload(&wire).expect("a terminated chain must parse");
        assert_eq!(msgs.len(), 1);
        match &msgs[0] {
            NetworkMessage::Push(p) => match &p.body {
                wz_codecs::push::PushOwnedVariant::CodecZenohMsgPut(put) => {
                    assert_eq!(
                        crate::put_payload::inline_bytes(put),
                        Some(&[0xAAu8, 0xBB, 0xCC][..])
                    );
                    assert_eq!(
                        crate::put_payload::chain(put).len(),
                        crate::ext_chain::NETWORK_EXT_CHAIN_DEPTH
                    );
                }
                other => panic!("expected a Put body, got {other:?}"),
            },
            other => panic!("expected a Push, got {other:?}"),
        }
    }

    /// THE PAST-THE-CAP LEG. More extensions than a node stores of a chain.
    /// The protocol bounds the chain by nothing, and a participant with an
    /// allocator reads any length, as upstream does: the owned parse reads each
    /// record in the lent form at the HEAP's capacity (`LentHeap`), where it
    /// read it at the node's (`wz_codecs::lent`, eight entries) and refused the
    /// ninth as storage (`CapacityExceeded`). The payload after the chain is
    /// the one on the wire, on the NESTED chain, which is the one that costs a
    /// payload; the `Push`'s own chain is absent here.
    #[test]
    fn a_chain_past_what_a_node_stores_is_read_whole_with_an_allocator() {
        for count in [
            crate::ext_chain::NETWORK_EXT_CHAIN_DEPTH + 1,
            40,
            300,
            5_000,
        ] {
            let wire = push_with_put_exts(count);
            let msgs = parse_frame_payload(&wire).expect("a terminated chain must parse");
            assert_eq!(msgs.len(), 1);
            match &msgs[0] {
                NetworkMessage::Push(p) => match &p.body {
                    wz_codecs::push::PushOwnedVariant::CodecZenohMsgPut(put) => {
                        assert_eq!(
                            crate::put_payload::inline_bytes(put),
                            Some(&[0xAAu8, 0xBB, 0xCC][..]),
                            "{count} extensions"
                        );
                        assert_eq!(crate::put_payload::chain(put).len(), count);
                    }
                    other => panic!("expected a Put body, got {other:?}"),
                },
                other => panic!("expected a Push, got {other:?}"),
            }
        }
    }

    /// The chain headers (the shared-memory marker's at its place) and the
    /// inline payload of the Put a Push record carries.
    #[cfg(feature = "rx-push")]
    fn put_reading(msg: &NetworkMessage) -> (Vec<u8>, Option<Vec<u8>>) {
        match msg {
            NetworkMessage::Push(p) => match &p.body {
                wz_codecs::push::PushOwnedVariant::CodecZenohMsgPut(put) => (
                    crate::put_payload::chain_headers(put).map_or_else(Vec::new, |h| h.collect()),
                    crate::put_payload::inline_bytes(put).map(<[u8]>::to_vec),
                ),
                other => panic!("expected a Put body, got {other:?}"),
            },
            other => panic!("expected a Push, got {other:?}"),
        }
    }

    /// The chain headers and the inline payload of the Put a lent Push carries, read where the
    /// frame lies: [`put_reading`] of its view. The fixtures carry no shared-memory marker.
    #[cfg(feature = "rx-push")]
    fn put_view_reading(push: &wz_codecs::push::PushView<'_>) -> (Vec<u8>, Option<Vec<u8>>) {
        match &push.body {
            wz_codecs::push::PushViewVariant::CodecZenohMsgPut(put) => (
                crate::put_payload::view_chain(put).map_or_else(Vec::new, |(rest, place)| {
                    assert_eq!(place, None, "the fixtures carry no marker");
                    sce_forge_runtime::codec::Entries::entries(rest)
                        .map(|e| e.header)
                        .collect()
                }),
                match &put.extensions_has_0x12 {
                    wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } => {
                        Some(payload.into_inner().to_vec())
                    }
                    _ => None,
                },
            ),
            other => panic!("expected a Put body, got {other:?}"),
        }
    }

    /// THE LENT WALK PAST THE CAP. The receive path lends a Push as its view,
    /// which holds a chain as the bytes it occupies, so a Push with more
    /// extensions than a node stores of a chain is lent like any other, read
    /// whole as the batch decode reads it, and the walk goes on from its end.
    /// Turned red by a lent form that holds the chain at the node's capacity,
    /// which refuses the long Push.
    #[cfg(feature = "rx-push")]
    #[test]
    fn the_lent_walk_lends_a_push_past_what_a_node_stores_and_goes_on_after_it() {
        let depth = crate::ext_chain::NETWORK_EXT_CHAIN_DEPTH;
        for count in [depth + 1, 32, 300] {
            let wire = [
                push_with_put_exts(depth),
                push_with_put_exts(count),
                push_with_put_exts(depth),
            ]
            .concat();
            let batch = parse_frame_payload(&wire).expect("the batch decode reads all three");
            assert_eq!(batch.len(), 3);
            let expected = put_reading(&batch[1]);
            assert_eq!(expected.0.len(), count, "the batch decode reads it whole");
            assert_eq!(expected.1.as_deref(), Some(&[0xAAu8, 0xBB, 0xCC][..]));
            let mut seen: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();
            let result = for_each_record(
                crate::ext_admit::ChainRules::BUILD,
                &wire,
                |one| match one {
                    WalkedRecord::Lent(crate::driver_loop::RecordView::Push(push)) => {
                        seen.push(put_view_reading(&push.view))
                    }
                    #[allow(unreachable_patterns)]
                    _ => panic!("only Pushes were encoded, and each is lent"),
                },
            );
            assert!(result.is_ok(), "{count} extensions: {result:?}");
            assert_eq!(seen.len(), 3, "{count} extensions");
            assert_eq!(seen[1].0.len(), count, "read whole where it lies");
            assert_eq!(seen[1].1, expected.1, "{count} extensions");
            assert_eq!(seen[2].0.len(), depth, "the walk goes on after it");
        }
    }

    /// A walk that lends hands each Push over as the view the codec decodes it to, and goes on
    /// where the codec's cursor goes on: a frame of Puts with and without the QoS extension, with
    /// a suffix and in either mapping, around a Put with a chain of its own, each lent record equal
    /// to the codec's decode of the same bytes in turn.
    #[cfg(feature = "rx-push")]
    #[test]
    fn the_lent_walk_hands_each_push_over_as_the_codec_reads_it() {
        let ours = [0x9du8, 3, 0x21, 0x1a, 0x01, 3, b'a', b'b', b'c'];
        let theirs = [0xddu8, 5, 0x21, 0x05, 0x01, 1, b'x'];
        let suffixed = [0x7du8, 5, 2, b'a', b'b', 0x01, 0];
        let declined = push_with_put_exts(2);
        let wire = [
            &ours[..],
            &declined[..],
            &theirs[..],
            &suffixed[..],
            &ours[..],
        ]
        .concat();
        let mut expected = Vec::new();
        let mut cursor = sce_forge_runtime::codec::SceCursor::new(&wire);
        while cursor.remaining() > 0 {
            expected.push(
                wz_codecs::push::PushView::decode(&mut cursor)
                    .expect("the codec reads each record"),
            );
        }
        assert_eq!(expected.len(), 5);
        let mut seen = Vec::new();
        let result = for_each_record(crate::ext_admit::ChainRules::BUILD, &wire, |one| {
            if let WalkedRecord::Lent(crate::driver_loop::RecordView::Push(push)) = one {
                seen.push(push.view.clone());
            } else {
                panic!("only Pushes were encoded, and each is lent");
            }
        });
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(seen, expected);
    }

    /// The slot profile's walk holds no owned form of a record, and lends a Push
    /// past what a node stores of a chain as it lends any other: the view reads
    /// the chain where it lies. Turned red by a lent form that holds the chain
    /// at the node's capacity, which refuses the second Push.
    #[cfg(feature = "rx-push")]
    #[test]
    fn the_slot_walk_lends_a_push_past_what_a_node_stores() {
        let depth = crate::ext_chain::NETWORK_EXT_CHAIN_DEPTH;
        let wire = [push_with_put_exts(depth), push_with_put_exts(depth + 1)].concat();
        let mut chains: Vec<usize> = Vec::new();
        let result = for_each_record(crate::ext_admit::ChainRules::BUILD, &wire, |one| {
            if let WalkedRecord::Lent(crate::driver_loop::RecordView::Push(push)) = one {
                chains.push(put_view_reading(&push.view).0.len());
            }
        });
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(chains, [depth, depth + 1]);
    }

    /// An observer keeps what it read and reports where it stopped, rather
    /// than losing the batch — G4's contract, which A1 must not undo. The
    /// leading clean record survives; the record the frame ends inside does
    /// not become a decoded message.
    #[test]
    fn the_best_effort_walk_halts_on_a_cut_record_without_losing_the_earlier_one() {
        let mut wire = wz_codecs::lent::Oam {
            id: 7,
            ..Default::default()
        }
        .encode_to_vec();
        let mut push = push_with_put_exts(crate::ext_chain::NETWORK_EXT_CHAIN_DEPTH + 1);
        // The frame ends inside the payload that follows the chain.
        push.truncate(push.len() - 2);
        wire.extend_from_slice(&push);

        let best = parse_frame_payload_best_effort(&wire);
        assert_eq!(best.messages.len(), 1, "the clean OAM record is kept");
        assert!(!best.is_complete(), "the cut record must halt the walk");
        assert!(best
            .messages
            .iter()
            .all(|m| !matches!(m, NetworkMessage::Push(_))));
    }
}

/// R2371 (`transport-stats`) — classify ONE network message for the counters:
/// which medium carried it, and which of upstream's four payload cells (if any)
/// it charges.
///
/// # Why a free function over the typed message, and not a `match` at the seams
///
/// The two counting seams — the TX chokepoint and the RX frame-payload walk —
/// see the same seven-MID enum, so one classifier serves both and the two
/// directions cannot drift into disagreeing about what a `Push(Del)` is. The
/// population is the ENUM: a new [`NetworkMessage`] variant makes the `match`
/// below non-exhaustive and the crate stops compiling, which is what keeps a new
/// message kind from silently counting as nothing.
///
/// # The four cells, and what falls outside them
///
/// Upstream's payload labels cover exactly `put` / `del` / `query` / `reply`
/// (`commons/zenoh-stats/src/stats.rs` @ `MessageLabel::Put`, whose `Reply` and
/// `ReplyErr` arms both fold onto `reply`). A `Push` or a `Request` carries a
/// Put or a Del; a `Request` may instead carry a Query; a `Response` carries a
/// Reply or an Err, and both are `reply`. Everything else — `Declare`,
/// `Interest`, `Oam`, `ResponseFinal`, `Unknown` — is control plane: it counts
/// toward `n_msgs` and toward no payload cell, which is upstream's shape and not
/// an omission.
///
/// # `pl_bytes` is the PAYLOAD, not the envelope
///
/// The wire seam already counts encoded bytes as `bytes`. This counts what
/// upstream's `pl_bytes` counts — the body's own payload — so a Del (a
/// tombstone, no payload field at all) and a Query with no parameters both
/// charge zero bytes against a non-zero message count, exactly as upstream's
/// histogram does.
///
/// # `resolve_alias` and the SPACE axis
///
/// The admin/user split is a property of the LITERAL key expression, and a
/// Wireexpr on the wire may be an ALIAS (`id != 0`) into the declaring side's id
/// space. `resolve_alias` is how the caller lends whichever space it owns: the
/// TX seam passes the session's own outbound mapping table, which is exactly the
/// space its own `id`s name, so an outbound aliased admin expression classifies
/// correctly.
///
/// An alias the resolver cannot resolve falls to
/// [`StatSpace::User`](crate::stats::StatSpace::User) — see
/// [`of_keyexpr`](crate::stats::StatSpace::of_keyexpr). Fully qualified because
/// this module does not import the axis enums: an unqualified link here is
/// exactly the shape that cost R2371 its first push. That is a DECIDED default
/// rather than an
/// oversight — it is `stats_space_of`'s `None` arm, pinned by this module's
/// `an_unresolvable_alias_counts_as_user`. The reasoning: the peer's id
/// space lives on the face (the forwarder's per-face table), not on the session,
/// so the inbound seam has no table to consult, and counting an unknown
/// expression as admin would move ADMIN traffic counts on nothing more than an
/// alias being used.
#[cfg(feature = "transport-stats")]
pub fn stats_class<F>(msg: &NetworkMessage, resolve_alias: F) -> crate::stats::NetworkStatsClass
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    use crate::stats::{MessageLabel, NetworkStatsClass};
    // The three arms below are `resolve_alias`'s ONLY consumers and each is
    // cfg-gated, so a build with all three off leaves the parameter genuinely
    // unused and this crate's `-D warnings` refuses to compile. That build is
    // not hypothetical: this crate's default set is `alloc` + the keyexpr
    // matchers, so `--features transport-stats` alone reaches it, which is
    // exactly the command Layer C1ak's first count guard runs.
    // The union is the one `stats_space_of` already declares rather than a
    // second list of the same three names, and binding it here keeps
    // `unused_variables` live for every other name in this function.
    #[cfg(not(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )))]
    let _ = &resolve_alias;
    match msg {
        #[cfg(feature = "codec-push")]
        NetworkMessage::Push(p) => push_stats_class(p, resolve_alias),
        #[cfg(feature = "codec-request")]
        NetworkMessage::Request(r) => request_stats_class(r, resolve_alias),
        #[cfg(feature = "codec-response")]
        NetworkMessage::Response(r) => response_stats_class(r, resolve_alias),
        // Control plane: `n_msgs` and nothing else. Listed rather than caught by
        // a wildcard so a NEW network MID has to be classified here on purpose.
        #[cfg(feature = "codec-response-final")]
        NetworkMessage::ResponseFinal(_) => NetworkStatsClass::control(MessageLabel::ResponseFinal),
        #[cfg(feature = "codec-declare")]
        NetworkMessage::Declare(_) => NetworkStatsClass::control(MessageLabel::Declare),
        NetworkMessage::Oam(_) => NetworkStatsClass::control(MessageLabel::Oam),
        NetworkMessage::Interest(_) => NetworkStatsClass::control(MessageLabel::Interest),
        // A body this build has no codec for; see `NetworkStatsClass::undecoded`.
        NetworkMessage::Unknown { .. } => NetworkStatsClass::undecoded(),
    }
}

/// R2825 — a received message's OWN priority band, read off its `ext_qos`:
/// the `priority` label the stats registry files it under
/// (`zenoh/src/net/routing/dispatcher/stats.rs` @ `fn priority(&self) -> Priority;`).
///
/// It is the band the message CARRIES, not the one the frame that brought it
/// was on — upstream reads the message, and a non-QoS session carries every
/// band in DEFAULT frames. Absent `ext_qos` is `Priority::DEFAULT`, as
/// upstream's decoder leaves it. An undecoded body has no extension to read.
#[cfg(feature = "transport-stats")]
pub fn network_message_priority(msg: &NetworkMessage) -> crate::qos::Priority {
    use crate::declare_ext_qos as qos;
    match msg {
        #[cfg(feature = "codec-push")]
        NetworkMessage::Push(p) => qos::read_push_qos(p).priority(),
        #[cfg(feature = "codec-request")]
        NetworkMessage::Request(r) => qos::read_request_qos(r).priority(),
        #[cfg(feature = "codec-response")]
        NetworkMessage::Response(r) => qos::read_response_qos(r).priority(),
        #[cfg(feature = "codec-response-final")]
        NetworkMessage::ResponseFinal(f) => qos::read_response_final_qos(f).priority(),
        #[cfg(feature = "codec-declare")]
        NetworkMessage::Declare(d) => qos::carried_declare_qos(d).priority(),
        NetworkMessage::Oam(o) => qos::read_oam_qos(o).priority(),
        NetworkMessage::Interest(i) => qos::read_interest_qos(i).priority(),
        NetworkMessage::Unknown { .. } => crate::qos::Priority::DEFAULT,
    }
}

/// The SPACE of a Wireexpr, resolving an alias through the caller's id space.
/// See [`stats_class`]'s note on `resolve_alias`.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
fn stats_space_of<F>(
    keyexpr: &crate::wire::parts::WireexprOwned,
    resolve_alias: &F,
) -> crate::stats::StatSpace
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    use wz_codecs::wireexpr::WireexprOwnedVariant as V;
    let (id, suffix) = match &keyexpr.body {
        V::WireexprNonlocal(b) => (b.id, b.suffix.as_option()),
        V::WireexprLocal(b) => (b.id, b.suffix.as_option()),
    };
    stats_space_of_key(
        id,
        suffix.map(|s| s.as_text().into_inner().as_str()),
        resolve_alias,
    )
}

/// [`stats_space_of`] for a key given as its parts, the mapping `id` and the `suffix`: the one
/// rule both an owned Wireexpr and a key a sender holds as borrowed parts are classified by.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
fn stats_space_of_key<F>(
    id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    resolve_alias: &F,
) -> crate::stats::StatSpace
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    stats_space_of_key_by(id, suffix, &|id| {
        resolve_alias(id).map(|prefix| crate::stats::StatSpace::of_keyexpr(&prefix))
    })
}

/// [`stats_space_of_key`] for a sender that reads the space of a declaration where the
/// declaration lies, with no string made of it: `space_of_alias` answers the space of the key the
/// mapping `id` names, `None` for an id the sender's space does not hold, which counts in the user
/// space as an alias that resolves to nothing does.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
fn stats_space_of_key_by<F>(
    id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    space_of_alias: &F,
) -> crate::stats::StatSpace
where
    F: Fn(crate::wire_id::ExprId) -> Option<crate::stats::StatSpace>,
{
    if id == 0 {
        // Fully literal: the suffix IS the whole expression.
        return crate::stats::StatSpace::of_keyexpr(suffix.unwrap_or_default());
    }
    space_of_alias(id).unwrap_or(crate::stats::StatSpace::User)
}

/// The key expression a data message addresses, an alias resolved through the caller's id space
/// as [`stats_class`] resolves one: what the session's `stats/filters` are matched against. `None`
/// for a message with no key expression, and for an alias the space does not hold, which counts
/// under no filter as it counts in the user space.
#[cfg(feature = "transport-stats")]
pub fn stats_keyexpr<F>(msg: &NetworkMessage, resolve_alias: F) -> Option<alloc::string::String>
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    #[cfg(not(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )))]
    let _ = &resolve_alias;
    match msg {
        #[cfg(feature = "codec-push")]
        NetworkMessage::Push(p) => stats_keyexpr_of_wireexpr(&p.keyexpr, &resolve_alias),
        #[cfg(feature = "codec-request")]
        NetworkMessage::Request(r) => stats_keyexpr_of_wireexpr(&r.keyexpr, &resolve_alias),
        #[cfg(feature = "codec-response")]
        NetworkMessage::Response(r) => stats_keyexpr_of_wireexpr(&r.keyexpr, &resolve_alias),
        _ => None,
    }
}

/// [`stats_keyexpr`] for a Wireexpr a sender holds.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
pub fn stats_keyexpr_of_wireexpr<F>(
    keyexpr: &crate::wire::parts::WireexprOwned,
    resolve_alias: &F,
) -> Option<alloc::string::String>
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    use wz_codecs::wireexpr::WireexprOwnedVariant as V;
    let (id, suffix) = match &keyexpr.body {
        V::WireexprNonlocal(b) => (b.id, b.suffix.as_option()),
        V::WireexprLocal(b) => (b.id, b.suffix.as_option()),
    };
    stats_keyexpr_of_key(
        id,
        suffix.map(|s| s.as_text().into_inner().as_str()),
        resolve_alias,
    )
}

/// [`stats_keyexpr`] for a key given as its parts, the mapping `id` and the `suffix`: the literal
/// when `id` is 0, else the alias's key with the suffix after it.
#[cfg(feature = "transport-stats")]
pub fn stats_keyexpr_of_key<F>(
    id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    resolve_alias: &F,
) -> Option<alloc::string::String>
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    if id == 0 {
        return suffix.map(alloc::string::String::from);
    }
    let mut keyexpr = resolve_alias(id)?;
    if let Some(suffix) = suffix {
        keyexpr.push_str(suffix);
    }
    Some(keyexpr)
}

/// [`push_stats_class`] for a plain `Put` a sender holds as borrowed parts (the key's mapping
/// `id` and `suffix`, and a payload of `pl_bytes`), with no owned message to read: a plain Put
/// has no attachment and no shared-memory marker, so its class is the one
/// [`push_stats_class`] gives the owned message of the same parts.
#[cfg(all(feature = "transport-stats", feature = "codec-push"))]
pub fn plain_put_stats_class<F>(
    id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    pl_bytes: usize,
    resolve_alias: F,
) -> crate::stats::NetworkStatsClass
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage};
    NetworkStatsClass::net(
        MessageLabel::Put,
        StatMessage::Put,
        stats_space_of_key(id, suffix, &resolve_alias),
        pl_bytes,
    )
}

/// [`plain_put_stats_class`] for a sender that holds the key's whole text: the space is the
/// key's own, as a literal key's is, whatever declaration names the key on the wire, so no alias
/// is resolved to classify it.
#[cfg(all(feature = "transport-stats", feature = "codec-push"))]
pub fn named_put_stats_class(keyexpr: &str, pl_bytes: usize) -> crate::stats::NetworkStatsClass {
    use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage, StatSpace};
    NetworkStatsClass::net(
        MessageLabel::Put,
        StatMessage::Put,
        StatSpace::of_keyexpr(keyexpr),
        pl_bytes,
    )
}

/// [`push_stats_class`] for a Put or a Del a sender writes from its parts (the key's mapping `id`
/// and `suffix`, the payload's length and the metadata), with no owned message to read: the class
/// [`push_stats_class`] gives the owned Push of the same parts, whose Del is sized by its
/// attachment alone. The attachment is counted as far as the build writes it.
#[cfg(all(feature = "transport-stats", feature = "codec-push"))]
pub fn publication_stats_class<F>(
    id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    kind: crate::sample::SampleKind,
    payload: usize,
    meta: &crate::metadata::PushMetadata<'_>,
    resolve_alias: F,
) -> crate::stats::NetworkStatsClass
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    use crate::sample::SampleKind;
    use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage};
    let attachment = if cfg!(feature = "pubsub-attachment") {
        meta.attachment.map_or(0, <[u8]>::len)
    } else {
        0
    };
    let space = stats_space_of_key(id, suffix, &resolve_alias);
    match kind {
        SampleKind::Put => NetworkStatsClass::net(
            MessageLabel::Put,
            StatMessage::Put,
            space,
            payload.saturating_add(attachment),
        ),
        SampleKind::Del => {
            NetworkStatsClass::net(MessageLabel::Del, StatMessage::Del, space, attachment)
        }
    }
}

/// [`request_stats_class`] for a get a sender writes from its parts, with no owned `Request` to
/// read: the class the owned `Request` of the same parts is given
/// ([`crate::query_parts::GetParts::owned_request`]), its payload what the writer writes of the
/// query's value and its attachment. A key named by a declaration is in the space
/// `space_of_alias` reads off that declaration, as `stats_space_of_key_by` reads it, so a get is
/// classified with no string made of its key.
#[cfg(all(feature = "transport-stats", feature = "request-query"))]
pub fn get_stats_class<F>(
    writer: &crate::lent_request::RequestWriter<'_>,
    space_of_alias: F,
) -> crate::stats::NetworkStatsClass
where
    F: Fn(crate::wire_id::ExprId) -> Option<crate::stats::StatSpace>,
{
    use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage};
    let key = writer.parts().key;
    NetworkStatsClass::net(
        MessageLabel::Query,
        StatMessage::Query,
        stats_space_of_key_by(key.id(), key.suffix(), &space_of_alias),
        writer.payload_len(),
    )
}

/// [`response_stats_class`] for a reply a sender writes from its parts, what it is and the key it
/// is made under, with no owned `Response` to read: a reply by its payload and the attachment the build writes, a Del by its attachment
/// alone, an Err by its payload, each in the space of the literal key the reply is stamped with. A
/// buffer of shared memory is written as its bytes, and is counted so.
#[cfg(all(feature = "transport-stats", feature = "codec-response"))]
pub fn reply_parts_stats_class(
    keyexpr: &str,
    kind: &crate::reply_stage::PartsKind<'_>,
) -> crate::stats::NetworkStatsClass {
    #[cfg(feature = "query-reply-err")]
    use crate::reply_stage::ErrParts;
    use crate::reply_stage::{AnswerParts, PartsBody, PartsKind};
    use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage, StatSpace};
    let space = StatSpace::of_keyexpr(keyexpr);
    match kind {
        PartsKind::Reply {
            answer: AnswerParts {
                body, attachment, ..
            },
            ..
        } => {
            #[cfg(feature = "pubsub-attachment")]
            let attachment = attachment.map_or(0, |attachment| attachment.len());
            #[cfg(not(feature = "pubsub-attachment"))]
            let attachment = {
                let _ = attachment;
                0
            };
            let payload = match body {
                PartsBody::Put(bytes) => bytes.len(),
                PartsBody::Del => 0,
                #[cfg(feature = "transport-shm")]
                PartsBody::Shared(handle) => handle.bytes().len(),
            };
            NetworkStatsClass::net(
                MessageLabel::Reply,
                StatMessage::Reply,
                space,
                payload.saturating_add(attachment),
            )
        }
        #[cfg(feature = "query-reply-err")]
        PartsKind::Err {
            error: ErrParts { payload, .. },
        } => NetworkStatsClass::net(
            MessageLabel::ReplyErr,
            StatMessage::Reply,
            space,
            payload.len(),
        ),
    }
}

/// Fold a classified body into a class, selecting the `shm` medium when the
/// body's extension chain carries the SHM descriptor marker — the wz twin of
/// upstream's `labels.shm`.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        all(feature = "codec-request", feature = "request-put-del"),
        feature = "codec-response"
    )
))]
fn stats_data_class<E: crate::ext_view::ExtEntryView>(
    kind: crate::stats::MessageLabel,
    message: crate::stats::StatMessage,
    space: crate::stats::StatSpace,
    pl_bytes: usize,
    extensions: Option<&[E]>,
) -> crate::stats::NetworkStatsClass {
    stats_class_marked(
        kind,
        message,
        space,
        pl_bytes,
        extensions,
        crate::ext_header::body_ext_id::SHM | crate::ext_header::EXT_FLAG_M,
    )
}

/// [`stats_data_class`] for a body whose shared-memory marker is not a `Put`'s:
/// the marker is named by its identity (its header without the chain flag), so
/// that the Query, whose marker is another extension at another id, is held to
/// its own (R3045). Before it a Query that carried the marker could not be
/// decoded at all, so there was no class to get wrong.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
fn stats_class_marked<E: crate::ext_view::ExtEntryView>(
    kind: crate::stats::MessageLabel,
    message: crate::stats::StatMessage,
    space: crate::stats::StatSpace,
    pl_bytes: usize,
    _extensions: Option<&[E]>,
    _marker: u8,
) -> crate::stats::NetworkStatsClass {
    let class = crate::stats::NetworkStatsClass::net(kind, message, space, pl_bytes);
    #[cfg(feature = "transport-shm")]
    if _extensions.is_some_and(|exts| crate::unit_ext::chain_has_ext_eid(exts, _marker)) {
        return class.on_shm();
    }
    class
}

/// The value length of the ZBUF extension of identity `eid` in `extensions`,
/// the last entry of it as every reader picks one
/// ([`crate::ext_view::last_by_eid`]), or `0`. The extension is told by its identity
/// ([`crate::ext_header::body_eid`]), as upstream tells it, so an extension of
/// the same id that is mandatory is another extension and is not sized.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
fn zbuf_ext_len<E: crate::ext_view::ExtEntryView>(extensions: Option<&[E]>, eid: u8) -> usize {
    crate::ext_view::last_by_eid(extensions.unwrap_or_default(), eid)
        .and_then(|ext| ext.plain_zbuf())
        .map_or(0, <[u8]>::len)
}

/// R2825 (open-debt item 820) — a data body's payload SIZE as upstream counts
/// it: the payload plus the ATTACHMENT, per carrier
/// (`commons/zenoh-protocol/src/network/push.rs` @ `PushBody::Del(d) => d.ext_attachment.as_ref().map_or(0, |a| a.buffer.len()),`).
/// A `Put` is its payload and its attachment, a `Del` its attachment alone.
/// Before R2825 the attachment was left out and a Del counted `0`.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        all(feature = "codec-request", feature = "request-put-del"),
        feature = "codec-response"
    )
))]
fn put_payload_size<S: wz_codecs::msg_put::MsgPutStorage>(
    put: &wz_codecs::msg_put::MsgPutOwned<S>,
) -> usize {
    crate::put_payload::payload_len(put).saturating_add(zbuf_ext_len(
        Some(crate::put_payload::chain(put)),
        crate::ext_header::body_eid::PUT_ATTACHMENT,
    ))
}

/// See [`put_payload_size`].
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        all(feature = "codec-request", feature = "request-put-del"),
        feature = "codec-response"
    )
))]
fn del_payload_size(extensions: Option<&[crate::wire::parts::ExtEntryOwned]>) -> usize {
    zbuf_ext_len(extensions, crate::ext_header::body_eid::DEL_ATTACHMENT)
}

/// [`stats_data_class`] for a `Put` body. A Put's shared-memory marker is the
/// layout it carries ([`crate::put_payload::is_sliced`]) rather than one of the
/// chain entries [`crate::put_payload::chain`] yields, so the `shm` medium is
/// read from the layout.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        all(feature = "codec-request", feature = "request-put-del"),
        feature = "codec-response"
    )
))]
fn put_stats_class<S: wz_codecs::msg_put::MsgPutStorage>(
    kind: crate::stats::MessageLabel,
    message: crate::stats::StatMessage,
    space: crate::stats::StatSpace,
    put: &wz_codecs::msg_put::MsgPutOwned<S>,
) -> crate::stats::NetworkStatsClass {
    let class = stats_data_class(
        kind,
        message,
        space,
        put_payload_size(put),
        Some(crate::put_payload::chain(put)),
    );
    #[cfg(feature = "transport-shm")]
    if crate::put_payload::is_sliced(put) {
        return class.on_shm();
    }
    class
}

/// [`stats_class`] for a `Push` body — the pub-sub data plane. Shared by the TX
/// chokepoint (which holds the typed body, not the enum) and the RX walk.
#[cfg(all(feature = "transport-stats", feature = "codec-push"))]
pub fn push_stats_class<F>(
    push: &crate::wire::PushOwned,
    resolve_alias: F,
) -> crate::stats::NetworkStatsClass
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    push_body_stats_class(push, stats_space_of(&push.keyexpr, &resolve_alias))
}

/// [`push_stats_class`] for `push` sent under the literal key `keyexpr` in place of the key it
/// names: the class of the Put a router delivers to a leaf, read off the Put it received, whose key
/// named an alias of the face it came from that no session it is sent on holds.
#[cfg(all(feature = "transport-stats", feature = "codec-push"))]
pub fn push_stats_class_under(
    push: &crate::wire::PushOwned,
    keyexpr: &str,
) -> crate::stats::NetworkStatsClass {
    push_body_stats_class(push, crate::stats::StatSpace::of_keyexpr(keyexpr))
}

/// The class of `push`'s body, its key expression read into `space`. Inlined into both callers,
/// so that [`push_stats_class`] is one body in a build that never classifies a Put under another
/// key, which is every build without a router.
#[cfg(all(feature = "transport-stats", feature = "codec-push"))]
#[inline(always)]
fn push_body_stats_class(
    push: &crate::wire::PushOwned,
    space: crate::stats::StatSpace,
) -> crate::stats::NetworkStatsClass {
    use crate::stats::{MessageLabel, StatMessage};
    use wz_codecs::push::PushOwnedVariant as V;
    match &push.body {
        V::CodecZenohMsgPut(b) | V::Default { body: b, .. } => {
            put_stats_class(MessageLabel::Put, StatMessage::Put, space, b)
        }
        V::CodecZenohMsgDel(b) => stats_data_class(
            MessageLabel::Del,
            StatMessage::Del,
            space,
            del_payload_size(b.extensions.entries()),
            b.extensions.entries(),
        ),
    }
}

/// [`stats_class`] for a `Request` body — a Put, a Del, or a Query.
#[cfg(all(feature = "transport-stats", feature = "codec-request"))]
pub fn request_stats_class<F>(
    request: &crate::wire::RequestOwned,
    resolve_alias: F,
) -> crate::stats::NetworkStatsClass
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    use crate::stats::{MessageLabel, StatMessage};
    use wz_codecs::request::RequestOwnedVariant as V;
    let space = stats_space_of(&request.keyexpr, &resolve_alias);
    // Every Request is a `query` to the registry whatever its body: upstream
    // labels by the network message, and its `Request` arm names one kind
    // (`commons/zenoh-stats/src/labels.rs` @ `NetworkBodyRef::Request(_) => MessageLabel::Query,`).
    match &request.body {
        #[cfg(feature = "request-put-del")]
        V::CodecZenohMsgPut(b) => put_stats_class(MessageLabel::Query, StatMessage::Put, space, b),
        #[cfg(feature = "request-put-del")]
        V::CodecZenohMsgDel(b) => stats_data_class(
            MessageLabel::Query,
            StatMessage::Del,
            space,
            del_payload_size(b.extensions.entries()),
            b.extensions.entries(),
        ),
        // An unknown tag carries a Query's body. The marker that precedes a Query's value is its
        // own extension, not a Put's (`ext_header::body_ext_id::QUERY_SHM`), and upstream's
        // `is_shm` for a Request reads it off the Query's value body.
        #[cfg(feature = "request-query")]
        V::CodecZenohQuery(query) | V::Default { body: query, .. } => stats_class_marked(
            MessageLabel::Query,
            StatMessage::Query,
            space,
            query_payload_size(query.extensions.entries()),
            query.extensions.entries(),
            crate::ext_header::body_ext_id::QUERY_SHM,
        ),
        // A body read past by its framing has nothing read of it to class.
        V::Crossed(_) => {
            let _ = space;
            crate::stats::NetworkStatsClass::undecoded()
        }
        // A Put or a Del arm the codec builds for another crate of the graph where this build
        // names neither has no class here.
        #[allow(unreachable_patterns)]
        _ => crate::stats::NetworkStatsClass::undecoded(),
    }
}

/// R2825 (open-debt item 820) — a Query's payload SIZE as upstream counts it:
/// the VALUE its body extension carries, without the encoding in front of it,
/// plus its attachment
/// (`commons/zenoh-protocol/src/network/request.rs` @ `+ q.ext_attachment.as_ref().map_or(0, |a| a.buffer.len())`).
/// Before R2825 this counted the selector PARAMETERS, which upstream never
/// counts: a `get` with parameters and no value reported bytes where upstream
/// reports none.
#[cfg(all(feature = "transport-stats", feature = "request-query"))]
fn query_payload_size(extensions: Option<&[crate::wire::parts::QueryExtEntryOwned]>) -> usize {
    crate::ext_view::query_value_payload_len(extensions.unwrap_or_default()).saturating_add(
        zbuf_ext_len(extensions, crate::ext_header::body_eid::QUERY_ATTACHMENT),
    )
}

/// [`stats_class`] for a `Response` body. Reply and Err BOTH fold onto
/// upstream's `reply` cell, which is upstream's own `MessageLabel::Reply |
/// MessageLabel::ReplyErr` arm rather than a wz simplification.
#[cfg(all(feature = "transport-stats", feature = "codec-response"))]
pub fn response_stats_class<F>(
    response: &crate::wire::ResponseOwned,
    resolve_alias: F,
) -> crate::stats::NetworkStatsClass
where
    F: Fn(crate::wire_id::ExprId) -> Option<alloc::string::String>,
{
    use crate::stats::{MessageLabel, StatMessage};
    use wz_codecs::response::ResponseOwnedVariant as V;
    let space = stats_space_of(&response.keyexpr, &resolve_alias);
    match &response.body {
        V::CodecZenohReply(b) | V::Default { body: b, .. } => {
            use wz_codecs::reply::ReplyOwnedVariant as RV;
            match &b.body {
                // A reply's body IS a push body upstream, so it is sized as one
                // (`commons/zenoh-protocol/src/network/response.rs` @ `ReplyBody::Del(d) => d.ext_attachment.as_ref().map_or(0, |a| a.buffer.len()),`).
                RV::CodecZenohMsgPut(p) | RV::Default { body: p, .. } => {
                    put_stats_class(MessageLabel::Reply, StatMessage::Reply, space, p)
                }
                RV::CodecZenohMsgDel(d) => stats_data_class(
                    MessageLabel::Reply,
                    StatMessage::Reply,
                    space,
                    del_payload_size(d.extensions.entries()),
                    d.extensions.entries(),
                ),
            }
        }
        // The JSON schema folds an Err onto `reply`; the registry does not.
        V::CodecZenohErr(b) => stats_data_class(
            MessageLabel::ReplyErr,
            StatMessage::Reply,
            space,
            b.payload_len as usize,
            b.extensions.entries(),
        ),
    }
}

/// What the transport counters read of one received record: its class, the band it carries and
/// the key it names. A record the walk lends is read here, off the record as the walk decoded it
/// ([`Self::of_lent`]); an owned record is read off its message ([`stats_class`],
/// [`network_message_priority`], [`stats_keyexpr`]) by the same rules, so a record counts the
/// same whichever form the build received it in, and counting a lent record decodes nothing
/// again and allocates nothing.
// Built where the record walk is (`walk_each_record`), its one reader: a test build reads
// the walk only where it walks Pushes off the wire or control records, so every item here carries
// the walk's test term rather than a bare `test`.
#[cfg(all(
    feature = "transport-stats",
    feature = "alloc",
    feature = "codec-frame",
    any(
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RecordClass<'k> {
    pub(crate) class: crate::stats::NetworkStatsClass,
    pub(crate) priority: crate::qos::Priority,
    /// The key's mapping id and suffix, for a data record; `None` for a control record.
    key: Option<(crate::wire_id::ExprId, Option<&'k str>)>,
}

#[cfg(all(
    feature = "transport-stats",
    feature = "alloc",
    feature = "codec-frame",
    any(
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    )
))]
impl<'k> RecordClass<'k> {
    /// The key expression the record addresses, an alias resolved through no space, as
    /// [`stats_keyexpr`] resolves the owned message's: what the session's `stats/filters` are
    /// matched against.
    #[cfg(any(feature = "session-unicast", all(test, feature = "codec-push")))]
    pub(crate) fn keyexpr(&self) -> Option<alloc::string::String> {
        let (id, suffix) = self.key?;
        stats_keyexpr_of_key(id, suffix, &|_id| None)
    }

    /// A control record of `label`, its band read off its chain.
    #[cfg(any(
        feature = "rx-control",
        all(feature = "codec-response-final", feature = "rx-response")
    ))]
    fn control<E: crate::ext_view::ExtEntryView>(
        label: crate::stats::MessageLabel,
        extensions: impl IntoIterator<Item = E>,
    ) -> Self {
        Self {
            class: crate::stats::NetworkStatsClass::control(label),
            priority: crate::declare_ext_qos::read_qos_of(extensions).priority(),
            key: None,
        }
    }

    /// The class of a record the walk lent, `None` for one it hands owned and for a Query handed as
    /// what it asks.
    pub(crate) fn of_lent(one: &WalkedRecord<'_, 'k>) -> Option<Self> {
        match one {
            WalkedRecord::Never(never, _) => match *never {},
            #[cfg(any(
                all(feature = "codec-push", feature = "rx-push"),
                all(feature = "codec-request", feature = "rx-request"),
                all(feature = "codec-response", feature = "rx-response"),
                feature = "rx-control",
                all(feature = "codec-response-final", feature = "rx-response")
            ))]
            WalkedRecord::Lent(crate::driver_loop::RecordView::Never(never, _)) => match *never {},
            #[cfg(all(feature = "codec-push", feature = "rx-push"))]
            WalkedRecord::Lent(crate::driver_loop::RecordView::Push(push)) => {
                Some(lent_push_class(&push.view))
            }
            #[cfg(all(feature = "codec-request", feature = "rx-request"))]
            WalkedRecord::Lent(crate::driver_loop::RecordView::Request(request)) => {
                Some(lent_request_class(&request.view))
            }
            // No walk lends one: the record it is of was counted as the walk read it.
            #[cfg(wz_asked_requests)]
            WalkedRecord::Lent(
                crate::driver_loop::RecordView::Asked(..) | crate::driver_loop::RecordView::Left,
            ) => None,
            #[cfg(wz_asked_replies)]
            WalkedRecord::Lent(crate::driver_loop::RecordView::Replied(_)) => None,
            // No walk lends one; the Request it is the publication of is counted as its kind.
            #[cfg(wz_request_publication)]
            WalkedRecord::Lent(crate::driver_loop::RecordView::Publication(request)) => {
                Some(lent_request_class(&request.view))
            }
            // No walk lends one, as an ask.
            #[cfg(all(
                feature = "storage-profile",
                feature = "codec-push",
                feature = "rx-push",
                any(feature = "pubsub-put", feature = "pubsub-delete")
            ))]
            WalkedRecord::Lent(crate::driver_loop::RecordView::NamedPush(_)) => None,
            #[cfg(all(
                feature = "storage-profile",
                feature = "codec-response",
                feature = "rx-response"
            ))]
            WalkedRecord::Lent(crate::driver_loop::RecordView::NamedReply(_)) => None,
            #[cfg(all(feature = "codec-response", feature = "rx-response"))]
            WalkedRecord::Lent(crate::driver_loop::RecordView::Response(response)) => {
                Some(lent_response_class(&response.view))
            }
            #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
            WalkedRecord::Lent(crate::driver_loop::RecordView::Declare(declare)) => {
                Some(Self::control(
                    crate::stats::MessageLabel::Declare,
                    crate::ext_view::walked(declare.extensions.as_option()),
                ))
            }
            #[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
            WalkedRecord::Lent(crate::driver_loop::RecordView::ResponseFinal(response_final)) => {
                Some(Self::control(
                    crate::stats::MessageLabel::ResponseFinal,
                    crate::ext_view::walked(response_final.extensions.as_option()),
                ))
            }
            #[cfg(feature = "rx-control")]
            WalkedRecord::Lent(crate::driver_loop::RecordView::Interest(interest)) => {
                Some(Self::control(
                    crate::stats::MessageLabel::Interest,
                    crate::ext_view::walked(interest.extensions.as_option()),
                ))
            }
            #[cfg(feature = "rx-control")]
            WalkedRecord::Lent(crate::driver_loop::RecordView::Oam(oam)) => Some(Self::control(
                crate::stats::MessageLabel::Oam,
                crate::ext_view::walked(oam.extensions.as_option()),
            )),
            // A MID this build has no decoder for: the owned walk's `Unknown`, which carries no
            // extension to read a band off.
            WalkedRecord::Skipped => Some(Self {
                class: crate::stats::NetworkStatsClass::undecoded(),
                priority: crate::qos::Priority::DEFAULT,
                key: None,
            }),
        }
    }
}

/// The length of the plain ZBuf body of the first entry of `extensions` whose identity is `eid`,
/// or `0`: [`zbuf_ext_len`] over the entries a chain yields.
#[cfg(any(
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-push",
        feature = "rx-push"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-request"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-response",
        feature = "rx-response"
    )
))]
fn zbuf_ext_len_in<E: crate::ext_view::ExtEntryView>(
    extensions: impl IntoIterator<Item = E>,
    eid: u8,
) -> usize {
    crate::ext_view::last_by_eid_in(extensions, eid)
        .and_then(|ext| ext.plain_zbuf().map(<[u8]>::len))
        .unwrap_or(0)
}

/// [`stats_class_marked`] over the entries a chain yields: the `shm` medium when one of them is
/// the marker `marker` names.
#[cfg(any(
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-push",
        feature = "rx-push"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-request"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-response",
        feature = "rx-response"
    )
))]
fn stats_class_marked_in<E: crate::ext_view::ExtEntryView>(
    kind: crate::stats::MessageLabel,
    message: crate::stats::StatMessage,
    space: crate::stats::StatSpace,
    pl_bytes: usize,
    _extensions: impl IntoIterator<Item = E>,
    _marker: u8,
) -> crate::stats::NetworkStatsClass {
    let class = crate::stats::NetworkStatsClass::net(kind, message, space, pl_bytes);
    #[cfg(feature = "transport-shm")]
    {
        let want = crate::ext_header::ext_eid(_marker);
        if _extensions
            .into_iter()
            .any(|ext| crate::ext_header::ext_eid(ext.header()) == want)
        {
            return class.on_shm();
        }
    }
    class
}

/// The marker a Put's and a Del's chain carries before a shared-memory body.
#[cfg(any(
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-push",
        feature = "rx-push"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-response",
        feature = "rx-response"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-request",
        feature = "request-put-del"
    )
))]
const DATA_SHM_MARKER: u8 = crate::ext_header::body_ext_id::SHM | crate::ext_header::EXT_FLAG_M;

/// The class of a lent Push: [`push_stats_class`]'s rules, read off the record where it lies.
#[cfg(all(
    feature = "transport-stats",
    feature = "alloc",
    feature = "codec-frame",
    any(
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    ),
    feature = "codec-push",
    feature = "rx-push"
))]
fn lent_push_class<'f>(push: &wz_codecs::push::PushView<'f>) -> RecordClass<'f> {
    use crate::stats::{MessageLabel, StatMessage};
    use wz_codecs::push::PushViewVariant as V;
    let (id, suffix, _) = crate::wireexpr_resolve::id_suffix_and_space_viewed(&push.keyexpr.body);
    let space = stats_space_of_key(id, suffix, &|_id| None);
    let class = match &push.body {
        V::CodecZenohMsgPut(put) | V::Default { body: put, .. } => {
            put_view_class(MessageLabel::Put, StatMessage::Put, space, put)
        }
        V::CodecZenohMsgDel(del) => del_view_class(MessageLabel::Del, StatMessage::Del, space, del),
    };
    RecordClass {
        class,
        priority: crate::declare_ext_qos::read_qos_of(crate::ext_view::walked(
            push.extensions.as_option(),
        ))
        .priority(),
        key: Some((id, suffix)),
    }
}

/// [`push_stats_class_under`] of a Push read as its view: the class of the Put a router sends a leaf
/// under `keyexpr`, the key it resolved, read off the Push where its frame lies.
#[cfg(all(wz_relay_wire, feature = "transport-stats"))]
pub fn push_view_stats_class_under(
    push: &wz_codecs::push::PushView<'_>,
    keyexpr: &str,
) -> crate::stats::NetworkStatsClass {
    use crate::stats::{MessageLabel, StatMessage};
    use wz_codecs::push::PushViewVariant as V;
    let space = crate::stats::StatSpace::of_keyexpr(keyexpr);
    match &push.body {
        V::CodecZenohMsgPut(put) | V::Default { body: put, .. } => {
            put_view_class(MessageLabel::Put, StatMessage::Put, space, put)
        }
        V::CodecZenohMsgDel(del) => del_view_class(MessageLabel::Del, StatMessage::Del, space, del),
    }
}

/// The class of a Put read as its view: [`put_stats_class`]'s rules, the payload inline or as its
/// slices, and the attachment beside it.
#[cfg(any(
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-response",
        feature = "rx-response"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-request",
        feature = "request-put-del"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-push",
        feature = "rx-push"
    )
))]
fn put_view_class(
    kind: crate::stats::MessageLabel,
    message: crate::stats::StatMessage,
    space: crate::stats::StatSpace,
    put: &wz_codecs::msg_put::MsgPutView<'_>,
) -> crate::stats::NetworkStatsClass {
    let payload = crate::put_payload::view_payload_len(put);
    let sliced = matches!(
        put.extensions_has_0x12,
        wz_codecs::msg_put::MsgPutExtensionsHas0x12::Has0x12 { .. }
    );
    let entries = || {
        crate::put_payload::view_chain(put)
            .map(|(rest, _)| sce_forge_runtime::codec::Entries::entries(rest))
            .into_iter()
            .flatten()
    };
    let class = stats_class_marked_in(
        kind,
        message,
        space,
        payload.saturating_add(zbuf_ext_len_in(
            entries(),
            crate::ext_header::body_eid::PUT_ATTACHMENT,
        )),
        entries(),
        DATA_SHM_MARKER,
    );
    #[cfg(feature = "transport-shm")]
    if sliced {
        return class.on_shm();
    }
    let _ = sliced;
    class
}

/// The class of a Del read as its view: its attachment is its size.
#[cfg(any(
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-response",
        feature = "rx-response"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-request",
        feature = "request-put-del"
    ),
    all(
        feature = "transport-stats",
        feature = "alloc",
        feature = "codec-frame",
        any(
            all(
                test,
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "rx-control"
                )
            ),
            feature = "session-unicast",
            wz_group_frames
        ),
        feature = "codec-push",
        feature = "rx-push"
    )
))]
fn del_view_class(
    kind: crate::stats::MessageLabel,
    message: crate::stats::StatMessage,
    space: crate::stats::StatSpace,
    del: &wz_codecs::msg_del::MsgDelView<'_>,
) -> crate::stats::NetworkStatsClass {
    let entries = || crate::ext_view::walked(del.extensions.as_option());
    stats_class_marked_in(
        kind,
        message,
        space,
        zbuf_ext_len_in(entries(), crate::ext_header::body_eid::DEL_ATTACHMENT),
        entries(),
        DATA_SHM_MARKER,
    )
}

/// The class of a lent Request: [`request_stats_class`]'s rules, read off its view. Read where a
/// walk lends a Request ([`RecordClass::of_lent`]), which a build that reads none never does.
#[cfg(all(
    feature = "transport-stats",
    feature = "alloc",
    feature = "codec-frame",
    any(
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    ),
    feature = "codec-request",
    feature = "rx-request"
))]
fn lent_request_class<'f>(request: &wz_codecs::request::RequestView<'f>) -> RecordClass<'f> {
    let (id, suffix, _) =
        crate::wireexpr_resolve::id_suffix_and_space_viewed(&request.keyexpr.body);
    let space = stats_space_of_key(id, suffix, &|_id| None);
    RecordClass {
        class: request_body_class(&request.body, space),
        priority: crate::declare_ext_qos::read_qos_of(crate::ext_view::walked(
            request.extensions.as_option(),
        ))
        .priority(),
        key: Some((id, suffix)),
    }
}

/// The class of a Request's body read as its view. Every Request is a `query` to the registry,
/// whatever its body, as [`request_stats_class`] files it.
#[cfg(all(
    feature = "transport-stats",
    feature = "alloc",
    feature = "codec-frame",
    any(
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    ),
    feature = "codec-request",
    feature = "rx-request"
))]
fn request_body_class(
    body: &wz_codecs::request::RequestViewVariant<'_>,
    space: crate::stats::StatSpace,
) -> crate::stats::NetworkStatsClass {
    #[cfg(feature = "request-put-del")]
    use crate::stats::{MessageLabel, StatMessage};
    use wz_codecs::request::RequestViewVariant as V;
    // As in `request_stats_class`: an unknown tag carries a Query's body, a body read past by its
    // framing has nothing read of it to class, and a Put or a Del arm this build does not name
    // has no class.
    match body {
        #[cfg(feature = "request-put-del")]
        V::CodecZenohMsgPut(put) => {
            put_view_class(MessageLabel::Query, StatMessage::Put, space, put)
        }
        #[cfg(feature = "request-put-del")]
        V::CodecZenohMsgDel(del) => {
            del_view_class(MessageLabel::Query, StatMessage::Del, space, del)
        }
        #[cfg(feature = "request-query")]
        V::CodecZenohQuery(query) | V::Default { body: query, .. } => {
            query_view_class(space, query)
        }
        V::Crossed(_) => {
            let _ = space;
            crate::stats::NetworkStatsClass::undecoded()
        }
        #[allow(unreachable_patterns)]
        _ => crate::stats::NetworkStatsClass::undecoded(),
    }
}

/// The class of a Query read as its view: its value without the encoding in front of it, inline
/// or as its slices, and its attachment, as [`query_payload_size`] sizes the owned one.
#[cfg(all(
    feature = "transport-stats",
    feature = "alloc",
    feature = "codec-frame",
    any(
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    ),
    feature = "codec-request",
    feature = "rx-request",
    feature = "request-query"
))]
fn query_view_class(
    space: crate::stats::StatSpace,
    query: &wz_codecs::query::QueryView<'_>,
) -> crate::stats::NetworkStatsClass {
    use crate::stats::{MessageLabel, StatMessage};
    let entries =
        || crate::ext_view::walked(query.extensions.as_option().map(core::ops::Deref::deref));
    let value = crate::ext_view::query_view_value_len(query);
    stats_class_marked_in(
        MessageLabel::Query,
        StatMessage::Query,
        space,
        value.saturating_add(zbuf_ext_len_in(
            entries(),
            crate::ext_header::body_eid::QUERY_ATTACHMENT,
        )),
        entries(),
        crate::ext_header::body_ext_id::QUERY_SHM,
    )
}

/// The class of a lent Response: [`response_stats_class`]'s rules, read off its view.
#[cfg(all(
    feature = "transport-stats",
    feature = "alloc",
    feature = "codec-frame",
    any(
        all(
            test,
            any(
                all(feature = "codec-push", feature = "rx-push"),
                feature = "rx-control"
            )
        ),
        feature = "session-unicast",
        wz_group_frames
    ),
    feature = "codec-response",
    feature = "rx-response"
))]
fn lent_response_class<'f>(response: &wz_codecs::response::ResponseView<'f>) -> RecordClass<'f> {
    use crate::stats::{MessageLabel, StatMessage};
    use wz_codecs::reply::ReplyViewVariant as RV;
    use wz_codecs::response::ResponseViewVariant as V;
    let (id, suffix, _) =
        crate::wireexpr_resolve::id_suffix_and_space_viewed(&response.keyexpr.body);
    let space = stats_space_of_key(id, suffix, &|_id| None);
    let class = match &response.body {
        V::CodecZenohReply(reply) | V::Default { body: reply, .. } => match &reply.body {
            RV::CodecZenohMsgPut(put) | RV::Default { body: put, .. } => {
                put_view_class(MessageLabel::Reply, StatMessage::Reply, space, put)
            }
            RV::CodecZenohMsgDel(del) => {
                del_view_class(MessageLabel::Reply, StatMessage::Reply, space, del)
            }
        },
        V::CodecZenohErr(err) => stats_class_marked_in(
            MessageLabel::ReplyErr,
            StatMessage::Reply,
            space,
            err.payload_len as usize,
            crate::ext_view::walked(err.extensions.as_option()),
            DATA_SHM_MARKER,
        ),
    };
    RecordClass {
        class,
        priority: crate::declare_ext_qos::read_qos_of(crate::ext_view::walked(
            response.extensions.as_option(),
        ))
        .priority(),
        key: Some((id, suffix)),
    }
}

// ── R311y578 — G4: the batch parse is best-effort for an OBSERVER while
//    staying strict for a PARTICIPANT. The fixtures are OAM records
//    (`N_MID_OAM = 0x1F`), whose codec is ungated in wz-codecs, so the
//    contract is pinned in every build that has `codec-frame` at all
//    rather than only in the lanes that select a body codec. ──
// The record-at-a-time walk against the batch decode it must agree with, and
// the one place it is meant to differ: a failure ends it AFTER the records
// before it were handed over.
// The walk reads an Oam where its frame lies only where control records are read off the wire.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "rx-control"
))]
mod record_walk_tests {
    use super::*;
    use alloc::vec;

    fn oam_record(id: u64) -> Vec<u8> {
        wz_codecs::lent::Oam {
            id,
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// What `for_each_record` hands over, one entry per call: the OAM id, or `('-', 0)` for the
    /// skipped tail a MID with no decoder begins.
    fn walk(
        payload: &[u8],
    ) -> (
        Vec<(char, u64)>,
        Result<(), crate::parse_error::InboundParseError>,
    ) {
        let (seen, result) = walk_read(payload);
        (seen, result.map(|_| ()))
    }

    /// [`walk`], with how much of the payload the walk read.
    fn walk_read(
        payload: &[u8],
    ) -> (
        Vec<(char, u64)>,
        Result<usize, crate::parse_error::InboundParseError>,
    ) {
        let mut seen = Vec::new();
        let result = try_for_each_record(crate::ext_admit::ChainRules::BUILD, payload, |one| {
            seen.push(match one {
                WalkedRecord::Lent(crate::driver_loop::RecordView::Oam(o)) => ('o', o.id),
                WalkedRecord::Skipped => ('-', 0),
                #[allow(unreachable_patterns)]
                _ => panic!("only Oams were encoded"),
            });
            Ok(())
        });
        (seen, result)
    }

    #[test]
    fn the_walk_hands_over_what_the_batch_decode_reads_in_order() {
        let payload = [oam_record(1), oam_record(2), oam_record(3)].concat();
        let batch: Vec<u64> = parse_frame_payload(&payload)
            .expect("the batch decodes")
            .iter()
            .map(|m| match m {
                NetworkMessage::Oam(o) => o.id,
                other => panic!("unexpected record {other:?}"),
            })
            .collect();
        let (seen, result) = walk(&payload);
        assert!(result.is_ok());
        assert_eq!(batch, vec![1, 2, 3]);
        assert_eq!(seen, vec![('o', 1), ('o', 2), ('o', 3)]);
        // An empty payload is a frame of no records: nothing handed over.
        assert_eq!(walk(&[]), (vec![], Ok(())));
    }

    #[test]
    fn a_record_that_does_not_decode_ends_the_walk_after_the_ones_before_it() {
        // The second record is an OAM header with its id cut off.
        let mut payload = oam_record(7);
        payload.push(wire_const::N_MID_OAM);
        assert!(
            parse_frame_payload(&payload).is_err(),
            "the batch decode refuses the whole frame"
        );
        let (seen, result) = walk(&payload);
        assert_eq!(seen, vec![('o', 7)], "the record before it was handed over");
        assert!(
            matches!(result, Err(crate::parse_error::InboundParseError::Codec(_))),
            "then the walk ends with the decode error: {result:?}"
        );
    }

    /// A frame of many records is read one record at a time where it lies, so what a peer sends
    /// fills nothing the walk holds.
    #[test]
    fn a_frame_of_many_records_is_read_one_record_at_a_time() {
        const RECORDS: u64 = 64;
        let payload: Vec<u8> = (0..RECORDS).flat_map(oam_record).collect();
        let (seen, result) = walk(&payload);
        assert!(result.is_ok());
        assert_eq!(seen.len(), RECORDS as usize, "every record was handed over");
        assert_eq!(seen.last(), Some(&('o', RECORDS - 1)), "in wire order");
    }

    /// A Push in a build that writes Pushes and reads none off the wire (`codec-push` without
    /// `rx-push`) is no record the walk hands over: it and what follows it are one skipped record,
    /// as a tag no arm of the build names is, after the records before it were handed over. Turned
    /// red by a walk that reads the Push, passes it and reads on, or ends before it.
    #[cfg(all(feature = "codec-push", not(feature = "rx-push")))]
    #[test]
    fn a_push_is_skipped_with_the_rest_where_the_build_reads_none() {
        let push = crate::push_build::build_push_literal("a/b", b"v")
            .expect("build")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec();
        let payload = [oam_record(4), push, oam_record(5)].concat();
        let (seen, read) = walk_read(&payload);
        assert_eq!(
            seen,
            vec![('o', 4), ('-', 0)],
            "the Push begins the skipped tail"
        );
        assert_eq!(
            read.ok(),
            Some(payload.len()),
            "the tail is read past whole"
        );
    }

    /// A Push record as a peer sends it, on `key`.
    #[cfg(all(feature = "codec-push", feature = "rx-push"))]
    fn push_record(key: &str) -> Vec<u8> {
        crate::push_build::build_push_literal(key, b"v")
            .expect("build")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec()
    }

    /// A consumer that hands each record it is handed to its closure and takes no other.
    #[cfg(any(
        all(feature = "codec-push", feature = "rx-push"),
        all(
            feature = "rx-response",
            feature = "codec-declare",
            feature = "declare-final",
            feature = "codec-response-final"
        )
    ))]
    struct TakesOne<F>(F);

    #[cfg(any(
        all(feature = "codec-push", feature = "rx-push"),
        all(
            feature = "rx-response",
            feature = "codec-declare",
            feature = "declare-final",
            feature = "codec-response-final"
        )
    ))]
    impl<'f, F: FnMut(WalkedRecord<'_, 'f>)> EachRecord<'f> for TakesOne<F> {
        fn take_record(
            &mut self,
            one: WalkedRecord<'_, 'f>,
        ) -> Result<(), crate::parse_error::InboundParseError> {
            (self.0)(one);
            Ok(())
        }

        fn takes(&mut self, _ahead: &[u8], follows: bool, _request: bool) -> bool {
            !follows
        }
    }

    /// A consumer that takes no more ends the walk before the next record: the walk says it
    /// stopped with records unread and how far it read. The control takes another each time and
    /// reads the payload whole. Turned red by a walk that reads on past the record its consumer
    /// took no more after.
    #[cfg(all(feature = "codec-push", feature = "rx-push"))]
    #[test]
    fn the_walk_ends_after_the_record_its_consumer_takes_no_more_after() {
        let first = push_record("a/1");
        let payload = [first.clone(), push_record("a/2")].concat();
        let mut taken = 0usize;
        let result = walk_each_record(
            crate::ext_admit::ChainRules::BUILD,
            &payload,
            &mut TakesOne(|_: WalkedRecord<'_, '_>| taken += 1),
            #[cfg(feature = "transport-stats")]
            &mut |_: &RecordClass<'_>| {},
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            None,
        );
        assert_eq!(result.ok(), Some((first.len(), true)));
        assert_eq!(taken, 1);
        let result = walk_each_record(
            crate::ext_admit::ChainRules::BUILD,
            &payload,
            &mut |_: WalkedRecord<'_, '_>| Ok(()),
            #[cfg(feature = "transport-stats")]
            &mut |_: &RecordClass<'_>| {},
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            None,
        );
        assert_eq!(result.ok(), Some((payload.len(), false)));
    }

    /// The walk lends a Push and an Oam where the payload lies, in wire order.
    #[cfg(all(feature = "codec-push", feature = "rx-push"))]
    #[test]
    fn the_walk_lends_each_push_and_oam_in_order() {
        let payload = [push_record("a/1"), oam_record(2), push_record("a/3")].concat();
        let mut seen: Vec<(char, alloc::string::String)> = Vec::new();
        let result = for_each_record(
            crate::ext_admit::ChainRules::BUILD,
            &payload,
            |one| match one {
                WalkedRecord::Lent(crate::driver_loop::RecordView::Push(push)) => {
                    let (_, suffix, _) = crate::wireexpr_resolve::id_suffix_and_space_viewed(
                        &push.view.keyexpr.body,
                    );
                    seen.push(('p', suffix.expect("a key").into()));
                }
                WalkedRecord::Lent(crate::driver_loop::RecordView::Oam(o)) => {
                    seen.push(('o', alloc::format!("{}", o.id)));
                }
                #[allow(unreachable_patterns)]
                _ => panic!("only Pushes and an OAM were encoded"),
            },
        );
        assert!(result.is_ok());
        assert_eq!(
            seen,
            vec![('p', "a/1".into()), ('o', "2".into()), ('p', "a/3".into())]
        );
    }

    /// A build with the transport counters counts each record the walk lends by its class, read off
    /// the record as the walk decoded it, and the class is the one the owned message of the same
    /// bytes is counted by: the class, the band and the key read the same for the batch walked lent
    /// and the batch decoded whole. The batch holds two Pushes and an Oam, and with their codecs a
    /// Query on a band of its own, a Reply with an attachment and an Err.
    #[cfg(all(
        feature = "transport-stats",
        feature = "codec-push",
        feature = "rx-push",
        feature = "rx-response"
    ))]
    #[test]
    fn a_lent_record_is_counted_as_the_same_record_walked_owned() {
        type Counted = (
            crate::stats::NetworkStatsClass,
            crate::qos::Priority,
            Option<alloc::string::String>,
        );
        // The optional records are elements of their own: a build without their codecs encodes
        // the three it always has, and no binding is mutated to add them.
        let records: [Vec<Vec<u8>>; 3] = [
            vec![push_record("a/1"), oam_record(2), push_record("a/3")],
            #[cfg(feature = "request-query")]
            vec![crate::request_build::RequestQueryBuilder::new(
                12,
                crate::wire_key::WireKey::literal("q/1").expect("a literal key"),
            )
            .request_qos(0x0D)
            .build()
            .expect("build")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec()],
            #[cfg(not(feature = "request-query"))]
            Vec::new(),
            #[cfg(feature = "codec-response")]
            vec![
                crate::response_build::ResponseReplyBuilder::new(
                    9,
                    crate::wire_key::WireKey::literal("r/1").expect("a literal key"),
                    b"reply",
                )
                .attachment(b"att")
                .build()
                .expect("build")
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec(),
                crate::response_build::ResponseErrBuilder::new(
                    9,
                    crate::wire_key::WireKey::literal("r/2").expect("a literal key"),
                    b"oops",
                )
                .build()
                .expect("build")
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec(),
            ],
            #[cfg(not(feature = "codec-response"))]
            Vec::new(),
        ];
        let payload = records.concat().concat();
        let owned: Vec<Counted> = parse_frame_payload(&payload)
            .expect("the batch decodes")
            .iter()
            .map(|message| {
                (
                    stats_class(message, |_id| None),
                    network_message_priority(message),
                    stats_keyexpr(message, |_id| None),
                )
            })
            .collect();
        let mut lent: Vec<Counted> = Vec::new();
        let result = walk_each_record(
            crate::ext_admit::ChainRules::BUILD,
            &payload,
            &mut |_: WalkedRecord<'_, '_>| Ok(()),
            &mut |class: &RecordClass<'_>| {
                lent.push((class.class, class.priority, class.keyexpr()))
            },
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            None,
        );
        assert!(result.is_ok());
        assert_eq!(
            lent.len(),
            records.iter().map(Vec::len).sum::<usize>(),
            "every record was lent and counted"
        );
        assert_eq!(
            lent, owned,
            "a lent batch counts as the same batch decoded whole"
        );
    }

    /// The walk: every kind this
    /// build decodes is lent where the payload lies, and what no consumer reads is
    /// skipped, so the walk builds no owned message at all.
    // The walk lends a Declare and an Interest only with `rx-control` and a ResponseFinal only with
    // `rx-response`; without them it skips the kind, and the walk this compares has nothing to lend.
    #[cfg(all(
        feature = "rx-control",
        feature = "rx-response",
        feature = "codec-declare",
        feature = "declare-final",
        feature = "codec-response-final"
    ))]
    mod control {
        use super::*;
        use crate::interest_build::build_interest_subscribers;
        use crate::parse_error::InboundParseError;
        use wz_codecs::declare::DeclareViewVariant as DeclareVariant;
        use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
        use wz_codecs::ext_unit::ExtUnit;

        fn declare_bytes(declare: &crate::transport_profile::owned::DeclareOwned) -> Vec<u8> {
            declare.try_as_borrowed().expect("a view").encode_to_vec()
        }

        fn interest_bytes(interest: &crate::transport_profile::owned::InterestOwned) -> Vec<u8> {
            interest.try_as_borrowed().expect("a view").encode_to_vec()
        }

        fn response_final_bytes(
            done: &crate::transport_profile::owned::ResponseFinalOwned,
        ) -> Vec<u8> {
            done.try_as_borrowed().expect("a view").encode_to_vec()
        }

        /// A DeclSubscriber of `id` on a literal keyexpr.
        fn subscriber(id: u64) -> Vec<u8> {
            declare_bytes(&fx::stamped(fx::declare(fx::decl_subscriber(
                id,
                0,
                Some("a/b"),
            ))))
        }

        /// A mandatory unit extension no message defines: upstream refuses a
        /// message that carries one.
        fn mandatory_unknown() -> ExtEntryOwned {
            ExtEntryOwned {
                header: 0x1e,
                body: ExtEntryOwnedVariant::CodecZenohExtUnit(ExtUnit::default()),
            }
        }

        /// What the walk handed over, one tag per call: the kind and an id that
        /// names the record.
        fn tag(one: WalkedRecord<'_, '_>) -> (char, u64) {
            match one {
                WalkedRecord::Lent(crate::driver_loop::RecordView::Declare(d)) => match &d.body {
                    DeclareVariant::CodecZenohDeclSubscriber(s) => ('s', s.id),
                    DeclareVariant::CodecZenohDeclFinal(_) => ('f', 0),
                    other => panic!("an unexpected declaration {other:?}"),
                },
                WalkedRecord::Lent(crate::driver_loop::RecordView::Interest(i)) => {
                    ('i', i.interest_id)
                }
                WalkedRecord::Lent(crate::driver_loop::RecordView::ResponseFinal(r)) => {
                    ('r', u64::from(r.request_id))
                }
                WalkedRecord::Skipped => ('-', 0),
                WalkedRecord::Lent(crate::driver_loop::RecordView::Oam(o)) => ('o', o.id),
                #[allow(unreachable_patterns)]
                _ => panic!("a kind this test did not encode"),
            }
        }

        fn walk(payload: &[u8]) -> (Vec<(char, u64)>, Result<(), InboundParseError>) {
            let mut seen = Vec::new();
            let result = for_each_record(crate::ext_admit::ChainRules::BUILD, payload, |one| {
                seen.push(tag(one))
            });
            (seen, result)
        }

        /// One payload of every kind, in an order that interleaves them.
        fn every_kind() -> Vec<u8> {
            [
                subscriber(7),
                interest_bytes(
                    &build_interest_subscribers(9, true, true, 0, Some("a/**")).expect("build"),
                ),
                response_final_bytes(&crate::response_final_build::build_response_final(
                    5,
                    crate::sample::QosLevel::default(),
                )),
                oam_record(2),
                declare_bytes(&fx::stamped(fx::declare(fx::decl_final()))),
            ]
            .concat()
        }

        #[test]
        fn the_control_walk_lends_every_kind_in_wire_order_and_owns_nothing() {
            let payload = every_kind();
            let (lent, result) = walk(&payload);
            assert!(result.is_ok());
            assert_eq!(
                lent,
                vec![('s', 7), ('i', 9), ('r', 5), ('o', 2), ('f', 0)],
                "(kind, id) of each record, the Oam lent to the heap host as the rest are"
            );
        }

        /// The pull reads each record where it lies as it reads its kind, and hands over what the
        /// control walk hands over, in the same order; it stops before a transport message, having
        /// read the bytes up to it, and says no record is left. Turned red by a pull that reads into
        /// the transport message, or one that says a record is left where a transport message is.
        #[test]
        fn the_pull_hands_over_what_the_control_walk_does_and_stops_before_a_transport_message() {
            let records = every_kind();
            // A KeepAlive behind the records: a transport message, the batch's to read.
            let payload = [records.clone(), alloc::vec![wire_const::T_MID_KEEP_ALIVE]].concat();
            let mut seen = Vec::new();
            let mut each = |walked: WalkedRecord<'_, '_>| -> Result<(), InboundParseError> {
                seen.push(tag(walked));
                Ok(())
            };
            let read = pull::hand_records(crate::ext_admit::ChainRules::BUILD, &payload, &mut each);
            assert_eq!(
                read.ok(),
                Some((records.len(), false)),
                "up to the KeepAlive"
            );
            let (walked, result) = walk(&payload);
            assert!(result.is_ok());
            assert_eq!(seen, walked, "the walk hands over what the pull reads");
        }

        /// A consumer that takes no more ends the pull after the record it took: the pull says how
        /// far it read, and that a record is left when one is, and not when a transport message
        /// follows. Turned red by a pull that reads the next record before it asks the consumer, or
        /// says a record is left where none is.
        #[test]
        fn a_consumer_that_takes_no_more_ends_the_pull_after_its_record() {
            let first = subscriber(7);
            let mut taken = Vec::new();
            let mut once = TakesOne(|walked: WalkedRecord<'_, '_>| taken.push(tag(walked)));
            let two = [first.clone(), subscriber(8)].concat();
            assert_eq!(
                pull::hand_records(crate::ext_admit::ChainRules::BUILD, &two, &mut once).ok(),
                Some((first.len(), true)),
                "the second record is left"
            );
            let behind = [first.clone(), alloc::vec![wire_const::T_MID_KEEP_ALIVE]].concat();
            assert_eq!(
                pull::hand_records(crate::ext_admit::ChainRules::BUILD, &behind, &mut once).ok(),
                Some((first.len(), false)),
                "a transport message is no record"
            );
            assert_eq!(taken, vec![('s', 7), ('s', 7)], "one record each time");
        }

        /// A record the session's namespace drops is read and handed to `refuse_record`, not taken,
        /// and the pull reads on to the records after it, which are taken. Turned red by a hand-over
        /// that takes a dropped record, or refuses a kept one.
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        #[test]
        fn a_record_the_namespace_drops_is_refused_and_the_pull_reads_on() {
            #[derive(Default)]
            struct DropsSecond {
                asked: usize,
                taken: Vec<(char, u64)>,
                refused: Vec<(char, u64)>,
            }
            impl<'f> EachRecord<'f> for DropsSecond {
                fn take_record(
                    &mut self,
                    one: WalkedRecord<'_, 'f>,
                ) -> Result<(), InboundParseError> {
                    self.taken.push(tag(one));
                    Ok(())
                }
                fn admit(
                    &mut self,
                    _ask: impl FnOnce(&mut dyn crate::lent_ingress::LentIngress) -> bool,
                ) -> bool {
                    self.asked += 1;
                    self.asked != 2
                }
                fn refuse_record(&mut self, one: WalkedRecord<'_, 'f>) {
                    self.refused.push(tag(one));
                }
            }
            let payload = [subscriber(7), subscriber(8), subscriber(9)].concat();
            let mut each = DropsSecond::default();
            let read = pull::hand_records(crate::ext_admit::ChainRules::BUILD, &payload, &mut each);
            assert_eq!(read.ok(), Some((payload.len(), false)), "read whole");
            assert_eq!(each.asked, 3, "the namespace is asked of each record");
            assert_eq!(each.taken, vec![('s', 7), ('s', 9)], "the kept ones");
            assert_eq!(each.refused, vec![('s', 8)], "the dropped one");
        }

        /// A consumer is asked of each record that follows another and of each Request, the first
        /// too, with nothing of it read: a Request it does not take is left though it does not
        /// decode, and of the first record of any other kind nothing is asked. Turned red by a pull
        /// that asks after the read, or of every record.
        #[test]
        fn a_consumer_is_asked_of_a_request_and_of_what_follows_before_either_is_read() {
            #[derive(Default)]
            struct Asked {
                asked: Vec<(bool, Option<usize>)>,
                refuses: bool,
            }
            impl<'f> EachRecord<'f> for Asked {
                fn take_record(
                    &mut self,
                    _one: WalkedRecord<'_, 'f>,
                ) -> Result<(), InboundParseError> {
                    Ok(())
                }
                fn takes(&mut self, ahead: &[u8], follows: bool, request: bool) -> bool {
                    self.asked.push((follows, request.then_some(ahead.len())));
                    !self.refuses
                }
            }
            let mut asked = Asked::default();
            let two = [subscriber(7), subscriber(8)].concat();
            let read = pull::hand_records(crate::ext_admit::ChainRules::BUILD, &two, &mut asked);
            assert_eq!(read.ok(), Some((two.len(), false)));
            assert_eq!(asked.asked, vec![(true, None)], "of the second alone");
            asked.refuses = true;
            asked.asked.clear();
            let read = pull::hand_records(crate::ext_admit::ChainRules::BUILD, &two, &mut asked);
            assert_eq!(read.ok(), Some((subscriber(7).len(), true)), "the second");
            #[cfg(all(feature = "codec-request", feature = "rx-request"))]
            {
                asked.asked.clear();
                let torn = [wire_const::N_MID_REQUEST, 0x80, 0x80];
                let read =
                    pull::hand_records(crate::ext_admit::ChainRules::BUILD, &torn, &mut asked);
                assert_eq!(read.ok(), Some((0, true)), "left, unread");
                assert_eq!(
                    asked.asked,
                    vec![(false, Some(torn.len()))],
                    "with every byte left of the walk"
                );
            }
        }

        /// An answer a consumer leaves ends the walk before it, unread, and a walk that begins there
        /// hands it, once in both: of what the walk reads, the consumer is asked of the answer and of
        /// each Declare, with every byte left of the walk. A first record is asked of as one that
        /// follows. Turned red by a pull that reads the answer before it asks, by one that stops past
        /// it, and by one that asks of no Declare made for no Interest (`may_be_left`).
        #[cfg(wz_asked_replies)]
        #[test]
        fn an_answer_a_consumer_leaves_is_read_once_by_the_walk_that_takes_it() {
            #[derive(Default)]
            struct Leaves {
                leaves: bool,
                ahead: Vec<usize>,
                declared: usize,
                taken: usize,
            }
            impl<'f> EachRecord<'f> for Leaves {
                fn take_record(
                    &mut self,
                    _one: WalkedRecord<'_, 'f>,
                ) -> Result<(), InboundParseError> {
                    self.taken += 1;
                    Ok(())
                }
                fn leaves_answer(&mut self, ahead: &[u8]) -> bool {
                    if declares(ahead) {
                        self.declared += 1;
                        return false;
                    }
                    assert_eq!(answered_by(ahead), Some((Answered::Request(300), false)));
                    self.ahead.push(ahead.len());
                    self.leaves
                }
            }
            let reply = crate::response_build::ResponseReplyBuilder::new(
                300,
                crate::wire_key::WireKey::literal("q/1").expect("a literal key"),
                b"v",
            )
            .build()
            .expect("build")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec();
            let frame = [subscriber(7), reply.clone(), subscriber(8)].concat();
            let before = subscriber(7).len();
            let left = frame.len() - before;
            let mut each = Leaves {
                leaves: true,
                ..Leaves::default()
            };
            let rules = crate::ext_admit::ChainRules::BUILD;
            let read = pull::hand_records(rules, &frame, &mut each);
            assert_eq!(read.ok(), Some((before, true)), "left where it lies");
            let read = pull::hand_records(rules, &frame[before..], &mut each);
            assert_eq!(read.ok(), Some((0, true)), "and left again");
            assert_eq!(each.taken, 1, "the record before it alone was read");
            each.leaves = false;
            let read = pull::hand_records(rules, &frame[before..], &mut each);
            assert_eq!(read.ok(), Some((left, false)));
            assert_eq!(each.taken, 3, "each record once");
            assert_eq!(each.ahead, [left; 3], "asked of the answer each time");
            assert_eq!(each.declared, 2, "and of each Declare once");
        }

        /// The end of a request's replies at the front of a walk is asked of before it is read, in a
        /// build whose close may ask its peer, and a consumer that leaves it finds it where it lies:
        /// behind another record it is asked of as any that follows is. Turned red by a walk that reads
        /// it unasked, whose closed session would take the answer its close waits for.
        #[cfg(wz_asked_replies)]
        #[test]
        fn an_end_of_replies_at_the_front_is_asked_of_before_it_is_read() {
            #[derive(Default)]
            struct Leaves {
                asked: usize,
                taken: usize,
            }
            impl<'f> EachRecord<'f> for Leaves {
                fn take_record(
                    &mut self,
                    _one: WalkedRecord<'_, 'f>,
                ) -> Result<(), InboundParseError> {
                    self.taken += 1;
                    Ok(())
                }
                fn leaves_answer(&mut self, ahead: &[u8]) -> bool {
                    let ends = !declares(ahead);
                    self.asked += usize::from(ends);
                    ends
                }
            }
            let end = [wire_const::N_MID_RESPONSE_FINAL, 5];
            let asks = crate::close_confirm::CloseQuestion::MAY_ASK;
            let rules = crate::ext_admit::ChainRules::BUILD;
            let mut each = Leaves::default();
            let read = pull::hand_records(rules, &end, &mut each);
            let left = if asks { (0, true) } else { (end.len(), false) };
            assert_eq!(read.ok(), Some(left), "at the front");
            assert_eq!((each.asked, each.taken), (asks.into(), (!asks).into()));
            let behind = [&subscriber(7)[..], &end].concat();
            let mut each = Leaves::default();
            let read = pull::hand_records(rules, &behind, &mut each);
            assert_eq!(read.ok(), Some((behind.len(), false)), "behind another");
            assert_eq!((each.asked, each.taken), (0, 2));
        }

        /// What a message answers is read off its first bytes: the request a Response names, with
        /// whether its key names a declared one, and the Interest a Declare is made for. A message that
        /// answers nothing one by one, one cut before its id, and a Response whose id is wider than a
        /// request's, answer none. Turned red by a token pushed to a subscriber read as an answer, by a
        /// panic at a cut head, or by an id cut to a request's width.
        #[cfg(all(feature = "codec-push", feature = "codec-response"))]
        #[test]
        fn a_message_says_what_it_answers_in_its_first_bytes() {
            use wire_const::{FLAG_N_DECLARE_I, N_MID_DECLARE, N_MID_PUSH, N_MID_RESPONSE};
            // Request 300 in two bytes, then the key's scope.
            let named = |scope: u8| [N_MID_RESPONSE, 0xac, 0x02, scope];
            assert_eq!(
                answered_by(&named(0)),
                Some((Answered::Request(300), false))
            );
            assert_eq!(answered_by(&named(4)), Some((Answered::Request(300), true)));
            assert_eq!(
                answered_by(&[N_MID_DECLARE | FLAG_N_DECLARE_I, 9]),
                Some((Answered::Interest(9), true))
            );
            for none in [
                &[N_MID_DECLARE, 9][..],
                &[N_MID_PUSH, 9],
                &[N_MID_RESPONSE, 0xac],
                // One past `u32::MAX`, whose low 32 bits are 0.
                &[N_MID_RESPONSE, 0x80, 0x80, 0x80, 0x80, 0x10, 0],
                &[N_MID_DECLARE | FLAG_N_DECLARE_I],
                &[],
            ] {
                assert_eq!(answered_by(none), None, "{none:?}");
            }
        }

        /// A message read by nobody is a reply of what it answers, a token declared for an Interest
        /// among them, whether its body came or its first bytes alone, and the end of an Interest's
        /// answers is none. Turned red by such an end taken for a token lost.
        #[cfg(all(wz_group_frames, feature = "codec-push", feature = "codec-response"))]
        #[test]
        fn the_end_of_an_interests_answers_is_a_reply_to_none() {
            use wire_const::{D_MID_FINAL, FLAG_N_DECLARE_I, N_MID_DECLARE, N_MID_RESPONSE};
            const DECLARES: u8 = N_MID_DECLARE | FLAG_N_DECLARE_I;
            let of = Some;
            for (wire, answers) in [
                (&[N_MID_RESPONSE, 7, 0][..], of(Answered::Request(7))),
                (&[DECLARES, 9, 0x06, 1, 0], of(Answered::Interest(9))),
                (&[DECLARES, 9], of(Answered::Interest(9))),
                (&[DECLARES, 9, D_MID_FINAL], None),
                (&[N_MID_DECLARE, 0x06, 1, 0], None),
            ] {
                assert_eq!(reply_to(wire), answers, "{wire:?}");
            }
        }

        /// A consumer is asked once the read of a Request has returned, and of a reply's and its
        /// end's where the build hands them past their read, of no other record, and told whether it
        /// was read: one that leaves it ends the pull behind it, a record left or not, and a Request
        /// that does not decode ends the pull with its error whatever the consumer answers. Turned
        /// red by a pull that reads on behind a Request left, by one that asks of a record of
        /// another kind, and by one that passes over a reply or its end (`is_reply`).
        #[cfg(all(feature = "request-query", feature = "rx-request"))]
        #[test]
        fn a_consumer_that_leaves_a_request_ends_the_pull_behind_it() {
            struct Leaves {
                leaves: bool,
                /// Whether each record asked of was read, and whether it was a Request.
                read: Vec<(bool, bool)>,
            }
            impl<'f> EachRecord<'f> for Leaves {
                fn take_record(
                    &mut self,
                    _one: WalkedRecord<'_, 'f>,
                ) -> Result<(), InboundParseError> {
                    Ok(())
                }
                fn asked_read(&mut self, read: bool, request: bool) -> bool {
                    self.read.push((read, request));
                    self.leaves
                }
            }
            let query = crate::request_build::laid_out::literal(3, "q/1");
            let behind = [subscriber(7), query.clone(), subscriber(8)].concat();
            let left = subscriber(7).len() + query.len();
            for (payload, leaves, answer) in [
                (&behind, true, (left, true)),
                (&query, true, (query.len(), true)),
                (&behind, false, (behind.len(), false)),
            ] {
                let mut each = Leaves {
                    leaves,
                    read: Vec::new(),
                };
                let read =
                    pull::hand_records(crate::ext_admit::ChainRules::BUILD, payload, &mut each);
                assert_eq!(read.ok(), Some(answer), "leaves {leaves}");
                assert_eq!(each.read, vec![(true, true)], "of the Request alone");
            }
            #[cfg(wz_asked_replies)]
            {
                let end = response_final_bytes(&crate::response_final_build::build_response_final(
                    3,
                    crate::sample::QosLevel::DEFAULT,
                ));
                let reply = crate::response_build::ResponseReplyBuilder::new(
                    3,
                    crate::wire_key::WireKey::literal("q/1").expect("a literal key"),
                    b"v",
                )
                .build()
                .expect("build")
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec();
                for (one, leaves) in [(&reply, true), (&reply, false), (&end, true), (&end, false)]
                {
                    let payload = [one.clone(), subscriber(8)].concat();
                    let ends = if leaves { one.len() } else { payload.len() };
                    let answer = (ends, leaves);
                    let mut each = Leaves {
                        leaves,
                        read: Vec::new(),
                    };
                    let read = pull::hand_records(
                        crate::ext_admit::ChainRules::BUILD,
                        &payload,
                        &mut each,
                    );
                    assert_eq!(read.ok(), Some(answer), "leaves {leaves}");
                    assert_eq!(each.read, vec![(true, false)], "of what answers alone");
                }
            }
            let mut each = Leaves {
                leaves: true,
                read: Vec::new(),
            };
            let torn = [wire_const::N_MID_REQUEST];
            let read = pull::hand_records(crate::ext_admit::ChainRules::BUILD, &torn, &mut each);
            assert!(
                matches!(read, Err(InboundParseError::Codec(_))),
                "the decode error: {read:?}"
            );
            assert_eq!(each.read, vec![(false, true)]);
        }

        /// A Request in a build that reads none (it writes Requests and neither answers them nor
        /// hands the publication one carries: `codec-request` without `rx-request`) is refused by
        /// name, the walk ending at it after the records before it. Turned red by a pull that reads
        /// the Request, or one that skips it unread.
        #[cfg(all(feature = "request-query", not(feature = "rx-request")))]
        #[test]
        fn a_request_is_refused_by_name_where_the_build_reads_none() {
            let request = crate::request_build::RequestQueryBuilder::new(
                3,
                crate::wire_key::WireKey::literal("q/1").expect("a literal key"),
            )
            .build()
            .expect("build");
            let rq = request.try_as_borrowed().expect("a view").encode_to_vec();
            let payload = [subscriber(7), rq, subscriber(8)].concat();
            let mut seen = Vec::new();
            let mut each = |walked: WalkedRecord<'_, '_>| -> Result<(), InboundParseError> {
                seen.push(tag(walked));
                Ok(())
            };
            let read = pull::hand_records(crate::ext_admit::ChainRules::BUILD, &payload, &mut each);
            assert!(
                matches!(
                    read,
                    Err(InboundParseError::Codec(
                        sce_forge_runtime::codec::CodecError::VariantArmNotBuilt
                    ))
                ),
                "{read:?}"
            );
            assert_eq!(seen, vec![('s', 7)], "the record before it, and none after");
        }

        /// An Interest its consumer passes is read and judged as one it is handed, and taken by
        /// nobody: the pull reads on to the record behind it, and one with a mandatory extension it
        /// does not know, or cut short, ends the pull with the error a handed one ends it with. The
        /// CONTROL is a consumer that passes none. Turned red by an Interest handed all the same, by
        /// one passed unread, or by one passed unjudged.
        #[test]
        fn an_interest_passed_is_read_and_judged_and_taken_by_nobody() {
            struct Passes {
                passes: bool,
                taken: Vec<(char, u64)>,
            }
            impl<'f> EachRecord<'f> for Passes {
                fn take_record(
                    &mut self,
                    one: WalkedRecord<'_, 'f>,
                ) -> Result<(), InboundParseError> {
                    self.taken.push(tag(one));
                    Ok(())
                }
                fn passes_interest(&mut self) -> bool {
                    self.passes
                }
            }
            let asks = build_interest_subscribers(3, true, true, 0, Some("k/**")).expect("build");
            let plain = interest_bytes(&asks);
            let refused = {
                let mut asks = asks;
                asks.extensions = Some(crate::held_list::one_entry(mandatory_unknown())).into();
                asks.header |= wire_const::FLAG_N_Z;
                interest_bytes(&asks)
            };
            let cut = plain[..plain.len() - 1].to_vec();
            let handed_whole = vec![('s', 7), ('i', 3), ('s', 8)];
            for (passes, taken) in [(false, handed_whole), (true, vec![('s', 7), ('s', 8)])] {
                let pull_of = |payload: &[u8]| {
                    let mut each = Passes {
                        passes,
                        taken: Vec::new(),
                    };
                    let rules = crate::ext_admit::ChainRules::BUILD;
                    let read = pull::hand_records(rules, payload, &mut each);
                    (read, each.taken)
                };
                let whole = [subscriber(7), plain.clone(), subscriber(8)].concat();
                let (read, seen) = pull_of(&whole);
                assert_eq!(read.ok(), Some((whole.len(), false)), "passes: {passes}");
                assert_eq!(seen, taken, "passes: {passes}");
                for (broken, name) in [(&refused, "unknown"), (&cut, "cut")] {
                    let (read, seen) = pull_of(&[subscriber(7), broken.clone()].concat());
                    let error = read.expect_err(name);
                    assert_eq!(
                        matches!(error, InboundParseError::Codec(_)),
                        name == "cut",
                        "passes: {passes}: {error:?}"
                    );
                    assert_eq!(seen, vec![('s', 7)], "{name}, passes: {passes}");
                }
            }
        }

        /// A record that does not decode ends the pull with its error, after the records before it
        /// were handed over. Turned red by a pull that reads on after it.
        #[test]
        fn a_record_that_does_not_decode_ends_the_pull_with_its_error() {
            let mut broken = subscriber(7);
            broken.push(wire_const::N_MID_DECLARE);
            let mut seen = Vec::new();
            let mut each = |walked: WalkedRecord<'_, '_>| -> Result<(), InboundParseError> {
                seen.push(tag(walked));
                Ok(())
            };
            let read = pull::hand_records(crate::ext_admit::ChainRules::BUILD, &broken, &mut each);
            assert!(
                matches!(read, Err(InboundParseError::Codec(_))),
                "the decode error: {read:?}"
            );
            assert_eq!(seen, vec![('s', 7)], "the record before it was handed over");
        }

        #[test]
        fn an_id_of_neither_space_ends_the_walk_with_an_error() {
            // Nothing says where a record of id 0x15 ends, so nothing behind it is read.
            let payload = [subscriber(7), alloc::vec![0x15, 0x01, 0x02], subscriber(8)].concat();
            let (lent, result) = walk(&payload);
            assert_eq!(result, Err(InboundParseError::UnassignedId { id: 0x15 }));
            assert_eq!(lent, vec![('s', 7)], "the record before it was handed over");
        }

        #[test]
        fn a_record_that_does_not_decode_ends_the_control_walk_after_the_ones_before_it() {
            let mut payload = subscriber(7);
            payload.push(wire_const::N_MID_DECLARE);
            let (lent, result) = walk(&payload);
            assert_eq!(lent, vec![('s', 7)], "the record before it was handed over");
            assert!(
                matches!(result, Err(InboundParseError::Codec(_))),
                "then the walk ends with the decode error: {result:?}"
            );
        }

        /// A mandatory extension nobody defines refuses the message on every kind, after the
        /// records before it.
        #[test]
        fn a_mandatory_extension_nobody_defines_refuses_each_control_kind() {
            let before = subscriber(1);
            let declare = {
                let mut d = fx::stamped(fx::declare(fx::decl_final()));
                d.extensions = Some(crate::held_list::one_entry(mandatory_unknown())).into();
                declare_bytes(&d)
            };
            let interest = {
                let mut i = build_interest_subscribers(3, true, true, 0, Some("k")).expect("build");
                i.extensions = Some(crate::held_list::one_entry(mandatory_unknown())).into();
                i.header |= wire_const::FLAG_N_Z;
                interest_bytes(&i)
            };
            let response_final = {
                let mut done = crate::response_final_build::build_response_final(
                    4,
                    crate::sample::QosLevel::default(),
                );
                done.extensions = Some(crate::held_list::one_entry(mandatory_unknown())).into();
                done.header |= wire_const::FLAG_N_Z;
                response_final_bytes(&done)
            };
            let oam = {
                use wz_codecs::lent::{ExtEntry, ExtEntryVariant};
                let mut chain = sce_forge_runtime::codec::BoundedList::new();
                let _ = chain.push(ExtEntry {
                    header: 0x1e,
                    body: ExtEntryVariant::CodecZenohExtUnit(ExtUnit::default()),
                });
                wz_codecs::lent::Oam {
                    header: wire_const::N_MID_OAM | wire_const::FLAG_N_Z,
                    id: 6,
                    extensions: Some(wz_codecs::Bounded::new(chain).expect("one entry of eight"))
                        .into(),
                    ..Default::default()
                }
                .encode_to_vec()
            };
            for (name, bad) in [
                ("declare", declare),
                ("interest", interest),
                ("response final", response_final),
                ("oam", oam),
            ] {
                let payload = [before.clone(), bad].concat();
                let (lent, lent_result) = walk(&payload);
                assert_eq!(
                    lent,
                    vec![('s', 1)],
                    "{name}: the record before it was handed over"
                );
                assert!(
                    matches!(
                        lent_result,
                        Err(InboundParseError::UnknownMandatoryExt { .. })
                    ),
                    "{name}: the walk refuses: {lent_result:?}"
                );
            }
        }

        /// An Interest whose chain carries the node id, the one mandatory extension an Interest
        /// declares, is handed over: its chain is judged against the Interest's own space. Turned red if `read_interest` judges against another
        /// carrier (`ChainAdmission::new(C::Network(N::Interest))`): an Oam or a declaration
        /// declares no node id, so the lent walk would refuse it.
        #[test]
        fn an_interests_node_id_is_judged_against_the_interests_space() {
            let interest = {
                let mut i = build_interest_subscribers(3, true, true, 0, Some("k")).expect("build");
                i.extensions = Some(crate::held_list::one_entry(ExtEntryOwned {
                    header: 0x33,
                    body: ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                        value: 5,
                    }),
                }))
                .into();
                i.header |= wire_const::FLAG_N_Z;
                interest_bytes(&i)
            };
            let payload = [subscriber(1), interest].concat();
            let (lent, lent_result) = walk(&payload);
            assert_eq!(
                (lent, lent_result),
                (vec![('s', 1), ('i', 3)], Ok(())),
                "the Interest is handed over"
            );
        }
    }

    /// A Push whose own chain carries an unknown MANDATORY extension ends the
    /// walk at that record with its refusal, after the records before it.
    #[cfg(all(feature = "codec-push", feature = "rx-push"))]
    #[test]
    fn a_push_a_participant_must_refuse_ends_the_walk_at_its_record() {
        let plain = push_record("a/1");
        let built = crate::push_build::build_push_literal("a/2", b"v").expect("build");
        let mut refused = built.try_as_borrowed().expect("a view");
        // Id 0xF, mandatory (0x10), unit encoding: defined by no network message.
        // The entry takes the profile of the borrowed Push it goes into.
        refused.extensions =
            Some(crate::held_list::one_entry(
                wz_codecs::ext_entry::ExtEntryIn {
                    header: 0x10 | 0x0F,
                    body: wz_codecs::ext_entry::ExtEntryVariantIn::CodecZenohExtUnit(
                        Default::default(),
                    ),
                },
            ))
            .into();
        refused.header |= 0x80;
        let refused = refused.encode_to_vec();
        let payload = [plain, refused, push_record("a/3")].concat();
        let mut handed = 0;
        let result = for_each_record(crate::ext_admit::ChainRules::BUILD, &payload, |_| {
            handed += 1
        });
        assert_eq!(handed, 1, "the record before it was handed over");
        assert!(
            matches!(
                result,
                Err(crate::parse_error::InboundParseError::UnknownMandatoryExt { .. })
            ),
            "{result:?}"
        );
    }

    /// The walk lends a Request, an Oam and a Response where the payload lies, in wire order; a
    /// Request or a Response a participant must refuse ends the walk at its record, after the
    /// records before it.
    #[cfg(all(
        all(feature = "request-query", feature = "rx-request"),
        feature = "codec-response",
        feature = "rx-response"
    ))]
    #[test]
    fn the_walk_lends_requests_and_responses_and_refuses_them_alike() {
        let request = crate::request_build::RequestQueryBuilder::new(
            3,
            crate::wire_key::WireKey::literal("q/1").expect("a literal key"),
        )
        .build()
        .expect("build");
        let response = crate::response_build::ResponseReplyBuilder::new(
            3,
            crate::wire_key::WireKey::literal("q/1").expect("a literal key"),
            b"v",
        )
        .build()
        .expect("build");
        let rq = request.try_as_borrowed().expect("a view").encode_to_vec();
        let rs = response.try_as_borrowed().expect("a view").encode_to_vec();
        let payload = [rq.clone(), oam_record(2), rs.clone()].concat();
        let mut seen: Vec<char> = Vec::new();
        let result = for_each_record(
            crate::ext_admit::ChainRules::BUILD,
            &payload,
            |one| match one {
                WalkedRecord::Lent(crate::driver_loop::RecordView::Request(request)) => {
                    assert_eq!(request.view.rid, 3);
                    seen.push('q');
                }
                WalkedRecord::Lent(crate::driver_loop::RecordView::Response(response)) => {
                    assert_eq!(response.view.request_id, 3);
                    seen.push('r');
                }
                WalkedRecord::Lent(crate::driver_loop::RecordView::Oam(_)) => seen.push('o'),
                #[allow(unreachable_patterns)]
                _ => panic!("no Push was encoded"),
            },
        );
        assert!(result.is_ok());
        assert_eq!(seen, vec!['q', 'o', 'r']);

        // Id 0xF, mandatory (0x10), unit encoding: defined by no network message.
        // The entry takes the profile of the borrowed message it goes into.
        let unknown = || wz_codecs::ext_entry::ExtEntryIn {
            header: 0x10 | 0x0F,
            body: wz_codecs::ext_entry::ExtEntryVariantIn::CodecZenohExtUnit(Default::default()),
        };
        let mut bad_request = request.try_as_borrowed().expect("a view");
        bad_request.extensions = Some(crate::held_list::one_entry(unknown())).into();
        bad_request.header |= 0x80;
        let mut bad_response = response.try_as_borrowed().expect("a view");
        bad_response.extensions = Some(crate::held_list::one_entry(unknown())).into();
        bad_response.header |= 0x80;
        for bad in [bad_request.encode_to_vec(), bad_response.encode_to_vec()] {
            let payload = [rq.clone(), bad, rs.clone()].concat();
            let mut handed = 0;
            let result = for_each_record(crate::ext_admit::ChainRules::BUILD, &payload, |_| {
                handed += 1
            });
            assert_eq!(handed, 1, "the record before it was handed over");
            assert!(
                matches!(
                    result,
                    Err(crate::parse_error::InboundParseError::UnknownMandatoryExt { .. })
                ),
                "{result:?}"
            );
        }
    }

    /// A record of a network id this build has no decoder for, whose length is unknowable, is one
    /// skipped record with the rest of the payload, as the batch decode absorbs them. Turned red by a
    /// walk or a decode that fails a batch upstream decodes.
    #[cfg(not(feature = "codec-response"))]
    #[test]
    fn a_kind_this_build_has_no_decoder_for_is_skipped_with_the_rest() {
        const RESPONSE: u8 = 0x1B;
        let payload = [oam_record(4), vec![RESPONSE, 0xAB], oam_record(5)].concat();
        let (seen, result) = walk(&payload);
        assert!(result.is_ok());
        assert_eq!(seen, vec![('o', 4), ('-', 0)]);
        let batch = parse_frame_payload(&payload).expect("the batch decodes");
        assert!(
            matches!(&batch[1], NetworkMessage::Unknown { mid: RESPONSE, body } if body.len() == payload.len() - oam_record(4).len()),
            "the batch decode absorbs the same tail: {batch:?}"
        );
    }

    /// Each id of neither space ends the walk with an error behind the records before it, and fails the
    /// batch decode, in every build. Turned red by either that passes one over with the rest.
    #[test]
    fn an_id_of_neither_space_ends_the_walk_and_fails_the_batch() {
        for id in 0x08..=0x18 {
            let payload = [oam_record(4), vec![id, 0xAB], oam_record(5)].concat();
            let (seen, result) = walk(&payload);
            assert_eq!(
                result,
                Err(crate::parse_error::InboundParseError::UnassignedId { id }),
                "id {id:#04x}"
            );
            assert_eq!(seen, vec![('o', 4)], "id {id:#04x}");
            assert_eq!(
                parse_frame_payload(&payload).err(),
                Some(CodecError::UndeclaredEnumValue),
                "id {id:#04x}"
            );
        }
    }

    /// A transport message is not a record of the frame: the walk ends before it, hands over
    /// nothing for it, and says how far it read, so the caller goes on from there. This is the
    /// batch of a sender that puts a message of the other reliability behind a second Frame
    /// header.
    #[test]
    fn a_transport_mid_ends_the_walk_before_it_and_the_walk_says_where() {
        let first = oam_record(4);
        for transport in [0x00_u8, 0x01, 0x04, 0x05, 0x06, 0x07] {
            let payload = [first.clone(), vec![transport, 0x00], oam_record(5)].concat();
            let (seen, read) = walk_read(&payload);
            assert_eq!(seen, vec![('o', 4)], "transport id {transport}");
            assert_eq!(read, Ok(first.len()), "up to the header and no further");
        }
        // A payload that opens with one has no record of its own.
        let (seen, read) = walk_read(&[0x05, 0x00]);
        assert_eq!(seen, vec![]);
        assert_eq!(read, Ok(0));
        // Without one, the walk reads to the end.
        let payload = [first.clone(), oam_record(5)].concat();
        let (seen, read) = walk_read(&payload);
        assert_eq!(seen, vec![('o', 4), ('o', 5)]);
        assert_eq!(read, Ok(payload.len()));
    }
}

#[cfg(all(test, feature = "storage-profile", feature = "codec-response"))]
mod lent_body_tests {
    use super::LentBody;
    use crate::reply_stage::TimestampParts;

    /// A body answers the timestamp and the encoding it was made of, though it holds the one by
    /// halves and no word for the other's absence: an encoding of the id 0 with a schema, whose id
    /// word is the one that stands for none, is told apart by its schema. Turned red by halves read
    /// back in the other order, and by an absence told by the id word alone.
    #[test]
    fn a_body_answers_the_timestamp_and_the_encoding_it_was_made_of() {
        let stamp = TimestampParts {
            time: 0x0123_4567_89ab_cdef,
            zid: &[7, 8],
        };
        let schema: &[u8] = b"s";
        for encoding in [
            None,
            Some((0, None)),
            Some((2 << 1, None)),
            Some((1, Some(schema))),
            Some((1, Some(&[][..]))),
            Some((u32::MAX, Some(schema))),
        ] {
            let stamped = LentBody::new(Some(b"v"), Some(stamp), encoding);
            assert_eq!(stamped.timestamp(), Some(stamp));
            assert_eq!(stamped.encoding(), encoding);
            let bare = LentBody::plain(b"v", encoding);
            assert_eq!(bare.timestamp(), None);
            assert_eq!(bare.encoding(), encoding);
        }
    }
}

#[cfg(all(test, feature = "alloc", feature = "codec-frame"))]
mod best_effort_batch_tests {
    use super::*;
    use alloc::vec;

    /// One encoded OAM record. `Oam::default()`'s header carries its own
    /// wire MID (`0x1F`), so the fixture is a real record through the real
    /// encoder rather than a hand-typed byte string.
    fn oam_record(id: u64) -> Vec<u8> {
        wz_codecs::lent::Oam {
            id,
            ..Default::default()
        }
        .encode_to_vec()
    }

    fn oam_ids(messages: &[NetworkMessage]) -> Vec<u64> {
        messages
            .iter()
            .filter_map(|m| match m {
                NetworkMessage::Oam(o) => Some(o.id),
                _ => None,
            })
            .collect()
    }

    /// A clean batch: both parsers agree, and the best-effort one reports
    /// no halt. Without this the halt assertions below could be satisfied
    /// by a parser that always halts.
    #[test]
    fn a_clean_batch_parses_identically_under_both_contracts() {
        let mut wire = oam_record(7);
        wire.extend_from_slice(&oam_record(8));

        let strict = parse_frame_payload(&wire).expect("clean batch");
        let best = parse_frame_payload_best_effort(&wire);

        assert_eq!(oam_ids(&strict), vec![7, 8]);
        assert_eq!(oam_ids(&best.messages), vec![7, 8]);
        assert!(best.is_complete(), "no halt on a clean batch");
        assert_eq!(best.halt, None);
        assert_eq!(best.unparsed_bytes, 0);
    }

    /// An empty payload is a valid EMPTY batch under both contracts — not
    /// a halt. A dissector that reported "unparsed" here would flag every
    /// keepalive-shaped frame.
    #[test]
    fn an_empty_payload_is_a_complete_empty_batch() {
        let best = parse_frame_payload_best_effort(&[]);
        assert!(best.messages.is_empty());
        assert!(best.is_complete());
        assert_eq!(best.unparsed_bytes, 0);
    }

    /// THE CASE G4 EXISTS FOR. A truncated trailing record makes the
    /// strict parse discard the whole batch — correct for a participant,
    /// for which a half-record means the two ends lost sync. An observer
    /// reading a capture whose tail was cut still has the earlier records,
    /// and they are exactly as real as they were.
    ///
    /// The two arms run over the SAME bytes, so the difference is the
    /// contract and nothing else.
    #[test]
    fn a_truncated_tail_loses_the_whole_batch_strictly_and_keeps_the_prefix_best_effort() {
        let first = oam_record(7);
        let second = oam_record(8);
        let mut wire = first.clone();
        // Keep only the second record's header byte: enough to dispatch on
        // the MID, not enough to decode the body.
        wire.push(second[0]);

        // Participant: everything is lost.
        assert!(
            parse_frame_payload(&wire).is_err(),
            "the strict contract fails the whole batch on a truncated record"
        );

        // Observer: the readable prefix survives, with a typed marker for
        // where the payload stopped being readable.
        let best = parse_frame_payload_best_effort(&wire);
        assert_eq!(
            oam_ids(&best.messages),
            vec![7],
            "the record that DID decode is kept"
        );
        assert!(!best.is_complete());
        match best.halt {
            Some(BatchHalt::CodecError { offset, error }) => {
                assert_eq!(
                    offset,
                    first.len(),
                    "the halt points at the failing record's own header, not at the \
                     cursor's high-water mark"
                );
                assert_eq!(
                    error,
                    CodecError::NeedMoreBytes,
                    "a truncated capture is NeedMoreBytes, which is why the error \
                     value is carried rather than flattened to a bool"
                );
            }
            other => panic!("expected a CodecError halt, got {other:?}"),
        }
        assert_eq!(best.unparsed_bytes, 1, "the lone header byte is unparsed");
    }

    /// An id of neither space mid-batch: the strict parse fails, as both
    /// originals' reads do, and the best-effort one absorbs the tail as
    /// `Unknown` and stops (its length is unknowable, so there is nothing
    /// to resynchronise on), and says WHERE.
    ///
    /// `0x18` is outside the seven-wide network MID set on purpose — the
    /// authored catalog covers all seven, so a meaningful Unknown fixture
    /// has to be synthetic. It is outside the transport MIDs (`0x00..=0x07`)
    /// too: one of those ends a `Frame`'s records instead.
    #[test]
    fn an_id_of_neither_space_fails_the_strict_parse_and_halts_the_other() {
        let first = oam_record(7);
        let mut wire = first.clone();
        wire.extend_from_slice(&[0x18, 0xAB, 0xCD]);

        assert_eq!(
            parse_frame_payload(&wire).err(),
            Some(CodecError::UndeclaredEnumValue)
        );

        let best = parse_frame_payload_best_effort(&wire);
        assert_eq!(oam_ids(&best.messages), vec![7]);
        match best.messages.last() {
            Some(NetworkMessage::Unknown { mid, body }) => {
                assert_eq!(*mid, 0x18);
                assert_eq!(
                    body.as_slice(),
                    &[0x18, 0xAB, 0xCD],
                    "the absorbed body starts AT the unknown header, not after it"
                );
            }
            other => panic!("expected a trailing Unknown, got {other:?}"),
        }
        assert_eq!(
            best.halt,
            Some(BatchHalt::UnknownMid {
                mid: 0x18,
                offset: first.len()
            })
        );
        assert_eq!(best.unparsed_bytes, 3);
        assert_eq!(best.next_message_at, None);
    }

    /// A batch whose sender put a message of the other reliability behind a
    /// second `Frame` header: the first `Frame`'s payload, read as the tail of
    /// the unit, holds its own records and then that header. The best-effort
    /// walk ends the records before it and says where it begins; nothing is
    /// absorbed, nothing is unparsed, and the batch is complete.
    #[test]
    fn a_second_frame_header_ends_the_records_of_the_first() {
        let first = [oam_record(7), oam_record(8)].concat();
        // A best-effort `Frame` header (`R` clear, no extensions) with sn 3, and one record.
        let second = [
            vec![wz_codecs::wire_const::T_MID_FRAME, 0x03],
            oam_record(9),
        ]
        .concat();
        let wire = [first.clone(), second].concat();

        let best = parse_frame_payload_best_effort(&wire);
        assert_eq!(oam_ids(&best.messages), vec![7, 8]);
        assert_eq!(best.next_message_at, Some(first.len()));
        assert!(best.is_complete(), "a transport message is no halt");
        assert_eq!(best.unparsed_bytes, 0);
        assert!(
            !best
                .messages
                .iter()
                .any(|m| matches!(m, NetworkMessage::Unknown { .. })),
            "the next transport message is not absorbed as an unknown record"
        );
        let (seven, eight) = (oam_record(7).len(), oam_record(8).len());
        assert_eq!(best.spans, vec![(0, seven), (seven, eight)]);
    }

    /// WHAT FAILS A FRAME'S BATCH, as upstream's batch reader reads it: a
    /// record that does not decode, and an id of neither space. A network id
    /// this build has no decoder for does not (upstream decodes it), nor does
    /// a second `Frame` header, which ends the records and is read as the next
    /// message.
    #[test]
    fn only_a_failed_record_or_an_id_of_neither_space_fails_a_frames_batch() {
        for mid in 0u8..32 {
            let absorbed = BatchParse {
                messages: vec![],
                spans: vec![],
                halt: Some(BatchHalt::UnknownMid { mid, offset: 0 }),
                unparsed_bytes: 1,
                next_message_at: None,
            };
            let of_neither_space = (0x08..=0x18).contains(&mid);
            assert_eq!(
                absorbed.fails_the_frames_batch(),
                of_neither_space,
                "mid {mid:#04x}"
            );
        }
        let first = oam_record(7);
        assert!(!parse_frame_payload_best_effort(&first).fails_the_frames_batch());
        let truncated = [first.clone(), vec![oam_record(8)[0]]].concat();
        assert!(parse_frame_payload_best_effort(&truncated).fails_the_frames_batch());
        let unknown = [first.clone(), vec![0x18, 0xAB]].concat();
        assert!(parse_frame_payload_best_effort(&unknown).fails_the_frames_batch());
        let second_frame = [
            first,
            vec![wz_codecs::wire_const::T_MID_FRAME, 0x03],
            oam_record(9),
        ]
        .concat();
        assert!(!parse_frame_payload_best_effort(&second_frame).fails_the_frames_batch());
    }

    /// Every transport MID ends a `Frame`'s records, the first byte of a
    /// payload included, and no network MID does.
    #[test]
    fn every_transport_mid_and_no_network_mid_ends_a_frames_records() {
        for mid in 0u8..32 {
            let best = parse_frame_payload_best_effort(&[mid]);
            if mid <= wz_codecs::wire_const::T_MID_JOIN {
                assert_eq!(best.next_message_at, Some(0), "mid {mid:#04x}");
                assert!(best.messages.is_empty(), "mid {mid:#04x}");
            } else {
                assert_eq!(best.next_message_at, None, "mid {mid:#04x}");
            }
        }
    }

    /// The bytes of a joined fragment chain are network messages only, as
    /// upstream decodes them: a transport MID there is an unknown record that
    /// halts the walk, and not the end of a `Frame`.
    #[test]
    fn a_transport_mid_in_a_reassembled_payload_halts_as_an_unknown_record() {
        let first = oam_record(7);
        let wire = [
            first.clone(),
            vec![wz_codecs::wire_const::T_MID_FRAME, 0x03],
            oam_record(9),
        ]
        .concat();
        let joined = parse_reassembled_payload_best_effort(&wire);
        assert_eq!(oam_ids(&joined.messages), vec![7]);
        assert_eq!(joined.next_message_at, None);
        assert_eq!(
            joined.halt,
            Some(BatchHalt::UnknownMid {
                mid: wz_codecs::wire_const::T_MID_FRAME,
                offset: first.len()
            })
        );
        assert_eq!(joined.unparsed_bytes, wire.len() - first.len());
    }

    /// The two walks share ONE per-MID dispatch (`decode_one_record`), so
    /// a build's codec selection cannot differ between them. Asserted over
    /// a batch of every record kind this build decodes: the strict and
    /// best-effort message sequences must be identical whenever the strict
    /// parse succeeds at all.
    #[test]
    fn both_walks_decode_the_same_records() {
        let mut wire = Vec::new();
        for id in 0..4u64 {
            wire.extend_from_slice(&oam_record(id));
        }
        let strict = parse_frame_payload(&wire).expect("clean batch");
        let best = parse_frame_payload_best_effort(&wire);
        assert_eq!(oam_ids(&strict), oam_ids(&best.messages));
        assert_eq!(strict.len(), best.messages.len());
        assert!(best.is_complete());
    }
}

// ── R311y804 — the Z-flagged DECLARATION-BODY ext chain, and why every
//    assertion below is about the SECOND record.
//
//    Each declaration body carries a `Z` bit at header bit 7 meaning "an
//    extension chain follows", and both upstreams consume it unconditionally:
//    zenoh loops `extension::skip` / `skip_all` per body
//    (zenoh-codec/src/network/declare.rs — :319 DeclareKeyExpr, :377
//    UndeclareKeyExpr, :452 DeclareSubscriber, :826 DeclareToken, :255 Final),
//    and pico calls `_z_msg_ext_skip_non_mandatories` / `_z_msg_ext_decode_iter`
//    at the same five sites (src/protocol/codec/declarations.c:181-191,
//    :192-200, :259-267, :301-309, :314-321). wz consumed it on the four bodies
//    that carry an ext of their OWN (the queryable info, the sourced
//    `ext_keyexpr`) and on none of these five.
//
//    A test that only asserts the Z-flagged record itself decodes proves
//    NOTHING — the old decoder returned `Ok` too, having simply stopped early.
//    What the unconsumed bytes cost is the REST OF THE BATCH: a batch is a run
//    of self-delimiting records with no per-record length prefix (see
//    `BatchHalt`'s header above), so record N+1 is found only by having fully
//    decoded record N. Each test therefore puts a second, ordinary
//    `Declare(UndeclKexpr id = 42)` after the Z-flagged one and asserts THAT
//    survives. Before this round every one of them read the ext header byte
//    `0x21` as a network MID (`0x21 & 0x1F == 0x01`, which is no N_MID),
//    absorbed the remainder as `Unknown`, and lost the second record.
//
//    The fixtures are hand-assembled bytes on purpose: wz's own builders write
//    Z=0 on all five bodies, as do both upstreams' 1.5.0 writers, so an
//    encode-then-decode round trip could not reach the arm under test. These
//    bytes are what a peer with one extension more than this revision knows
//    about puts on the wire. ──
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-declare"
))]
mod declare_body_ext_chain_tests {
    use super::*;

    /// A terminal ZINT extension: id 1, `enc = ZINT` (`0b01 << 5`), no `M`, no
    /// `Z` — so the chain ends here — carrying VLE(42).
    const TERMINAL_ZINT_EXT: [u8; 2] = [0x21, 0x2A];

    /// The mapping id of the record every test appends AFTER the Z-flagged one.
    const SENTINEL_ID: u64 = 42;

    /// That record: a plain `Declare(UndeclKexpr)`, two bytes of body, no flags,
    /// nothing shared with the record before it — so decoding it back out with
    /// the right id is not something a desynchronised cursor produces.
    fn sentinel_record() -> Vec<u8> {
        alloc::vec![wire_const::N_MID_DECLARE, 0x01, SENTINEL_ID as u8]
    }

    /// `[Declare(<z_flagged_body>), Declare(UndeclKexpr 42)]`.
    fn batch_after(z_flagged_body: &[u8]) -> Vec<u8> {
        let mut wire = alloc::vec![wire_const::N_MID_DECLARE];
        wire.extend_from_slice(z_flagged_body);
        wire.extend_from_slice(&sentinel_record());
        wire
    }

    /// The shared assertion: two records came back, and the SECOND is the
    /// sentinel with its id intact.
    fn assert_sentinel_survived(wire: &[u8], what: &str) -> Vec<NetworkMessage> {
        let msgs = parse_frame_payload(wire)
            .unwrap_or_else(|e| panic!("{what}: the batch must parse, got {e:?}"));
        assert_eq!(
            msgs.len(),
            2,
            "{what}: the Z-flagged body swallowed the record after it"
        );
        match &msgs[1] {
            NetworkMessage::Declare(d) => match &d.body {
                wz_codecs::declare::DeclareOwnedVariant::CodecZenohUndeclKexpr(u) => {
                    assert_eq!(
                        u.id, SENTINEL_ID,
                        "{what}: the second record decoded at the wrong offset"
                    );
                }
                other => panic!("{what}: expected the sentinel UndeclKexpr, got {other:?}"),
            },
            other => panic!("{what}: expected a Declare, got {other:?}"),
        }
        msgs
    }

    /// DeclSubscriber, and the one fixture with a MULTI-entry chain: the first
    /// entry sets its own `Z` (0x80) so the loop must run twice. A decoder that
    /// consumed exactly one entry fails here while passing every single-entry
    /// sibling below.
    #[test]
    fn a_z_flagged_decl_subscriber_does_not_swallow_the_next_record() {
        let body = alloc::vec![
            0x02 | 0x80, // DeclSubscriber MID 0x02 | Z
            0x07,        // subscriber id
            0x00,        // wireexpr mapping id (N=0, so no suffix)
            0xA1,        // ext id 1, ZINT, Z set -> one more follows
            0x2A,        // VLE(42)
            0x22,        // ext id 2, ZINT, terminal
            0x07,        // VLE(7)
        ];
        let msgs = assert_sentinel_survived(&batch_after(&body), "decl_subscriber");
        match &msgs[0] {
            NetworkMessage::Declare(d) => match &d.body {
                wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclSubscriber(s) => {
                    assert_eq!(
                        s.extensions.as_option().map_or(0, |e| e.len()),
                        2,
                        "both chain entries must be held, not skipped"
                    );
                }
                other => panic!("expected a DeclSubscriber, got {other:?}"),
            },
            other => panic!("expected a Declare, got {other:?}"),
        }
    }

    #[test]
    fn a_z_flagged_decl_token_does_not_swallow_the_next_record() {
        let mut body = alloc::vec![
            0x06 | 0x80, // DeclToken MID 0x06 | Z
            0x09,        // token id
            0x00,        // wireexpr mapping id (N=0)
        ];
        body.extend_from_slice(&TERMINAL_ZINT_EXT);
        assert_sentinel_survived(&batch_after(&body), "decl_token");
    }

    /// DeclKexpr is the sharper of the two bodies that did not model bit 7 at
    /// all — the flag was absent from `decl_kexpr.scxml`, so there was no `z()`
    /// accessor to have ignored.
    #[test]
    // R311y806 — the `<MID> | 0x80` spelling is what makes this group of hand-
    // assembled fixtures readable: each names its declaration MID and then sets
    // bit 7. DeclKexpr's MID is 0x00, so clippy reads the OR as an identity and
    // asks for a bare `0x80` — which would leave this the one fixture in the
    // group that does not say which body it is. The lint is right about the
    // arithmetic and wrong about the intent, so it is silenced HERE rather than
    // the byte being collapsed. R311y804 shipped this and the `--all-features`
    // clippy lane (C1bf) reddened on it hosted.
    #[allow(clippy::identity_op)]
    fn a_z_flagged_decl_kexpr_does_not_swallow_the_next_record() {
        let mut body = alloc::vec![
            0x00 | 0x80, // DeclKexpr MID 0x00 | Z (N=0)
            0x03,        // mapping id
            0x00,        // wireexpr mapping id
        ];
        body.extend_from_slice(&TERMINAL_ZINT_EXT);
        assert_sentinel_survived(&batch_after(&body), "decl_kexpr");
    }

    /// UndeclKexpr had the `Z` flag declared with no chain behind it, which is
    /// the shape that reads as deliberate and is not: its three Undecl_*
    /// siblings all consume a chain because their SOURCED form rides one, and
    /// this body has no ext of its own to have prompted the same work.
    #[test]
    fn a_z_flagged_undecl_kexpr_does_not_swallow_the_next_record() {
        let mut body = alloc::vec![
            0x01 | 0x80, // UndeclKexpr MID 0x01 | Z
            0x05,        // mapping id
        ];
        body.extend_from_slice(&TERMINAL_ZINT_EXT);
        assert_sentinel_survived(&batch_after(&body), "undecl_kexpr");
    }

    #[test]
    fn a_z_flagged_decl_final_does_not_swallow_the_next_record() {
        let mut body = alloc::vec![0x1A | 0x80]; // DeclFinal MID 0x1A | Z
        body.extend_from_slice(&TERMINAL_ZINT_EXT);
        assert_sentinel_survived(&batch_after(&body), "decl_final");
    }

    /// An UNKNOWN declaration MID with a chain, decoded through the `DeclFinal`
    /// catch-all arm. wz ABSORBS an unknown declaration where both upstreams
    /// reject the whole message, so wz is the implementation for which
    /// consuming the chain changes an outcome rather than tidying one.
    #[test]
    fn an_unknown_declaration_kind_with_a_chain_does_not_swallow_the_next_record() {
        // MID 0x0B is in no `declare::id::*` upstream and no wz arm.
        let mut body = alloc::vec![0x0B | 0x80];
        body.extend_from_slice(&TERMINAL_ZINT_EXT);
        assert_sentinel_survived(&batch_after(&body), "unknown declaration kind");
    }

    /// wz HOLDS the chain where both upstreams DISCARD it (zenoh's `skip`,
    /// pico's `skip_non_mandatories`), so a decoded body re-encodes to the bytes
    /// it came from. That is a superset of upstream behaviour, and it separates
    /// "the chain is consumed" from "the chain is modelled" — a skip-only
    /// decoder passes every test above and fails this one.
    #[test]
    fn a_decoded_z_flagged_body_re_encodes_to_the_bytes_it_came_from() {
        use sce_forge_runtime::codec::SceCursor;
        let wire = alloc::vec![
            wire_const::N_MID_DECLARE,
            0x02 | 0x80, // DeclSubscriber | Z
            0x07,
            0x00,
            0x21,
            0x2A,
        ];
        let mut cursor = SceCursor::new(&wire);
        let decoded = wz_codecs::lent::Declare::decode(&mut cursor).expect("decode");
        assert_eq!(
            cursor.remaining(),
            0,
            "the decode left the extension bytes on the cursor"
        );
        assert_eq!(decoded.encode_to_vec(), wire);
    }
}

// ── R2825 (open-debt item 820) — payload SIZE is upstream's `payload_size()`:
//    the payload plus the attachment, a Del its attachment alone, a Query the
//    value in its body extension without the encoding, never its parameters. ──
#[cfg(all(
    test,
    feature = "transport-stats",
    feature = "codec-push",
    feature = "codec-request"
))]
mod payload_size_tests {
    use super::*;
    use crate::ext_header::body_ext_id;
    use crate::wire::parts::{ExtEntryOwned, ExtEntryOwnedVariant, ExtZbufOwned, MsgPutOwned};
    use crate::wire::wire_bytes as owned_bytes;

    /// A ZBUF extension `id` carrying `value` — the shape an attachment and a
    /// query value both have on the wire (`ENC_ZBUF` in the header's high bits).
    fn zbuf_ext(id: u8, value: &[u8]) -> ExtEntryOwned {
        ExtEntryOwned {
            header: 0x40 | id,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: value.len() as u64,
                value: owned_bytes(value).expect("alloc profile"),
            }),
        }
    }

    /// An inline Put of twelve payload bytes carrying `exts` in its chain.
    fn twelve_byte_put_with(exts: alloc::vec::Vec<ExtEntryOwned>) -> MsgPutOwned {
        let mut put: MsgPutOwned =
            crate::put_payload::inline(b"twelve bytes").expect("a literal put");
        crate::put_payload::set_chain(&mut put, exts).expect("within the bound");
        put
    }

    #[test]
    fn a_put_counts_its_payload_and_its_attachment() {
        let with = twelve_byte_put_with(alloc::vec![zbuf_ext(
            body_ext_id::PUT_ATTACHMENT,
            b"attached"
        )]);
        assert_eq!(put_payload_size(&with), 12 + 8);
        assert_eq!(put_payload_size(&twelve_byte_put_with(alloc::vec![])), 12);
        // The Del's id on a Put body is not the Put's attachment.
        let wrong = twelve_byte_put_with(alloc::vec![zbuf_ext(
            body_ext_id::DEL_ATTACHMENT,
            b"attached"
        )]);
        assert_eq!(put_payload_size(&wrong), 12);
    }

    #[test]
    fn a_del_counts_its_attachment_alone() {
        let exts = alloc::vec![zbuf_ext(body_ext_id::DEL_ATTACHMENT, b"four")];
        assert_eq!(del_payload_size(Some(&exts)), 4);
        assert_eq!(del_payload_size(None), 0);
    }

    /// A Query's size is its VALUE's payload — the encoding in front of it is
    /// not counted — plus its attachment. Parameters are not an extension and
    /// cannot reach this function at all, which is the point.
    #[cfg(feature = "request-query")]
    #[test]
    fn a_query_counts_its_value_payload_and_attachment_not_its_encoding() {
        let encoding = crate::encoding::encoding_from_mime("text/plain;utf-8");
        let mut value = encoding
            .to_codec()
            .expect("a MIME encoding's schema is within its bound")
            .encode_to_vec();
        let encoding_len = value.len();
        value.extend_from_slice(b"value!");
        let exts: alloc::vec::Vec<_> = [
            zbuf_ext(body_ext_id::QUERY_BODY, &value),
            zbuf_ext(body_ext_id::QUERY_ATTACHMENT, b"xyz"),
        ]
        .into_iter()
        .map(|ext| {
            crate::ext_view::query_ext_from_generic(ext)
                .expect("a value and an attachment are entries of the Query's chain")
        })
        .collect();
        assert!(
            encoding_len > 1,
            "the encoding really occupies bytes to leave out"
        );
        assert_eq!(query_payload_size(Some(&exts)), 6 + 3);
        assert_eq!(query_payload_size(None), 0);
    }

    /// The classifier a Push goes through uses these sizes: a literal Put with
    /// an attachment appended classifies at payload + attachment.
    #[test]
    fn the_push_classifier_sizes_with_the_attachment() {
        use wz_codecs::push::PushOwnedVariant as V;
        let mut push = crate::push_build::build_push_literal("demo/size", b"twelve bytes")
            .expect("build a literal put");
        match &mut push.body {
            V::CodecZenohMsgPut(b) | V::Default { body: b, .. } => {
                let mut entries = crate::put_payload::chain(b).to_vec();
                entries.push(zbuf_ext(body_ext_id::PUT_ATTACHMENT, b"attached"));
                crate::put_payload::set_chain(b, entries).expect("within the bound");
            }
            V::CodecZenohMsgDel(_) => unreachable!("a literal put"),
        }
        let class = push_stats_class(&push, |_| None);
        assert_eq!(class.kind, Some(crate::stats::MessageLabel::Put));
        assert_eq!(class.payload.map(|p| p.pl_bytes), Some(12 + 8));
    }

    /// A Put whose sender holds the key's whole text classifies as the literal Put of that key,
    /// in the user space and the admin space, whatever declaration names the key on the wire.
    #[test]
    fn a_named_put_classifies_as_the_literal_put_of_its_key() {
        for key in ["demo/plain", "@/admin/key", "@/router/abc/tail"] {
            assert_eq!(
                named_put_stats_class(key, 13),
                plain_put_stats_class(0, Some(key), 13, |_| None),
                "{key}"
            );
        }
        assert_ne!(
            named_put_stats_class("@/router/abc", 13),
            named_put_stats_class("demo/declared", 13),
            "the admin space is told from the user space by the text"
        );
    }

    /// A plain Put a sender holds as borrowed parts classifies as the owned message of the same
    /// parts does: literal and aliased, user and admin space, an alias resolved or not.
    #[test]
    fn a_plain_put_classifies_as_its_owned_message_does() {
        let resolve = |id: crate::wire_id::ExprId| match id {
            7 => Some(alloc::string::String::from("@/router/abc")),
            8 => Some(alloc::string::String::from("demo/declared")),
            _ => None,
        };
        let cases: [(crate::wire_id::ExprId, Option<&str>); 6] = [
            (0, Some("demo/plain")),
            (0, Some("@/admin/key")),
            (7, None),
            (8, Some("/tail")),
            (9, None),
            (8, None),
        ];
        for (id, suffix) in cases {
            let value = b"payload bytes";
            let owned = if id == 0 {
                crate::push_build::build_push_literal(suffix.unwrap_or_default(), value)
            } else {
                crate::push_build::build_push_aliased(id, suffix, value)
            }
            .expect("build a put");
            assert_eq!(
                plain_put_stats_class(id, suffix, value.len(), resolve),
                push_stats_class(&owned, resolve),
                "the key ({id}, {suffix:?})"
            );
        }
    }
}

// ── R3011 (open-debt item 850) — the receive walk can SHARE the frame it decodes
//    from. The pin's origin seam is only worth having if a decoded payload really
//    is a range of the frame: `subrange_of` is address-based, so a walk over a COPY
//    of the frame would decode correctly and share nothing, and no value-level
//    assertion would notice. These tests read the ADDRESS. ──
#[cfg(all(test, feature = "rx-shared-bytes", feature = "codec-push"))]
mod shared_decode_tests {
    use super::*;
    use crate::link::RxBytes;
    use wz_codecs_test_support::TestWire;

    const PAYLOAD: &[u8] = b"shared-payload";

    /// The batch a Frame would carry: one literal Put.
    fn batch() -> Vec<u8> {
        crate::push_build::build_push_literal("demo/x", PAYLOAD)
            .expect("build a literal put")
            .wire()
    }

    fn push_payload(message: &NetworkMessage) -> &[u8] {
        let NetworkMessage::Push(push) = message else {
            panic!("the batch is one Push, got {message:?}");
        };
        let crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
            panic!("a literal put carries a Put body");
        };
        crate::put_payload::inline_bytes(put).expect("an inline Put")
    }

    fn lies_within(whole: &[u8], part: &[u8]) -> bool {
        whole.as_ptr_range().contains(&part.as_ptr())
    }

    /// Whether the message's payload is a range of lent storage rather than
    /// bytes it owns: what `RxSharedBytes::is_shared` answers.
    fn payload_is_lent(message: &NetworkMessage) -> bool {
        let NetworkMessage::Push(push) = message else {
            panic!("the batch is Pushes, got {message:?}");
        };
        let crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
            panic!("a literal put carries a Put body");
        };
        let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } =
            &put.extensions_has_0x12
        else {
            panic!("an inline Put");
        };
        payload.is_shared()
    }

    /// A completed reassembly chain is a BORROWED slice, a slot the reassembler
    /// reuses the moment the completion returns, so what is decoded out of it
    /// must not point there. It is copied once into a lent buffer and every
    /// message is a range of that one copy: the payloads are lent (and not
    /// owned, as the copying walk's are), lie outside the borrowed bytes, and
    /// survive the slot being overwritten.
    #[test]
    fn a_batch_that_is_only_a_slice_is_decoded_into_one_copy_the_messages_share() {
        let mut slot = batch();
        slot.extend_from_slice(&batch());
        let messages = parse_frame_payload_lending(&slot).expect("the batch parses");
        assert_eq!(messages.len(), 2);
        for message in &messages {
            assert!(payload_is_lent(message), "a range of the one lent copy");
            assert!(
                !lies_within(&slot, push_payload(message)),
                "a copy of its own, not a slice of the slot it was reassembled in"
            );
        }
        slot.fill(0);
        for message in &messages {
            assert_eq!(
                push_payload(message),
                PAYLOAD,
                "the slot is reused; the messages must not notice"
            );
        }
        // The control: the copying walk over the same slice owns each payload.
        let copied = parse_frame_payload(&batch()).expect("the batch parses");
        assert!(
            !payload_is_lent(&copied[0]),
            "the copying walk's payload is owned"
        );
    }

    /// The discriminator: a lent frame decodes to a payload that sits INSIDE the
    /// frame's own bytes, and the message holds the storage, so the frame handle
    /// can go while the payload stays readable. Replacing the origin with `None`
    /// in `parse_frame_payload_in` copies the payload out and reds the address
    /// check.
    #[test]
    fn a_walk_over_a_lent_frame_decodes_its_payload_as_a_range_of_that_frame() {
        let frame = RxBytes::lend(batch());
        assert!(frame.is_shared(), "the premise: this frame is lent storage");
        let messages = parse_frame_payload_in(&frame).expect("the batch parses");
        assert_eq!(messages.len(), 1);
        assert_eq!(push_payload(&messages[0]), PAYLOAD);
        assert!(
            lies_within(frame.as_slice(), push_payload(&messages[0])),
            "the payload must be a range of the frame, not a copy of it"
        );
        drop(frame);
        assert_eq!(
            push_payload(&messages[0]),
            PAYLOAD,
            "the message keeps the storage alive after the frame handle is gone"
        );
    }

    /// The control: the copying walk over the same bytes puts the payload
    /// OUTSIDE them. Without this, the address check above could pass for a
    /// reason that has nothing to do with sharing.
    #[test]
    fn the_copying_walk_over_the_same_bytes_does_not_share_them() {
        let bytes = batch();
        let messages = parse_frame_payload(&bytes).expect("the batch parses");
        assert_eq!(push_payload(&messages[0]), PAYLOAD);
        assert!(
            !lies_within(&bytes, push_payload(&messages[0])),
            "the copying walk owns its payload"
        );
    }

    /// An OWNED frame has no storage to share, so its sub-ranges are copies: the
    /// cost the owned arm always had, stated so a change to it is a decision.
    #[test]
    fn a_walk_over_an_owned_frame_copies_because_there_is_nothing_to_share() {
        let frame = RxBytes::from(batch());
        assert!(!frame.is_shared(), "the premise: this frame is owned");
        let messages = parse_frame_payload_in(&frame).expect("the batch parses");
        assert_eq!(push_payload(&messages[0]), PAYLOAD);
        assert!(!lies_within(frame.as_slice(), push_payload(&messages[0])));
    }

    /// The Response arm is projected through the same macro with its own call
    /// site, so it is witnessed on its own: a Reply's Put payload is a range of
    /// the lent frame too.
    #[cfg(feature = "codec-response")]
    #[test]
    fn a_reply_put_payload_is_a_range_of_the_lent_frame() {
        let bytes = crate::response_build::build_response_reply(
            7,
            crate::wire_key::WireKey::literal("demo/q").expect("a literal key"),
            PAYLOAD,
        )
        .expect("build a literal reply")
        .wire();
        let frame = RxBytes::lend(bytes);
        let messages = parse_frame_payload_in(&frame).expect("the batch parses");
        let NetworkMessage::Response(response) = &messages[0] else {
            panic!("the batch is one Response, got {:?}", messages[0]);
        };
        let crate::wire::ResponseOwnedVariant::CodecZenohReply(reply) = &response.body else {
            panic!("a literal reply carries a Reply body");
        };
        let crate::wire::parts::ReplyOwnedVariant::CodecZenohMsgPut(put) = &reply.body else {
            panic!("a literal reply carries a Put");
        };
        let payload = crate::put_payload::inline_bytes(put).expect("an inline Put");
        assert_eq!(payload, PAYLOAD);
        assert!(lies_within(frame.as_slice(), payload));
    }
}

// The statistics classifier sizes an attachment by the extension upstream counts
// as the attachment, which is told by its identity and not by the id field
// (`commons/zenoh-codec/src/zenoh/put.rs` @ `Ok(match iext::eid(ext) {`).
#[cfg(all(
    test,
    feature = "transport-stats",
    feature = "alloc",
    feature = "codec-frame",
    feature = "attachment-bytes",
    any(
        all(feature = "codec-push", feature = "rx-push"),
        all(
            any(
                feature = "codec-request",
                all(feature = "codec-response", feature = "rx-response")
            ),
            any(feature = "rx-control", feature = "session-unicast", wz_group_frames)
        )
    )
))]
mod attachment_identity_tests {
    use super::*;
    use crate::ext_header::{body_eid, lookalike_headers};

    #[test]
    fn an_extension_of_the_attachments_id_is_not_sized_as_the_attachment() {
        let entry = |header: u8| {
            let mut e = crate::attachment::encode_attachment_ext::<crate::wire::WireStorage>(
                crate::attachment::ATTACHMENT_EXT_ID_QUERY,
                &[0xAB; 3],
            )
            .unwrap();
            e.header = header;
            e
        };
        assert_eq!(
            zbuf_ext_len(
                Some(&[entry(body_eid::QUERY_ATTACHMENT)][..]),
                body_eid::QUERY_ATTACHMENT
            ),
            3
        );
        for header in lookalike_headers(body_eid::QUERY_ATTACHMENT).filter(|h| (h >> 5) & 3 == 2) {
            assert_eq!(
                zbuf_ext_len(Some(&[entry(header)][..]), body_eid::QUERY_ATTACHMENT),
                0,
                "{header:#04x} shares only the id with the attachment"
            );
        }
    }

    /// A Query that carries its attachment twice is sized by the last, the one upstream's decoder
    /// keeps (`commons/zenoh-codec/src/zenoh/query.rs` @ `ext_attachment = Some(a);`) and whose
    /// length its statistics count, held and walked alike.
    #[test]
    fn a_repeated_attachment_is_sized_by_its_last_entry() {
        let entry = |bytes: &[u8]| {
            crate::attachment::encode_attachment_ext::<crate::wire::WireStorage>(
                crate::attachment::ATTACHMENT_EXT_ID_QUERY,
                bytes,
            )
            .unwrap()
        };
        let chain = [entry(&[0xAB; 3]), entry(&[0xCD; 5])];
        assert_eq!(
            zbuf_ext_len(Some(&chain[..]), body_eid::QUERY_ATTACHMENT),
            5
        );
        assert_eq!(zbuf_ext_len_in(chain.iter(), body_eid::QUERY_ATTACHMENT), 5);
    }
}

// The mandatory-extension rule for the network messages and the zenoh bodies:
// every header a chain entry can have, on every chain, against the extensions
// upstream's reader of that message defines. A message whose chain holds an
// extension its reader does not define, with the M bit set, is refused whole
// (`commons/zenoh-codec/src/common/extension.rs` @ `if u.is_mandatory() {`), and
// one with the M bit clear is skipped. The extension is told by its identity,
// the header without the chain flag, so a defined id in another shape is another
// extension.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-push",
    feature = "request-query",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "codec-declare",
    feature = "declare-final"
))]
mod mandatory_extension_rule_tests {
    use super::*;
    use crate::ext_admit::ExtAdmission;
    use crate::wire::WireStorage;
    use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant, ExtEntryStorage};
    use wz_codecs::ext_unit::ExtUnit;
    use wz_codecs::ext_zbuf::ExtZbufOwned;
    use wz_codecs::ext_zint::ExtZint;

    /// Every header a chain entry can have without the chain flag, with the
    /// reserved encoding left out: it has no body shape to build.
    fn headers() -> impl Iterator<Item = u8> {
        (0u8..0x80).filter(|h| (h >> 5) & 3 != 3)
    }

    /// One generic entry with `header` and the body its encoding needs. These tests judge the
    /// mandatory-extension rule, so the body of an identity some message declares is one every
    /// reader of that identity reads (the readers' well-formed cases in `ext_admit`): the
    /// verdict then turns on the header alone. Every other identity carries the empty body.
    fn entry<S: ExtEntryStorage>(header: u8) -> ExtEntryOwned<S>
    where
        <S as sce_forge_runtime::codec::HoldsBytes<wz_codecs::ext_zbuf::ExtZbufValueField>>::Bytes:
            wz_codecs::SceByteBuf,
    {
        let zbuf: &[u8] = match header {
            // A timestamp: a time, an id length of 1, an id that is not zero.
            0x42 => &[0x05, 0x01, 0x01],
            // A responder (zid length, zid, entity id) and a Query's value (an encoding
            // with no schema, then the payload): these bytes are both.
            0x43 => &[0x00, 0x01, 0x07],
            // A source info: a zid, an entity id and a sequence number.
            0x41 => &[0x00, 0x01, 0x02, 0x03],
            // A timestamp stack: flags that are not zero, then one interception.
            0x47 => &[0x01, 0x01, 0x02, 0x01, 0xAA],
            // An undeclaration's key: a scope and a UTF-8 suffix.
            0x5F => &[0x01, 0x00, b'a'],
            _ => &[],
        };
        let body = match (header >> 5) & 3 {
            0 => ExtEntryOwnedVariant::CodecZenohExtUnit(ExtUnit::default()),
            1 => ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value: 0 }),
            _ => ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: zbuf.len() as u64,
                value: crate::codec_owned::owned_bytes(zbuf).expect("a short body fits"),
            }),
        };
        ExtEntryOwned { header, body }
    }

    /// One Query-chain entry: the generic one moved into the Query's own kind.
    fn query_entry(header: u8) -> crate::wire::parts::QueryExtEntryOwned {
        crate::ext_view::query_ext_from_generic(entry::<WireStorage>(header))
            .expect("every identity's well-formed entry is an entry of the Query's chain")
    }

    /// `put` with its chain the one entry `header`, in the layout that entry requires: a Put
    /// holds the shared-memory marker's identity only in the sliced layout, so the marker
    /// makes `put` a sliced Put and every other header leaves it inline.
    fn put_with_one_entry(put: &mut crate::wire::parts::MsgPutOwned, header: u8) {
        use crate::ext_header::ext_eid;
        if ext_eid(header) == ext_eid(crate::put_payload::marker_header()) {
            *put = crate::put_payload::shm(&[0x01]).expect("one slice fits");
        }
        crate::put_payload::set_chain(put, [entry(header)]).expect("one entry fits either layout");
    }

    /// The verdict upstream's reader gives a chain of this one entry: refused when
    /// it is mandatory and the message does not define it.
    fn expected(defined_mandatory: &[u8], header: u8) -> ExtAdmission {
        if header & crate::ext_header::EXT_FLAG_M != 0 && !defined_mandatory.contains(&header) {
            ExtAdmission::UnknownMandatory { eid: header }
        } else {
            ExtAdmission::Admissible
        }
    }

    /// Runs every header through `place`, which puts it on one chain of one
    /// message, and checks the verdict against `defined_mandatory`.
    fn every_header(name: &str, defined_mandatory: &[u8], place: impl Fn(u8) -> NetworkMessage) {
        for header in headers() {
            assert_eq!(
                place(header).ext_admission(crate::ext_admit::ChainRules::BUILD),
                expected(defined_mandatory, header),
                "{name}: {header:#04x}"
            );
        }
    }

    /// The node id (`zextz64!(0x3, true)`) and the target (`zextz64!(0x4, true)`).
    const NODE_ID: u8 = 0x33;
    const TARGET: u8 = 0x34;
    /// The wire expression (`zextzbuf!(0x0f, true)`).
    const WIRE_EXPR: u8 = 0x5F;
    /// The shared-memory marker of a `Put` and an `Err` (`zextunit!(0x2, true)`),
    /// defined for a build that reads it: upstream compiles its reader arm only
    /// with `shared-memory`, and wz reads it only with `transport-shm`.
    const SHM: &[u8] = if cfg!(feature = "transport-shm") {
        &[0x12]
    } else {
        &[]
    };

    fn push(place: impl Fn(&mut crate::wire::PushOwned, u8)) -> impl Fn(u8) -> NetworkMessage {
        move |header| {
            let mut push = crate::push_build::build_push_literal("k", b"v").unwrap();
            place(&mut push, header);
            NetworkMessage::Push(Box::new(push))
        }
    }

    #[test]
    fn a_push_defines_the_node_id_and_its_put_the_shm_marker() {
        every_header(
            "push envelope",
            &[NODE_ID],
            push(|p, h| p.extensions = Some(crate::held_list::one_entry(entry(h))).into()),
        );
        every_header(
            "push put body",
            SHM,
            push(|p, h| match &mut p.body {
                crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) => put_with_one_entry(put, h),
                other => panic!("a literal push carries a Put, got {other:?}"),
            }),
        );
    }

    #[test]
    fn a_push_del_defines_no_mandatory_extension() {
        every_header("push del body", &[], |header| {
            let mut push = crate::push_build::build_push_del_literal("k").unwrap();
            match &mut push.body {
                crate::wire::PushOwnedVariant::CodecZenohMsgDel(del) => {
                    del.extensions = Some(crate::held_list::one_entry(entry(header))).into();
                }
                other => panic!("a literal del carries a Del, got {other:?}"),
            }
            NetworkMessage::Push(Box::new(push))
        });
    }

    #[test]
    fn a_request_defines_the_node_id_and_the_target_and_its_query_nothing() {
        let request = || {
            crate::request_build::build_request_query(
                1,
                crate::wire_key::WireKey::literal("k").expect("a literal key"),
            )
            .unwrap()
        };
        every_header("request envelope", &[NODE_ID, TARGET], |header| {
            let mut request = request();
            request.extensions = Some(crate::held_list::one_entry(entry(header))).into();
            NetworkMessage::Request(Box::new(request))
        });
        every_header("request query body", &[], |header| {
            let mut request = request();
            match &mut request.body {
                crate::wire::RequestOwnedVariant::CodecZenohQuery(query) => {
                    query.extensions = Some(
                        crate::held_list::lawful(crate::held_list::one_entry(query_entry(header)))
                            .expect("a chain of one entry follows its law"),
                    )
                    .into();
                }
                other => panic!("a query request carries a Query, got {other:?}"),
            }
            NetworkMessage::Request(Box::new(request))
        });
    }

    #[test]
    fn a_response_defines_nothing_mandatory_and_its_reply_put_and_err_the_shm_marker() {
        let reply = || {
            crate::response_build::build_response_reply(
                1,
                crate::wire_key::WireKey::literal("k").expect("a literal key"),
                b"v",
            )
            .unwrap()
        };
        every_header("response envelope", &[], |header| {
            let mut response = reply();
            response.extensions = Some(crate::held_list::one_entry(entry(header))).into();
            NetworkMessage::Response(Box::new(response))
        });
        every_header("reply envelope", &[], |header| {
            let mut response = reply();
            match &mut response.body {
                crate::wire::ResponseOwnedVariant::CodecZenohReply(reply) => {
                    reply.extensions = Some(crate::held_list::one_entry(entry(header))).into();
                }
                other => panic!("a reply carries a Reply, got {other:?}"),
            }
            NetworkMessage::Response(Box::new(response))
        });
        every_header("reply put body", SHM, |header| {
            let mut response = reply();
            match &mut response.body {
                crate::wire::ResponseOwnedVariant::CodecZenohReply(reply) => {
                    match &mut reply.body {
                        crate::wire::parts::ReplyOwnedVariant::CodecZenohMsgPut(put) => {
                            put_with_one_entry(put, header);
                        }
                        other => panic!("a literal reply carries a Put, got {other:?}"),
                    }
                }
                other => panic!("a reply carries a Reply, got {other:?}"),
            }
            NetworkMessage::Response(Box::new(response))
        });
        every_header("err body", SHM, |header| {
            let mut response = crate::response_build::build_response_err(
                1,
                crate::wire_key::WireKey::literal("k").expect("a literal key"),
                b"e",
            )
            .unwrap();
            match &mut response.body {
                crate::wire::ResponseOwnedVariant::CodecZenohErr(err) => {
                    err.extensions = Some(crate::held_list::one_entry(entry(header))).into();
                }
                other => panic!("an err response carries an Err, got {other:?}"),
            }
            NetworkMessage::Response(Box::new(response))
        });
    }

    #[test]
    fn the_small_envelopes_define_what_upstream_declares() {
        every_header("response final", &[], |header| {
            let mut done = crate::response_final_build::build_response_final(
                1,
                crate::sample::QosLevel::DEFAULT,
            );
            done.extensions = Some(crate::held_list::one_entry(entry(header))).into();
            NetworkMessage::ResponseFinal(done)
        });
        every_header("oam", &[], |header| {
            let mut oam = wz_codecs::lent::Oam::default()
                .try_into_owned_in::<crate::transport_profile::TransportStorage>()
                .unwrap();
            oam.extensions = Some(crate::held_list::one_entry(entry(header))).into();
            NetworkMessage::Oam(oam)
        });
        every_header("interest", &[NODE_ID], |header| {
            let mut interest = crate::interest_build::build_interest_final(1);
            interest.extensions = Some(crate::held_list::one_entry(entry(header))).into();
            NetworkMessage::Interest(interest)
        });
    }

    #[test]
    fn a_declare_defines_the_node_id_and_only_an_undeclare_the_wire_expression() {
        every_header("declare envelope", &[NODE_ID], |header| {
            let mut declare = fx::stamped(fx::declare(fx::decl_final()));
            declare.extensions = Some(crate::held_list::one_entry(entry(header))).into();
            NetworkMessage::Declare(Box::new(declare))
        });
        every_header("undeclare subscriber", &[WIRE_EXPR], |header| {
            let mut declare = fx::stamped(fx::declare(fx::undecl_subscriber(1)));
            match &mut declare.body {
                wz_codecs::declare::DeclareOwnedVariant::CodecZenohUndeclSubscriber(d) => {
                    d.extensions = Some(crate::held_list::one_entry(entry(header))).into();
                }
                other => panic!("an undeclare carries its body, got {other:?}"),
            }
            NetworkMessage::Declare(Box::new(declare))
        });
        every_header("declare subscriber", &[], |header| {
            let mut declare = fx::stamped(fx::declare(fx::decl_subscriber(1, 0, Some("k"))));
            match &mut declare.body {
                wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => {
                    d.extensions = Some(crate::held_list::one_entry(entry(header))).into();
                }
                other => panic!("a declare carries its body, got {other:?}"),
            }
            NetworkMessage::Declare(Box::new(declare))
        });
    }

    /// The decode reads such a batch, so a capture sees it, and the participant
    /// seam refuses it whole, as it refuses a batch that does not decode. That is
    /// wz's rule for every batch it cannot act on, and it is narrower than
    /// upstream's by the messages BEFORE the offender: upstream's frame reader
    /// hands those on one at a time (`io/zenoh-transport/src/unicast/universal/rx.rs`
    /// @ `for mut msg in frame {`) and then fails the rest of the batch
    /// (`.map_err(|_| zerror!("{}: decoding error", link.link))?;` in the same
    /// file). The difference is the same for both causes and is not this rule's.
    #[test]
    fn a_batch_with_a_mandatory_look_alike_decodes_and_is_refused_by_the_participant() {
        // A Push whose Put carries the node-id look-alike `0x23` (optional) and
        // one carrying `0x13` (a mandatory unit, defined by no one).
        let wire_of = |header: u8| {
            let mut push = crate::push_build::build_push_literal("k", b"v").unwrap();
            match &mut push.body {
                crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) => {
                    // Neither header is the shared-memory marker, so the Put stays inline;
                    // the setter sets the body header's `Z` bit with the chain.
                    crate::put_payload::set_chain(put, [entry(header)]).expect("one entry fits");
                }
                _ => unreachable!(),
            }
            use wz_codecs_test_support::TestWire as _;
            push.wire()
        };
        let optional = wire_of(0x03);
        parse_frame_payload(&optional).expect("the optional one decodes");
        assert!(
            admit_frame_payload_lending(crate::ext_admit::ChainRules::BUILD, &optional).is_ok()
        );
        let mandatory = wire_of(0x13);
        parse_frame_payload(&mandatory).expect("the decode reads the mandatory one");
        assert_eq!(
            admit_frame_payload_lending(crate::ext_admit::ChainRules::BUILD, &mandatory)
                .unwrap_err(),
            crate::parse_error::InboundParseError::UnknownMandatoryExt { eid: 0x13 }
        );
        // The verdict is the first offender's, judged as the batch is read, and a batch that does
        // not decode is refused for that, whatever the rule says of a message before the damage.
        let both = [&optional[..], &mandatory[..], &optional[..]].concat();
        assert_eq!(
            admit_frame_payload_lending(crate::ext_admit::ChainRules::BUILD, &both).unwrap_err(),
            crate::parse_error::InboundParseError::UnknownMandatoryExt { eid: 0x13 }
        );
        let cut = [&mandatory[..], &optional[..optional.len() - 1]].concat();
        assert!(matches!(
            admit_frame_payload_lending(crate::ext_admit::ChainRules::BUILD, &cut),
            Err(crate::parse_error::InboundParseError::Codec(_))
        ));
    }
}

// The space a key expression is counted in, as `stats_class` classifies it. The
// module's name avoids the words of the `--lib` filters the count guards select
// by, so adding it moves none of them.
#[cfg(all(
    test,
    feature = "transport-stats",
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
mod alias_space_tests {
    use super::stats_space_of_key;
    use crate::stats::StatSpace;
    use crate::wire_id::ExprId;
    use alloc::string::String;

    /// An alias the caller's id space cannot resolve counts in the USER space,
    /// whatever its suffix says: the inbound seam holds no table of the peer's
    /// ids, and counting an unknown expression as admin would move admin counts
    /// on nothing more than an alias being used.
    #[test]
    fn an_unresolvable_alias_counts_as_user() {
        let unknown = |_: ExprId| -> Option<String> { None };
        assert_eq!(stats_space_of_key(7, None, &unknown), StatSpace::User);
        assert_eq!(
            stats_space_of_key(7, Some("@/abc/session"), &unknown),
            StatSpace::User
        );
    }

    /// The controls: an alias the space resolves is classified by what it names,
    /// and a literal key by itself. Without them the case above would also pass
    /// a classifier that counted everything as user.
    #[test]
    fn a_resolved_alias_and_a_literal_key_are_classified_by_their_text() {
        let admin = |_: ExprId| -> Option<String> { Some(String::from("@/abc")) };
        assert_eq!(
            stats_space_of_key(7, Some("/session"), &admin),
            StatSpace::Admin
        );
        let unknown = |_: ExprId| -> Option<String> { None };
        assert_eq!(
            stats_space_of_key(0, Some("@/abc/session"), &unknown),
            StatSpace::Admin
        );
        assert_eq!(
            stats_space_of_key(0, Some("demo/x"), &unknown),
            StatSpace::User
        );
    }
}

// A chain that carries one extension twice is read as upstream reads it, on every network
// message and every body it carries whose extension wz reads. Each of upstream's decoders assigns
// the entry an extension's arm meets, so a later entry replaces an earlier one: the chain reads as
// the chain of its last entry alone, and no decoder refuses the repetition or keeps the first
// (`crate::ext_view::last_by_eid`, which cites each decoder). Every test reads the chain held, as
// the heap receive path holds it, and walked where its frame lies, as the in-place and the slot
// receive paths read it, and holds each reading to the reading of the last entry alone and away
// from that of the first.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "storage-profile",
    feature = "codec-push",
    feature = "request-query",
    feature = "codec-response",
    feature = "codec-declare"
))]
mod repeated_extension_tests {
    use super::{parse_frame_payload, NetworkMessage};
    use crate::ext_header::body_eid::{DEL_ATTACHMENT, QUERY_ATTACHMENT, QUERY_VALUE, SOURCE_INFO};
    use crate::ext_header::network_eid::{QOS, RESPONDER};
    use crate::ext_nodeid::{read_z64_of, NODEID_EXT_HEADER as NODE_ID};
    use crate::ext_view::walked;
    use crate::held_list::HeldList;
    use crate::wire::WireStorage;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::{Bounded, SceCursor};
    use wz_codecs::ext_entry::{
        ExtEntryFrom, ExtEntryOwned, ExtEntryOwnedVariant, ExtEntryStorage,
    };
    use wz_codecs::ext_zbuf::{ExtZbufOwned, ExtZbufValueField};
    use wz_codecs::ext_zint::ExtZint;
    use wz_codecs_test_support::TestWire as _;

    /// A z64 entry of `header` holding `value`.
    fn z64<S: ExtEntryStorage>(header: u8, value: u64) -> ExtEntryOwned<S> {
        ExtEntryOwned {
            header,
            body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value }),
        }
    }

    /// A ZBuf entry of `header` holding `bytes`.
    fn zbuf<S: for<'x> ExtEntryFrom<'x>>(header: u8, bytes: &[u8]) -> ExtEntryOwned<S> {
        let value = sce_forge_runtime::codec::Bytes::try_from(bytes)
            .expect("a test value is within the protocol's bound")
            .store::<S, ExtZbufValueField>()
            .expect("the heap holds a test value");
        ExtEntryOwned {
            header,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: bytes.len() as u64,
                value,
            }),
        }
    }

    /// A chain of `entries`, in order, as a message holds it; the encoder sets each entry's
    /// chain flag.
    fn chain<E, L: crate::held_list::GrowableList<E>>(
        entries: Vec<E>,
    ) -> Bounded<L, { usize::MAX }, 1> {
        crate::held_list::held(entries).expect("a chain of a few entries is within its bound")
    }

    /// The body of a source-info extension naming the two-byte zid `[0xA0, n]`, entity `n` and
    /// sequence number `n`.
    fn source_info(n: u8) -> Vec<u8> {
        crate::source_info_ext::encode_source_info_ext_body(&[0xA0, n], u32::from(n), u32::from(n))
            .expect("a two-byte zid is a zid")
    }

    /// `both` is the reading of the chain that carries the extension twice, `last` and `first`
    /// the readings of each of its entries alone.
    #[track_caller]
    fn assert_reads_last<T: PartialEq + core::fmt::Debug>(what: &str, both: T, last: T, first: T) {
        assert_ne!(last, first, "{what}: the two entries must read apart");
        assert_eq!(
            both, last,
            "{what}: a repeated extension is read by its last entry"
        );
    }

    /// A Push read where its frame lies is routed as it came exactly when the same Push held
    /// whole is (`as_routed` answers `None`): a chain that carries each declared extension once
    /// is; one that carries the QoS twice, or a Del whose chain carries the source info twice, is
    /// not. Turned red by a view predicate that misses a repetition the held rule drops.
    #[test]
    fn a_push_read_where_it_lies_is_as_routed_exactly_when_the_held_push_is() {
        let with_chain = |entries: Vec<ExtEntryOwned<WireStorage>>| {
            let mut push = crate::push_build::build_push_literal("k", b"v").expect("a literal put");
            push.extensions = Some(chain(entries)).into();
            crate::ext_nodeid::sync_header_z(&mut push.header, true);
            push
        };
        let once = with_chain(alloc::vec![z64(QOS, 5), z64(NODE_ID, 7)]);
        let twice = with_chain(alloc::vec![z64(QOS, 5), z64(QOS, 2)]);
        let mut del = crate::push_build::build_push_del_literal("k").expect("a literal del");
        match &mut del.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgDel(body) => {
                body.extensions = Some(chain(alloc::vec![
                    zbuf(SOURCE_INFO, &source_info(1)),
                    zbuf(SOURCE_INFO, &source_info(2)),
                ]))
                .into();
                crate::ext_nodeid::sync_header_z(&mut body.header, true);
            }
            _ => panic!("a literal del carries a Del"),
        }
        for (case, push, routed_as_it_came) in [
            ("once", once, true),
            ("twice", twice, false),
            ("del", del, false),
        ] {
            let held = NetworkMessage::Push(alloc::boxed::Box::new(push.clone()));
            assert_eq!(
                super::as_routed(&held).is_none(),
                routed_as_it_came,
                "{case}: the held rule"
            );
            let wire = push.wire();
            let view = wz_codecs::push::PushView::decode(&mut SceCursor::new(&wire))
                .expect("the Push decodes where it lies");
            assert_eq!(
                super::push_view_is_as_routed(&view),
                routed_as_it_came,
                "{case}: the view reads as the held rule"
            );
        }
    }

    /// The Push (`commons/zenoh-codec/src/network/push.rs` @ `ext_qos = q;` and
    /// `ext_nodeid = nid;`) and the Del it carries (`commons/zenoh-codec/src/zenoh/del.rs` @
    /// `ext_sinfo = Some(s);` and `ext_attachment = Some(a);`).
    #[test]
    fn a_push_and_its_del_read_a_repeated_extension_by_its_last_entry() {
        let (sinfo_first, sinfo_last) = (source_info(1), source_info(2));
        let mut push = crate::push_build::build_push_del_literal("k").expect("a literal del");
        push.extensions = Some(chain(alloc::vec![
            z64(QOS, 5),
            z64(NODE_ID, 7),
            z64(QOS, 2),
            z64(NODE_ID, 9),
        ]))
        .into();
        crate::ext_nodeid::sync_header_z(&mut push.header, true);
        match &mut push.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgDel(del) => {
                del.extensions = Some(chain(alloc::vec![
                    zbuf(SOURCE_INFO, &sinfo_first),
                    zbuf(DEL_ATTACHMENT, b"first"),
                    zbuf(SOURCE_INFO, &sinfo_last),
                    zbuf(DEL_ATTACHMENT, b"last"),
                ]))
                .into();
                crate::ext_nodeid::sync_header_z(&mut del.header, true);
            }
            _ => panic!("a literal del carries a Del"),
        }
        let wire = push.wire();
        let messages = parse_frame_payload(&wire).expect("the Push decodes");
        let [NetworkMessage::Push(held)] = messages.as_slice() else {
            panic!("the wire is one Push");
        };
        let view = wz_codecs::push::PushView::decode(&mut SceCursor::new(&wire))
            .expect("the Push decodes where it lies");

        let envelope = HeldList::entries(&held.extensions).expect("the Push holds its chain");
        let (qos_last, qos_first) = (z64::<WireStorage>(QOS, 2), z64::<WireStorage>(QOS, 5));
        let alone_qos = |e: &ExtEntryOwned<WireStorage>| crate::sample::extract_qos_in([e]);
        for both in [
            crate::sample::extract_qos_in(envelope),
            crate::sample::extract_qos_in(walked(view.extensions.as_option())),
        ] {
            assert_reads_last(
                "push qos",
                both,
                alone_qos(&qos_last),
                alone_qos(&qos_first),
            );
        }
        for both in [
            read_z64_of(envelope, NODE_ID),
            read_z64_of(walked(view.extensions.as_option()), NODE_ID),
        ] {
            assert_reads_last("push node id", both, Some(9), Some(7));
        }
        assert_eq!(
            crate::ext_nodeid::read_source(crate::held_list::HeldList::entries(&held.extensions)),
            9
        );

        let held_del = match &held.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgDel(del) => {
                HeldList::entries(&del.extensions).expect("the Del holds its chain")
            }
            _ => panic!("the Push carries a Del"),
        };
        let walked_del = || {
            walked(match &view.body {
                wz_codecs::push::PushViewVariant::CodecZenohMsgDel(del) => {
                    del.extensions.as_option()
                }
                _ => panic!("the Push carries a Del"),
            })
        };
        let sinfo = |bytes: &[u8]| {
            crate::sample::extract_source_info(&[zbuf::<WireStorage>(SOURCE_INFO, bytes)])
        };
        for both in [
            crate::sample::extract_source_info(held_del),
            crate::sample::extract_source_info_in(walked_del())
                .map(crate::sample::SourceRef::to_info),
        ] {
            assert_reads_last(
                "del source info",
                both,
                sinfo(&sinfo_last),
                sinfo(&sinfo_first),
            );
        }
        #[cfg(feature = "attachment-bytes")]
        {
            use crate::attachment::ATTACHMENT_EXT_ID_DEL as DEL;
            use crate::attachment::{decode_attachment_ext, decode_attachment_ext_in};
            for both in [
                decode_attachment_ext(held_del, DEL),
                decode_attachment_ext_in(walked_del(), DEL),
            ] {
                assert_reads_last(
                    "del attachment",
                    both,
                    Some(&b"last"[..]),
                    Some(&b"first"[..]),
                );
            }
        }
    }

    /// The Put a Push carries (`commons/zenoh-codec/src/zenoh/put.rs` @ `*ext_sinfo = Some(s);`
    /// and `*ext_attachment = Some(a);`), whose chain the payload's layout holds.
    #[test]
    fn a_put_reads_a_repeated_extension_by_its_last_entry() {
        let (sinfo_first, sinfo_last) = (source_info(1), source_info(2));
        let mut push = crate::push_build::build_push_literal("k", b"v").expect("a literal put");
        match &mut push.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) => {
                crate::put_payload::set_chain(
                    put,
                    [
                        zbuf(SOURCE_INFO, &sinfo_first),
                        zbuf(crate::ext_header::body_eid::PUT_ATTACHMENT, b"first"),
                        zbuf(SOURCE_INFO, &sinfo_last),
                        zbuf(crate::ext_header::body_eid::PUT_ATTACHMENT, b"last"),
                    ],
                )
                .expect("an inline Put holds a chain of four entries");
            }
            _ => panic!("a literal put carries a Put"),
        }
        let wire = push.wire();
        let messages = parse_frame_payload(&wire).expect("the Push decodes");
        let [NetworkMessage::Push(held)] = messages.as_slice() else {
            panic!("the wire is one Push");
        };
        let view = wz_codecs::push::PushView::decode(&mut SceCursor::new(&wire))
            .expect("the Push decodes where it lies");
        let held_put = match &held.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) => crate::put_payload::chain(put),
            _ => panic!("the Push carries a Put"),
        };
        let walked_put = || {
            let wz_codecs::push::PushViewVariant::CodecZenohMsgPut(put) = &view.body else {
                panic!("the Push carries a Put");
            };
            crate::put_payload::view_chain(put)
                .map(|(rest, _)| sce_forge_runtime::codec::Entries::entries(rest))
                .into_iter()
                .flatten()
        };
        let sinfo = |bytes: &[u8]| {
            crate::sample::extract_source_info(&[zbuf::<WireStorage>(SOURCE_INFO, bytes)])
        };
        for both in [
            crate::sample::extract_source_info(held_put),
            crate::sample::extract_source_info_in(walked_put())
                .map(crate::sample::SourceRef::to_info),
        ] {
            assert_reads_last(
                "put source info",
                both,
                sinfo(&sinfo_last),
                sinfo(&sinfo_first),
            );
        }
        #[cfg(feature = "attachment-bytes")]
        {
            use crate::attachment::ATTACHMENT_EXT_ID_PUSH as PUT;
            use crate::attachment::{decode_attachment_ext, decode_attachment_ext_in};
            for both in [
                decode_attachment_ext(held_put, PUT),
                decode_attachment_ext_in(walked_put(), PUT),
            ] {
                assert_reads_last(
                    "put attachment",
                    both,
                    Some(&b"last"[..]),
                    Some(&b"first"[..]),
                );
            }
        }
    }

    /// The Request (`commons/zenoh-codec/src/network/request.rs` @ `ext_qos = q;`,
    /// `ext_nodeid = nid;`, `ext_target = rt;` and `ext_timeout = Some(`) and the Query it carries
    /// (`commons/zenoh-codec/src/zenoh/query.rs` @ `ext_sinfo = Some(s);`, `ext_body = Some(s);`
    /// and `ext_attachment = Some(a);`).
    #[test]
    fn a_request_and_its_query_read_a_repeated_extension_by_its_last_entry() {
        use crate::query_mode::TARGET_EXT_HEADER as TARGET;
        use crate::request_routing_context::TIMEOUT_EXT_HEADER as TIMEOUT;
        let (sinfo_first, sinfo_last) = (source_info(1), source_info(2));
        // A value is its encoding (0: none, no schema) and its payload.
        let (value_first, value_last) = ([0x00, b'a'], [0x00, b'b', b'b']);
        let mut request = crate::request_build::build_request_query(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .expect("a query request");
        request.extensions = Some(chain(alloc::vec![
            z64(QOS, 5),
            z64(TARGET, 1),
            z64(TIMEOUT, 100),
            z64(NODE_ID, 7),
            z64(QOS, 2),
            z64(TARGET, 2),
            z64(TIMEOUT, 200),
            z64(NODE_ID, 9),
        ]))
        .into();
        crate::ext_nodeid::sync_header_z(&mut request.header, true);
        let entry = |header: u8, bytes: &[u8]| {
            crate::ext_view::query_ext_from_generic(zbuf::<WireStorage>(header, bytes))
                .expect("a test's entry is an entry of the Query's chain")
        };
        match &mut request.body {
            crate::wire::RequestOwnedVariant::CodecZenohQuery(query) => {
                query.extensions = Some(
                    crate::held_list::lawful(chain(alloc::vec![
                        entry(SOURCE_INFO, &sinfo_first),
                        entry(QUERY_VALUE, &value_first),
                        entry(QUERY_ATTACHMENT, b"first"),
                        entry(SOURCE_INFO, &sinfo_last),
                        entry(QUERY_VALUE, &value_last),
                        entry(QUERY_ATTACHMENT, b"last"),
                    ]))
                    .expect("a chain with no shared-memory marker follows its law"),
                )
                .into();
                crate::ext_nodeid::sync_header_z(&mut query.header, true);
            }
            _ => panic!("a query request carries a Query"),
        }
        let wire = request.wire();
        let messages = parse_frame_payload(&wire).expect("the Request decodes");
        let [NetworkMessage::Request(held)] = messages.as_slice() else {
            panic!("the wire is one Request");
        };
        let view = wz_codecs::request::RequestView::decode(&mut SceCursor::new(&wire))
            .expect("the Request decodes where it lies");

        let envelope = HeldList::entries(&held.extensions).expect("the Request holds its chain");
        let alone = |header: u8, value: u64| [z64::<WireStorage>(header, value)];
        for both in [
            crate::declare_ext_qos::read_qos_of(envelope),
            crate::declare_ext_qos::read_qos_of(walked(view.extensions.as_option())),
        ] {
            assert_reads_last(
                "request qos",
                both,
                crate::declare_ext_qos::read_qos_of(alone(QOS, 2)),
                crate::declare_ext_qos::read_qos_of(alone(QOS, 5)),
            );
        }
        for both in [
            crate::request_routing_context::read_target_of(envelope),
            crate::request_routing_context::read_target_of(walked(view.extensions.as_option())),
        ] {
            assert_reads_last(
                "request target",
                both,
                crate::request_routing_context::read_target_of(alone(TARGET, 2)),
                crate::request_routing_context::read_target_of(alone(TARGET, 1)),
            );
        }
        assert_eq!(
            crate::request_routing_context::read_request_target(held),
            crate::request_routing_context::read_target_of(alone(TARGET, 2))
        );
        // The in-place receive path reads the target and the QoS in one walk.
        assert_eq!(
            crate::ext_nodeid::read_two_z64_of(walked(view.extensions.as_option()), TARGET, QOS),
            (Some(2), Some(2))
        );
        for both in [
            read_z64_of(envelope, TIMEOUT),
            read_z64_of(walked(view.extensions.as_option()), TIMEOUT),
        ] {
            assert_reads_last("request timeout", both, Some(200), Some(100));
        }
        assert_eq!(
            crate::request_routing_context::read_request_timeout_ms(held),
            Some(200)
        );
        for both in [
            read_z64_of(envelope, NODE_ID),
            read_z64_of(walked(view.extensions.as_option()), NODE_ID),
        ] {
            assert_reads_last("request node id", both, Some(9), Some(7));
        }

        let held_query = match &held.body {
            crate::wire::RequestOwnedVariant::CodecZenohQuery(query) => {
                HeldList::entries(&query.extensions).expect("the Query holds its chain")
            }
            _ => panic!("the Request carries a Query"),
        };
        let walked_query = || {
            walked(match &view.body {
                wz_codecs::request::RequestViewVariant::CodecZenohQuery(query) => {
                    query.extensions.as_option().map(core::ops::Deref::deref)
                }
                _ => panic!("the Request carries a Query"),
            })
        };
        let sinfo = |bytes: &[u8]| crate::sample::extract_source_info(&[entry(SOURCE_INFO, bytes)]);
        for both in [
            crate::sample::extract_source_info(held_query),
            crate::sample::extract_source_info_in(walked_query())
                .map(crate::sample::SourceRef::to_info),
        ] {
            assert_reads_last(
                "query source info",
                both,
                sinfo(&sinfo_last),
                sinfo(&sinfo_first),
            );
        }
        assert_reads_last(
            "query value length",
            crate::ext_view::query_value_payload_len(held_query),
            2,
            1,
        );
        #[cfg(feature = "query-value")]
        {
            use crate::query_value_ext::{decode_query_value_ext, decode_query_value_ext_in};
            for both in [
                decode_query_value_ext(held_query).map(|(_, payload)| payload),
                decode_query_value_ext_in(walked_query()).map(|(_, payload)| payload),
            ] {
                assert_reads_last("query value", both, Some(&b"bb"[..]), Some(&b"a"[..]));
            }
        }
        #[cfg(feature = "attachment-bytes")]
        {
            use crate::attachment::ATTACHMENT_EXT_ID_QUERY as QUERY;
            use crate::attachment::{decode_attachment_ext, decode_attachment_ext_in};
            for both in [
                decode_attachment_ext(held_query, QUERY),
                decode_attachment_ext_in(walked_query(), QUERY),
            ] {
                assert_reads_last(
                    "query attachment",
                    both,
                    Some(&b"last"[..]),
                    Some(&b"first"[..]),
                );
            }
        }
    }

    /// The Response (`commons/zenoh-codec/src/network/response.rs` @ `ext_qos = q;` and
    /// `ext_respid = Some(t);`) and the Err it carries (`commons/zenoh-codec/src/zenoh/err.rs` @
    /// `ext_sinfo = Some(s);`).
    #[test]
    fn a_response_and_its_err_read_a_repeated_extension_by_its_last_entry() {
        let (sinfo_first, sinfo_last) = (source_info(1), source_info(2));
        // The responder: the zid's length less one in the high nibble, the zid, the entity id.
        let (responder_first, responder_last) = ([0x10, 0xCA, 0xFE, 0x03], [0x00, 0xAB, 0x07]);
        let mut response = crate::response_build::build_response_err(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
            b"e",
        )
        .expect("an err response");
        response.extensions = Some(chain(alloc::vec![
            zbuf(RESPONDER, &responder_first),
            z64(QOS, 5),
            zbuf(RESPONDER, &responder_last),
            z64(QOS, 2),
        ]))
        .into();
        crate::ext_nodeid::sync_header_z(&mut response.header, true);
        match &mut response.body {
            crate::wire::ResponseOwnedVariant::CodecZenohErr(err) => {
                err.extensions = Some(chain(alloc::vec![
                    zbuf(SOURCE_INFO, &sinfo_first),
                    zbuf(SOURCE_INFO, &sinfo_last),
                ]))
                .into();
                crate::ext_nodeid::sync_header_z(&mut err.header, true);
            }
            _ => panic!("an err response carries an Err"),
        }
        let wire = response.wire();
        let messages = parse_frame_payload(&wire).expect("the Response decodes");
        let [NetworkMessage::Response(held)] = messages.as_slice() else {
            panic!("the wire is one Response");
        };
        let view = wz_codecs::response::ResponseView::decode(&mut SceCursor::new(&wire))
            .expect("the Response decodes where it lies");

        let envelope = HeldList::entries(&held.extensions).expect("the Response holds its chain");
        for both in [
            crate::reply::response_responder(envelope),
            crate::reply::response_responder(walked(view.extensions.as_option())),
        ] {
            assert_reads_last(
                "response responder",
                both,
                Some((&[0xAB][..], 7)),
                Some((&[0xCA, 0xFE][..], 3)),
            );
        }
        let (qos_last, qos_first) = (z64::<WireStorage>(QOS, 2), z64::<WireStorage>(QOS, 5));
        let alone_qos = |e: &ExtEntryOwned<WireStorage>| crate::sample::extract_qos_in([e]);
        for both in [
            crate::sample::extract_qos_in(envelope),
            crate::sample::extract_qos_in(walked(view.extensions.as_option())),
        ] {
            assert_reads_last(
                "response qos",
                both,
                alone_qos(&qos_last),
                alone_qos(&qos_first),
            );
        }

        let held_err = match &held.body {
            crate::wire::ResponseOwnedVariant::CodecZenohErr(err) => {
                HeldList::entries(&err.extensions).expect("the Err holds its chain")
            }
            _ => panic!("the Response carries an Err"),
        };
        let walked_err = walked(match &view.body {
            wz_codecs::response::ResponseViewVariant::CodecZenohErr(err) => {
                err.extensions.as_option()
            }
            _ => panic!("the Response carries an Err"),
        });
        let sinfo = |bytes: &[u8]| {
            crate::sample::extract_source_info(&[zbuf::<WireStorage>(SOURCE_INFO, bytes)])
        };
        for both in [
            crate::sample::extract_source_info(held_err),
            crate::sample::extract_source_info_in(walked_err)
                .map(crate::sample::SourceRef::to_info),
        ] {
            assert_reads_last(
                "err source info",
                both,
                sinfo(&sinfo_last),
                sinfo(&sinfo_first),
            );
        }
    }

    /// The Declare (`commons/zenoh-codec/src/network/declare.rs` @ `ext_qos = q;` and
    /// `ext_nodeid = nid;`), the undeclaration's wire expression (the same file @
    /// `ext_wire_expr = we;`) and a queryable's info (the same file @ `ext_info = i;`).
    #[test]
    fn a_declare_and_its_bodies_read_a_repeated_extension_by_its_last_entry() {
        let mut undeclare = fx::stamped(fx::declare(fx::undecl_subscriber(1)));
        undeclare.extensions = Some(chain(alloc::vec![
            z64(QOS, 5),
            z64(NODE_ID, 7),
            z64(QOS, 2),
            z64(NODE_ID, 9),
        ]))
        .into();
        crate::ext_nodeid::sync_header_z(&mut undeclare.header, true);
        match &mut undeclare.body {
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohUndeclSubscriber(d) => {
                d.extensions = Some(chain(alloc::vec![
                    crate::declare_ext_keyexpr::build_ext_keyexpr("first")
                        .expect("a literal keyexpr"),
                    crate::declare_ext_keyexpr::build_ext_keyexpr("last")
                        .expect("a literal keyexpr"),
                ]))
                .into();
                crate::ext_nodeid::sync_header_z(&mut d.header, true);
            }
            _ => panic!("an undeclaration carries its body"),
        }
        let wire = undeclare.wire();
        let messages = parse_frame_payload(&wire).expect("the Declare decodes");
        let [NetworkMessage::Declare(held)] = messages.as_slice() else {
            panic!("the wire is one Declare");
        };
        let view = wz_codecs::declare::DeclareView::decode(&mut SceCursor::new(&wire))
            .expect("the Declare decodes where it lies");

        let envelope = HeldList::entries(&held.extensions).expect("the Declare holds its chain");
        let alone_qos =
            |value: u64| crate::declare_ext_qos::read_qos_of(&[z64::<WireStorage>(QOS, value)]);
        for both in [
            crate::declare_ext_qos::read_qos_of(envelope),
            crate::declare_ext_qos::read_qos_of(walked(view.extensions.as_option())),
        ] {
            assert_reads_last("declare qos", both, alone_qos(2), alone_qos(5));
        }
        for both in [
            read_z64_of(envelope, NODE_ID),
            read_z64_of(walked(view.extensions.as_option()), NODE_ID),
        ] {
            assert_reads_last("declare node id", both, Some(9), Some(7));
        }
        let wire_expr = match &held.body {
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohUndeclSubscriber(d) => {
                crate::declare_ext_keyexpr::read_ext_keyexpr(crate::held_list::HeldList::entries(
                    &d.extensions,
                ))
            }
            _ => panic!("the Declare carries the undeclaration"),
        };
        assert_reads_last(
            "undeclaration wire expression",
            wire_expr,
            Some("last"),
            Some("first"),
        );

        let mut queryable = fx::stamped(fx::declare(fx::decl_queryable(1, 0, Some("k"))));
        let info = crate::queryable_info::QUERYABLE_INFO_EXT_HEADER;
        let (info_first, info_last) = (0x01, 0x0300);
        match &mut queryable.body {
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclQueryable(d) => {
                d.extensions = Some(chain(alloc::vec![
                    z64(info, info_first),
                    z64(info, info_last),
                ]))
                .into();
                crate::ext_nodeid::sync_header_z(&mut d.header, true);
            }
            _ => panic!("a queryable declaration carries its body"),
        }
        let wire = queryable.wire();
        let messages = parse_frame_payload(&wire).expect("the Declare decodes");
        let [NetworkMessage::Declare(held)] = messages.as_slice() else {
            panic!("the wire is one Declare");
        };
        let read = match &held.body {
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclQueryable(d) => {
                crate::queryable_info::read_queryable_info_in(HeldList::entries(&d.extensions))
            }
            _ => panic!("the Declare carries the queryable"),
        };
        let alone = |value: u64| {
            crate::queryable_info::read_queryable_info_in(Some(
                &[z64::<WireStorage>(info, value)][..],
            ))
        };
        assert_reads_last("queryable info", read, alone(info_last), alone(info_first));
    }

    /// The Interest (`commons/zenoh-codec/src/network/interest.rs` @ `ext_qos = q;` and
    /// `ext_nodeid = nid;`).
    #[test]
    fn an_interest_reads_a_repeated_extension_by_its_last_entry() {
        let mut interest = crate::interest_build::build_interest_final(1);
        interest.extensions = Some(chain(alloc::vec![
            z64(QOS, 5),
            z64(NODE_ID, 7),
            z64(QOS, 2),
            z64(NODE_ID, 9),
        ]))
        .into();
        crate::ext_nodeid::sync_header_z(&mut interest.header, true);
        let wire = interest.wire();
        let messages = parse_frame_payload(&wire).expect("the Interest decodes");
        let [NetworkMessage::Interest(held)] = messages.as_slice() else {
            panic!("the wire is one Interest");
        };
        let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire))
            .expect("the Interest decodes where it lies");
        let envelope = HeldList::entries(&held.extensions).expect("the Interest holds its chain");
        let alone_qos =
            |value: u64| crate::declare_ext_qos::read_qos_of(&[z64::<WireStorage>(QOS, value)]);
        for both in [
            crate::declare_ext_qos::read_qos_of(envelope),
            crate::declare_ext_qos::read_qos_of(walked(view.extensions.as_option())),
        ] {
            assert_reads_last("interest qos", both, alone_qos(2), alone_qos(5));
        }
        for both in [
            read_z64_of(envelope, NODE_ID),
            read_z64_of(walked(view.extensions.as_option()), NODE_ID),
        ] {
            assert_reads_last("interest node id", both, Some(9), Some(7));
        }
    }

    /// A message's readings a participant may act on: the batch decode held and judged as a batch,
    /// and the record walk that lends each record where its frame lies.
    #[cfg(all(feature = "rx-push", feature = "rx-response"))]
    fn refusals(wire: &[u8]) -> [Result<(), crate::parse_error::InboundParseError>; 2] {
        use super::for_each_record;
        let held = parse_frame_payload(wire)
            .expect("the record decodes")
            .iter()
            .find_map(|message| {
                message
                    .ext_admission(crate::ext_admit::ChainRules::BUILD)
                    .refusal()
            })
            .map_or(Ok(()), Err);
        let mut handed = 0usize;
        let walked = for_each_record(crate::ext_admit::ChainRules::BUILD, wire, |_| handed += 1);
        assert!(
            walked.is_ok() || handed == 0,
            "a refused record is not handed over"
        );
        [held, walked]
    }

    /// A declared extension whose LAST entry its reader refuses refuses the whole message on every
    /// reading, where it was read as absent: upstream reads each entry with the extension's reader
    /// and propagates what that reader refuses (`commons/zenoh-codec/src/network/push.rs` @
    /// `let (t, ext): (ext::TimestampType, bool) = eodec.read(&mut *reader)?;`,
    /// `commons/zenoh-codec/src/network/request.rs` @ `_ => return Err(DidntRead),`,
    /// `commons/zenoh-codec/src/zenoh/mod.rs` @ `let sn: u32 = self.codec.read(&mut *reader)?;`).
    /// The same message with that entry well formed is admitted on every reading.
    // The walk reads a Push only with `rx-push` and a Response only with `rx-response`.
    #[cfg(all(feature = "rx-push", feature = "rx-response"))]
    #[test]
    fn a_malformed_last_entry_refuses_the_message_on_every_reading() {
        use crate::ext_header::ext_eid;
        use crate::parse_error::InboundParseError::MalformedExt;
        use crate::query_mode::TARGET_EXT_HEADER as TARGET;
        // `pub type Timestamp = zextzbuf!(0x2, false);`
        const TIMESTAMP: u8 = 0x42;
        // A timestamp is a time, the length of an id and the id; an id cut short is no id.
        let (stamp_good, stamp_cut) = ([0x05, 0x01, 0x01], [0x05, 0x02, 0x01]);
        let push = |last: &[u8]| {
            let mut push = crate::push_build::build_push_del_literal("k").expect("a literal del");
            push.extensions = Some(chain(alloc::vec![
                zbuf(TIMESTAMP, &stamp_good),
                zbuf(TIMESTAMP, last),
            ]))
            .into();
            crate::ext_nodeid::sync_header_z(&mut push.header, true);
            push.wire()
        };
        // A Request's target is 0, 1 or 2.
        let request = |last: u64| {
            let mut request = crate::request_build::build_request_query(
                1,
                crate::wire_key::WireKey::literal("k").expect("a literal key"),
            )
            .expect("a query request");
            request.extensions = Some(chain(alloc::vec![z64(TARGET, 1), z64(TARGET, last)])).into();
            crate::ext_nodeid::sync_header_z(&mut request.header, true);
            request.wire()
        };
        // A source info is a zid, an entity id and a sequence number; one cut short has none.
        let sinfo_good = source_info(2);
        let sinfo_cut = &sinfo_good[..sinfo_good.len() - 1];
        let response = |last: &[u8]| {
            let mut response = crate::response_build::build_response_err(
                1,
                crate::wire_key::WireKey::literal("k").expect("a literal key"),
                b"e",
            )
            .expect("an err response");
            match &mut response.body {
                crate::wire::ResponseOwnedVariant::CodecZenohErr(err) => {
                    err.extensions = Some(chain(alloc::vec![
                        zbuf(SOURCE_INFO, &source_info(1)),
                        zbuf(SOURCE_INFO, last),
                    ]))
                    .into();
                    crate::ext_nodeid::sync_header_z(&mut err.header, true);
                }
                _ => panic!("an err response carries an Err"),
            }
            response.wire()
        };
        let cases = [
            (
                "push timestamp",
                push(&stamp_good),
                push(&stamp_cut),
                TIMESTAMP,
            ),
            ("request target", request(2), request(3), ext_eid(TARGET)),
            (
                "err source info",
                response(&sinfo_good),
                response(sinfo_cut),
                SOURCE_INFO,
            ),
        ];
        for (what, good, bad, eid) in cases {
            if what == "request target" && !cfg!(feature = "rx-request") {
                // The walk refuses the kind by name, whatever the entry.
                continue;
            }
            assert_eq!(
                refusals(&good),
                [Ok(()); 2],
                "{what}: the well-formed control"
            );
            assert_eq!(refusals(&bad), [Err(MalformedExt { eid }); 2], "{what}");
        }
    }

    /// The shape of a chain as its readers see it: each entry's identity and body, in order, the
    /// chain flag aside.
    fn shape<E: crate::ext_view::ExtEntryView>(
        entries: &[E],
    ) -> Vec<(u8, Option<Vec<u8>>, Option<u64>)> {
        entries
            .iter()
            .map(|e| {
                // A Query's value is read as its fields: its payload stands for its body here.
                let body = e
                    .plain_zbuf()
                    .or_else(|| e.value_parts().map(|value| value.payload));
                (e.eid(), body.map(<[u8]>::to_vec), e.zint())
            })
            .collect()
    }

    /// What a router routes of a message whose chains repeat a declared extension is the message
    /// upstream's decoder makes of it (`super::as_routed`): each declared extension
    /// once, as its last entry, the order of the rest kept. An extension a body does not declare
    /// is kept as often as it came, as upstream's body decoder keeps each
    /// (`commons/zenoh-codec/src/zenoh/del.rs` @ `ext_unknown.push(u);`), and a Query's value
    /// is its last. A message that repeats nothing is routed as it came.
    #[test]
    fn a_routed_message_holds_a_repeated_declared_extension_once_as_its_last_entry() {
        use super::as_routed;
        use crate::ext_header::body_eid::PUT_ATTACHMENT;
        // A ZBuf of id 0xA, which no Del declares.
        const UNKNOWN: u8 = 0x4A;
        let decoded = |wire: Vec<u8>| {
            let mut messages = parse_frame_payload(&wire).expect("the record decodes");
            assert_eq!(messages.len(), 1);
            messages.remove(0)
        };
        let (sinfo_first, sinfo_last) = (source_info(1), source_info(2));

        let mut push = crate::push_build::build_push_del_literal("k").expect("a literal del");
        push.extensions = Some(chain(alloc::vec![
            z64(QOS, 5),
            z64(NODE_ID, 7),
            z64(QOS, 2)
        ]))
        .into();
        crate::ext_nodeid::sync_header_z(&mut push.header, true);
        match &mut push.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgDel(del) => {
                del.extensions = Some(chain(alloc::vec![
                    zbuf(SOURCE_INFO, &sinfo_first),
                    zbuf(UNKNOWN, b"u1"),
                    zbuf(DEL_ATTACHMENT, b"first"),
                    zbuf(SOURCE_INFO, &sinfo_last),
                    zbuf(UNKNOWN, b"u2"),
                    zbuf(DEL_ATTACHMENT, b"last"),
                ]))
                .into();
                crate::ext_nodeid::sync_header_z(&mut del.header, true);
            }
            _ => panic!("a literal del carries a Del"),
        }
        let Some(NetworkMessage::Push(routed)) = as_routed(&decoded(push.wire())) else {
            panic!("a Push that repeats an extension is routed as another Push");
        };
        let envelope: [ExtEntryOwned<WireStorage>; 2] = [z64(NODE_ID, 7), z64(QOS, 2)];
        assert_eq!(
            shape(routed.extensions.entries().expect("a chain")),
            shape(&envelope)
        );
        let body: [ExtEntryOwned<WireStorage>; 4] = [
            zbuf(UNKNOWN, b"u1"),
            zbuf(SOURCE_INFO, &sinfo_last),
            zbuf(UNKNOWN, b"u2"),
            zbuf(DEL_ATTACHMENT, b"last"),
        ];
        match &routed.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgDel(del) => {
                assert_eq!(
                    shape(del.extensions.entries().expect("a chain")),
                    shape(&body)
                )
            }
            _ => panic!("the routed Push carries the Del"),
        }
        let again = decoded(routed.wire());
        assert!(
            as_routed(&again).is_none(),
            "the routed Push encodes, decodes and repeats nothing"
        );

        let mut put = crate::push_build::build_push_literal("k", b"v").expect("a literal put");
        match &mut put.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgPut(p) => crate::put_payload::set_chain(
                p,
                [
                    zbuf(PUT_ATTACHMENT, b"first"),
                    zbuf(PUT_ATTACHMENT, b"last"),
                ],
            )
            .expect("two entries are within the bound"),
            _ => panic!("a literal put carries a Put"),
        }
        let Some(NetworkMessage::Push(routed)) = as_routed(&decoded(put.wire())) else {
            panic!("a Put that repeats its attachment is routed as another Push");
        };
        let attachment: [ExtEntryOwned<WireStorage>; 1] = [zbuf(PUT_ATTACHMENT, b"last")];
        match &routed.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgPut(p) => {
                assert_eq!(shape(crate::put_payload::chain(p)), shape(&attachment))
            }
            _ => panic!("the routed Push carries the Put"),
        }

        let entry = |header: u8, bytes: &[u8]| {
            crate::ext_view::query_ext_from_generic(zbuf::<WireStorage>(header, bytes))
                .expect("a test's entry is an entry of the Query's chain")
        };
        let mut request = crate::request_build::build_request_query(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .expect("a query request");
        request.extensions = Some(chain(alloc::vec![z64(QOS, 5), z64(QOS, 2)])).into();
        crate::ext_nodeid::sync_header_z(&mut request.header, true);
        match &mut request.body {
            crate::wire::RequestOwnedVariant::CodecZenohQuery(query) => {
                query.extensions = Some(
                    crate::held_list::lawful(chain(alloc::vec![
                        entry(SOURCE_INFO, &sinfo_first),
                        entry(QUERY_VALUE, &[0x00, b'a']),
                        entry(QUERY_ATTACHMENT, b"a"),
                        entry(QUERY_VALUE, &[0x00, b'b']),
                    ]))
                    .expect("a chain with no shared-memory marker follows its law"),
                )
                .into();
                crate::ext_nodeid::sync_header_z(&mut query.header, true);
            }
            _ => panic!("a query request carries a Query"),
        }
        let Some(NetworkMessage::Request(routed)) = as_routed(&decoded(request.wire())) else {
            panic!("a Request that repeats an extension is routed as another Request");
        };
        let qos: [ExtEntryOwned<WireStorage>; 1] = [z64(QOS, 2)];
        assert_eq!(
            shape(routed.extensions.entries().expect("a chain")),
            shape(&qos)
        );
        let query = [
            entry(SOURCE_INFO, &sinfo_first),
            entry(QUERY_ATTACHMENT, b"a"),
            entry(QUERY_VALUE, &[0x00, b'b']),
        ];
        match &routed.body {
            crate::wire::RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(
                    shape(q.extensions.entries().expect("a chain")),
                    shape(&query)
                )
            }
            _ => panic!("the routed Request carries the Query"),
        }

        let plain = crate::push_build::build_push_literal("k", b"v").expect("a literal put");
        assert!(
            as_routed(&decoded(plain.wire())).is_none(),
            "a message that repeats nothing is routed as it came"
        );
    }

    /// An extension of id 0xB, a z64 and not mandatory, which no network envelope, declaration or
    /// zenoh body declares, upstream or wz.
    const UNDECLARED: u8 = 0x2B;

    /// The one message `wire` holds, as the receive path holds it.
    fn one_message(wire: &[u8]) -> NetworkMessage {
        let mut messages = parse_frame_payload(wire).expect("the record decodes");
        assert_eq!(messages.len(), 1, "the wire is one message");
        messages.remove(0)
    }

    /// A router forwards exactly the extensions a message's kind declares
    /// (`super::as_routed`): on a Push, a Request, a Response, a Declare and its declaration and
    /// an Interest, an entry of an extension the envelope or the declaration does not declare is
    /// dropped and the declared one beside it is kept, as upstream's readers skip the one and
    /// read the other (`commons/zenoh-codec/src/network/push.rs` @
    /// `has_ext = extension::skip(reader, "Push", ext)?;`). An undeclared entry a zenoh body
    /// carries is kept, as upstream's body readers hold it. Each routed message encodes, decodes
    /// and is then routed as it came. Turned red by `routing_drops_at` keeping an undeclared
    /// entry on an envelope or a declaration, or dropping one on a zenoh body.
    #[test]
    fn a_routed_message_carries_only_the_extensions_its_kind_declares() {
        use super::as_routed;

        let mut push = crate::push_build::build_push_literal("k", b"v").expect("a literal put");
        push.extensions = Some(chain(alloc::vec![z64(UNDECLARED, 1), z64(QOS, 2)])).into();
        crate::ext_nodeid::sync_header_z(&mut push.header, true);
        match &mut push.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgPut(p) => {
                crate::put_payload::set_chain(p, [z64(UNDECLARED, 3)])
                    .expect("one entry is within the bound")
            }
            _ => panic!("a literal put carries a Put"),
        }
        let Some(NetworkMessage::Push(routed)) = as_routed(&one_message(&push.wire())) else {
            panic!("a Push carrying an undeclared extension is routed as another Push");
        };
        let qos: [ExtEntryOwned<WireStorage>; 1] = [z64(QOS, 2)];
        assert_eq!(
            shape(routed.extensions.entries().expect("a chain")),
            shape(&qos),
            "push: the declared QoS alone"
        );
        let kept: [ExtEntryOwned<WireStorage>; 1] = [z64(UNDECLARED, 3)];
        match &routed.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgPut(p) => assert_eq!(
                shape(crate::put_payload::chain(p)),
                shape(&kept),
                "push: the Put keeps the entry it does not declare"
            ),
            _ => panic!("the routed Push carries the Put"),
        }
        assert!(
            as_routed(&one_message(&routed.wire())).is_none(),
            "push: the routed message is routed as it came"
        );

        let mut request = crate::request_build::build_request_query(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .expect("a query request");
        request.extensions = Some(chain(alloc::vec![z64(QOS, 2), z64(UNDECLARED, 1)])).into();
        crate::ext_nodeid::sync_header_z(&mut request.header, true);
        let Some(NetworkMessage::Request(routed)) = as_routed(&one_message(&request.wire())) else {
            panic!("a Request carrying an undeclared extension is routed as another Request");
        };
        assert_eq!(
            shape(routed.extensions.entries().expect("a chain")),
            shape(&qos),
            "request: the declared QoS alone"
        );
        assert!(
            as_routed(&one_message(&routed.wire())).is_none(),
            "request: the routed message is routed as it came"
        );

        let responder = [0x00, 0xAB, 0x07];
        let mut response = crate::response_build::build_response_err(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
            b"e",
        )
        .expect("an err response");
        response.extensions = Some(chain(alloc::vec![
            z64(UNDECLARED, 1),
            zbuf(RESPONDER, &responder),
        ]))
        .into();
        crate::ext_nodeid::sync_header_z(&mut response.header, true);
        match &mut response.body {
            crate::wire::ResponseOwnedVariant::CodecZenohErr(err) => {
                err.extensions = Some(chain(alloc::vec![z64(UNDECLARED, 4)])).into();
                crate::ext_nodeid::sync_header_z(&mut err.header, true);
            }
            _ => panic!("an err response carries an Err"),
        }
        let Some(NetworkMessage::Response(routed)) = as_routed(&one_message(&response.wire()))
        else {
            panic!("a Response carrying an undeclared extension is routed as another Response");
        };
        let responder_alone: [ExtEntryOwned<WireStorage>; 1] = [zbuf(RESPONDER, &responder)];
        assert_eq!(
            shape(routed.extensions.entries().expect("a chain")),
            shape(&responder_alone),
            "response: the declared responder alone"
        );
        let err_kept: [ExtEntryOwned<WireStorage>; 1] = [z64(UNDECLARED, 4)];
        match &routed.body {
            crate::wire::ResponseOwnedVariant::CodecZenohErr(err) => assert_eq!(
                shape(err.extensions.entries().expect("a chain")),
                shape(&err_kept),
                "response: the Err keeps the entry it does not declare"
            ),
            _ => panic!("the routed Response carries the Err"),
        }
        assert!(
            as_routed(&one_message(&routed.wire())).is_none(),
            "response: the routed message is routed as it came"
        );

        let mut undeclare = fx::stamped(fx::declare(fx::undecl_subscriber(1)));
        undeclare.extensions = Some(chain(alloc::vec![z64(UNDECLARED, 1), z64(NODE_ID, 7)])).into();
        crate::ext_nodeid::sync_header_z(&mut undeclare.header, true);
        match &mut undeclare.body {
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohUndeclSubscriber(d) => {
                d.extensions = Some(chain(alloc::vec![
                    crate::declare_ext_keyexpr::build_ext_keyexpr("k").expect("a literal keyexpr"),
                    z64(UNDECLARED, 2),
                ]))
                .into();
                crate::ext_nodeid::sync_header_z(&mut d.header, true);
            }
            _ => panic!("an undeclaration carries its body"),
        }
        let Some(NetworkMessage::Declare(routed)) = as_routed(&one_message(&undeclare.wire()))
        else {
            panic!("a Declare carrying an undeclared extension is routed as another Declare");
        };
        let node_id: [ExtEntryOwned<WireStorage>; 1] = [z64(NODE_ID, 7)];
        assert_eq!(
            shape(routed.extensions.entries().expect("a chain")),
            shape(&node_id),
            "declare: the declared node id alone"
        );
        let wire_expr =
            [crate::declare_ext_keyexpr::build_ext_keyexpr("k").expect("a literal keyexpr")];
        match &routed.body {
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohUndeclSubscriber(d) => {
                assert_eq!(
                    shape(d.extensions.entries().expect("a chain")),
                    shape(&wire_expr),
                    "declare: the undeclaration keeps its declared wire expression alone"
                )
            }
            _ => panic!("the routed Declare carries the undeclaration"),
        }
        assert!(
            as_routed(&one_message(&routed.wire())).is_none(),
            "declare: the routed message is routed as it came"
        );

        let mut interest = crate::interest_build::build_interest_final(1);
        interest.extensions = Some(chain(alloc::vec![z64(QOS, 2), z64(UNDECLARED, 1)])).into();
        crate::ext_nodeid::sync_header_z(&mut interest.header, true);
        let Some(NetworkMessage::Interest(routed)) = as_routed(&one_message(&interest.wire()))
        else {
            panic!("an Interest carrying an undeclared extension is routed as another Interest");
        };
        assert_eq!(
            shape(routed.extensions.entries().expect("a chain")),
            shape(&qos),
            "interest: the declared QoS alone"
        );
        assert!(
            as_routed(&one_message(&routed.wire())).is_none(),
            "interest: the routed message is routed as it came"
        );
    }

    /// The mesh hop limit is an extension wz declares on a Push, so a router routes it as a
    /// declared one: kept beside the declared QoS while the undeclared entry is dropped, and held
    /// once, as its last entry, when the chain repeats it. Turned red by `wz_declared` leaving the
    /// hop limit out, which hands the next node of a mesh a fresh budget.
    #[test]
    fn a_routed_push_keeps_the_mesh_hop_limit_wz_declares() {
        use crate::push_routing_context::{read_push_hoplimit, HOPLIMIT_EXT_HEADER};
        let mut push = crate::push_build::build_push_literal("k", b"v").expect("a literal put");
        push.extensions = Some(chain(alloc::vec![
            z64(HOPLIMIT_EXT_HEADER, 4),
            z64(UNDECLARED, 1),
            z64(QOS, 2),
            z64(HOPLIMIT_EXT_HEADER, 3),
        ]))
        .into();
        crate::ext_nodeid::sync_header_z(&mut push.header, true);
        let Some(NetworkMessage::Push(routed)) = super::as_routed(&one_message(&push.wire()))
        else {
            panic!("a Push carrying an undeclared extension is routed as another Push");
        };
        let expected: [ExtEntryOwned<WireStorage>; 2] = [z64(QOS, 2), z64(HOPLIMIT_EXT_HEADER, 3)];
        assert_eq!(
            shape(routed.extensions.entries().expect("a chain")),
            shape(&expected),
            "the QoS and the last hop limit, the undeclared entry gone"
        );
        assert_eq!(read_push_hoplimit(&routed), Some(3));
    }

    /// A chain that carries only extensions its message does not declare is routed as no chain,
    /// and the message's extension flag says so: a declaration that declares none and an Interest
    /// each leave with no extension, encode, and decode with none. Turned red by
    /// `drop_for_routing` leaving the header's extension flag set over an emptied chain, or by
    /// `routing_drops_at` keeping the entry.
    #[test]
    fn a_chain_of_undeclared_extensions_alone_is_routed_as_no_chain() {
        use super::as_routed;
        use crate::ext_nodeid::MESSAGE_FLAG_Z;

        let mut subscriber = fx::stamped(fx::declare(fx::decl_subscriber(1, 0, Some("k"))));
        match &mut subscriber.body {
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => {
                d.extensions = Some(chain(alloc::vec![z64(UNDECLARED, 2)])).into();
                crate::ext_nodeid::sync_header_z(&mut d.header, true);
            }
            _ => panic!("a subscriber declaration carries its body"),
        }
        let Some(NetworkMessage::Declare(routed)) = as_routed(&one_message(&subscriber.wire()))
        else {
            panic!("a declaration carrying an undeclared extension is routed as another Declare");
        };
        match &routed.body {
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => {
                assert!(
                    d.extensions.is_none(),
                    "the declaration leaves with no chain"
                );
                assert_eq!(d.header & MESSAGE_FLAG_Z, 0, "and says it carries none");
            }
            _ => panic!("the routed Declare carries the declaration"),
        }
        let NetworkMessage::Declare(again) = one_message(&routed.wire()) else {
            panic!("the routed Declare decodes as a Declare");
        };
        match &again.body {
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => {
                assert!(
                    d.extensions.is_none(),
                    "the declaration decodes with no chain"
                )
            }
            _ => panic!("the decoded Declare carries the declaration"),
        }

        let mut interest = crate::interest_build::build_interest_final(1);
        interest.extensions = Some(chain(alloc::vec![z64(UNDECLARED, 1)])).into();
        crate::ext_nodeid::sync_header_z(&mut interest.header, true);
        let Some(NetworkMessage::Interest(routed)) = as_routed(&one_message(&interest.wire()))
        else {
            panic!("an Interest carrying an undeclared extension is routed as another Interest");
        };
        assert!(
            routed.extensions.is_none(),
            "the Interest leaves with no chain"
        );
        assert_eq!(
            routed.header & MESSAGE_FLAG_Z,
            0,
            "and says it carries none"
        );
        let NetworkMessage::Interest(again) = one_message(&routed.wire()) else {
            panic!("the routed Interest decodes as an Interest");
        };
        assert!(
            again.extensions.is_none(),
            "the Interest decodes with no chain"
        );
    }

    /// A message whose only undeclared entry rides a zenoh body is routed as it came: the body
    /// keeps the entry, and nothing else is dropped. Turned red by `routing_drops_at` dropping an
    /// entry a zenoh body does not declare.
    #[test]
    fn an_undeclared_extension_on_a_zenoh_body_alone_is_routed_as_it_came() {
        let mut push = crate::push_build::build_push_literal("k", b"v").expect("a literal put");
        match &mut push.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgPut(p) => {
                crate::put_payload::set_chain(p, [z64(UNDECLARED, 3)])
                    .expect("one entry is within the bound")
            }
            _ => panic!("a literal put carries a Put"),
        }
        assert!(
            super::as_routed(&one_message(&push.wire())).is_none(),
            "a Put's undeclared entry is forwarded as it came"
        );
    }
}

/// The question the walk asks of each record before it is lent, in a build that keeps a group
/// member's declarations (`multicast-declarations`), whether or not it strips a namespace.
#[cfg(all(
    test,
    feature = "multicast-declarations",
    feature = "rx-push",
    feature = "rx-control"
))]
mod declared_ingress_tests {
    use super::*;

    /// An ingress that refuses every Declare, counting the ones it is asked about.
    struct RefusesDeclares(usize);

    impl crate::lent_ingress::LentIngress for RefusesDeclares {
        fn declare(&mut self, _declare: &mut wz_codecs::declare::DeclareView<'_>) -> bool {
            self.0 += 1;
            false
        }
    }

    /// A frame of a Declare and a Push: the walk asks its ingress of the Declare, which it refuses,
    /// and hands the Push on. Turned red by a walk of this build that asks no ingress of a record.
    #[test]
    fn a_walk_of_a_declarations_build_asks_its_ingress_of_each_record() {
        let declare = wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohUndeclSubscriber(
                wz_codecs::lent::UndeclSubscriber {
                    id: 9,
                    ..Default::default()
                },
            ),
            ..Default::default()
        }
        .encode_to_vec();
        let push = crate::push_build::build_push_literal("a/1", b"v")
            .expect("a literal put")
            .encode_to_vec();
        let payload = [declare, push].concat();
        let mut ingress = RefusesDeclares(0);
        let mut taken = 0usize;
        let result = walk_each_record(
            crate::ext_admit::ChainRules::BUILD,
            &payload,
            &mut |_: WalkedRecord<'_, '_>| {
                taken += 1;
                Ok(())
            },
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut |_: &RecordClass<'_>| {},
            Some(&mut ingress),
        );
        assert!(result.is_ok());
        assert_eq!(
            (ingress.0, taken),
            (1, 1),
            "the Declare asked and dropped, the Push handed on"
        );
    }
}
