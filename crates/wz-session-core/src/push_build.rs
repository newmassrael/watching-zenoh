// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Outbound pub/sub `Push` network-message builders.
//!
//! The `build_push_*` family constructs the `PushOwned` codec struct for
//! the four publish shapes (literal / DECLARE-aliased keyexpr × Put / Del)
//! plus their metadata-bearing `_with_meta` counterparts (timestamp,
//! encoding, source_info, attachment, qos). Pure wz-codecs constructors —
//! no runtime / no FSM coupling; the transport-`Frame` envelope is applied
//! separately by `frame_encode::encode_frame_with_push`.
//!
//! Hoisted from `wz-runtime-tokio::session_glue` so both runtime profiles
//! share one Push-builder SSOT — the MCU `#![no_std]` profile cannot
//! depend on the tokio crate. Owned `Vec` output, so alloc-gated; the
//! whole module is `codec-push`-gated at the `lib.rs` declaration, and the
//! per-field metadata branches are further gated on their `pubsub-*`
//! features so an arbitrary publish subset carries only the encode paths
//! it composes.

use alloc::vec::Vec;

use sce_forge_runtime::codec::{Bounded, CodecError};
use wz_codecs::wire_const;

// R3011 — every part of a message built here is spelled at the wire profile
// (`crate::wire`), because the builders' output is both encoded and dispatched
// to local subscribers, and the dispatch takes the message type a receive path
// hands up.
use crate::wire::parts::{
    ExtEntryOwned, MsgDelOwned, MsgPutOwned, WireexprLocalOwned, WireexprOwned,
    WireexprOwnedVariant,
};
use crate::wire::{PushOwned, PushOwnedVariant};

use crate::held_list::GrowableList;
use crate::metadata::PushMetadata;

#[cfg(feature = "pubsub-source-info")]
use crate::source_info_ext::encode_source_info_ext_entry;
// R311y308 — `ExtEntryOwnedVariant` is named by the QoS (ZInt) construction
// branch ONLY, so the import follows `pubsub-qos` alone.
//
// The pre-y308 gate was `any(pubsub-source-info, <the QoS trio>)` with a
// comment claiming source_info names the variant too. That went stale at
// R311ek, which moved the source_info full-entry construction behind
// `encode_source_info_ext_entry` (source_info now receives a finished
// `ExtEntryOwned` and never names the variant). The stale union broke
// `pubsub-source-info` ON + `pubsub-qos` OFF with an unused import — a
// subset no lane built until Layer C1bj surfaced it. Same class as the
// `alloc::vec::Vec` gate in `pubsub.rs`: an import gate that encodes
// *which cfg arm happens to name a type* drifts the moment that arm is
// refactored, and only an unbuilt subset pays.
#[cfg(any(feature = "pubsub-qos", feature = "group-link-once"))]
use crate::wire::parts::ExtEntryOwnedVariant;
#[cfg(any(feature = "pubsub-qos", feature = "group-link-once"))]
use wz_codecs::ext_zint::ExtZint;

/// A Push's extension chain, or its body's, as the codec's field holds it: the
/// protocol bounds a chain by nothing, so the field's bound is `usize::MAX` and
/// at least one entry. Named here rather than inferred because some builders
/// only take the list out of it (`into_inner`), which gives the bound nothing to
/// be inferred from.
type ExtChain<L> = Bounded<L, { usize::MAX }, 1>;

/// R121e — build a `Push` network-message with a literal keyexpr
/// (id=0 + inline suffix) and a `Put` body carrying `value` as
/// payload bytes.
///
/// Wire-spec sourcing:
///
/// * `WireexprLocal { id: 0, suffix: Some(s) }` encodes as "the
///   keyexpr IS the literal string `s`, no DECLARE alias
///   indirection". `id = 0` is the Zenoh sentinel for "no
///   declared mapping" (zenoh-pico
///   `include/zenoh-pico/api/types.h::_z_keyexpr_set_no_id` path);
///   zenoh-pico's session-receive resolver
///   (`_z_session_recv_push`) treats id=0 + suffix=Some as the
///   literal-keyexpr path with no table lookup. This is the
///   simplest publisher shape — DECLARE-aliased Push (id != 0,
///   prior DeclKexpr to assign id → suffix) is a follow-up
///   optimisation for repeated-keyexpr traffic and is not on the
///   AP MVP critical path.
///
/// * `Push.header` carries:
///   - bits 0..4: MID = `N_MID_PUSH` (0x1D, network.h:34).
///   - bit 5:     `N` flag = 1 (suffix carrier present).
///   - bit 6:     `M` flag — derived from the WireexprLocal arm
///     at encode time (push.rs:189 `_derived_header`); MUST NOT
///     be set here.
///   - bit 7:     `Z` flag = 0 (no Push-level extensions for the
///     MVP path).
///
/// * `MsgPut` body carries:
///   - `header` = 0x01 (msg_put MID, no timestamp / encoding /
///     ext flags — payload-only Put per network.c:118).
///   - `payload_len` = `value.len()` VLE-encoded.
///   - `payload` = the application bytes.
///
/// Pure builder — no I/O, no FSM state coupling. Mirrors the
/// shape of `encode_init` / `encode_open` / `encode_close`.
///
/// R311h — gated on `codec-push` (return type is the gated
/// `wz_codecs::push::Push`; principled exemption from the
/// signature-stability sweep per `feedback_signature_stability`).
pub fn build_push_literal(keyexpr_suffix: &str, value: &[u8]) -> Result<PushOwned, CodecError> {
    Ok(PushOwned {
        // `N_MID_PUSH | M | N`: the key is a literal in the sender's mapping.
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | 0x20,
        keyexpr: literal_wireexpr(keyexpr_suffix)?,
        extensions: Default::default(),
        // The bare Put header, no optional field, the application bytes in the
        // inline payload layout.
        body: PushOwnedVariant::CodecZenohMsgPut(crate::put_payload::inline(value)?),
    })
}

/// Build a literal (`id == 0`) keyexpr `Wireexpr` carrying `suffix` verbatim —
/// the un-aliased wire form [`build_push_literal`] embeds, factored out as the
// `literal_wireexpr` (the SSOT literal-`Wireexpr` constructor) was relocated to
// the codec-agnostic [`wireexpr_build`](crate::wireexpr_build) module so the
// Request forward path can reuse it without the Push codec. Re-exported so the
// Push builders below (and any external `push_build::literal_wireexpr` caller)
// keep working unchanged.
pub use crate::wireexpr_build::literal_wireexpr;

/// Re-express a `Push`'s keyexpr as the literal `suffix` (c3c-3 B1 normalize):
/// set the keyexpr to a literal ([`literal_wireexpr`]) AND the header's `N`
/// (suffix-present, `0x20`) bit, which a literal keyexpr always carries. The two
/// MUST stay in sync — a clear `N` bit with a suffix-bearing wireexpr drops the
/// peer's decoder into an offset-shifted read of the following `MsgPut` header.
/// The linkstate forwarder calls this on the outbound carrier so a downstream
/// link (no shared alias table) receives a self-contained literal Push, even
/// when the inbound was a pure-aliased Push whose `N` bit was clear.
pub fn set_push_keyexpr_literal(push: &mut PushOwned, suffix: &str) -> Result<(), CodecError> {
    crate::wireexpr_build::set_literal_keyexpr_fields(&mut push.keyexpr, &mut push.header, suffix)
}

/// The `M` flag of a Push header ([`crate::wireexpr_build::MAPPING_FLAG`]): every builder here names
/// its key in the sender's mapping.
const FLAG_PUSH_M: u8 = crate::wireexpr_build::MAPPING_FLAG;

/// R121g — build a `Push` network-message that references a peer-
/// declared keyexpr mapping. Mirror of [`build_push_literal`] for
/// the DECLARE-aliased path: instead of carrying the full literal
/// suffix on every Push, the publisher first sends a
/// `Declare(DeclKexpr)` (via `build_declare_kexpr` / the
/// `send_declare_keyexpr` action) that registers `id` → "demo/test",
/// then emits subsequent Pushes carrying only that `id` (and
/// optionally a per-Push suffix appended to the declared prefix).
///
/// Wire-spec sourcing:
///
/// * `WireexprLocal { id: N, suffix: None }` — pure aliased Push.
///   The peer (z_sub) consults its keyexpr table built from prior
///   inbound `DeclKexpr` records (zenoh-pico's
///   `_z_session_recv_declaration` path) and resolves `id=N` to the
///   declared keyexpr. This is the bandwidth-efficient shape for
///   repeated-keyexpr publishers.
///
/// * `WireexprLocal { id: N, suffix: Some(s) }` — composite. The
///   peer concatenates its declared prefix with `s` to form the
///   effective keyexpr. Used when one DECLARE establishes a prefix
///   (e.g. `myhouse/sensors/`) and many publishers add per-sensor
///   suffixes (`temp`, `humidity`) without redeclaring.
///
/// Panics if `mapping_id == 0` — id zero is the literal-keyexpr
/// sentinel (`build_push_literal`'s arm). The split keeps the two
/// shapes apart at the API surface so a caller cannot silently
/// invert them.
pub fn build_push_aliased(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    value: &[u8],
) -> Result<PushOwned, CodecError> {
    assert!(
        mapping_id != 0,
        "build_push_aliased requires a non-zero mapping id; use build_push_literal for id=0",
    );
    let suffix_len = suffix.map(|s| s.len() as u64);
    let suffix_string = suffix.map(crate::wire::wire_string).transpose()?;
    // Push.header.N (bit 5, 0x20) is the "suffix carrier present"
    // flag: set when the WireexprLocal carries a non-None suffix,
    // clear for a pure-aliased Push (`suffix=None`). The peer's
    // wireexpr decoder reads this bit to decide whether to expect
    // `VLE(suffix_len) + suffix bytes` after the id; an out-of-sync
    // N flag drops the codec into an offset-shifted read of the
    // following MsgPut header, which the peer surfaces as
    // `Unknown message type received` (zenoh-pico
    // `_z_network_message_decode` MID switch on a stale byte).
    let n_flag = if suffix.is_some() { 0x20u8 } else { 0x00u8 };
    Ok(PushOwned {
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | n_flag,
        keyexpr: WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: mapping_id,
                suffix_len: suffix_len.into(),
                suffix: suffix_string.into(),
            }),
        },
        extensions: Default::default(),
        body: PushOwnedVariant::CodecZenohMsgPut(crate::put_payload::inline(value)?),
    })
}

/// R219 — build a literal-keyexpr `Push` whose body is a `MsgDel`
/// (delete-keyexpr signal) instead of `MsgPut`. Mirror of
/// [`build_push_literal`] for the deletion-of-resource path that
/// zenoh-pico emits on `z_delete` (`vendor/zenoh-pico/src/api/api.c`
/// `z_delete` → `_z_write` with `Z_SAMPLE_KIND_DELETE`).
///
/// Wire-shape differences from [`build_push_literal`]:
///
/// * `MsgDel` body carries:
///   - `header` = 0x02 (msg_del MID, no timestamp / ext flags
///     — payload-less Del per network.c:118 mapping table).
///   - No `payload_len` / `payload` fields — `MsgDel` is a marker
///     message; the keyexpr identifies the resource being deleted.
/// * Push.header N flag (0x20) is set the same as the literal-keyexpr
///   Put path, and so is the M flag of its WireexprLocal key.
///
/// Subscriber-side observation: zenoh-pico's `_z_trigger_subscriptions`
/// fires the registered callback with `z_sample_kind = DELETE`. The
/// stock `z_sub` example does not surface the kind in its printout
/// (only the keyexpr + payload), so an integration test against
/// `z_sub` sees the Del as a `Received` line with an empty value
/// substring — distinguishable from a Put-with-empty-value only by
/// the wz-side codec round-trip witness.
pub fn build_push_del_literal(keyexpr_suffix: &str) -> Result<PushOwned, CodecError> {
    let suffix_len = keyexpr_suffix.len() as u64;
    Ok(PushOwned {
        // `N_MID_PUSH | M | N`: the literal Put path's header. Identical
        // header shape to the Put path; only the inner body MID
        // (0x02 vs 0x01) and the absence of payload bytes differ
        // on the wire.
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | 0x20,
        keyexpr: WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: 0,
                suffix_len: Some(suffix_len).into(),
                suffix: Some(crate::wire::wire_string(keyexpr_suffix)?).into(),
            }),
        },
        extensions: Default::default(),
        body: PushOwnedVariant::CodecZenohMsgDel(MsgDelOwned {
            header: 0x02,
            timestamp: Default::default(),
            extensions: Default::default(),
        }),
    })
}

/// R311qd — re-key a `Push` for forwarding to a peer that has no expr-id
/// mapping for the source's keyexpr (the router data-plane re-literalization,
/// `crate::routing`). If the Push already carries a literal (`id == 0`)
/// keyexpr it is decodable by any peer as-is and returned verbatim (body +
/// metadata preserved, exact bytes); otherwise it is cloned and re-keyed to
/// `keyexpr` as a literal (`id == 0`), preserving the Put/Del body and setting
/// the Push N flag.
///
/// This is the wire-layer SSOT for that operation: the literal-keyexpr
/// construction and the N-flag bit live here next to [`build_push_literal`]
/// (the only other place that builds a literal-keyexpr Push header), so the
/// routing kernel that forwards stays free of wire-format knowledge.
pub fn reliteralize_push(push: &PushOwned, keyexpr: &str) -> Result<PushOwned, CodecError> {
    // Already literal → any peer decodes it without a mapping; forward verbatim.
    if push_keyexpr_is_literal(push) {
        return Ok(push.clone());
    }
    let mut fwd = push.clone();
    fwd.keyexpr = WireexprOwned {
        body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
            id: 0,
            suffix_len: Some(keyexpr.len() as u64).into(),
            suffix: Some(crate::wire::wire_string(keyexpr)?).into(),
        }),
    };
    // Push.header N flag (0x20, "suffix carrier present") — set because the
    // re-literalized keyexpr now carries a suffix (an aliased source had it
    // clear). The same header bits `build_push_literal` sets, M with them: the key is now
    // a literal in the sender's mapping.
    fwd.header |= FLAG_PUSH_M | 0x20;
    Ok(fwd)
}

/// Whether a Push's keyexpr is a literal (`id == 0`) — decodable by any peer
/// without an expr-id mapping. The forward fast-path predicate for
/// [`reliteralize_push`].
fn push_keyexpr_is_literal(push: &PushOwned) -> bool {
    match &push.keyexpr.body {
        WireexprOwnedVariant::WireexprLocal(arm) => arm.id == 0,
        WireexprOwnedVariant::WireexprNonlocal(arm) => arm.id == 0,
    }
}

/// R219 — build a DECLARE-aliased `Push` whose body is `MsgDel`.
/// Mirror of [`build_push_aliased`] for the deletion path. Same
/// aliased-keyexpr precondition as the Put variant: the peer must
/// have absorbed a `Declare(DeclKexpr(mapping_id, ...))` earlier
/// so its keyexpr table can resolve the id.
///
/// Panics if `mapping_id == 0` — id zero is the literal-keyexpr
/// sentinel ([`build_push_del_literal`]'s arm). The split keeps
/// the two shapes apart at the API surface so a caller cannot
/// silently invert them.
pub fn build_push_del_aliased(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
) -> Result<PushOwned, CodecError> {
    assert!(
        mapping_id != 0,
        "build_push_del_aliased requires a non-zero mapping id; use build_push_del_literal for id=0",
    );
    let suffix_len = suffix.map(|s| s.len() as u64);
    let suffix_string = suffix.map(crate::wire::wire_string).transpose()?;
    // Same N-flag derivation as build_push_aliased: bit 5 set when
    // a per-Push suffix tail is present, cleared for the
    // pure-aliased shape. The flag has identical decoder semantics
    // regardless of the inner body MID (Put vs Del).
    let n_flag = if suffix.is_some() { 0x20u8 } else { 0x00u8 };
    Ok(PushOwned {
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | n_flag,
        keyexpr: WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: mapping_id,
                suffix_len: suffix_len.into(),
                suffix: suffix_string.into(),
            }),
        },
        extensions: Default::default(),
        body: PushOwnedVariant::CodecZenohMsgDel(MsgDelOwned {
            header: 0x02,
            timestamp: Default::default(),
            extensions: Default::default(),
        }),
    })
}

/// R2370 — which push body an extension chain is being built for.
///
/// The two bodies agree on the `source_info` ext id (0x01) and disagree on the
/// attachment's, so a shared builder cannot infer it. The caller states the
/// BODY — a fact it always knows — and the wire id stays a detail of the
/// gated branch that emits it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PushBodyKind {
    Put,
    Del,
}

/// R233 — build the body-level extension chain (`source_info` +
/// `attachment`) for a `MsgPut` or `MsgDel`. Returns `None` when
/// both fields are absent so the caller can leave
/// `MsgPut.extensions` / `MsgDel.extensions` as `None` and avoid
/// emitting an empty `<u8;ZBuf>` chain. Z chain-continuation flags
/// on the produced entries are NOT pre-set — the SCE-emitted
/// `MsgPut::encode` / `MsgDel::encode` iterate the chain and the
/// surrounding wire serializer applies the Z bit at the right
/// position via the per-entry codec emit.
/// R2370 — `body` is a PARAMETER because the two push bodies do not share one
/// attachment ext id. Upstream declares the Put body's attachment at 0x03
/// (`commons/zenoh-protocol/src/zenoh/put.rs` @ `pub type Attachment`) and the
/// Del body's at 0x02
/// (`commons/zenoh-protocol/src/zenoh/del.rs` @ `pub type Attachment`);
/// this function is reached by both, and hardcoding the
/// Put id here is what made wz emit a Del attachment zenoh reads as
/// `ext_unknown`. The reply path already distinguished them
/// (`response_build.rs`); the push path did not, and nothing pinned it because
/// the two ids encode identically.
///
/// The caller names the BODY, not the id, so the `attachment` module — which
/// is gated on `attachment-bytes` — is referenced only inside the
/// `pubsub-attachment` branch below. Passing the id in from the call sites
/// instead put `crate::attachment::…` in ungated position and broke every
/// build without the feature (`wz-capture`, `wz-session-lwip`).
#[cfg_attr(not(feature = "pubsub-attachment"), allow(unused_variables))]
fn build_body_extensions<L: GrowableList<ExtEntryOwned>>(
    source_info: Option<&crate::sample::SourceInfo>,
    attachment: Option<&[u8]>,
    body: PushBodyKind,
) -> Result<Option<ExtChain<L>>, CodecError> {
    let mut exts: Vec<ExtEntryOwned> = Vec::new();
    // Push source_info ext (id 0x01) — gated on `pubsub-source-info` so a
    // codec-push subset that does not compose source identification carries
    // no source_info encode path. The subscriber-side decode is gated on
    // the same feature (pubsub.rs), so off-subset both ends agree the wire
    // carries no source_info. M flag stays clear (informational); Z chain
    // bit applied below.
    #[cfg(feature = "pubsub-source-info")]
    if let Some(si) = source_info {
        // The full-entry SSOT (header ENC_ZBUF|0x01 + ExtZbuf wrap). Z
        // chain-continuation bit applied by apply_chain_z_bits below.
        exts.push(encode_source_info_ext_entry(si.zid(), si.eid(), si.sn())?);
    }
    #[cfg(not(feature = "pubsub-source-info"))]
    let _ = source_info;
    // Push attachment ext — gated on `pubsub-attachment` so a codec-push
    // subset that does not compose attachments carries no attachment encode
    // path. The ext wire shape lives in the wz-session-core `attachment` SSOT
    // module (selected by pubsub-attachment). The ID is per-body (R2370): the
    // SSOT constants are resolved HERE, inside the gate, because the module
    // that owns them is itself gated. M flag stays clear (informational); Z
    // chain bit applied below.
    #[cfg(feature = "pubsub-attachment")]
    if let Some(bytes) = attachment {
        let attachment_ext_id = match body {
            PushBodyKind::Put => crate::attachment::ATTACHMENT_EXT_ID_PUSH,
            PushBodyKind::Del => crate::attachment::ATTACHMENT_EXT_ID_DEL,
        };
        exts.push(crate::attachment::encode_attachment_ext(
            attachment_ext_id,
            bytes,
        )?);
    }
    #[cfg(not(feature = "pubsub-attachment"))]
    let _ = attachment;
    if exts.is_empty() {
        return Ok(None);
    }
    crate::ext_nodeid::apply_chain_z_bits(&mut exts);
    crate::held_list::held(exts).map(Some)
}

// R233 / R311ru — the per-entry chain-continuation `Z`-bit normalisation that
// `MsgPut`/`MsgDel`/`Push::encode` rely on (the author owns Z; the SCE-emitted
// encoders do not flip it) now lives in the shared `crate::ext_nodeid` SSOT,
// consolidated with the two routing-context modules that re-implemented it.

/// R233 — build the outer Push extension chain (currently only QoS).
/// Returns `None` when no outer extension is requested so the caller
/// can leave `Push.extensions = None` and clear the Push-header Z
/// bit. zenoh-pico mirror: `_z_n_msg_encode_push` outer-ext switch
/// at network.c — qos lands on the outer chain, source_info /
/// attachment on the body chain (`_z_push_body_encode_extensions`).
fn build_push_outer_extensions<L: GrowableList<ExtEntryOwned>>(
    qos: Option<crate::sample::QosLevel>,
    #[cfg(feature = "pubsub-ts-stack")] ts_stack: Option<&crate::ts_stack::TsStack>,
    #[cfg(feature = "group-link-once")] way_number: Option<u32>,
) -> Result<Option<ExtChain<L>>, CodecError> {
    // Only the QoS ext is pushed here, and it is gated: with `pubsub-qos` off the chain is empty.
    #[cfg_attr(not(feature = "pubsub-qos"), allow(unused_mut))]
    let mut exts: Vec<ExtEntryOwned> = Vec::new();
    // Push outer QoS ext (id 0x01) — gated on `pubsub-qos`, the ONE compile
    // unit for the ext (its single byte packs priority / congestion-control /
    // express, so they compose together or not at all; R311y307 merged the
    // three former per-field features into this one because their gates
    // covered only the typed setters while this encode path gated on their
    // UNION). The subscriber-side decode gates on the same single feature
    // (pubsub.rs), so off-subset both ends agree the wire carries no QoS.
    #[cfg(feature = "pubsub-qos")]
    // R311y226 — suppress the DEFAULT-byte ext (priority Data / Drop /
    // no-express, raw 0x05) so a plain publish stays wire-identical to
    // the metadata-stripped baseline. The wz analog of zenoh-pico's
    // encode-time `has_qos_ext = msg->_qos._val != _Z_N_QOS_DEFAULT._val`
    // (`src/protocol/codec/network.c` 44) — ONE gate for every producer
    // (publish_qos / PublishOptions::with_qos / SHM), not per-caller.
    if let Some(q) = qos {
        if q != crate::sample::QosLevel::DEFAULT {
            exts.push(ExtEntryOwned {
                // ENC_ZINT(0x20) | id_qos(0x01). No M flag — qos is
                // informational per zenoh-pico `_z_n_msg_encode_push`
                // outer-chain emit (network.c).
                header: 0x20 | 0x01,
                body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint {
                    value: q.raw as u64,
                }),
            });
        }
    }
    #[cfg(not(feature = "pubsub-qos"))]
    let _ = qos;
    // The timestamp stack (id 0x07), after the QoS by id; `set_ts_stack` makes the chain's `Z`
    // bits right, and the chain stays absent when there is nothing in it.
    let mut chain = if exts.is_empty() { None } else { Some(exts) };
    #[cfg(feature = "pubsub-ts-stack")]
    if ts_stack.is_some() {
        crate::ts_stack::set_ts_stack(&mut chain, ts_stack);
    }
    #[cfg(feature = "group-link-once")]
    if let Some(number) = way_number {
        chain.get_or_insert_default().push(ExtEntryOwned {
            header: crate::way_number::WAY_NUMBER_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint {
                value: u64::from(number),
            }),
        });
    }
    if let Some(exts) = chain.as_mut() {
        crate::ext_nodeid::apply_chain_z_bits(exts);
    }
    chain.map(crate::held_list::held).transpose()
}

/// The outer extension chain of a Push built from `meta`: its QoS, with `pubsub-ts-stack` the
/// timestamp stack it starts, and with `group-link-once` its number.
fn outer_extensions_of<L: GrowableList<ExtEntryOwned>>(
    meta: &PushMetadata,
) -> Result<Option<ExtChain<L>>, CodecError> {
    build_push_outer_extensions(
        meta.qos,
        #[cfg(feature = "pubsub-ts-stack")]
        meta.ts_stack.as_ref(),
        #[cfg(feature = "group-link-once")]
        meta.way_number,
    )
}

/// R311fx — SSOT for the `pubsub-timestamp` send-side gate. The inline
/// `MsgPut` / `MsgDel` timestamp field is the single place a caller-set
/// timestamp reaches the wire, so the "is a timestamp emitted" policy
/// lives here once rather than being re-stated at each Put/Del builder
/// (sibling of [`build_body_extensions`], which is the one gate-point
/// for the ext-based metadata). When `pubsub-timestamp` is off the
/// result is forced `None` so the `_Z_FLAG_Z_*_T` (0x20) header bit the
/// builders OR in stays clear and no timestamp is serialised. The param
/// keeps the builders' signatures stable across the toggle.
fn gated_timestamp_field(
    timestamp: Option<&crate::sample::TimestampHint>,
) -> Result<Option<crate::wire::parts::TimestampOwned>, CodecError> {
    #[cfg(feature = "pubsub-timestamp")]
    {
        timestamp
            .map(|t| {
                t.to_codec()
                    .and_then(|t| t.try_into_owned_in::<crate::wire::WireStorage>())
            })
            .transpose()
    }
    #[cfg(not(feature = "pubsub-timestamp"))]
    {
        let _ = timestamp;
        Ok(None)
    }
}

/// SSOT for the `pubsub-encoding` send-side gate. The inline `MsgPut`
/// encoding field is the single place a caller-set encoding reaches the
/// wire (Put only; `MsgDel` has no encoding slot per zenoh-pico
/// `_z_msg_del_t`), so the "is an encoding emitted" policy lives here
/// once — sibling of [`gated_timestamp_field`]. When `pubsub-encoding`
/// is off the result is forced `None` so the `_Z_FLAG_Z_P_E` (0x40)
/// header bit the builder ORs in stays clear and no encoding is
/// serialised. The param keeps the builder's signature stable across
/// the toggle.
fn gated_encoding_field(
    encoding: Option<crate::sample::EncodingRef<'_>>,
) -> Result<Option<crate::wire::parts::EncodingOwned>, CodecError> {
    #[cfg(feature = "pubsub-encoding")]
    {
        encoding
            .filter(|e| !e.is_default())
            .map(|e| {
                e.to_codec()
                    .and_then(|e| e.try_into_owned_in::<crate::wire::WireStorage>())
            })
            .transpose()
    }
    #[cfg(not(feature = "pubsub-encoding"))]
    {
        let _ = encoding;
        Ok(None)
    }
}

/// R311y450 — whether a Push carries a `Put` body, the guard zenoh's
/// `treat_timestamp!` opens with (`if let PushBody::Put(data)`,
/// `zenoh/src/net/routing/dispatcher/pubsub.rs:181`).
///
/// Separate from [`read_push_timestamp`] because the two `None`s it would
/// otherwise conflate are different decisions: a `Del` must be left alone, while
/// a `Put` with no timestamp is exactly the message to stamp. Collapsing them
/// would make a forwarder mint a stamp for every Del it relays — invisible on
/// the wire, but it advances the node clock's logical counter for a message that
/// can never carry the result.
pub fn push_is_put(push: &PushOwned) -> bool {
    matches!(&push.body, PushOwnedVariant::CodecZenohMsgPut(_))
}

/// R311y450 — READ the inline `MsgPut` timestamp off a Push, or `None` when the
/// Push carries none. The node-clock forward stamp (`treat_timestamp`) reads
/// this to pick between its ABSORB branch (a timestamp is present — feed it to
/// the HLC) and its STAMP branch (absent — mint one), the same
/// `if let Some(ref ts) = data.timestamp` split zenoh's `treat_timestamp!` macro
/// makes at `zenoh/src/net/routing/dispatcher/pubsub.rs:182`.
///
/// PUT ONLY, faithfully: zenoh guards the whole macro body on
/// `if let PushBody::Put(data)` (`pubsub.rs:181`), so a `Del` is never stamped
/// and never absorbed. `PushOwnedVariant::Default` is an unknown body tag, which
/// [`crate::pubsub`]'s dispatch already treats as neither a confirmed Put nor a
/// confirmed Del; it is not a Put here either.
pub fn read_push_timestamp(push: &PushOwned) -> Option<crate::sample::TimestampHint> {
    match &push.body {
        PushOwnedVariant::CodecZenohMsgPut(put) => put
            .timestamp
            .as_option()
            .map(crate::sample::TimestampHint::from_codec),
        _ => None,
    }
}

/// R311y450 — STAMP a Push's inline `MsgPut` timestamp in place, keeping the
/// `_Z_FLAG_Z_P_T` (0x20) header bit in sync with the field it signals. Returns
/// whether the Push now carries the timestamp (`false` = not a Put body, or the
/// `pubsub-timestamp` gate is off).
///
/// The wire-shaped half of the node-clock forward stamp. The clock that decides
/// WHETHER to stamp is std-side — `uhlc` cannot enter this `no_std` crate (it
/// carries an unconditional `extern crate alloc` and a non-optional
/// `rand`/`getrandom`) — so this crate owns only the codec edit and
/// `wz-runtime-tokio` owns the policy.
///
/// Field-and-header sync is the same contract [`set_push_keyexpr_literal`]
/// carries for the `N` bit: a set field with its flag bit clear drops the peer's
/// decoder into an offset-shifted read of the rest of the body. Routing through
/// `gated_timestamp_field` — the `pubsub-timestamp` send-side SSOT — is what
/// keeps a forward stamp from appearing on a build whose own builders would
/// refuse to emit one.
pub fn set_push_timestamp(
    push: &mut PushOwned,
    timestamp: &crate::sample::TimestampHint,
) -> Result<bool, CodecError> {
    let PushOwnedVariant::CodecZenohMsgPut(put) = &mut push.body else {
        return Ok(false);
    };
    let Some(field) = gated_timestamp_field(Some(timestamp))? else {
        return Ok(false);
    };
    put.timestamp = Some(field).into();
    put.header |= 0x20;
    Ok(true)
}

/// [`read_push_timestamp`] for the publication of a session's own, which stamps a `Del` as it
/// stamps a `Put`: the time the body carries, whichever kind it is.
pub fn read_publication_timestamp(push: &PushOwned) -> Option<crate::sample::TimestampHint> {
    match &push.body {
        PushOwnedVariant::CodecZenohMsgPut(put) => put
            .timestamp
            .as_option()
            .map(crate::sample::TimestampHint::from_codec),
        PushOwnedVariant::CodecZenohMsgDel(del) => del
            .timestamp
            .as_option()
            .map(crate::sample::TimestampHint::from_codec),
        _ => None,
    }
}

/// [`set_push_timestamp`] for the publication of a session's own: a `Del` carries the time in its
/// body, with the `T` flag (`0x20`) kept in step with the field, as a `Put` does. `false` for a
/// body of neither kind, or on a build that does not carry a timestamp.
pub fn set_publication_timestamp(
    push: &mut PushOwned,
    timestamp: &crate::sample::TimestampHint,
) -> Result<bool, CodecError> {
    if let PushOwnedVariant::CodecZenohMsgDel(del) = &mut push.body {
        let Some(field) = gated_timestamp_field(Some(timestamp))? else {
            return Ok(false);
        };
        del.timestamp = Some(field).into();
        del.header |= 0x20;
        return Ok(true);
    }
    set_push_timestamp(push, timestamp)
}

/// R233 — build a `MsgPut` body carrying caller-set metadata
/// (timestamp, encoding, source_info, attachment). Sets the
/// `_Z_FLAG_Z_P_T` (0x20) and `_Z_FLAG_Z_P_E` (0x40) header bits to
/// signal the optional inline fields to the peer decoder.
/// Extensions are attached as a body-level chain via
/// [`build_body_extensions`]; the SCE-emitted `MsgPut::encode`
/// surfaces them per zenoh-pico's
/// `_z_push_body_encode_extensions` order.
fn build_msg_put_with_meta(
    payload: &[u8],
    timestamp: Option<&crate::sample::TimestampHint>,
    encoding: Option<crate::sample::EncodingRef<'_>>,
    source_info: Option<&crate::sample::SourceInfo>,
    attachment: Option<&[u8]>,
) -> Result<MsgPutOwned, CodecError> {
    let extensions =
        build_body_extensions::<Vec<ExtEntryOwned>>(source_info, attachment, PushBodyKind::Put)?;
    let mut put = MsgPutOwned {
        timestamp: gated_timestamp_field(timestamp)?.into(),
        encoding: gated_encoding_field(encoding)?.into(),
        ..crate::put_payload::inline(payload)?
    };
    // The chain goes in through the one setter, which keeps it and the payload
    // layout together and syncs the header's `Z` bit (0x80).
    if let Some(chain) = extensions {
        crate::put_payload::set_chain(&mut put, chain.into_inner())?;
    }
    // `MsgPutOwned` is read-only (no `set_*` write accessors —
    // those live on the borrowed view per the owned-encode-omitted
    // SCE policy), so the header flag bits are OR'd directly. Bit
    // masks match `MsgPut::set_t/set_e` (0x20/0x40).
    if put.timestamp.is_some() {
        put.header |= 0x20;
    }
    if put.encoding.is_some() {
        put.header |= 0x40;
    }
    Ok(put)
}

/// R233 — build a `MsgDel` body carrying caller-set metadata
/// (timestamp, source_info, attachment). zenoh-pico's `_z_msg_del_t`
/// carries no encoding slot, so `encoding` is intentionally absent
/// from the parameter list — the loopback path drops opts.encoding
/// for Del kind in `crate::session::build_loopback_sample` and the
/// wire path drops it here, keeping wire-vs-loopback parity. Sets
/// the `_Z_FLAG_Z_D_T` (0x20) header bit when a timestamp is
/// attached.
fn build_msg_del_with_meta(
    timestamp: Option<&crate::sample::TimestampHint>,
    source_info: Option<&crate::sample::SourceInfo>,
    attachment: Option<&[u8]>,
) -> Result<MsgDelOwned, CodecError> {
    // R2370 — name the DEL body, which resolves to ext id 0x02 rather than the
    // Put's 0x03. Upstream declares them separately per body and the reply path
    // already honoured that; this arm did not, and the two ids encode
    // identically so nothing caught it.
    let extensions = build_body_extensions(source_info, attachment, PushBodyKind::Del)?;
    let mut del = MsgDelOwned {
        header: 0x02,
        timestamp: gated_timestamp_field(timestamp)?.into(),
        extensions: extensions.into(),
    };
    // `MsgDelOwned` is read-only; OR the header flag bits directly
    // (masks match `MsgDel::set_t/set_z` — 0x20/0x80).
    if del.timestamp.is_some() {
        del.header |= 0x20;
    }
    if del.extensions.is_some() {
        del.header |= 0x80;
    }
    Ok(del)
}

/// R233 — metadata-bearing counterpart of [`build_push_literal`].
/// Routes timestamp / encoding into the inline `MsgPut` fields,
/// source_info / attachment into the body extension chain, and qos
/// into the outer Push extension chain. The Push-header Z bit (0x80)
/// is OR'd when an outer extension is present.
pub fn build_push_literal_with_meta(
    keyexpr_suffix: &str,
    value: &[u8],
    meta: &PushMetadata,
) -> Result<PushOwned, CodecError> {
    let outer_exts = outer_extensions_of(meta)?;
    let z_flag = if outer_exts.is_some() { 0x80u8 } else { 0x00u8 };
    Ok(PushOwned {
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | 0x20 | z_flag,
        keyexpr: WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: 0,
                suffix_len: Some(keyexpr_suffix.len() as u64).into(),
                suffix: Some(crate::wire::wire_string(keyexpr_suffix)?).into(),
            }),
        },
        extensions: outer_exts.into(),
        body: PushOwnedVariant::CodecZenohMsgPut(build_msg_put_with_meta(
            value,
            meta.timestamp,
            meta.encoding,
            meta.source_info,
            meta.attachment,
        )?),
    })
}

/// transport-shm — build a `MsgPut` whose PAYLOAD is the SHM descriptor (not the
/// data bytes) and whose body ext chain carries the `ext_shm` 0x2 marker
/// (`crate::extshm`). The parallel of [`build_msg_put_with_meta`] for the SHM
/// swap: the data lives in the shared segment, the wire carries only the
/// descriptor + the marker that tells the RX to resolve it. The chain always has
/// at least the marker, so the Z header bit (0x80) is always set.
#[cfg(feature = "transport-shm")]
pub(crate) fn build_msg_put_shm(
    descriptor: &crate::extshm::ShmDescriptor,
    timestamp: Option<&crate::sample::TimestampHint>,
    encoding: Option<crate::sample::EncodingRef<'_>>,
    source_info: Option<&crate::sample::SourceInfo>,
    attachment: Option<&[u8]>,
) -> Result<MsgPutOwned, CodecError> {
    let descriptor_bytes = crate::extshm::encode_shm_descriptor(descriptor);
    // Reuse the source_info / attachment SSOT, then append the 0x2 marker and
    // re-normalise the chain-continuation Z bits over the full chain.
    let mut exts =
        build_body_extensions::<Vec<ExtEntryOwned>>(source_info, attachment, PushBodyKind::Put)?
            .map(Bounded::into_inner)
            .unwrap_or_default();
    exts.push(crate::extshm::encode_shm_marker_ext());
    crate::ext_nodeid::apply_chain_z_bits(&mut exts);
    // The marker in the chain is what makes the payload SLICED: the descriptor
    // goes out as one slice of kind SHM_PTR, which is what upstream's receiver
    // reads. A sliced Put holds the chain with the marker and the slices
    // together, so the chain goes in through the setter that keeps them so.
    let mut put = MsgPutOwned {
        timestamp: gated_timestamp_field(timestamp)?.into(),
        encoding: gated_encoding_field(encoding)?.into(),
        ..crate::put_payload::shm(&descriptor_bytes)?
    };
    crate::put_payload::set_chain(&mut put, exts)?;
    if put.timestamp.is_some() {
        put.header |= 0x20;
    }
    if put.encoding.is_some() {
        put.header |= 0x40;
    }
    // The body ext chain always carries the marker, so Z (0x80) is always set.
    put.header |= 0x80;
    Ok(put)
}

/// transport-shm — the SHM counterpart of [`build_push_literal_with_meta`]: the
/// Put carries the descriptor + the 0x2 marker. Used by `publish_shm` when the
/// session has negotiated SHM.
#[cfg(feature = "transport-shm")]
pub fn build_push_shm_literal(
    keyexpr_suffix: &str,
    descriptor: &crate::extshm::ShmDescriptor,
    meta: &PushMetadata,
) -> Result<PushOwned, CodecError> {
    let outer_exts = outer_extensions_of(meta)?;
    let z_flag = if outer_exts.is_some() { 0x80u8 } else { 0x00u8 };
    Ok(PushOwned {
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | 0x20 | z_flag,
        keyexpr: WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: 0,
                suffix_len: Some(keyexpr_suffix.len() as u64).into(),
                suffix: Some(crate::wire::wire_string(keyexpr_suffix)?).into(),
            }),
        },
        extensions: outer_exts.into(),
        body: PushOwnedVariant::CodecZenohMsgPut(build_msg_put_shm(
            descriptor,
            meta.timestamp,
            meta.encoding,
            meta.source_info,
            meta.attachment,
        )?),
    })
}

/// transport-shm -- the SHM counterpart of [`build_push_aliased_with_meta`]: a Put on a
/// DECLARED keyexpr (an id, and optionally a suffix after the declared prefix) whose payload
/// is the descriptor and whose body chain carries the 0x2 marker.
///
/// A payload that lives in shared memory and a key that was declared are independent
/// choices, and a program that makes both must not be sent the bytes because the literal
/// builder was the only SHM one: the key half is the aliased builder's, the body half the
/// literal SHM builder's, and this is where they meet.
///
/// Panics if `mapping_id == 0`, as [`build_push_aliased_with_meta`] does: id zero is the
/// literal sentinel and [`build_push_shm_literal`] is its builder.
#[cfg(feature = "transport-shm")]
pub fn build_push_shm_aliased(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    descriptor: &crate::extshm::ShmDescriptor,
    meta: &PushMetadata,
) -> Result<PushOwned, CodecError> {
    assert!(
        mapping_id != 0,
        "build_push_shm_aliased requires a non-zero mapping id; \
         use build_push_shm_literal for id=0",
    );
    let outer_exts = outer_extensions_of(meta)?;
    let z_flag = if outer_exts.is_some() { 0x80u8 } else { 0x00u8 };
    let suffix_len = suffix.map(|s| s.len() as u64);
    let suffix_string = suffix.map(crate::wire::wire_string).transpose()?;
    // The same N flag the aliased Put sets: present exactly when a suffix follows the id.
    let n_flag = if suffix.is_some() { 0x20u8 } else { 0x00u8 };
    Ok(PushOwned {
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | n_flag | z_flag,
        keyexpr: WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: mapping_id,
                suffix_len: suffix_len.into(),
                suffix: suffix_string.into(),
            }),
        },
        extensions: outer_exts.into(),
        body: PushOwnedVariant::CodecZenohMsgPut(build_msg_put_shm(
            descriptor,
            meta.timestamp,
            meta.encoding,
            meta.source_info,
            meta.attachment,
        )?),
    })
}

/// R233 — metadata-bearing counterpart of [`build_push_aliased`].
pub fn build_push_aliased_with_meta(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    value: &[u8],
    meta: &PushMetadata,
) -> Result<PushOwned, CodecError> {
    assert!(
        mapping_id != 0,
        "build_push_aliased_with_meta requires a non-zero mapping id; \
         use build_push_literal_with_meta for id=0",
    );
    let outer_exts = outer_extensions_of(meta)?;
    let z_flag = if outer_exts.is_some() { 0x80u8 } else { 0x00u8 };
    let suffix_len = suffix.map(|s| s.len() as u64);
    let suffix_string = suffix.map(crate::wire::wire_string).transpose()?;
    let n_flag = if suffix.is_some() { 0x20u8 } else { 0x00u8 };
    Ok(PushOwned {
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | n_flag | z_flag,
        keyexpr: WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: mapping_id,
                suffix_len: suffix_len.into(),
                suffix: suffix_string.into(),
            }),
        },
        extensions: outer_exts.into(),
        body: PushOwnedVariant::CodecZenohMsgPut(build_msg_put_with_meta(
            value,
            meta.timestamp,
            meta.encoding,
            meta.source_info,
            meta.attachment,
        )?),
    })
}

/// R233 — metadata-bearing counterpart of [`build_push_del_literal`].
/// `encoding` is dropped silently because `_z_msg_del_t` carries no
/// encoding slot — the loopback path enforces the same projection
/// in `crate::session::build_loopback_sample`.
pub fn build_push_del_literal_with_meta(
    keyexpr_suffix: &str,
    meta: &PushMetadata,
) -> Result<PushOwned, CodecError> {
    let outer_exts = outer_extensions_of(meta)?;
    let z_flag = if outer_exts.is_some() { 0x80u8 } else { 0x00u8 };
    Ok(PushOwned {
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | 0x20 | z_flag,
        keyexpr: WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: 0,
                suffix_len: Some(keyexpr_suffix.len() as u64).into(),
                suffix: Some(crate::wire::wire_string(keyexpr_suffix)?).into(),
            }),
        },
        extensions: outer_exts.into(),
        body: PushOwnedVariant::CodecZenohMsgDel(build_msg_del_with_meta(
            meta.timestamp,
            meta.source_info,
            meta.attachment,
        )?),
    })
}

/// R233 — metadata-bearing counterpart of [`build_push_del_aliased`].
pub fn build_push_del_aliased_with_meta(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    meta: &PushMetadata,
) -> Result<PushOwned, CodecError> {
    assert!(
        mapping_id != 0,
        "build_push_del_aliased_with_meta requires a non-zero mapping id; \
         use build_push_del_literal_with_meta for id=0",
    );
    let outer_exts = outer_extensions_of(meta)?;
    let z_flag = if outer_exts.is_some() { 0x80u8 } else { 0x00u8 };
    let suffix_len = suffix.map(|s| s.len() as u64);
    let suffix_string = suffix.map(crate::wire::wire_string).transpose()?;
    let n_flag = if suffix.is_some() { 0x20u8 } else { 0x00u8 };
    Ok(PushOwned {
        header: wire_const::N_MID_PUSH | FLAG_PUSH_M | n_flag | z_flag,
        keyexpr: WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: mapping_id,
                suffix_len: suffix_len.into(),
                suffix: suffix_string.into(),
            }),
        },
        extensions: outer_exts.into(),
        body: PushOwnedVariant::CodecZenohMsgDel(build_msg_del_with_meta(
            meta.timestamp,
            meta.source_info,
            meta.attachment,
        )?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // .wire() + Push::decode are named only by the two `_with_meta` round-trip
    // tests, which both construct every metadata field, so they gate on the
    // full metadata feature set.
    use crate::frame_encode::encode_frame_with_push;
    use crate::inbound::{parse_inbound, InboundFrame};
    use crate::network_message::{parse_frame_payload, NetworkMessage};
    #[cfg(all(
        feature = "pubsub-attachment",
        feature = "pubsub-timestamp",
        feature = "pubsub-encoding",
        feature = "pubsub-source-info",
        feature = "pubsub-qos"
    ))]
    use wz_codecs::lent::Push;
    #[cfg(all(
        feature = "pubsub-attachment",
        feature = "pubsub-timestamp",
        feature = "pubsub-encoding",
        feature = "pubsub-source-info",
        feature = "pubsub-qos"
    ))]
    use wz_codecs_test_support::TestWire;
    // QosLevel + TimestampHint are named ungated by push_metadata_is_empty;
    // EncodingHint / SourceInfo only by the pubsub-gated encoding / source-info
    // coverage tests, so they narrow to those features.
    #[cfg(feature = "pubsub-encoding")]
    use crate::sample::EncodingHint;
    #[cfg(feature = "pubsub-source-info")]
    use crate::sample::SourceInfo;
    use crate::sample::{QosLevel, TimestampHint};

    /// transport-shm — the TX swap: `build_push_shm_literal` carries the SHM
    /// DESCRIPTOR as the Put payload (not data bytes) and the 0x2 ext_shm marker
    /// on the body ext chain. The deterministic wire-form proof (the live
    /// is_shm-gated publish_shm path is proven end-to-end by shm_e2e).
    #[cfg(feature = "transport-shm")]
    #[test]
    fn build_push_shm_literal_carries_descriptor_and_marker() {
        let descriptor = crate::extshm::ShmDescriptor {
            data_len: 4096,
            metadata_id: 0x12,
            metadata_index: 0x34,
            generation: 0,
        };
        let meta = PushMetadata::default();
        let push = build_push_shm_literal("demo/shm", &descriptor, &meta).expect("build shm push");
        let put = match &push.body {
            PushOwnedVariant::CodecZenohMsgPut(put) => put,
            _ => panic!("expected a MsgPut body"),
        };
        // The marker makes the payload sliced: one slice of kind SHM_PTR whose
        // bytes are the descriptor, and the inline pair is absent.
        match crate::put_payload::layout(put) {
            crate::put_payload::PutPayload::Sliced(slices) => {
                assert_eq!(slices.len(), 1, "one shared-memory buffer, one slice");
                assert_eq!(
                    crate::put_payload::slice_kind(slices[0].kind),
                    crate::put_payload::SLICE_KIND_SHM_PTR
                );
                assert_eq!(
                    crate::extshm::decode_shm_descriptor(
                        slices[0].bytes.as_bytes().into_inner().as_slice()
                    ),
                    Some(descriptor),
                    "the slice is the SHM descriptor, not data bytes"
                );
            }
            crate::put_payload::PutPayload::Inline(_) => {
                panic!("a Put that carries the SHM marker must use the sliced layout")
            }
        }
        assert_eq!(
            put.payload_len,
            Default::default(),
            "the inline pair is absent"
        );
        assert!(
            crate::put_payload::is_sliced(put),
            "the Put body carries the ext_shm 0x2 marker"
        );
    }

    /// transport-shm -- a Put on a DECLARED keyexpr carries the descriptor and the marker
    /// exactly as the literal one does, and names its key exactly as the inline aliased
    /// Put does: the id alone, or the id and the suffix after the declared prefix, with
    /// the N flag present only when a suffix follows. Each half is read against its
    /// counterpart rather than restated, so a change to either builder moves this test.
    #[cfg(feature = "transport-shm")]
    #[test]
    fn build_push_shm_aliased_names_its_key_like_the_inline_put_and_carries_the_descriptor() {
        let descriptor = crate::extshm::ShmDescriptor {
            data_len: 1024,
            metadata_id: 0x12,
            metadata_index: 0x34,
            generation: 7,
        };
        let meta = PushMetadata::default();
        for suffix in [None, Some("/kitchen")] {
            let shm =
                build_push_shm_aliased(5, suffix, &descriptor, &meta).expect("build shm aliased");
            let inline =
                build_push_aliased_with_meta(5, suffix, b"x", &meta).expect("build inline aliased");
            assert_eq!(
                shm.header, inline.header,
                "the Push header (N flag included) of the key {suffix:?}"
            );
            let (shm_key, inline_key) = match (&shm.keyexpr.body, &inline.keyexpr.body) {
                (
                    WireexprOwnedVariant::WireexprLocal(a),
                    WireexprOwnedVariant::WireexprLocal(b),
                ) => (a, b),
                _ => panic!("a declared keyexpr is a local wire expression"),
            };
            assert_eq!(shm_key.id, 5);
            assert_eq!(
                (shm_key.id, &shm_key.suffix_len, &shm_key.suffix),
                (inline_key.id, &inline_key.suffix_len, &inline_key.suffix),
                "the key half is the inline aliased Put's"
            );
            let put = match &shm.body {
                PushOwnedVariant::CodecZenohMsgPut(put) => put,
                _ => panic!("expected a MsgPut body"),
            };
            match crate::put_payload::layout(put) {
                crate::put_payload::PutPayload::Sliced(slices) => {
                    assert_eq!(slices.len(), 1);
                    assert_eq!(
                        crate::extshm::decode_shm_descriptor(
                            slices[0].bytes.as_bytes().into_inner().as_slice()
                        ),
                        Some(descriptor),
                        "the slice is the descriptor"
                    );
                }
                crate::put_payload::PutPayload::Inline(_) => {
                    panic!("a Put that carries the SHM marker must use the sliced layout")
                }
            }
            assert!(
                crate::put_payload::is_sliced(put),
                "the body carries the ext_shm 0x2 marker"
            );
        }
    }

    #[cfg(all(feature = "codec-push", feature = "pubsub-timestamp"))]
    #[test]
    fn build_msg_put_with_meta_sets_timestamp_field_and_t_flag() {
        let ts = TimestampHint::new(0xDEAD_BEEF_CAFE_BABE, &[0xAA, 0xBB]).unwrap();
        let put = build_msg_put_with_meta(b"payload", Some(&ts), None, None, None).unwrap();
        assert!(put.timestamp.is_some(), "set_t routes through Option");
        assert_eq!(
            put.timestamp.as_option().unwrap().time,
            0xDEAD_BEEF_CAFE_BABE
        );
        assert_eq!(
            put.timestamp.as_option().unwrap().zid.as_slice(),
            &[0xAA, 0xBB]
        );
        assert!(put.t(), "T flag must be set when timestamp is attached");
        assert!(!put.e(), "E flag must remain clear when encoding is absent");
        assert!(!put.z(), "Z flag must remain clear without body extensions");
    }

    #[cfg(all(feature = "codec-push", feature = "pubsub-encoding"))]
    #[test]
    fn build_msg_put_with_meta_sets_encoding_field_and_e_flag() {
        let enc = EncodingHint {
            packed_id: 13,
            schema: Some("application/json".into()),
        };
        let put = build_msg_put_with_meta(b"payload", None, Some(enc.view()), None, None).unwrap();
        assert!(put.encoding.is_some());
        assert_eq!(put.encoding.as_option().unwrap().packed_id, 13);
        assert_eq!(
            put.encoding
                .as_option()
                .unwrap()
                .schema
                .as_option()
                .map(|s| s.as_bytes().into_inner().as_slice()),
            Some(&b"application/json"[..])
        );
        // schema_len round-trips from the original schema's byte length.
        assert_eq!(
            put.encoding.as_option().unwrap().schema_len,
            Some("application/json".len() as u64).into()
        );
        assert!(put.e(), "E flag must be set when encoding is attached");
        assert!(
            !put.t(),
            "T flag must remain clear when timestamp is absent"
        );
    }

    #[cfg(all(feature = "codec-push", feature = "pubsub-source-info"))]
    #[test]
    fn build_msg_put_with_meta_attaches_source_info_ext_and_sets_z_flag() {
        let si = SourceInfo::new(&[0x11, 0x22, 0x33, 0x44], 7, 42);
        let put = build_msg_put_with_meta(b"payload", None, None, Some(&si), None).unwrap();
        let exts = crate::put_payload::chain(&put);
        assert_eq!(exts.len(), 1, "body ext chain populated");
        // source_info ext: ENC_ZBUF(0x40) | ext_id(0x01) — M and Z bits
        // are NOT pre-set; Z bit application happens at codec emit time.
        assert_eq!(exts[0].header & 0x4F, 0x41);
        assert!(
            put.z(),
            "Z flag must be set when body extensions are present"
        );
        if let wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZbuf(z) = &exts[0].body {
            // First byte of source_info payload is `(zidlen - 1) << 4`.
            assert_eq!(z.value[0], (4 - 1) << 4);
            assert_eq!(&z.value[1..5], &[0x11, 0x22, 0x33, 0x44]);
        } else {
            panic!("source_info must use ExtZbuf body");
        }
    }

    #[cfg(all(
        feature = "codec-push",
        feature = "pubsub-attachment",
        feature = "pubsub-source-info"
    ))]
    #[test]
    fn build_msg_put_with_meta_attaches_attachment_ext_after_source_info() {
        // Both source_info + attachment together — order matters: pico's
        // _z_push_body_encode_extensions emits source_info before
        // attachment so the chain position must mirror that ordering.
        let si = SourceInfo::new(&[0xDE, 0xAD], 7, 0);
        let put =
            build_msg_put_with_meta(b"payload", None, None, Some(&si), Some(b"attach-payload"))
                .unwrap();
        let exts = crate::put_payload::chain(&put);
        assert_eq!(exts.len(), 2, "source_info + attachment = 2 entries");
        assert_eq!(exts[0].header & 0x4F, 0x41, "source_info first");
        assert_eq!(exts[1].header & 0x4F, 0x43, "attachment second");
        if let wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZbuf(z) = &exts[1].body {
            assert_eq!(
                z.value.as_bytes().into_inner().as_slice(),
                b"attach-payload"
            );
        } else {
            panic!("attachment must use ExtZbuf body");
        }
    }

    #[test]
    fn build_msg_put_with_meta_leaves_extensions_none_on_empty_inputs() {
        let put = build_msg_put_with_meta(b"payload", None, None, None, None).unwrap();
        assert!(crate::put_payload::chain(&put).is_empty());
        assert!(!put.z(), "Z flag must remain clear with no extensions");
        assert!(!put.t(), "T flag clear with no timestamp");
        assert!(!put.e(), "E flag clear with no encoding");
    }

    #[cfg(all(feature = "codec-push", feature = "pubsub-timestamp"))]
    #[test]
    fn build_msg_del_with_meta_carries_timestamp_but_not_encoding_param() {
        // The MsgDel builder's parameter list intentionally has no
        // encoding slot — _z_msg_del_t has no encoding field on the
        // wire. This test pins that the API forbids a caller from
        // accidentally attaching encoding to a Del wire form.
        let ts = TimestampHint::new(0x0102_0304_0506_0708, &[0x99]).unwrap();
        let del = build_msg_del_with_meta(Some(&ts), None, None).unwrap();
        assert!(del.timestamp.is_some());
        assert!(del.t(), "T flag set when Del carries timestamp");
        assert!(!del.z(), "Z flag clear with no extensions");
    }

    /// R2370 — the push-path Del attachment's EXT ID, which nothing pinned.
    ///
    /// Upstream declares the Del body's attachment at 0x02
    /// (`commons/zenoh-protocol/src/zenoh/del.rs` @ `pub type Attachment`), NOT
    /// the Put body's 0x03
    /// (`commons/zenoh-protocol/src/zenoh/put.rs` @ `pub type Attachment`), and
    /// this tree already knows it: `attachment::ATTACHMENT_EXT_ID_DEL` is 0x02
    /// and the REPLY Del arm uses it. The push arm reaches the attachment
    /// encode through the shared `build_body_extensions`, which hardcodes the
    /// PUSH id, so wz's two Del arms disagree with each other.
    ///
    /// Found by RE-AUDITING the attachment surface, not by a red: the sibling
    /// Put test pins 0x43 and the other Del test covers `encoding`, so no
    /// witness ever named this id -- and the two ids encode identically, so no
    /// length or round-trip check can catch the difference. That is the same
    /// trap R311y769 documented when it fixed the REPLY Del arm; this is the
    /// push arm, which that round did not reach.
    #[cfg(all(
        feature = "codec-push",
        feature = "pubsub-attachment",
        feature = "pubsub-source-info"
    ))]
    #[test]
    fn build_msg_del_with_meta_attaches_at_the_del_ext_id_not_the_push_one() {
        let si = SourceInfo::new(&[0xDE, 0xAD], 7, 0);
        let del = build_msg_del_with_meta(None, Some(&si), Some(b"attach-payload")).unwrap();
        let exts = del
            .extensions
            .as_option()
            .map(core::ops::Deref::deref)
            .expect("body ext chain populated");
        assert_eq!(exts.len(), 2, "source_info + attachment = 2 entries");
        assert_eq!(exts[0].header & 0x4F, 0x41, "source_info first");
        // R2470 — the expected byte is a LITERAL, and that is the whole
        // difference between this assertion and the one it replaced.
        //
        // It read `0x40 | crate::attachment::ATTACHMENT_EXT_ID_DEL`, comparing
        // the emitted header against THE SAME CONSTANT THE PRODUCER USED. That
        // is a tautology: it holds for every value the constant could take, so
        // the test passed unchanged with the constant set to the Put's `0x03`
        // -- measured, by doing exactly that. Its name and its message both
        // said `0x02` and nothing pinned it, which is the shape this workspace
        // already has a rule for: a check that compares a table against itself
        // cannot fail, so the expectation has to come from outside the code
        // under test. Its Put sibling above always used the literal `0x43`,
        // which is why that arm was graded and this one was not.
        //
        // `0x42` is ENC_ZBUF (0x40) | the Del attachment id (0x02).
        assert_eq!(
            exts[1].header & 0x4F,
            0x42,
            "a Del body's attachment carries the DEL ext id (0x02), the one \
             upstream declares for THIS body -- emitting the Put id puts a byte \
             on the wire zenoh reads as ext_unknown",
        );
    }

    /// R2546 — a PUT push carries an attachment LONGER than the ext-zbuf
    /// body's declared capacity (`sce:max-size="32"` on the `value` field of
    /// `sources/codecs/ext_zbuf.scxml`).
    ///
    /// That number is the INLINE profile's capacity, and under `alloc` the
    /// owned projection is a growable `Vec` where it is advisory — which is
    /// the whole of wz's parity with zenoh here, since upstream's attachment
    /// declares no ceiling at all (`commons/zenoh-protocol/src/zenoh/put.rs`
    /// @ `pub type Attachment = zextzbuf!(0x3, false);`). "Advisory" is a
    /// claim about behaviour and needs a witness per carrier.
    ///
    /// THIS ARM HAD NONE, and it was measured rather than noticed: damaging
    /// `attachment::encode_attachment_ext` to truncate at the declared
    /// capacity redded exactly two tests -- the QUERY carrier's
    /// (`request_build`) and the reply's inner MsgPut (`response_build`) --
    /// and nothing in this module. So a publisher's own `put()` was the
    /// unproven path, on the most ordinary carrier there is. The 32 in the
    /// assertion below is the literal from that SSOT rather than
    /// `request_build::QUERY_EXT_ZBUF_MAX_LEN`, which a `codec-push`-only
    /// subset cannot reach; `scripts/lib/attachment_capacity_witness_gate.py`
    /// is what holds the two numbers together.
    #[cfg(all(feature = "codec-push", feature = "pubsub-attachment"))]
    #[test]
    fn build_msg_put_with_meta_carries_an_attachment_over_the_declared_capacity() {
        let big: Vec<u8> = (0..200u32).map(|i| (i % 251) as u8).collect();
        assert!(
            big.len() > 32,
            "the payload must exceed the declared ext-zbuf capacity (32) or \
             this witnesses nothing"
        );
        let put = build_msg_put_with_meta(b"payload", None, None, None, Some(&big)).unwrap();
        let exts = crate::put_payload::chain(&put);
        assert_eq!(exts.len(), 1, "attachment alone = 1 entry");
        assert_eq!(
            exts[0].header & 0x4F,
            0x43,
            "ENC_ZBUF (0x40) | the PUT body's attachment id (0x03)"
        );
        if let wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZbuf(z) = &exts[0].body {
            assert_eq!(
                z.value_len,
                big.len() as u64,
                "the length prefix names the WHOLE payload, not the capacity"
            );
            assert_eq!(
                z.value.as_slice(),
                big.as_slice(),
                "every byte past the declared capacity survived the owned \
                 projection"
            );
        } else {
            panic!("attachment must use ExtZbuf body");
        }
    }

    /// R2546 — the same boundary on the DEL push arm, which is a SEPARATE
    /// carrier rather than the same one twice: upstream declares the Del
    /// body's attachment at its own id (`commons/zenoh-protocol/src/zenoh/
    /// del.rs` @ `pub type Attachment = zextzbuf!(0x2, false);`) and wz emits
    /// it through a distinct `PushBodyKind::Del` arm, which R2370 had to fix
    /// after R311y769 fixed only the reply side.
    ///
    /// This carrier had no over-capacity witness of any kind — the id test
    /// above uses a 14-byte payload — so a `del()` carrying a real attachment
    /// was green by never being tried.
    #[cfg(all(feature = "codec-push", feature = "pubsub-attachment"))]
    #[test]
    fn build_msg_del_with_meta_carries_an_attachment_over_the_declared_capacity() {
        let big: Vec<u8> = (0..200u32).map(|i| (i % 251) as u8).collect();
        assert!(
            big.len() > 32,
            "the payload must exceed the declared ext-zbuf capacity (32) or \
             this witnesses nothing"
        );
        let del = build_msg_del_with_meta(None, None, Some(&big)).unwrap();
        let exts = del
            .extensions
            .as_option()
            .map(core::ops::Deref::deref)
            .expect("body ext chain populated");
        assert_eq!(exts.len(), 1, "attachment alone = 1 entry");
        assert_eq!(
            exts[0].header & 0x4F,
            0x42,
            "ENC_ZBUF (0x40) | the DEL body's attachment id (0x02)"
        );
        if let wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZbuf(z) = &exts[0].body {
            assert_eq!(
                z.value_len,
                big.len() as u64,
                "the length prefix names the WHOLE payload, not the capacity"
            );
            assert_eq!(
                z.value.as_slice(),
                big.as_slice(),
                "every byte past the declared capacity survived the owned \
                 projection"
            );
        } else {
            panic!("attachment must use ExtZbuf body");
        }
    }

    /// The chain of a Push that starts no timestamp stack.
    fn outer_chain_of(qos: Option<QosLevel>) -> Option<ExtChain<Vec<ExtEntryOwned>>> {
        build_push_outer_extensions(
            qos,
            #[cfg(feature = "pubsub-ts-stack")]
            None,
            #[cfg(feature = "group-link-once")]
            None,
        )
        .expect("two entries at most")
    }

    #[cfg(all(feature = "codec-push", feature = "pubsub-qos"))]
    #[test]
    fn build_push_outer_extensions_emits_qos_with_zint_body() {
        let exts = outer_chain_of(Some(QosLevel::from_raw(0b0001_1010)))
            .expect("qos populates outer chain");
        assert_eq!(exts.len(), 1);
        // ENC_ZINT(0x20) | id_qos(0x01); no M, no Z (single ext).
        assert_eq!(exts[0].header & 0x2F, 0x21);
        if let wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZint(z) = &exts[0].body {
            assert_eq!(z.value, 0b0001_1010);
        } else {
            panic!("qos must use ExtZint body");
        }
    }

    #[test]
    fn build_push_outer_extensions_returns_none_without_qos() {
        assert!(outer_chain_of(None).is_none());
    }

    #[cfg(all(feature = "codec-push", feature = "pubsub-qos"))]
    #[test]
    fn build_push_outer_extensions_suppresses_default_qos_byte() {
        // R311y226 — the DEFAULT byte (Data/Drop/no-express, raw 0x05) is
        // suppressed so a plain publish stays wire-identical (pico
        // has_qos_ext gate, network.c:44); a non-default byte still emits.
        assert_eq!(crate::sample::QosLevel::DEFAULT.raw, 0x05);
        assert!(
            outer_chain_of(Some(crate::sample::QosLevel::DEFAULT)).is_none(),
            "DEFAULT qos byte must not emit an outer ext"
        );
        assert!(
            outer_chain_of(Some(QosLevel::from_raw(0x11))).is_some(),
            "a non-default qos byte must emit"
        );
    }

    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn build_push_outer_extensions_carries_the_timestamp_stack_after_the_qos() {
        use crate::ts_stack::{point, read_ts_stack, TsStack};

        let mut stack = TsStack::new(point::SEND | point::RECEIVE);
        stack.record(point::SEND, alloc::vec![1, 2], false);
        // Alone, it is the one extension of the chain, and nothing follows it.
        let alone = build_push_outer_extensions::<Vec<ExtEntryOwned>>(
            None,
            Some(&stack),
            #[cfg(feature = "group-link-once")]
            None,
        )
        .expect("within the bound")
        .expect("a chain");
        assert_eq!(alone.len(), 1);
        assert_eq!(alone[0].header & 0x7f, crate::ts_stack::TS_STACK_EXT_HEADER);
        assert_eq!(read_ts_stack(alone.iter()), Some(stack.clone()));
        // With a non-default QoS, the QoS comes first and the chain continues to the stack.
        #[cfg(feature = "pubsub-qos")]
        {
            let both = build_push_outer_extensions::<Vec<ExtEntryOwned>>(
                Some(QosLevel::from_raw(0x11)),
                Some(&stack),
                #[cfg(feature = "group-link-once")]
                None,
            )
            .expect("within the bound")
            .expect("a chain");
            assert_eq!(both.len(), 2);
            assert_eq!(both[0].header & 0x0f, 0x01, "the QoS first");
            assert_ne!(both[0].header & 0x80, 0, "and the chain goes on");
            assert_eq!(both[1].header & 0x80, 0, "the stack ends it");
            assert_eq!(read_ts_stack(both.iter()), Some(stack));
        }
    }

    /// A Push built or rewritten here is the Push its own bytes read back as, header included:
    /// a literal, an alias with and without a suffix, a Del, a Push re-literalized and one set to a
    /// literal. Turned red by a builder or a setter whose header leaves out a flag its key's
    /// writer writes, the `M` flag of a key in the sender's mapping among them.
    #[test]
    fn a_built_push_is_the_push_its_bytes_read_back_as() {
        let read_back = |push: &PushOwned| {
            let bytes = push.encode_to_vec();
            let view = wz_codecs::push::PushView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&bytes),
            )
            .expect("its own bytes decode");
            crate::wire::push_of_view(&view).expect("the owned form")
        };
        let aliased = build_push_aliased(9, None, b"hi").unwrap();
        let mut set_literal = aliased.clone();
        set_push_keyexpr_literal(&mut set_literal, "home/temp").unwrap();
        let pushes = [
            (
                "literal",
                build_push_literal("demo/test", b"hello").unwrap(),
            ),
            ("alias", aliased.clone()),
            (
                "alias with suffix",
                build_push_aliased(9, Some("/x"), b"hi").unwrap(),
            ),
            ("del literal", build_push_del_literal("demo/test").unwrap()),
            ("del alias", build_push_del_aliased(7, None).unwrap()),
            (
                "re-literalized",
                reliteralize_push(&aliased, "home/temp").unwrap(),
            ),
            ("set to a literal", set_literal),
        ];
        for (case, push) in pushes {
            assert_eq!(read_back(&push), push, "{case}");
        }
    }

    /// `build_push_literal` populates the Push struct with the
    /// header / wireexpr / msg_put shape the wire-spec calls for:
    /// `N_MID_PUSH | M | N` in the header, the flags its bytes carry,
    /// `WireexprLocal { id=0, suffix=Some(s) }` for the literal
    /// keyexpr, and `MsgPut` with the supplied payload bytes.
    #[test]
    fn build_push_literal_shapes_struct_for_literal_keyexpr() {
        let push = build_push_literal("demo/test", b"hello").unwrap();
        // header bits: N_MID_PUSH (0x1D) | M flag (0x40) | N flag (0x20) = 0x7D.
        assert_eq!(
            push.header, 0x7D,
            "Push.header must carry N_MID_PUSH (0x1D) | M flag (0x40) | N flag (0x20)"
        );
        match &push.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(arm) => {
                assert_eq!(arm.id, 0, "literal-keyexpr path uses id=0 sentinel");
                assert_eq!(
                    arm.suffix
                        .as_option()
                        .map(|s| s.as_text().into_inner().as_str()),
                    Some("demo/test"),
                    "suffix must carry the literal keyexpr string"
                );
                assert_eq!(
                    arm.suffix_len,
                    Some(9).into(),
                    "suffix_len must match suffix.len() so the encoder emits the VLE width"
                );
            }
            WireexprOwnedVariant::WireexprNonlocal(_) => {
                panic!("literal-keyexpr path must select the WireexprLocal arm (M=1)")
            }
        }
        match &push.body {
            PushOwnedVariant::CodecZenohMsgPut(put) => {
                assert_eq!(put.header, 0x01, "MsgPut header MID = 0x01 with no flags");
                assert_eq!(
                    crate::put_payload::inline_bytes(put),
                    Some(&b"hello"[..]),
                    "MsgPut.payload carries the application bytes verbatim"
                );
                assert_eq!(
                    put.payload_len,
                    Some(5).into(),
                    "MsgPut.payload_len must match payload.len() for the VLE writer"
                );
                assert!(put.timestamp.is_none(), "no timestamp flag on the MVP path");
                assert!(put.encoding.is_none(), "no encoding flag on the MVP path");
                assert!(
                    crate::put_payload::chain(put).is_empty(),
                    "no MsgPut-level extensions on the MVP path"
                );
            }
            other => panic!(
                "MVP build_push_literal must emit MsgPut body, got {:?}",
                match other {
                    PushOwnedVariant::CodecZenohMsgDel(_) => "MsgDel",
                    PushOwnedVariant::Default { .. } => "Default",
                    PushOwnedVariant::CodecZenohMsgPut(_) => unreachable!(),
                }
            ),
        }
        assert!(
            push.extensions.is_none(),
            "no Push-level extensions on the MVP path"
        );
    }

    /// R121g — `build_push_aliased` produces a `WireexprLocal`
    /// with the non-zero mapping id, while `build_push_literal`
    /// produces id=0 + inline suffix. The aliased Push is the
    /// efficient repeated-keyexpr shape that follows a peer-side
    /// `DeclKexpr` registration.
    #[test]
    fn build_push_aliased_carries_non_zero_id_with_optional_suffix() {
        let pure = build_push_aliased(7, None, b"hello").unwrap();
        match &pure.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(w) => {
                assert_eq!(w.id, 7, "pure aliased Push id must equal mapping_id");
                assert_eq!(
                    w.suffix,
                    Default::default(),
                    "pure aliased Push must omit suffix"
                );
                assert_eq!(
                    w.suffix_len,
                    Default::default(),
                    "pure aliased Push must omit suffix_len"
                );
            }
            _ => panic!("build_push_aliased must produce a WireexprLocal arm"),
        }
        match &pure.body {
            PushOwnedVariant::CodecZenohMsgPut(p) => {
                assert_eq!(crate::put_payload::inline_bytes(p), Some(&b"hello"[..]));
                assert_eq!(p.payload_len, Some(5).into());
            }
            _ => panic!("build_push_aliased must wrap a MsgPut body"),
        }

        let composite = build_push_aliased(7, Some("tail"), b"hi").unwrap();
        match &composite.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(w) => {
                assert_eq!(w.id, 7);
                assert_eq!(
                    w.suffix
                        .as_option()
                        .map(|s| s.as_text().into_inner().as_str()),
                    Some("tail")
                );
                assert_eq!(w.suffix_len, Some(4).into());
            }
            _ => panic!("composite aliased Push must produce a WireexprLocal arm"),
        }
    }

    /// R121g — `build_push_aliased` rejects `mapping_id == 0` so a
    /// caller cannot silently produce a literal-keyexpr Push via
    /// the aliased entry point.
    #[test]
    #[should_panic(expected = "build_push_aliased requires a non-zero mapping id")]
    fn build_push_aliased_rejects_zero_mapping_id() {
        let _ = build_push_aliased(0, Some("demo"), b"");
    }

    /// R219 — `build_push_del_literal` produces a literal-keyexpr
    /// Push whose body is the `MsgDel` arm (inner header 0x02,
    /// no payload, no timestamp / extensions). The outer Push
    /// header + WireexprLocal shape match the Put literal path.
    #[test]
    fn build_push_del_literal_shapes_struct_for_literal_keyexpr() {
        let push = build_push_del_literal("demo/test").unwrap();
        assert_eq!(
            push.header, 0x7D,
            "Push.header must carry N_MID_PUSH (0x1D) | M (0x40) | N (0x20) — same as the Put literal path"
        );
        match &push.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(arm) => {
                assert_eq!(arm.id, 0, "literal-keyexpr path uses id=0 sentinel");
                assert_eq!(
                    arm.suffix
                        .as_option()
                        .map(|s| s.as_text().into_inner().as_str()),
                    Some("demo/test"),
                    "suffix must carry the literal keyexpr string"
                );
                assert_eq!(
                    arm.suffix_len,
                    Some(9).into(),
                    "suffix_len must match suffix.len() for the VLE writer"
                );
            }
            WireexprOwnedVariant::WireexprNonlocal(_) => {
                panic!("literal-keyexpr path must select the WireexprLocal arm (M=1)")
            }
        }
        match &push.body {
            PushOwnedVariant::CodecZenohMsgDel(del) => {
                assert_eq!(del.header, 0x02, "MsgDel header MID = 0x02 with no flags");
                assert!(
                    del.timestamp.is_none(),
                    "MVP Del path emits no timestamp flag"
                );
                assert!(
                    del.extensions.is_none(),
                    "MVP Del path emits no MsgDel-level extensions"
                );
            }
            other => panic!(
                "build_push_del_literal must emit MsgDel body, got {:?}",
                match other {
                    PushOwnedVariant::CodecZenohMsgPut(_) => "MsgPut",
                    PushOwnedVariant::Default { .. } => "Default",
                    PushOwnedVariant::CodecZenohMsgDel(_) => unreachable!(),
                }
            ),
        }
        assert!(
            push.extensions.is_none(),
            "no Push-level extensions on the MVP path"
        );
    }

    /// R219 — `build_push_del_aliased` produces a DECLARE-aliased
    /// Push whose body is the `MsgDel` arm. Both pure-aliased
    /// (suffix=None) and composite-aliased (suffix=Some) shapes are
    /// exercised so the N-flag derivation matches the Put aliased
    /// path. The MsgDel body content is identical across shapes.
    #[test]
    fn build_push_del_aliased_carries_non_zero_id_with_optional_suffix() {
        let pure = build_push_del_aliased(7, None).unwrap();
        assert_eq!(
            pure.header,
            wire_const::N_MID_PUSH | FLAG_PUSH_M,
            "pure aliased Push (no suffix) must clear the N flag",
        );
        match &pure.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(w) => {
                assert_eq!(w.id, 7, "pure aliased Push id must equal mapping_id");
                assert_eq!(
                    w.suffix,
                    Default::default(),
                    "pure aliased Push must omit suffix"
                );
                assert_eq!(
                    w.suffix_len,
                    Default::default(),
                    "pure aliased Push must omit suffix_len"
                );
            }
            _ => panic!("build_push_del_aliased must produce a WireexprLocal arm"),
        }
        match &pure.body {
            PushOwnedVariant::CodecZenohMsgDel(d) => {
                assert_eq!(d.header, 0x02);
            }
            _ => panic!("build_push_del_aliased must wrap a MsgDel body"),
        }

        let composite = build_push_del_aliased(7, Some("tail")).unwrap();
        assert_eq!(
            composite.header,
            wire_const::N_MID_PUSH | FLAG_PUSH_M | 0x20,
            "composite aliased Push (suffix present) must set the N flag",
        );
        match &composite.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(w) => {
                assert_eq!(w.id, 7);
                assert_eq!(
                    w.suffix
                        .as_option()
                        .map(|s| s.as_text().into_inner().as_str()),
                    Some("tail")
                );
                assert_eq!(w.suffix_len, Some(4).into());
            }
            _ => panic!("composite aliased Push must produce a WireexprLocal arm"),
        }
        match &composite.body {
            PushOwnedVariant::CodecZenohMsgDel(d) => {
                assert_eq!(d.header, 0x02);
            }
            _ => panic!("composite aliased Push must wrap a MsgDel body"),
        }
    }

    /// R219 — `build_push_del_aliased` rejects `mapping_id == 0` so
    /// a caller cannot silently produce a literal-keyexpr Del Push
    /// via the aliased entry point.
    #[test]
    #[should_panic(expected = "build_push_del_aliased requires a non-zero mapping id")]
    fn build_push_del_aliased_rejects_zero_mapping_id() {
        let _ = build_push_del_aliased(0, Some("demo"));
    }

    /// R219 — round-trip the literal-keyexpr Del path through
    /// `encode_frame_with_push` + `parse_inbound` so the wz
    /// receive-side parser surfaces the `MsgDel` inner body
    /// (not `MsgPut`) on the decoded `Push`. Establishes the wire-
    /// shape witness that pairs with the e2e zenoh-pico interop
    /// test — z_sub's printout cannot distinguish Del from
    /// empty-Put, so the codec-level round-trip is the definitive
    /// proof that the wz-side encoder emits the Del MID.
    #[test]
    fn build_push_del_literal_round_trips_through_frame_decode_as_msg_del() {
        let push = build_push_del_literal("demo/test").unwrap();
        let wire = encode_frame_with_push(/*sn=*/ 0, push, /*reliable=*/ true);
        let parsed = parse_inbound(&wire).expect("parse_inbound on Del-bearing Frame");
        let payload = match parsed {
            InboundFrame::Frame { payload, .. } => payload,
            _ => panic!("expected Frame variant from parse_inbound"),
        };
        let messages =
            parse_frame_payload(&payload).expect("parse_frame_payload on Del-bearing Frame");
        assert_eq!(
            messages.len(),
            1,
            "Frame must carry exactly one Push record after round-trip"
        );
        match &messages[0] {
            NetworkMessage::Push(p) => match &p.body {
                PushOwnedVariant::CodecZenohMsgDel(d) => {
                    assert_eq!(
                        d.header, 0x02,
                        "round-tripped MsgDel must preserve its MID byte"
                    );
                }
                other => panic!(
                    "round-tripped Push body must be MsgDel, got {:?}",
                    match other {
                        PushOwnedVariant::CodecZenohMsgPut(_) => "MsgPut",
                        PushOwnedVariant::Default { .. } => "Default",
                        PushOwnedVariant::CodecZenohMsgDel(_) => unreachable!(),
                    }
                ),
            },
            _ => panic!("expected NetworkMessage::Push from round-trip"),
        }
    }

    #[test]
    fn push_metadata_is_empty_returns_true_only_when_all_fields_none() {
        let empty = PushMetadata::default();
        assert!(empty.is_empty());

        let stamp = TimestampHint::default();
        let with_ts = PushMetadata {
            timestamp: Some(&stamp),
            ..Default::default()
        };
        assert!(!with_ts.is_empty());

        let with_qos = PushMetadata {
            qos: Some(QosLevel::from_raw(0)),
            ..Default::default()
        };
        assert!(!with_qos.is_empty());
    }

    #[cfg(feature = "pubsub-qos")]
    #[test]
    fn build_push_literal_with_meta_sets_push_header_z_bit_when_qos_attached() {
        let meta = PushMetadata {
            qos: Some(QosLevel::from_raw(0x10)),
            ..Default::default()
        };
        let push = build_push_literal_with_meta("home/temp", b"22.5", &meta).unwrap();
        // Push.header bit 7 (0x80) = Z chain-continuation for outer
        // extensions. Must be set when an outer extension is present.
        assert_eq!(push.header & 0x80, 0x80);
        assert!(push.extensions.is_some());
        // No body metadata → MsgPut.extensions stays None.
        if let PushOwnedVariant::CodecZenohMsgPut(put) = &push.body {
            assert!(crate::put_payload::chain(put).is_empty());
            assert!(!put.z(), "MsgPut Z stays clear without body extensions");
        } else {
            panic!("CodecZenohMsgPut variant expected");
        }
    }

    #[cfg(all(
        feature = "pubsub-attachment",
        feature = "pubsub-timestamp",
        feature = "pubsub-encoding",
        feature = "pubsub-source-info",
        feature = "pubsub-qos"
    ))]
    #[test]
    fn build_push_literal_with_meta_round_trips_through_codec_encode_decode() {
        // End-to-end: build → encode_to_vec → decode → field equality.
        // Validates that the wire form survives SCE's encode/decode
        // path with every metadata field set, not just that the
        // in-memory Push struct shape is correct.
        let stamp = TimestampHint::new(0x1122_3344_5566_7788, &[0xAA, 0xBB, 0xCC]).unwrap();
        let encoded = EncodingHint {
            packed_id: 5,
            schema: Some("text/plain".into()),
        };
        let source = SourceInfo::new(&[0x01, 0x02, 0x03, 0x04], 7, 42);
        let meta = PushMetadata {
            timestamp: Some(&stamp),
            encoding: Some(encoded.view()),
            source_info: Some(&source),
            attachment: Some(b"attach"),
            qos: Some(QosLevel::from_raw(0b0001_1010)),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "group-link-once")]
            way_number: None,
        };
        let push = build_push_literal_with_meta("home/temp", b"payload", &meta).unwrap();
        let encoded = push.wire();

        // Decode back via SCE-emitted cursor path. wz-codecs re-exports
        // SceCursor through the runtime crate; use the same path the
        // dispatcher takes when handling wire-arrived frames.
        let mut cursor = sce_forge_runtime::codec::SceCursor::new(&encoded);
        let decoded = Push::decode(&mut cursor)
            .expect("Push round-trip decode")
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();

        // Outer Push extensions: qos must round-trip.
        let outer = decoded
            .extensions
            .as_option()
            .map(core::ops::Deref::deref)
            .expect("outer ext chain present");
        assert_eq!(outer.len(), 1);
        if let wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZint(z) = &outer[0].body {
            assert_eq!(z.value, 0b0001_1010);
        } else {
            panic!("qos outer ext must decode to ExtZint");
        }

        // Inner MsgPut: timestamp/encoding/extensions round-trip.
        if let PushOwnedVariant::CodecZenohMsgPut(put) = &decoded.body {
            let ts = put.timestamp.as_option().expect("timestamp round-trips");
            assert_eq!(ts.time, 0x1122_3344_5566_7788);
            assert_eq!(ts.zid.as_slice(), &[0xAA, 0xBB, 0xCC]);
            let enc = put.encoding.as_option().expect("encoding round-trips");
            assert_eq!(enc.packed_id, 5);
            assert_eq!(
                enc.schema
                    .as_option()
                    .map(|s| s.as_bytes().into_inner().as_slice()),
                Some(&b"text/plain"[..])
            );
            let body_exts = crate::put_payload::chain(put);
            assert_eq!(body_exts.len(), 2, "source_info + attachment");
            // Use the runtime's dispatcher projection to validate the
            // bytes resolve back to the original metadata.
            let si = crate::sample::extract_source_info(body_exts)
                .expect("source_info round-trips through wire");
            assert_eq!(
                (si.zid(), si.eid(), si.sn()),
                (&[0x01, 0x02, 0x03, 0x04][..], 7, 42)
            );
            let att = crate::attachment::decode_attachment_ext(
                body_exts,
                crate::attachment::ATTACHMENT_EXT_ID_PUSH,
            )
            .map(<[u8]>::to_vec)
            .expect("attachment round-trips through wire");
            assert_eq!(att, b"attach");
        } else {
            panic!("CodecZenohMsgPut variant expected");
        }
    }

    // Constructs every PushMetadata field (incl. encoding / source_info /
    // qos) to prove the Del wire form DROPS encoding, so it gates on all of
    // those features even though the encoding is intentionally not emitted.
    #[cfg(all(
        feature = "pubsub-attachment",
        feature = "pubsub-timestamp",
        feature = "pubsub-encoding",
        feature = "pubsub-source-info",
        feature = "pubsub-qos"
    ))]
    #[test]
    fn build_push_del_literal_with_meta_round_trips_metadata_minus_encoding() {
        // Del path: timestamp + source_info + attachment + qos must
        // round-trip; encoding has no parameter slot so the wire form
        // cannot carry it. Mirrors the loopback path's projection.
        let stamp = TimestampHint::new(0xAABB_CCDD, &[0x42]).unwrap();
        let encoded = EncodingHint {
            packed_id: 99,
            schema: Some("ignored".into()),
        };
        let source = SourceInfo::new(&[0xDE, 0xAD], 1, 2);
        let meta = PushMetadata {
            timestamp: Some(&stamp),
            encoding: Some(encoded.view()),
            source_info: Some(&source),
            attachment: Some(b"del-att"),
            qos: Some(QosLevel::from_raw(0x10)),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "group-link-once")]
            way_number: None,
        };
        let push = build_push_del_literal_with_meta("home/temp", &meta).unwrap();
        let encoded = push.wire();
        let mut cursor = sce_forge_runtime::codec::SceCursor::new(&encoded);
        let decoded = Push::decode(&mut cursor)
            .expect("Push(MsgDel) round-trip")
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();

        if let PushOwnedVariant::CodecZenohMsgDel(del) = &decoded.body {
            assert_eq!(del.timestamp.as_option().unwrap().time, 0xAABB_CCDD);
            let body_exts = del
                .extensions
                .as_option()
                .map(core::ops::Deref::deref)
                .expect("body ext chain present");
            // Del bodies carry source_info + attachment but NOT encoding.
            assert_eq!(body_exts.len(), 2);
            let si = crate::sample::extract_source_info(body_exts).unwrap();
            assert_eq!((si.eid(), si.sn()), (1, 2));
            // R2370 — decode at the DEL id. This test named
            // ATTACHMENT_EXT_ID_PUSH and PASSED, because the emit used the same
            // wrong id: a round trip is symmetric, so it cannot see an id that
            // is wrong on BOTH sides. That is why the repair needed a witness
            // naming the id against upstream rather than another round trip.
            let att = crate::attachment::decode_attachment_ext(
                body_exts,
                crate::attachment::ATTACHMENT_EXT_ID_DEL,
            )
            .map(<[u8]>::to_vec)
            .unwrap();
            assert_eq!(att, b"del-att");
        } else {
            panic!("CodecZenohMsgDel variant expected");
        }
    }

    #[test]
    fn reliteralize_push_passes_a_literal_keyexpr_through_verbatim() {
        // A literal (id=0) source is decodable by any peer as-is; reliteralize
        // returns it verbatim and IGNORES the passed keyexpr (the fast path).
        let literal = build_push_literal("demo/test", b"hi").unwrap();
        let fwd = reliteralize_push(&literal, "ignored/keyexpr").unwrap();
        assert_eq!(
            fwd, literal,
            "a literal source is forwarded verbatim, the keyexpr arg ignored"
        );
    }

    #[test]
    fn reliteralize_push_re_keys_an_aliased_keyexpr_to_a_literal() {
        // An aliased (id=9, no suffix) Put — its Push header has the N flag CLEAR.
        let aliased = build_push_aliased(9, None, b"hi").unwrap();
        assert_eq!(
            aliased.header,
            wire_const::N_MID_PUSH | FLAG_PUSH_M,
            "aliased source carries the N flag clear (no suffix)"
        );

        let fwd = reliteralize_push(&aliased, "home/temp").unwrap();

        match &fwd.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(arm) => {
                assert_eq!(arm.id, 0, "re-literalized to the id=0 sentinel");
                assert_eq!(
                    arm.suffix
                        .as_option()
                        .map(|s| s.as_text().into_inner().as_str()),
                    Some("home/temp")
                );
                assert_eq!(arm.suffix_len, Some(9).into());
            }
            WireexprOwnedVariant::WireexprNonlocal(_) => {
                panic!("re-literalize must select the WireexprLocal arm")
            }
        }
        // N flag SET (suffix now present), same header bit build_push_literal uses.
        assert_eq!(
            fwd.header,
            wire_const::N_MID_PUSH | FLAG_PUSH_M | 0x20,
            "N flag set after re-literalize (the keyexpr now carries a suffix)"
        );
        // The Put body is preserved verbatim through the re-key.
        match &fwd.body {
            PushOwnedVariant::CodecZenohMsgPut(put) => {
                assert_eq!(
                    crate::put_payload::inline_bytes(put),
                    Some(&b"hi"[..]),
                    "payload preserved through re-key"
                );
            }
            _ => panic!("MsgPut body expected"),
        }
    }
}
