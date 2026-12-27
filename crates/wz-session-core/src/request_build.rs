// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Request-builder cluster — runtime-agnostic wire-record construction
//! for the `z_get` initiator path. The minimal one-shot helpers
//! (`build_request_query` + the five `build_request_query_with_*`
//! layered variants) plus the fluent [`RequestQueryBuilder`] compose a
//! `Request(Query)` network message from a request id, a keyexpr
//! (literal / aliased / compound), and the optional Query-layer +
//! Request-layer settings — mirroring zenoh-pico's `_z_request_encode ->
//! _z_query_encode` chain.
//!
//! R311eh — lifted verbatim from `wz-runtime-tokio::session_glue`, the
//! mirror of the R311dv [`crate::response_build`] move. The cluster is
//! pure value construction over `wz_codecs` records (no `async`, no
//! `LinkDriver`, no tokio), so it belongs in the no_std core where both
//! the tokio (AP) and lwIP (MCU) runtimes can reach it.
//! `wz-runtime-tokio::session_glue` re-exports the public surface so
//! `crate::session_glue::{build_request_query*, RequestQueryBuilder,
//! REQUEST_QUERY_PARAMETERS_MAX_LEN, QUERY_EXT_ZBUF_MAX_LEN}` callers
//! (the `session.rs` `z_get` path + the session_glue regression /
//! byte-stable tests) resolve unchanged. The whole module gates on
//! `all(alloc, codec-request)` — without the Request codec there is no
//! wire frame to build, and the builders allocate owned codec buffers.

// The production query-body / request-level ext chains build with
// `Vec::new()` + `push` (the `vec![..]` macro is used only in the test
// module, which carries its own `use alloc::vec`).
#[cfg(feature = "request-query")]
use alloc::vec::Vec;

#[cfg(feature = "request-query")]
use wz_codecs::ext_zint::ExtZint;

// R3011 — a Request is built at the wire profile (`crate::wire`), the type a
// receive path hands to the registries, so the part types and the byte
// constructor are the wire-profile ones. The constructor keeps the name the
// default-profile helper has in `codec_owned`: what it builds is the same
// kind of field, at the profile the message is on.
// What only a Query's builders name; a build without `request-query` keeps the re-keying of a
// Request alone.
#[cfg(feature = "request-query")]
use crate::qos::{CongestionControl, Priority};
#[cfg(feature = "request-query")]
use crate::query_mode::{ConsolidationMode, QueryTarget, TARGET_EXT_ID};
#[cfg(feature = "request-query")]
use crate::query_parts::{QueryParts, PARAMETERS_RIDE};
#[cfg(feature = "request-query")]
use crate::request_routing_context::TIMEOUT_EXT_ID;
use crate::wire::parts::WireexprOwnedVariant;
#[cfg(feature = "request-query")]
use crate::wire::parts::{
    ExtEntryOwned, ExtEntryOwnedVariant, ExtZbufOwned, QueryOwned, TimestampOwned,
};
#[cfg(feature = "request-query")]
use crate::wire::wire_bytes as owned_bytes;
use crate::wire::RequestOwned;
#[cfg(feature = "request-query")]
use crate::wire::RequestOwnedVariant;
#[cfg(feature = "request-query")]
use crate::wire_key::{WireKey, WireKeyBuf};
use sce_forge_runtime::codec::CodecError;

/// R121j-1 — build a `Request` network-message that carries a
/// `Query` body, addressed to the keyexpr resolved by
/// `key`. Mirrors zenoh-pico
/// `_z_request_encode` at
/// `vendor/zenoh-pico/src/protocol/codec/network.c:114-169` with the
/// `_Z_REQUEST_QUERY` tag-arm + `_z_query_encode` body at
/// `vendor/zenoh-pico/src/protocol/codec/message.c:394-451`.
///
/// AP MVP scope: emits the minimal Query shape with no consolidation
/// (`Z_CONSOLIDATION_MODE_DEFAULT`), no parameters, no Query-level
/// extensions (body / info / attachment), and no Request-level
/// extensions (qos / tstamp / target / budget / timeout_ms). Under
/// these defaults zenoh-pico's `_z_msg_query_required_extensions`
/// returns zero, `_z_n_msg_request_needed_exts` returns zero, and
/// the outer Z flag stays clear — the wire reduces to:
///
/// ```text
///   [Request.header = _Z_MID_N_REQUEST (0x1C)
///                      | (suffix.is_some() ? 0x20 : 0)   // N
///                      | codegen-derived 0x40             // M from Local
///                      | (Z extensions = 0 here)]
///   VLE(rid)
///   wireexpr.encode  (id VLE + optional suffix_len VLE + suffix bytes)
///   [Query.header = _Z_MID_Z_QUERY (0x03)]   // no C / P / Z flags
/// ```
///
/// Future rounds add layered helpers:
///   - `build_request_query_with_consolidation(consolidation_mode)`
///     sets bit 5 (`_Z_FLAG_Z_Q_C`) + emits the 1-byte consolidation
///     value (message.c:411-413).
///   - `build_request_query_with_parameters(params)` sets bit 6
///     (`_Z_FLAG_Z_Q_P`) + emits the params slice (message.c:426-428).
///   - `build_request_query_with_exts(...)` adds the body / info /
///     attachment Query-level extensions or the qos / tstamp /
///     target / budget / timeout_ms Request-level extensions.
///
/// Each layered helper extends this byte-compare contract with its
/// own vectors; the minimal shape pinned here is the foundation.
///
/// `rid` is the request id the peer echoes back in its Response /
/// ResponseFinal; reuse by the caller is allowed but the AP MVP path
/// allocates a fresh `rid` per `z_get` to keep the in-flight Query
/// table simple.
///
/// `key` is the queried keyexpr as the wire names it ([`WireKey`]): a literal, the peer's mapping
/// for an id, or that mapping and a suffix. It has no value for no key.
#[cfg(feature = "request-query")]
pub fn build_request_query(
    rid: crate::wire_id::RequestId,
    key: WireKey<'_>,
) -> Result<RequestOwned, CodecError> {
    RequestQueryBuilder::new(rid, key).build()
}

/// Re-express a `Request`'s keyexpr as the literal `suffix` (c3c-3 B1
/// normalize) — the Request twin of
/// [`set_push_keyexpr_literal`](crate::push_build::set_push_keyexpr_literal):
/// set the keyexpr to a literal
/// ([`literal_wireexpr`](crate::wireexpr_build::literal_wireexpr)) AND the
/// header's `N` (suffix-present, `0x20`; zenoh `request::flag::N = 1 << 5`,
/// `request.rs:23`) bit, which a literal keyexpr always carries. The two MUST
/// stay in sync — a clear `N` with a suffix-bearing wireexpr offset-shifts the
/// peer's decode of the following Query body. The linkstate forwarder calls
/// this on the outbound carrier so a downstream link (no shared alias table)
/// receives a self-contained literal Request, even when the inbound was a
/// pure-aliased Request whose `N` bit was clear.
pub fn set_request_keyexpr_literal(
    request: &mut RequestOwned,
    suffix: &str,
) -> Result<(), CodecError> {
    crate::wireexpr_build::set_literal_keyexpr_fields(
        &mut request.keyexpr,
        &mut request.header,
        suffix,
    )
}

/// R311y840 — re-key a `Request` for routing to a face that has no expr-id
/// mapping for the querier's keyexpr: the query-plane twin of
/// `push_build::reliteralize_push`, with the same contract. A Request already
/// carrying a literal (`id == 0`) keyexpr is decodable by any peer and is
/// returned verbatim; an aliased one is cloned and re-keyed to `keyexpr` as a
/// literal.
///
/// Separate from [`set_request_keyexpr_literal`] rather than layered over it at
/// the call site because the VERBATIM arm is the load-bearing half: rewriting an
/// already-literal Request would rebuild bytes the router is meant to pass
/// through untouched, and a router that re-encodes what it could relay is a
/// router whose output drifts from its input for no reason.
#[cfg(feature = "codec-request")]
pub fn reliteralize_request(
    request: &RequestOwned,
    keyexpr: &str,
) -> Result<RequestOwned, CodecError> {
    let already_literal = match &request.keyexpr.body {
        WireexprOwnedVariant::WireexprLocal(arm) => arm.id == 0,
        WireexprOwnedVariant::WireexprNonlocal(arm) => arm.id == 0,
    };
    if already_literal {
        return Ok(request.clone());
    }
    let mut routed = request.clone();
    set_request_keyexpr_literal(&mut routed, keyexpr)?;
    Ok(routed)
}

/// R311mu (Level B, B5b-2b-2) — metadata-bearing `Request(Query)`
/// builder: the build half of the prior
/// `SessionLinkActions::send_request_query_with_meta` (dispatch stays on
/// the action bundle). Extracted so the `z_get` initiator path can route
/// the Query through the transport send seam
/// (`Session::send_network_message`) as a `NetworkMessage::Request` value
/// — the same build/dispatch split `build_push_aliased_with_meta` &
/// kin already give the publish path. Threads each set
/// [`QueryMetadata`](crate::metadata::QueryMetadata) slot onto the fluent
/// [`RequestQueryBuilder`]; `build()` emits the Query exts in zenoh-pico
/// body order (value 0x03 -> source_info 0x01 -> attachment 0x05) regardless
/// of the setter call order. Written in `form`, the asking session's: its target goes only where the
/// form carries one.
#[cfg(feature = "request-query")]
pub fn build_request_query_with_meta(
    rid: crate::wire_id::RequestId,
    key: WireKey<'_>,
    meta: &crate::metadata::QueryMetadata,
    form: crate::policy::QueryForm,
) -> Result<RequestOwned, CodecError> {
    build_request_query_of(rid, key, &QueryParts::of_metadata(meta), form)
}

/// [`build_request_query_with_meta`] of a query whose slots lie with their holder: `query` is read
/// where it lies, and the Request holds the one copy of its bytes.
#[cfg(feature = "request-query")]
pub fn build_request_query_of(
    rid: crate::wire_id::RequestId,
    key: WireKey<'_>,
    query: &QueryParts<'_>,
    form: crate::policy::QueryForm,
) -> Result<RequestOwned, CodecError> {
    let mut builder = RequestQueryBuilder::new(rid, key);
    if let Some(target) = query.target.filter(|_| form.carries_target()) {
        builder = builder.request_target(target);
    }
    if query.timeout_ms != 0 {
        builder = builder.request_timeout_ms(query.timeout_ms as u64);
    }
    // Request-level QoS ext threading. UNGATED, matching the
    // [`RequestQueryBuilder::request_qos`] setter it feeds and the
    // `QueryParts::qos` slot itself — there is no `query-qos` cargo atom;
    // the Request outer QoS ext is part of the Request envelope every query
    // build already emits into, not a separately composable codec vertical.
    //
    // The DEFAULT byte is SUPPRESSED, mirroring the Push side's
    // `build_push_outer_extensions` treatment: zenoh-pico decodes an absent
    // qos ext as `_Z_N_QOS_DEFAULT` (`_val = 5` = Data / Drop / no-express),
    // so emitting `QosLevel::DEFAULT` explicitly would put bytes on the wire
    // that carry no information and would make an options-default `z_get`
    // wire-differ from a no-options one.
    if query.qos != crate::sample::QosLevel::DEFAULT {
        builder = builder.request_qos(query.qos.raw);
    }
    #[cfg(feature = "pubsub-ts-stack")]
    if let Some(stack) = query.ts_stack {
        builder = builder.request_ts_stack(stack);
    }
    builder.build_over(build_query(query)?)
}

/// transport-shm -- give a built Query the VALUE that a shared-memory buffer holds:
/// the marker, then the value as a declared length, an encoding, a count and one
/// slice whose bytes are `descriptor`. This is what upstream writes for a query whose
/// value it sends through shared memory, and what its receiver reads back
/// (`commons/zenoh-codec/src/zenoh/mod.rs` @ `impl<W, const VID: u8, const SID: u8> WCodec<(&ext::ValueType<{ VID }, { SID }>, bool), &mut W>`).
///
/// The marker and the value go FIRST in the chain, before the source info and the
/// attachment, as a plain value does (pico's `_z_query_encode` order), and the
/// chain's continuation flags are set over the whole chain again.
///
/// The length it declares is upstream's: the encoding's bytes plus, for each
/// slice, one byte and the LOGICAL length of the buffer, which is `data_len` and not
/// the length of the descriptor written (`commons/zenoh-codec/src/core/zbuf.rs` @
/// `message.zslices().fold(0, |acc, x| acc + 1 + x.len())`). A receiver that follows
/// upstream requires the length to cover the encoding and reads the slices by
/// their own structure, so this is the number upstream's own writer puts there and
/// not a minimum.
///
/// A Query that already carries a value is refused: two values in one chain are two
/// extensions at one identifier, and which one a receiver reads is its own business.
#[cfg(all(feature = "request-query", feature = "transport-shm"))]
pub fn attach_query_value_shm(
    query: &mut crate::wire::parts::QueryOwned,
    encoding: &crate::sample::EncodingHint,
    descriptor: &crate::extshm::ShmDescriptor,
) -> Result<(), CodecError> {
    use crate::ext_header::{body_ext_id, EXT_ENC_ZBUF, EXT_FLAG_Z};
    use crate::wire::parts::{QueryExtEntryOwned, QueryExtEntryOwnedVariant};
    use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
    use wz_codecs::ext_unit::ExtUnit;
    use wz_codecs::query_value_zbuf::{QueryValueZbufAfterShm, QueryValueZbufOwned};

    if crate::ext_view::last_by_eid(
        crate::held_list::HeldList::entries(&query.extensions).unwrap_or(&[]),
        crate::ext_header::body_eid::QUERY_VALUE,
    )
    .is_some()
    {
        // The chain already describes a value, and so does the one asked for: two
        // descriptions of one wire that contradict each other, which is what
        // this error says of a chain and a field.
        return Err(CodecError::PresentIfMismatch);
    }

    let descriptor_bytes = crate::extshm::encode_shm_descriptor(descriptor);
    let encoding_codec = encoding.to_codec()?;
    let declared = (encoding_codec.encode_to_vec().len() as u64)
        .saturating_add(1)
        .saturating_add(u64::from(descriptor.data_len));
    // The marker is a unit of an identity no arm of the Query's entry names.
    let marker =
        crate::ext_view::query_ext_from_generic(ExtEntryOwned::<crate::wire::WireStorage> {
            header: body_ext_id::QUERY_SHM,
            body: ExtEntryOwnedVariant::CodecZenohExtUnit(ExtUnit::default()),
        })?;
    let value = QueryExtEntryOwned {
        header: EXT_ENC_ZBUF | body_ext_id::QUERY_BODY,
        body: QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(QueryValueZbufOwned {
            after_shm: QueryValueZbufAfterShm::AfterShm {
                encoding: encoding_codec.try_into_owned_in::<crate::wire::WireStorage>()?,
                slices: crate::put_payload::shm_slices::<crate::wire::WireStorage, _, _>(
                    &descriptor_bytes,
                )?,
                value_len: declared,
            },
            slice_count: Some(1).into(),
        }),
    };

    let mut chain = alloc::vec![marker, value];
    chain.extend(
        query
            .extensions
            .take()
            .map(|lawful| lawful.into_parts().1.into_inner())
            .unwrap_or_default(),
    );
    // The marker and the value at least, so the last is the chain's last entry.
    let last = chain.len().saturating_sub(1);
    for (i, ext) in chain.iter_mut().enumerate() {
        ext.header = if i == last {
            ext.header & !EXT_FLAG_Z
        } else {
            ext.header | EXT_FLAG_Z
        };
    }
    query.header |= 0x80; // Q_Z: the chain is present
    query.extensions = Some(crate::held_list::lawful(crate::held_list::held(chain)?)?).into();
    Ok(())
}

/// The value of a Query, if its extension chain holds one as a list of slices: the entry and the
/// slices. A value that is a run of bytes, or a Query without one, answers `None`. The value is
/// the last entry of its identity, the one every reader of the chain reads
/// ([`crate::ext_view::last_by_eid`]), so a forwarder re-expresses the value its peer will read.
#[cfg(all(feature = "request-query", feature = "transport-shm"))]
fn sliced_query_value(
    query: &crate::wire::parts::QueryOwned,
) -> Option<(
    usize,
    &[wz_codecs::zbuf_slice::ZbufSliceOwned<crate::wire::WireStorage>],
)> {
    use crate::ext_header::body_eid;
    use crate::held_list::HeldList;
    use crate::wire::parts::QueryExtEntryOwnedVariant;
    use wz_codecs::query_value_zbuf::QueryValueZbufAfterShm;

    let entries = query.extensions.entries()?;
    let index = crate::ext_view::last_index_by_eid(entries, body_eid::QUERY_VALUE)?;
    match &entries.get(index)?.body {
        QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(value) => match &value.after_shm {
            QueryValueZbufAfterShm::AfterShm { slices, .. } => Some((index, slices.as_slice())),
            QueryValueZbufAfterShm::NotAfterShm { .. } => None,
        },
        _ => None,
    }
}

/// transport-shm -- the serialized descriptor of every shared-memory slice of a Query's value, in
/// order. Empty for a Query whose value is bytes or absent, which is nearly every Query.
#[cfg(all(feature = "request-query", feature = "transport-shm"))]
pub fn query_value_shm_descriptors(query: &crate::wire::parts::QueryOwned) -> Vec<&[u8]> {
    sliced_query_value(query)
        .map(|(_, slices)| crate::put_payload::shm_descriptors_of(slices))
        .unwrap_or_default()
}

/// transport-shm -- what a Query whose value went through shared memory says of that value: its
/// encoding, and the serialized descriptor of each of its shared-memory slices in order. A reader
/// of the value (a queryable of the session that routed the Query) reads the chunks the
/// descriptors name and takes the encoding from here. `None` for a Query whose value is bytes, or
/// that has none, or whose value is slices none of which is a descriptor.
#[cfg(all(feature = "request-query", feature = "transport-shm"))]
pub fn query_value_shm_parts(
    query: &crate::wire::parts::QueryOwned,
) -> Option<(crate::sample::EncodingHint, Vec<&[u8]>)> {
    use crate::wire::parts::QueryExtEntryOwnedVariant;
    use wz_codecs::query_value_zbuf::QueryValueZbufAfterShm;

    let (index, slices) = sliced_query_value(query)?;
    let descriptors = crate::put_payload::shm_descriptors_of(slices);
    if descriptors.is_empty() {
        return None;
    }
    let entry = crate::held_list::HeldList::entries(&query.extensions)?.get(index)?;
    let QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(value) = &entry.body else {
        return None;
    };
    let QueryValueZbufAfterShm::AfterShm { encoding, .. } = &value.after_shm else {
        return None;
    };
    Some((
        crate::sample::EncodingHint::from_codec(encoding),
        descriptors,
    ))
}

/// transport-shm -- re-express the shared-memory slices of a Query's VALUE for ONE peer, in place:
/// the query twin of [`crate::put_payload::relay_shm_slices`], and upstream's `map_to_partner`
/// run on the value of a `Request` (`io/zenoh-transport/src/common/shm/interop.rs` @
/// `fn map_to_partner<`, which `map_zmsg_to_partner` applies to a query's `ext_body`).
///
/// `decide` is offered the descriptor bytes of EACH shared-memory slice, in order, exactly once,
/// and answers [`Relayed::Descriptor`](crate::put_payload::Relayed::Descriptor) to keep the slice
/// a descriptor, [`Relayed::Bytes`](crate::put_payload::Relayed::Bytes) to send what the chunk
/// holds, or `None` for a slice it holds nothing for, which fails the whole Query and leaves it
/// untouched.
///
/// The length the value declares is not touched while a descriptor is left: it counts the
/// LOGICAL length of each slice (see [`attach_query_value_shm`]), a descriptor of the chunk and
/// the bytes of the same chunk have the same one, and so the number the sender wrote is the
/// number of the rewritten value.
///
/// When no shared-memory slice is left the value is a run of bytes again: the entry becomes the
/// plain value (`encoding || payload`), the marker leaves the chain, the continuation flags are
/// renormalised over what is left, and an empty chain is absent and takes the header's `Z` flag
/// with it. A peer that cannot read shared memory is never sent the marker, because its reader
/// would take the first bytes of the value for a count of slices.
#[cfg(all(feature = "request-query", feature = "transport-shm"))]
pub fn relay_query_value_shm(
    query: &mut crate::wire::parts::QueryOwned,
    decide: impl FnMut(&[u8]) -> Option<crate::put_payload::Relayed>,
) -> Result<(), crate::put_payload::RelayFault> {
    use crate::ext_header::{body_ext_id, EXT_ENC_ZBUF, EXT_FLAG_Z};
    use crate::put_payload::{
        has_shared_slice, join_slices, remake_slices, slice_list, RelayFault,
    };
    use crate::wire::parts::{QueryExtEntryOwned, QueryExtEntryOwnedVariant};
    use wz_codecs::query_value_zbuf::{QueryValueZbufAfterShm, QueryValueZbufOwned};

    let Some((index, slices)) = sliced_query_value(query) else {
        return Ok(());
    };
    let remade = remake_slices(slices, decide)?;
    let unrepresentable = |_| RelayFault::Unrepresentable;
    let entries = crate::held_list::HeldList::entries(&query.extensions)
        .ok_or(RelayFault::Unrepresentable)?;
    let Some(QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(value)) =
        entries.get(index).map(|entry| &entry.body)
    else {
        return Err(RelayFault::Unrepresentable);
    };

    let mut kept: Vec<QueryExtEntryOwned> = Vec::new();
    if has_shared_slice(&remade) {
        let mut value = value.clone();
        value.slice_count = Some(remade.len() as u32).into();
        let QueryValueZbufAfterShm::AfterShm { slices, .. } = &mut value.after_shm else {
            return Err(RelayFault::Unrepresentable);
        };
        *slices = slice_list(&remade)?;
        for (position, ext) in entries.iter().enumerate() {
            let mut ext = ext.clone();
            if position == index {
                ext.body = QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(value.clone());
            }
            kept.push(ext);
        }
        // No entry came or went, so the continuation flags are as they were.
        query.extensions = Some(query_chain(kept)?).into();
        return Ok(());
    }

    // No descriptor is left: the value is the encoding and the bytes of the slices, as a peer that
    // reads no shared memory reads it.
    let QueryValueZbufAfterShm::AfterShm { encoding, .. } = &value.after_shm else {
        return Err(RelayFault::Unrepresentable);
    };
    let payload = join_slices(remade);
    let plain = QueryExtEntryOwned {
        header: EXT_ENC_ZBUF | body_ext_id::QUERY_BODY,
        body: QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(QueryValueZbufOwned {
            after_shm: QueryValueZbufAfterShm::NotAfterShm {
                value: wz_codecs::query_value::QueryValueOwned {
                    encoding: encoding.clone(),
                    payload: crate::wire::wire_bytes(&payload).map_err(unrepresentable)?,
                },
            },
            slice_count: Default::default(),
        }),
    };
    for (position, ext) in entries.iter().enumerate() {
        if position == index {
            kept.push(plain.clone());
        } else if crate::ext_header::ext_eid(ext.header) != body_ext_id::QUERY_SHM {
            // The marker is dropped by its identity, as the chain read it: an
            // extension that shares only its 4-bit id is another extension.
            kept.push(ext.clone());
        }
    }
    // The value's plain entry at least, so the last is the chain's last entry.
    let last = kept.len().saturating_sub(1);
    for (position, ext) in kept.iter_mut().enumerate() {
        ext.header = if position == last {
            ext.header & !EXT_FLAG_Z
        } else {
            ext.header | EXT_FLAG_Z
        };
    }
    query.extensions = Some(query_chain(kept)?).into();
    Ok(())
}

/// `entries` as the extension chain of a wire-profile Query.
#[cfg(all(feature = "request-query", feature = "transport-shm"))]
fn query_chain(
    entries: Vec<crate::wire::parts::QueryExtEntryOwned>,
) -> Result<
    wz_codecs::query::QueryExtensionsList<crate::wire::WireStorage>,
    crate::put_payload::RelayFault,
> {
    let unrepresentable = |_| crate::put_payload::RelayFault::Unrepresentable;
    crate::held_list::lawful(crate::held_list::held(entries).map_err(unrepresentable)?)
        .map_err(unrepresentable)
}

/// R121j-2a — fluent builder for `Request(Query)` that composes the
/// layered options exposed individually by R121j-1a/1b/1c/1d/1e
/// (consolidation / parameters / Query-attachment / Request-timeout
/// / Request-target). The five one-shot helpers below stay as thin
/// wrappers around this builder so existing callers see no surface
/// change; the builder unlocks the multi-layer composition that the
/// one-shot helpers cannot express (each one-shot resets the
/// extensions vec, so chaining two of them via `.body` mutation
/// silently drops the first).
///
/// Setter validation (panic conditions) is preserved per layer:
/// `parameters` rejects empty / oversize, `query_attachment` rejects
/// empty / oversize, `request_timeout_ms` rejects zero. The default
/// values that zenoh-pico's encoder omits from the wire
/// (`ConsolidationMode::AUTO`, `QueryTarget::BEST_MATCHING`, empty
/// params / attachment, zero timeout) remain non-representable —
/// callers wanting any of those simply do not call the corresponding
/// setter, leaving the field as `None` in the builder so `build()`
/// emits the minimal-shape wire bytes that match zenoh-pico's
/// encode-on-non-default predicate at network.c / message.c.
///
/// Request-level extension ordering at `build()` time follows
/// zenoh-pico's `_z_request_encode` chain
/// (vendor/zenoh-pico/src/protocol/codec/network.c:122-167):
/// qos → tstamp → target → budget → timeout. The intermediate Z
/// chain-continuation bits are set on every entry except the last.
/// (Only target + timeout are implemented as setters today; qos /
/// tstamp / budget sub-setters layer in once their codec wiring lands
/// — see the audit-traced carry in the Round 121j-1d /1e entries.)
/// The type a Request's reply BUDGET is carried as, and the ONE place its
/// width is written down.
///
/// R311y901, open-debt item 410. This row's pair is a PRODUCER rather than a
/// reader — nothing in this tree consumes a `budget` extension — so the width
/// binding runs the other way: [`RequestQueryBuilder::request_budget`] accepts
/// a `Budget`, and `dissect::read_budget_z64` narrows to [`BUDGET_BITS`]. Both
/// come from this alias, so the `32` literal the dissector used to carry is
/// gone.
///
/// Upstream is `BudgetType::new(l.value as u32)` over a `NonZeroU32`
/// (`commons/zenoh-codec/src/network/request.rs`
/// @ `ext_limit = ext::BudgetType::new(l.value as u32);`), which is why the setter
/// refuses zero: a low word of zero collapses the extension to `None` and the
/// query runs with no budget at all. That second half is what the dissector's
/// `absent_to_receiver` reports, and it is bound to the same fact.
#[cfg(feature = "codec-request")]
pub type Budget = u32;

/// How many bits of a `budget` extension a receiver acts on — derived from
/// [`Budget`] rather than restated.
#[cfg(feature = "codec-request")]
pub const BUDGET_BITS: u32 = Budget::BITS;

/// The Query body a Request carries: its consolidation, its parameters and its body extensions
/// (the value, the source info, the attachment), set one by one inside [`RequestQueryBuilder`]. Whoever
/// has them all states them to [`build_query`].
#[cfg(feature = "request-query")]
#[derive(Default)]
pub struct QueryBuilder {
    consolidation: Option<ConsolidationMode>,
    parameters: Option<Vec<u8>>,
    #[cfg(feature = "query-source-info")]
    source_info: Option<crate::sample::SourceInfo>,
    #[cfg(feature = "query-attachment")]
    attachment: Option<Vec<u8>>,
    #[cfg(feature = "query-value")]
    value: Option<(crate::sample::EncodingHint, Vec<u8>)>,
}

#[cfg(feature = "request-query")]
impl QueryBuilder {
    /// A Query body with nothing set: the header alone.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the Query-body consolidation mode. Subsequent calls
    /// overwrite (last-wins; standard builder idiom). See
    /// [`ConsolidationMode`] for the wire-byte contract.
    pub fn consolidation(mut self, mode: ConsolidationMode) -> Self {
        self.consolidation = Some(mode);
        self
    }

    /// Set the Query-body parameters slice. Panics on empty
    /// (zenoh-pico's encoder clears Q_P on empty) and on
    /// `len > REQUEST_QUERY_PARAMETERS_MAX_LEN` (wz codec bound).
    pub fn parameters(mut self, params: &[u8]) -> Self {
        assert!(
            !params.is_empty(),
            "QueryBuilder::parameters requires a non-empty params slice",
        );
        assert_parameters_fit(params);
        self.parameters = Some(params.to_vec());
        self
    }

    /// Set the Query-level source-info extension (querier identity:
    /// zid / eid / sn). Gated on `query-source-info` (wire-data helper)
    /// so a `codec-request` subset that does not compose querier
    /// provenance carries no source-info encode path. The ext is emitted
    /// as `ENC_ZBUF | 0x01` on the Query body chain (zenoh-pico
    /// `_z_query_encode` message.c:438-444) — the same wire shape as the
    /// Push body source-info, built through the shared
    /// [`crate::source_info_ext::encode_source_info_ext_body`] SSOT.
    #[cfg(feature = "query-source-info")]
    pub fn query_source_info(mut self, source_info: crate::sample::SourceInfo) -> Self {
        self.source_info = Some(source_info);
        self
    }

    /// Set the Query-level attachment extension payload. Panics on empty
    /// (zenoh-pico's `_z_bytes_check` predicate clears the ext for an empty
    /// slice, so an empty attachment is a caller error). Gated on
    /// `query-attachment` (wire-data helper) so a `codec-request` subset that
    /// does not compose query attachments carries no attachment encode path.
    ///
    /// **Size (A8c-1, corrected by the A8c session-review):** there is NO
    /// builder-side size cap. This whole module is
    /// `#[cfg(all(alloc, codec-request))]` (lib.rs), so it only ever compiles
    /// with the `alloc` feature, where the ExtZbuf `value` carrier is an
    /// unbounded `Vec` (the `N` of `SceBytes<N>` is advisory under `alloc` —
    /// every `sce:max-size` field degrades to unbounded, proven by the
    /// 200-byte reply attachment, A8a), matching zenoh's unbounded query
    /// `ZBytes`. So a large attachment — e.g. a storage
    /// `AlignmentQuery::Diff` / `Intervals` / `Events`, which exceeds 32
    /// bytes — rides intact. [`QUERY_EXT_ZBUF_MAX_LEN`] (`32`) is the `no_std`
    /// DECODE bound only: a `no_std` wz peer decodes the ext into a
    /// `heapless::Vec<u8, 32>` and rejects an over-32 attachment with
    /// `CodecError::TooManyElements` (a clean type-level reject, not
    /// corruption). The A8c-1 `#[cfg(not(alloc))]` assert that lived here was
    /// dead code (this module never compiles under `not(alloc)`) and was
    /// removed; zenoh and alloc-wz peers accept arbitrarily large ZBuf.
    #[cfg(feature = "query-attachment")]
    pub fn query_attachment(mut self, attachment: &[u8]) -> Self {
        assert!(
            !attachment.is_empty(),
            "QueryBuilder::query_attachment requires a non-empty attachment slice",
        );
        self.attachment = Some(attachment.to_vec());
        self
    }

    /// Set the Query-level VALUE extension (the querier's attached payload +
    /// encoding — the "Q_B / Q_E" wire slots). Gated on `query-value` (wire-data
    /// helper) so a `codec-request` subset that does not compose querier values
    /// carries no value encode path. The ext is emitted as `ENC_ZBUF | 0x03` on
    /// the Query body chain — FIRST, before source_info (`0x01`) and attachment
    /// (`0x05`), matching zenoh-pico's `_z_query_encode` emit order (body →
    /// info → attachment, `message.c:433-448`) — built through the shared
    /// [`crate::query_value_ext::encode_query_value_ext`] SSOT. `encoding` is a
    /// required argument; pass the zero encoding
    /// (`EncodingHint { packed_id: 0, schema: None }`) to attach only a payload.
    /// Unlike attachment, an EMPTY payload is allowed (a value may be
    /// encoding-only) — but a fully-empty value (empty payload AND the zero
    /// encoding) emits NO ext at all, matching zenoh-pico's `.body` predicate
    /// (`build()` applies the guard, so this setter never forces a spurious
    /// empty value ext).
    #[cfg(feature = "query-value")]
    pub fn query_value(mut self, payload: &[u8], encoding: crate::sample::EncodingHint) -> Self {
        self.value = Some((encoding, payload.to_vec()));
        self
    }

    /// Materialise the Query body, as [`build_query`] does.
    pub fn build(self) -> Result<QueryOwned, CodecError> {
        query_body(&QueryParts {
            consolidation: self.consolidation,
            parameters: self.parameters.as_deref().unwrap_or(&[]),
            #[cfg(feature = "query-value")]
            value: self.value.as_ref().map(|(encoding, payload)| {
                (crate::sample::EncodingRef::of(encoding), payload.as_slice())
            }),
            #[cfg(feature = "query-source-info")]
            source_info: self.source_info.as_ref(),
            #[cfg(feature = "query-attachment")]
            attachment: self.attachment.as_deref().unwrap_or(&[]),
            ..QueryParts::PLAIN
        })
    }
}

/// The Query body `parts` states: its consolidation, value, source info, attachment and selector
/// parameters, each under the feature that composes it. The header has `Q_C` (0x20), `Q_P` (0x40)
/// and `Q_Z` (0x80) set as the consolidation, the parameters and the extension chain are there: an
/// attachment or parameters of no bytes state none, as zenoh-pico's encoder writes none. Panics on
/// parameters past [`REQUEST_QUERY_PARAMETERS_MAX_LEN`].
#[cfg(feature = "request-query")]
pub fn build_query(parts: &QueryParts<'_>) -> Result<QueryOwned, CodecError> {
    if PARAMETERS_RIDE {
        return query_body(parts);
    }
    query_body(&QueryParts {
        parameters: &[],
        anyke: false,
        ..*parts
    })
}

/// [`build_query`], with the parameters whatever the build composes: [`QueryBuilder::parameters`]
/// writes them in every build.
#[cfg(feature = "request-query")]
fn query_body(parts: &QueryParts<'_>) -> Result<QueryOwned, CodecError> {
    let mut query = QueryOwned {
        // MID 0x03 (_Z_MID_Z_QUERY); the flags follow from what is set.
        header: 0x03,
        consolidation: Default::default(),
        parameters_len: Default::default(),
        parameters: Default::default(),
        extensions: Default::default(),
    };
    if let Some(mode) = parts.consolidation {
        query.header |= 0x20;
        query.consolidation = Some(u64::from(mode.wire_byte())).into();
    }
    if let Some(params) = parts.sent_parameters() {
        assert_parameters_fit(&params);
        query.header |= 0x40;
        query.parameters_len = Some(params.len() as u64).into();
        query.parameters = Some(owned_bytes(&params)?).into();
    }
    // Query body ext chain in zenoh-pico encode order:
    // value (0x03) → source_info (0x01) → attachment (0x05)
    // (message.c:433-448 — the value/body ext is emitted FIRST, before
    // source_info, despite its higher id). Z chain-continuation bit set
    // on every entry except the last (mirrors the Request-level ext
    // assembly below); the Q_Z (0x80) header flag marks the chain's
    // presence.
    let mut query_exts: Vec<ExtEntryOwned> = Vec::new();
    #[cfg(feature = "query-value")]
    if let Some((encoding, payload)) = parts.value {
        // zenoh-pico emits the value ext iff the value is non-empty:
        // `_z_msg_query_required_extensions.body =
        //  _z_bytes_check(payload) || _z_encoding_check(encoding)`
        // (definitions/message.c:33), where `_z_encoding_check` = id != 0
        // || schema present (net/encoding.h). A fully-empty value (empty
        // payload + default encoding id 0 / no schema) emits NO ext —
        // matching pico byte-for-byte rather than a spurious empty
        // `0x43 || VLE(1) || 0x00`. `EncodingHint.packed_id` is
        // `id << 1 | schema_flag`, so id != 0 is `packed_id >> 1 != 0`.
        let encoding_non_default = (encoding.packed_id >> 1) != 0 || encoding.schema.is_some();
        if !payload.is_empty() || encoding_non_default {
            // The value ext (ENC_ZBUF|0x03, body = encoding || payload);
            // emitted first per pico's order. Z bit applied in the
            // finalize loop below.
            query_exts.push(crate::query_value_ext::encode_query_value_ext(
                &encoding.to_hint(),
                payload,
            )?);
        }
    }
    #[cfg(feature = "query-source-info")]
    if let Some(si) = parts.source_info {
        // The full-entry source_info SSOT (header ENC_ZBUF|0x01 +
        // ExtZbuf wrap); the Z bit is applied in the finalize loop.
        query_exts.push(crate::source_info_ext::encode_source_info_ext_entry(
            si.zid(),
            si.eid(),
            si.sn(),
        )?);
    }
    #[cfg(feature = "query-attachment")]
    if !parts.attachment.is_empty() {
        query_exts.push(crate::attachment::encode_attachment_ext(
            crate::attachment::ATTACHMENT_EXT_ID_QUERY,
            parts.attachment,
        )?);
    }
    if !query_exts.is_empty() {
        query.header |= 0x80; // Q_Z (Query body exts present)
        crate::ext_nodeid::apply_chain_z_bits(&mut query_exts);
        // R3044 -- the Query's chain holds its own kind of entry (the
        // ZBuf arm reads a value differently after a shared-memory
        // marker). The three entries built above are all plain, so each
        // becomes the plain shape of the Query's entry.
        query.extensions = Some(crate::held_list::lawful(crate::held_list::held(
            query_exts
                .into_iter()
                .map(crate::ext_view::query_ext_from_generic)
                .collect::<Result<Vec<_>, _>>()?,
        )?)?)
        .into();
    }
    Ok(query)
}

/// The bound of the Query codec's parameters, which a caller holds its selector to.
#[cfg(feature = "request-query")]
fn assert_parameters_fit(params: &[u8]) {
    assert!(
        params.len() <= REQUEST_QUERY_PARAMETERS_MAX_LEN,
        "params slice length {} exceeds the Query codec's max-size ({})",
        params.len(),
        REQUEST_QUERY_PARAMETERS_MAX_LEN,
    );
}

#[cfg(feature = "request-query")]
pub struct RequestQueryBuilder {
    rid: crate::wire_id::RequestId,
    key: WireKeyBuf,
    // Query-layer settings.
    query: QueryBuilder,
    // Request-layer ext settings.
    request_qos: Option<u8>,
    // The time and the zid, made the extension's timestamp when the Request is built.
    request_tstamp: Option<(u64, Vec<u8>)>,
    request_target: Option<QueryTarget>,
    request_budget: Option<Budget>,
    request_timeout_ms: Option<u64>,
    #[cfg(feature = "pubsub-ts-stack")]
    request_ts_stack: Option<crate::ts_stack::TsStack>,
}

#[cfg(feature = "request-query")]
impl RequestQueryBuilder {
    /// Begin a builder rooted in the same baseline contract as
    /// [`build_request_query`]: the minimal Request(Query) envelope naming `key`.
    pub fn new(rid: crate::wire_id::RequestId, key: WireKey<'_>) -> Self {
        Self {
            rid,
            key: WireKeyBuf::from(key),
            query: QueryBuilder::new(),
            request_qos: None,
            request_tstamp: None,
            request_target: None,
            request_budget: None,
            request_timeout_ms: None,
            #[cfg(feature = "pubsub-ts-stack")]
            request_ts_stack: None,
        }
    }

    /// Set the Request-level qos extension to the caller-supplied
    /// packed byte. Bit layout per zenoh-pico's `_z_n_qos_create`
    /// (`vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/network.h`):
    ///
    /// ```text
    ///   bits 0-2: priority (0-7; zenoh-pico z_priority_t)
    ///   bit  3:   nodrop   (1 = BLOCK on congestion; 0 = DROP)
    ///   bit  4:   express  (1 = express path; 0 = normal)
    ///   bits 5-7: reserved (zero)
    /// ```
    ///
    /// The setter is intentionally low-level — wz exposes the
    /// pre-packed byte so callers integrating directly with
    /// zenoh-pico-defined constants can pass `_z_n_qos_create`'s
    /// output verbatim. A typed wrapper layering over this setter
    /// (`.request_qos_typed(priority, congestion, express)`) is a
    /// future ergonomic refinement.
    ///
    /// Emit position in the Request-level ext chain is FIRST (qos →
    /// tstamp → target → budget → timeout), matching zenoh-pico's
    /// `_z_request_encode` order at
    /// `vendor/zenoh-pico/src/protocol/codec/network.c`.
    pub fn request_qos(mut self, packed: u8) -> Self {
        self.request_qos = Some(packed);
        self
    }

    /// Typed wrapper over [`Self::request_qos`] — packs `(priority,
    /// congestion, express)` into the wire byte using the exact bit
    /// layout zenoh-pico's `_z_n_qos_create` produces at
    /// `vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/network.h:84-89`:
    ///
    /// ```text
    ///   packed = (express << 4) | (nodrop << 3) | priority
    ///   where nodrop = (congestion == Block ? 1 : 0)
    /// ```
    ///
    /// Caller-facing typed inputs keep the priority / congestion /
    /// express semantics legible at the call site (vs the raw
    /// [`Self::request_qos`] packed-byte form). The wrapper does NOT
    /// validate the bit layout itself — it delegates to the same
    /// [`Self::request_qos`] storage so the chain emit path stays
    /// uniform.
    pub fn request_qos_typed(
        self,
        priority: Priority,
        congestion: CongestionControl,
        express: bool,
    ) -> Self {
        // R311y226 — delegate the `_z_n_qos_create` bit layout to the SOLE
        // packer so the Push-side and Request-side QoS setters never drift.
        self.request_qos(crate::sample::QosLevel::from_parts(priority, congestion, express).raw)
    }

    /// Set the Request-level timestamp extension. `time` is the
    /// 64-bit NTP-style timestamp the requester is correlating against
    /// (typically `Hal::now_ticks_*` lifted into the zenoh-pico NTP
    /// 64-bit shape); `zid` is the requester's zid bytes (1..=16 bytes
    /// per zenoh `_z_id_t` capacity at
    /// `vendor/zenoh-pico/include/zenoh-pico/protocol/core.h`'s
    /// `_Z_ID_LENGTH = 16`). Panics on empty zid (zenoh-pico's
    /// `_z_id_encode_as_slice` at
    /// `vendor/zenoh-pico/src/protocol/codec/message.c:58-70` rejects
    /// zero-length zid as a zenoh-protocol violation) and on a zid
    /// longer than 16 bytes.
    ///
    /// Wire shape per `_z_request_encode` at
    /// `vendor/zenoh-pico/src/protocol/codec/network.c:132-137`:
    ///
    /// ```text
    ///   ext_header  = ENC_ZBUF(0x40) | id_tstamp(0x02)
    ///                 (NO M flag — zenoh-pico emits ext_tstamp as
    ///                  non-mandatory; the ext gets only the Z chain-
    ///                  continuation bit if a later ext follows.)
    ///   ext_value   = VLE(timestamp_body_len) + Timestamp.encode_bytes
    ///   Timestamp   = VLE(time) + VLE(zid_len) + zid_bytes
    /// ```
    ///
    /// Emit position in the Request-level ext chain is SECOND (qos →
    /// tstamp → target → budget → timeout), matching zenoh-pico's
    /// `_z_request_encode` order. The wire-shape match is verified by
    /// the byte-stable `request_query_builder_request_tstamp_emits_*`
    /// tests below.
    pub fn request_tstamp(mut self, time: u64, zid: &[u8]) -> Self {
        assert!(
            !zid.is_empty(),
            "RequestQueryBuilder::request_tstamp requires a non-empty zid \
             (zenoh-pico rejects len=0 as a protocol violation)",
        );
        assert!(
            zid.len() <= 16,
            "RequestQueryBuilder::request_tstamp zid length {} exceeds zenoh _Z_ID_LENGTH (16)",
            zid.len(),
        );
        self.request_tstamp = Some((time, zid.to_vec()));
        self
    }

    /// The Query body's consolidation mode: [`QueryBuilder::consolidation`].
    pub fn consolidation(mut self, mode: ConsolidationMode) -> Self {
        self.query = self.query.consolidation(mode);
        self
    }

    /// The Query body's parameters: [`QueryBuilder::parameters`].
    pub fn parameters(mut self, params: &[u8]) -> Self {
        self.query = self.query.parameters(params);
        self
    }

    /// The Query body's source-info extension: [`QueryBuilder::query_source_info`].
    #[cfg(feature = "query-source-info")]
    pub fn query_source_info(mut self, source_info: crate::sample::SourceInfo) -> Self {
        self.query = self.query.query_source_info(source_info);
        self
    }

    /// The Query body's attachment extension: [`QueryBuilder::query_attachment`].
    #[cfg(feature = "query-attachment")]
    pub fn query_attachment(mut self, attachment: &[u8]) -> Self {
        self.query = self.query.query_attachment(attachment);
        self
    }

    /// The Query body's value extension: [`QueryBuilder::query_value`].
    #[cfg(feature = "query-value")]
    pub fn query_value(mut self, payload: &[u8], encoding: crate::sample::EncodingHint) -> Self {
        self.query = self.query.query_value(payload, encoding);
        self
    }

    /// Set the Request-level target extension. Wire mapping per
    /// [`QueryTarget::wire_byte`]; the M=1 mandatory marker is set on
    /// the emitted ExtEntry header per zenoh-pico convention
    /// (network.c:140).
    pub fn request_target(mut self, target: QueryTarget) -> Self {
        self.request_target = Some(target);
        self
    }

    /// Set the Request-level budget extension. Panics on zero
    /// (zenoh-pico's `_z_n_msg_request_needed_exts` at
    /// `vendor/zenoh-pico/src/protocol/definitions/network.c`
    /// declares `ext_budget = msg->_ext_budget != 0`, so a zero
    /// budget is encoded as "ext absent"). The value is the
    /// per-Query reply-volume budget; emit position sits between
    /// target and timeout in the Request-level ext chain.
    pub fn request_budget(mut self, value: Budget) -> Self {
        assert!(
            value != 0,
            "RequestQueryBuilder::request_budget requires a non-zero budget; \
             zenoh-pico's ext_budget predicate clears the ext on zero",
        );
        self.request_budget = Some(value);
        self
    }

    /// Set the Request-level timeout extension. Panics on zero (the
    /// zenoh-pico encoder predicate clears the ext on zero).
    pub fn request_timeout_ms(mut self, timeout_ms: u64) -> Self {
        assert!(
            timeout_ms != 0,
            "RequestQueryBuilder::request_timeout_ms requires a non-zero timeout",
        );
        self.request_timeout_ms = Some(timeout_ms);
        self
    }

    /// Set the Request-level timestamp stack (extension `0x7`), which follows the other Request
    /// extensions. The nodes the Request crosses add their interceptions to it.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn request_ts_stack(mut self, stack: &crate::ts_stack::TsStack) -> Self {
        self.request_ts_stack = Some(stack.clone());
        self
    }

    /// Materialise the Request: the envelope naming the key around the Query body
    /// ([`QueryBuilder::build`]), then the Request-level extensions
    /// in zenoh-pico's emit order with proper Z chain-continuation
    /// bits on intermediate entries.
    pub fn build(mut self) -> Result<RequestOwned, CodecError> {
        let query = core::mem::take(&mut self.query).build()?;
        self.build_over(query)
    }

    /// [`Self::build`] around `query`, a body built apart.
    fn build_over(self, query: QueryOwned) -> Result<RequestOwned, CodecError> {
        let key = self.key.as_key();
        let mut request = RequestOwned {
            // MID 0x1C (_Z_MID_N_REQUEST), M for the sender's space the key is named in, and N
            // when text follows the key's id; Z is set below with the Request's extensions.
            header: 0x1C | crate::wireexpr_build::key_flags(key),
            rid: self.rid,
            keyexpr: crate::wireexpr_build::key_wireexpr(key)?,
            extensions: Default::default(),
            body: RequestOwnedVariant::CodecZenohQuery(query),
        };

        // Request-level extensions in zenoh-pico encode order: qos →
        // tstamp → target → budget → timeout (network.c:122-167).
        // Today qos + tstamp + target + budget + timeout are exposed;
        // any future ext lands in its position-correct slot here.
        let mut request_exts: Vec<ExtEntryOwned> = Vec::new();
        if let Some(packed) = self.request_qos {
            request_exts.push(ExtEntryOwned {
                // ENC_ZINT(0x20) | id_qos(0x01). No M flag — qos is
                // an informational hint, not mandatory per the
                // ext_qos M=0 convention at zenoh-pico
                // vendor/zenoh-pico/src/protocol/codec/network.c.
                // Z bit set below as a chain-continuation step if a
                // later ext follows.
                header: 0x20 | 0x01,
                body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint {
                    value: packed as u64,
                }),
            });
        }
        if let Some((time, zid)) = self.request_tstamp {
            let tstamp = TimestampOwned {
                time,
                zid_len: zid.len() as u64,
                // The zid field's bound is the 1..=16 the setter held the zid to.
                zid: owned_bytes(&zid)?,
            };
            // ENC_ZBUF(0x40) | id_tstamp(0x02). No M flag — zenoh-pico
            // emits ext_tstamp as non-mandatory at network.c:132-137
            // (only the Z chain-continuation bit is OR'd in, no
            // _Z_MSG_EXT_FLAG_M). Z bit set below as a chain step if
            // target / budget / timeout follow. The ext value carries
            // a self-describing length prefix (zenoh-pico's
            // `_z_timestamp_encode_ext` at message.c:95-100 emits
            // `_z_zsize_encode(ext_size)` before the Timestamp body;
            // wz's ExtZbuf encode at ext_zbuf.rs auto-emits
            // VLE(value_len) + bytes which matches that wire shape).
            let body_bytes = tstamp.as_borrowed().encode_to_vec();
            request_exts.push(ExtEntryOwned {
                header: 0x40 | 0x02,
                body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                    value_len: body_bytes.len() as u64,
                    // W3: ext_zbuf value owned mirror is bounded Vec<u8, 32>.
                    value: owned_bytes(&body_bytes)?,
                }),
            });
        }
        if let Some(target) = self.request_target {
            request_exts.push(ExtEntryOwned {
                // ENC_ZINT(0x20) | M(0x10) | TARGET_EXT_ID(0x04). Z bit
                // set below as a chain step if a later ext follows. The id is
                // the SSOT const the read_request_target reader also keys on.
                header: 0x20 | 0x10 | TARGET_EXT_ID,
                body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint {
                    value: target.wire_byte() as u64,
                }),
            });
        }
        if let Some(budget) = self.request_budget {
            request_exts.push(ExtEntryOwned {
                // ENC_ZINT(0x20) | id_budget(0x05). No M flag —
                // budget is informational per zenoh-pico's encode
                // pattern at network.c:144-149. Position between
                // target and timeout per the same source.
                header: 0x20 | 0x05,
                body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint {
                    value: budget as u64,
                }),
            });
        }
        if let Some(timeout_ms) = self.request_timeout_ms {
            request_exts.push(ExtEntryOwned {
                // ENC_ZINT(0x20) | TIMEOUT_EXT_ID(0x06). M stays clear
                // (timeout is informational). The id is the SSOT const the
                // read_request_timeout_ms reader (the relay deadline) keys on.
                header: 0x20 | TIMEOUT_EXT_ID,
                body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value: timeout_ms }),
            });
        }
        // The timestamp stack (id 0x07) is the last Request extension, as in upstream's codec.
        #[cfg(feature = "pubsub-ts-stack")]
        if let Some(stack) = &self.request_ts_stack {
            let mut chain = Some(core::mem::take(&mut request_exts));
            crate::ts_stack::set_ts_stack(&mut chain, Some(stack));
            request_exts = chain.unwrap_or_default();
        }

        if !request_exts.is_empty() {
            request.header |= 0x80; // N_Z (Request-level exts present)
                                    // Z chain-continuation on every entry but the last, so the decoder loop consumes the
                                    // whole chain.
            crate::ext_nodeid::apply_chain_z_bits(&mut request_exts);
            request.extensions = Some(crate::held_list::held(request_exts)?).into();
        }

        Ok(request)
    }
}
/// R121j-1a — build a `Request(Query)` with an explicit
/// consolidation mode (one of the three "transmitted" zenoh-pico
/// modes). Wire shape extends [`build_request_query`]'s minimal
/// baseline by one byte:
///
/// ```text
///   [Request.header | M_derived]      // same as build_request_query
///   VLE(rid)
///   wireexpr.encode
///   [Query.header = _Z_MID_Z_QUERY (0x03) | _Z_FLAG_Z_Q_C (0x20)]
///   uint8(consolidation.wire_byte())   // <-- the layered addition
/// ```
///
/// The Q_C flag at bit 5 (`_Z_FLAG_Z_Q_C`) is set unconditionally
/// here — by construction the caller chose a non-AUTO mode, so
/// zenoh-pico's `has_consolidation` predicate
/// (`msg->_consolidation != Z_CONSOLIDATION_MODE_DEFAULT`,
/// message.c:402) is true and the encoder emits the flag + the byte.
///
/// `key` is named as [`build_request_query`] names it. No
/// params, no exts — those are separate layered helpers.
#[cfg(feature = "request-query")]
pub fn build_request_query_with_consolidation(
    rid: crate::wire_id::RequestId,
    key: WireKey<'_>,
    consolidation: ConsolidationMode,
) -> Result<RequestOwned, CodecError> {
    RequestQueryBuilder::new(rid, key)
        .consolidation(consolidation)
        .build()
}

/// R121j-1b — `parameters` slice max-size enforced by the wz Query
/// codec (sources/codecs/query.scxml's `sce:max-size="256"` on the
/// `parameters` field). Zenoh-pico's `_z_slice_t` is variable-length
/// upstream; wz's stripped-down scope bounds it at 256 to keep the
/// codec deterministic. The builder rejects `params.len() > 256` so
/// the caller surfaces the size violation at the call site rather
/// than as a runtime decoder error on the peer.
pub const REQUEST_QUERY_PARAMETERS_MAX_LEN: usize = 256;

/// R121j-1b — build a `Request(Query)` with an explicit parameters
/// slice (selector + key=value tail string in zenoh-pico, e.g.
/// `"category=temperature"`). Layered on top of [`build_request_query`]:
///
/// ```text
///   [Request.header | M_derived]      // same as build_request_query
///   VLE(rid)
///   wireexpr.encode
///   [Query.header = _Z_MID_Z_QUERY (0x03) | _Z_FLAG_Z_Q_P (0x40)]
///   VLE(params.len())                  // <-- the layered addition
///   params bytes
/// ```
///
/// The Q_P flag at bit 6 (`_Z_FLAG_Z_Q_P` per
/// vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/message.h:103)
/// is set unconditionally here — zenoh-pico's encoder sets it on any
/// non-empty `_parameters` slice (message.c:398-401), and the wz codec
/// gates the `parameters_len` / `parameters` field pair on `header.P`
/// (query.scxml's `sce:present-if="header.P"` on both).
///
/// Empty `params` is rejected (zenoh-pico's `has_params` predicate is
/// `_z_slice_check(&params) && params.len > 0`, so an empty slice
/// would clear Q_P and emit no params — the caller for an empty
/// case should call [`build_request_query`] directly). Slice length
/// above [`REQUEST_QUERY_PARAMETERS_MAX_LEN`] is also rejected to
/// match the wz codec's `sce:max-size="256"` bound.
///
/// `_implicit_anyke` (zenoh-pico's `**` / `?` selector convention
/// that prepends `_Z_QUERY_PARAMS_KEY_ANYKE` to the params at encode
/// time, message.c:414-425) is NOT modelled here — AP MVP simple
/// `z_get` does not set it. A future helper
/// (`build_request_query_with_parameters_and_anyke`) can layer the
/// anyke-prepend on top.
#[cfg(feature = "request-query")]
pub fn build_request_query_with_parameters(
    rid: crate::wire_id::RequestId,
    key: WireKey<'_>,
    params: &[u8],
) -> Result<RequestOwned, CodecError> {
    RequestQueryBuilder::new(rid, key)
        .parameters(params)
        .build()
}

/// The `no_std` ExtZbuf `value` carrier bound (sources/codecs/ext_zbuf.scxml's
/// `sce:max-size="32"`), the heapless `Vec<u8, 32>` capacity shared across all
/// ExtZbuf-encoded extensions (attachment, value-as-payload,
/// source_info-as-payload). zenoh-pico's `_z_msg_ext_t.body._zbuf._val` is
/// variable-length upstream (no codec-level bound).
///
/// R121j-1c originally asserted this bound on EVERY `query_attachment` call.
/// **A8c-1 (storage-aligner) intended to relax it to `no_std`-only; the A8c
/// session-review corrected that**: the `request_build` module is
/// `#[cfg(all(alloc, codec-request))]` (lib.rs), so the builder ONLY compiles
/// under `alloc`, where the `value` carrier is an unbounded `Vec` (the `N` is
/// advisory — every `sce:max-size` field degrades to unbounded under `alloc`),
/// matching zenoh's unbounded query `ZBytes`. So a larger attachment (e.g. an
/// `AlignmentQuery`) rides intact and there is no builder-side cap at all (the
/// `not(alloc)` assert A8c-1 added was dead code in an alloc-only module and
/// was removed). This constant survives purely as the documented `no_std`
/// DECODE bound: a `no_std` wz peer decodes the ext into a
/// `heapless::Vec<u8, 32>` and rejects an over-32 attachment with
/// `CodecError::TooManyElements` (a clean type-level reject, not corruption).
/// zenoh and alloc-wz peers accept arbitrarily large ZBuf payloads, so
/// wz-emit -> {zenoh, alloc-wz}-receive is unaffected.
pub const QUERY_EXT_ZBUF_MAX_LEN: usize = 32;

/// R121j-1c — build a `Request(Query)` with a single attachment
/// extension. Mirrors zenoh-pico's `_z_query_encode` attachment-ext
/// path (message.c:446-448): `_z_uint8_encode(extheader =
/// _Z_MSG_EXT_ENC_ZBUF | 0x05)` then `_z_bytes_encode(&attachment)`.
///
/// Wire shape (single-ext, attachment-only — no source_info, no
/// body/value ext):
///
/// ```text
///   [Request.header | M_derived]      // same as build_request_query
///   VLE(rid)
///   wireexpr.encode
///   [Query.header = _Z_MID_Z_QUERY(0x03) | _Z_FLAG_Z_Z(0x80)]
///   [ExtEntry.header = _Z_MSG_EXT_ENC_ZBUF(0x40) | ext_id(0x05)
///                       | Z(0x00, last entry)]               // = 0x45
///   VLE(attachment.len())
///   attachment bytes
/// ```
///
/// The Q_Z flag (Query-level, 0x80 = `_Z_FLAG_Z_Z` at the network
/// message layer per
/// vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/message.h:35)
/// signals "extension chain follows"; it is distinct from the
/// ext_entry.Z bit (chain-continuation marker, 0x80 on each entry
/// header except the last). With a single attachment ext, Q_Z is
/// set on Query.header and ext_entry.Z stays clear (no successor).
///
/// `ext_id = 0x05` is the attachment slot per zenoh-pico's
/// `_z_query_decode_extensions` switch (message.c:467: `case
/// _Z_MSG_EXT_ENC_ZBUF | 0x05: // Attachment`). The M flag
/// (mandatory, 0x10) stays clear — attachment is informational, the
/// peer may safely ignore it without breaking the query semantics
/// (matches zenoh-pico's encode shape at message.c:447 which emits
/// no M bit).
///
/// `attachment.is_empty()` is rejected: zenoh-pico's
/// `_z_msg_query_required_extensions` (message.c at the
/// `required_exts.attachment = _z_bytes_check(...) ? true : false`
/// site) only sets the attachment requirement when the bytes slice
/// is non-empty, so an empty attachment would silently clear the
/// ext from the wire and emit only the bare Query header (the
/// caller's intent is then plain `build_request_query`).
///
/// There is no builder-side size cap (this module is alloc-only and the
/// ExtZbuf carrier is unbounded under `alloc`), so a larger attachment — e.g.
/// an `AlignmentQuery` — rides intact. [`QUERY_EXT_ZBUF_MAX_LEN`] is the
/// `no_std` DECODE bound only; see the constant's doc-comment.
///
/// Source-info and body(Value) extensions are NOT covered by this
/// helper — separate concerns with their own sub-codec wiring
/// (source_info ext needs zid+eid+sn struct; body Value ext needs
/// the Value codec encoding+payload pair). Future
/// `build_request_query_with_source_info` /
/// `_with_body_value` / `_with_full_exts` helpers layer those.
#[cfg(all(feature = "request-query", feature = "query-attachment"))]
pub fn build_request_query_with_attachment(
    rid: crate::wire_id::RequestId,
    key: WireKey<'_>,
    attachment: &[u8],
) -> Result<RequestOwned, CodecError> {
    RequestQueryBuilder::new(rid, key)
        .query_attachment(attachment)
        .build()
}

/// R121j-1d — build a `Request(Query)` carrying a Request-level
/// timeout extension. Mirrors zenoh-pico's `_z_request_encode`
/// timeout-ext path (vendor/zenoh-pico/src/protocol/codec/network.c:150-155):
/// `_z_uint8_encode(extheader = _Z_MSG_EXT_ENC_ZINT | 0x06)` followed
/// by `_z_zint64_encode(timeout_ms)`.
///
/// Wire shape (single Request-level ext, timeout-only — no qos /
/// tstamp / target / budget):
///
/// ```text
///   [Request.header | _Z_FLAG_Z_Z(0x80) | M_derived | N if suffix]
///   VLE(rid)
///   wireexpr.encode
///   [ExtEntry.header = _Z_MSG_EXT_ENC_ZINT(0x20) | ext_id_timeout(0x06)
///                       | Z(0x00, last entry)]                = 0x26
///   VLE(timeout_ms)                                       // ExtZint body
///   [Query.header = _Z_MID_Z_QUERY(0x03)]                 // inner body
/// ```
///
/// Two distinct Z bits at two layers — clarification:
/// 1. Request.header Z (0x80, `_Z_FLAG_Z_Z` at the network message
///    layer) gates the Request-level tlv-chain (Request.extensions).
///    This is set here.
/// 2. ExtEntry.header Z (0x80, chain-continuation marker on each
///    entry) signals "more entries follow"; for a single timeout ext
///    it stays clear (no successor).
///
/// `ext_id = 0x06` matches `_z_request_decode_extensions` case at
/// network.c:199-202 (`case 0x06 | _Z_MSG_EXT_ENC_ZINT`). M flag
/// (mandatory, 0x10) stays clear — timeout is informational; if the
/// peer ignores it the query simply doesn't time out at the peer's
/// table (matches zenoh-pico's encode at network.c:152 emitting no
/// M bit, unlike the target ext at line 140 which DOES set M).
///
/// `timeout_ms == 0` is rejected to match zenoh-pico's encoder
/// predicate `exts.ext_timeout_ms = msg->_ext_timeout_ms != 0`
/// (network.c at the `_z_n_msg_request_needed_exts` site at
/// vendor/zenoh-pico/src/protocol/definitions/network.c:29). A zero
/// timeout would silently clear the ext from the wire — the caller's
/// intent for "no timeout" is plain [`build_request_query`].
///
/// QoS / target / budget / tstamp Request-level exts are NOT covered
/// by this helper; sub-helpers for each follow the same pattern with
/// the appropriate ext_id and enc shape (qos/budget/timeout use
/// ZINT; tstamp uses ZBUF; target uses ZINT + M=1 since target is
/// mandatory for cross-router queries per network.c:140).
#[cfg(feature = "request-query")]
pub fn build_request_query_with_timeout_ms(
    rid: crate::wire_id::RequestId,
    key: WireKey<'_>,
    timeout_ms: u64,
) -> Result<RequestOwned, CodecError> {
    RequestQueryBuilder::new(rid, key)
        .request_timeout_ms(timeout_ms)
        .build()
}
/// R121j-1e — build a `Request(Query)` carrying a Request-level
/// query-target extension. Mirrors zenoh-pico's `_z_request_encode`
/// target-ext path (network.c:138-143): `_z_uint8_encode(extheader =
/// _Z_MSG_EXT_ENC_ZINT | 0x04 | _Z_MSG_EXT_FLAG_M)` followed by
/// `_z_zsize_encode(target_enum_value)`.
///
/// Wire shape (single Request-level ext, target-only):
///
/// ```text
///   [Request.header | _Z_FLAG_Z_Z(0x80) | M_derived | N if suffix]
///   VLE(rid)
///   wireexpr.encode
///   [ExtEntry.header = _Z_MSG_EXT_ENC_ZINT(0x20)
///                       | _Z_MSG_EXT_FLAG_M(0x10)
///                       | ext_id_target(0x04)
///                       | Z(0x00, last entry)]               = 0x34
///   VLE(target.wire_byte())                              // ExtZint body
///   [Query.header = _Z_MID_Z_QUERY(0x03)]
/// ```
///
/// `M = 1` on this ext header — target is **mandatory** for
/// cross-router dispatch (zenoh-pico network.c:140 ORs in
/// `_Z_MSG_EXT_FLAG_M` unconditionally for target, distinct from
/// timeout/qos/budget which leave M clear). A peer that does not
/// understand the target ext MUST reject the frame via
/// `_z_msg_ext_unknown_error` (per the ext_entry codec's M-flag
/// contract); routers without target awareness drop the query.
///
/// `ext_id = 0x04` matches `_z_request_decode_extensions` case at
/// network.c:186-191 (`case 0x04 | _Z_MSG_EXT_ENC_ZINT |
/// _Z_MSG_EXT_FLAG_M`).
///
/// `Z_QUERY_TARGET_BEST_MATCHING` (the default) is not part of
/// [`QueryTarget`] because zenoh-pico's encoder predicate clears
/// the ext on that value; the peer infers BEST_MATCHING from
/// ext-absence. Callers wanting BEST_MATCHING use plain
/// [`build_request_query`] and let the peer fall back to default.
#[cfg(feature = "request-query")]
pub fn build_request_query_with_target(
    rid: crate::wire_id::RequestId,
    key: WireKey<'_>,
    target: QueryTarget,
) -> Result<RequestOwned, CodecError> {
    RequestQueryBuilder::new(rid, key)
        .request_target(target)
        .build()
}

// R311fs — the byte-stable RequestQueryBuilder / build_request_query
// regression tests, relocated from wz-runtime-tokio::session_glue to
// their SSOT home now that the production code lives here (R311eh).
// The builders are re-exported by session_glue, so the runtime crate
// kept duplicate copies of these tests after the move; this is the
// dedup. TestWire mirrors the session_glue owned->wire projection.
/// A Request(Query) as a peer writes it, laid out byte by byte so a test of a build that writes no
/// Query (`request-query` off) has one to read, its body crossed: the reader of such a build reads
/// the Request and passes its Query over by its framing.
#[cfg(test)]
pub(crate) mod laid_out {
    use alloc::vec::Vec;

    /// The Request's header naming a literal key: MID 0x1C, N (a suffix) 0x20, M (the sender's
    /// mapping) 0x40.
    const REQUEST_LITERAL: u8 = 0x7C;
    /// The bare Query body's header: MID 0x03, no flag.
    const QUERY: u8 = 0x03;

    /// The bytes of a Request(Query) numbered `rid` on the literal `key`, each of whose fields
    /// fits one byte of its VLE: what [`super::build_request_query`] writes for it.
    pub(crate) fn literal(rid: u8, key: &str) -> Vec<u8> {
        assert!(rid < 0x80 && key.len() < 0x80, "one-byte VLE fields");
        let mut wire = alloc::vec![REQUEST_LITERAL, rid, 0x00, key.len() as u8];
        wire.extend_from_slice(key.as_bytes());
        wire.push(QUERY);
        wire
    }

    /// The bytes laid out by hand are the ones the session's builder writes. Turned red by a
    /// header, field or body byte of `literal` the builder does not write.
    #[cfg(feature = "request-query")]
    #[test]
    fn a_request_laid_out_by_hand_is_the_one_the_builder_writes() {
        for rid in [1, 2] {
            let key = crate::wire_key::WireKey::literal("demo/q").expect("a literal key");
            let built = super::build_request_query(u32::from(rid), key).expect("request");
            assert_eq!(
                built.try_as_borrowed().expect("a view").encode_to_vec(),
                literal(rid, "demo/q")
            );
        }
    }

    /// Where the build writes no Query, the codec reads the bytes laid out by hand whole, the
    /// Query passed over as a body it crosses. Turned red by a layout the codec stops short of
    /// or reads past, or whose body is not the Query.
    #[cfg(not(feature = "request-query"))]
    #[test]
    fn a_request_laid_out_by_hand_reads_whole_with_its_query_crossed() {
        use sce_forge_runtime::codec::SceCursor;
        use wz_codecs::request::{RequestView, RequestViewVariant};
        let bytes = literal(1, "demo/q");
        let mut cursor = SceCursor::new(&bytes).observing();
        let view = cursor
            .read_frame(|reader| RequestView::read_with(reader, &mut wz_codecs::Observer))
            .expect("the Request reads");
        assert_eq!(cursor.remaining(), 0, "read whole");
        match &view.body {
            RequestViewVariant::Crossed(crossed) => {
                assert_eq!(crossed.tag(), QUERY);
                assert_eq!(crossed.body().as_slice(), &[QUERY][..]);
            }
            #[cfg(feature = "request-put-del")]
            other => panic!("the Query is crossed; got {other:?}"),
        }
    }
}

#[cfg(all(test, feature = "request-query"))]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    // owned -> wire bytes via the borrowed encode view; R311fu moved
    // the trait + its impls to the wz-codecs-tier `wz-codecs-test-support`
    // sibling (SSOT across the request / response / query byte-compare
    // tests). This module already compiles only under `codec-request`,
    // which forwards `wz-codecs-test-support/codec-request`, so the
    // `RequestOwned` impl is in scope.
    use wz_codecs_test_support::TestWire;

    /// A Request built or re-keyed here is the Request its own bytes read back as, header included:
    /// an alias, an alias and a suffix, a literal, one built with metadata, one set to a literal and
    /// one re-literalized. Turned red by a builder or a setter whose header leaves out a flag its
    /// key's writer writes, the `M` flag of a key in the sender's mapping among them.
    #[cfg(feature = "request-query")]
    #[test]
    fn a_built_request_is_the_request_its_bytes_read_back_as() {
        let read_back = |request: &RequestOwned| {
            let bytes = request.encode_to_vec();
            let view = wz_codecs::request::RequestView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&bytes),
            )
            .expect("its own bytes decode");
            crate::wire::request_of_view(&view).expect("the owned form")
        };
        let key = |id, suffix| crate::wire_key::WireKey::from_parts(id, suffix).expect("a key");
        let alias = build_request_query(42, key(7, None)).unwrap();
        let mut set_literal = alias.clone();
        set_request_keyexpr_literal(&mut set_literal, "demo/test").unwrap();
        let requests = [
            ("alias", alias.clone()),
            (
                "alias and suffix",
                build_request_query(42, key(7, Some("tail"))).unwrap(),
            ),
            (
                "literal",
                build_request_query(
                    42,
                    crate::wire_key::WireKey::literal("demo/test").expect("a literal key"),
                )
                .unwrap(),
            ),
            (
                "with metadata",
                build_request_query_with_meta(
                    42,
                    key(7, Some("tail")),
                    &crate::metadata::QueryMetadata::default(),
                    crate::policy::QueryForm::DEFAULT,
                )
                .unwrap(),
            ),
            ("set to a literal", set_literal),
            (
                "re-literalized",
                reliteralize_request(&alias, "demo/test").unwrap(),
            ),
        ];
        for (case, request) in requests {
            assert_eq!(read_back(&request), request, "{case}");
        }
    }

    /// R121j-1 — `build_request_query` produces a Request envelope
    /// carrying a `Query` inner body in the minimal AP MVP shape (no
    /// consolidation, no params, no exts at either level). Three
    /// vectors lock the alias / composite / literal trio mirroring
    /// the DECLARE builders, but using `_Z_MID_N_REQUEST (0x1C)` for
    /// the outer header and `_Z_MID_Z_QUERY (0x03)` for the inner
    /// Query header.
    #[cfg(feature = "request-query")]
    #[test]
    fn build_request_query_wraps_query_in_request_envelope() {
        // Case 1 — pure alias.
        let alias = build_request_query(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .unwrap();
        assert_eq!(
            alias.header, 0x5C,
            "Request header carries MID 0x1C | M(0x40) (no N since no suffix): the Local wireexpr arm",
        );
        assert_eq!(alias.rid, 42, "Request.rid must equal the requested rid");
        match &alias.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(w) => {
                assert_eq!(w.id, 7);
                assert!(w.suffix.is_none());
            }
            _ => panic!("Request.keyexpr must use WireexprLocal arm"),
        }
        assert!(
            alias.extensions.is_none(),
            "minimal shape: no Request-level exts"
        );
        match &alias.body {
            RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(
                    q.header, 0x03,
                    "Query.header is MID 0x03 only — no C / P / Z flags in minimal shape"
                );
                assert!(q.consolidation.is_none());
                assert!(q.parameters_len.is_none());
                assert!(q.parameters.is_none());
                assert!(q.extensions.is_none());
            }
            _ => panic!("Request.body must use CodecZenohQuery arm"),
        }

        // Case 2 — composite (id=7 + tail "tail").
        let composite = build_request_query(
            42,
            crate::wire_key::WireKey::from_parts(7, Some("tail")).expect("a key"),
        )
        .unwrap();
        assert_eq!(
            composite.header, 0x7C,
            "Request header carries MID 0x1C | M(0x40) | N(0x20) = 0x7C when suffix present",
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
            _ => panic!(),
        }

        // Case 3 — literal (id=0 sentinel + suffix carries the keyexpr).
        let literal = build_request_query(
            42,
            crate::wire_key::WireKey::literal("demo/test").expect("a literal key"),
        )
        .unwrap();
        assert_eq!(
            literal.header, 0x7C,
            "literal case still sets M and N (suffix present)"
        );
        match &literal.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(w) => {
                assert_eq!(w.id, 0, "literal sentinel id=0");
                assert_eq!(
                    w.suffix
                        .as_option()
                        .map(|s| s.as_text().into_inner().as_str()),
                    Some("demo/test")
                );
            }
            _ => panic!(),
        }
    }

    /// R121j-1 — Wire-byte regression gate: the bytes emitted by
    /// `build_request_query(...).wire()` must equal zenoh-pico's
    /// `_z_request_encode` + `_z_query_encode` output for the
    /// minimal-shape inputs (no consolidation, no params, no exts at
    /// either level). Three vectors lock the alias / composite /
    /// literal trio:
    ///
    /// References:
    ///   - `_z_request_encode` (vendor/zenoh-pico/src/protocol/codec/network.c:114-169)
    ///     — emits `[header | N | M | Z=0]`, `VLE(rid)`, `wireexpr.encode`,
    ///     and switches into `_z_query_encode` for `_Z_REQUEST_QUERY`.
    ///   - `_z_query_encode` (vendor/zenoh-pico/src/protocol/codec/message.c:394-451)
    ///     — emits `[header | C | P | Z]` then optional consolidation /
    ///     params / exts. In the minimal shape only the header byte
    ///     (0x03) is emitted.
    #[cfg(feature = "request-query")]
    #[test]
    fn build_request_query_emits_zenoh_pico_compatible_wire_bytes() {
        // Case 1 — pure alias (rid=42, mapping_id=7, no suffix).
        // Wire shape:
        //   Request.header = MID(0x1C) | M(0x40) = 0x5C
        //   VLE(rid=42)     = 0x2A
        //   wireexpr.id VLE(7) = 0x07
        //   Query.header   = MID(0x03)
        let alias = build_request_query(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .unwrap();
        let alias_wire = alias.wire();
        let alias_expected = vec![
            0x5C, // Request: MID 0x1C | M 0x40
            0x2A, // VLE(rid=42)
            0x07, // wireexpr.id VLE(7)
            0x03, // Query: MID _Z_MID_Z_QUERY only
        ];
        assert_eq!(
            alias_wire, alias_expected,
            "Request(Query) alias-case wire bytes must match zenoh-pico reference"
        );

        // Case 2 — composite (rid=42, id=7 + suffix "abc"):
        //   Request.header = MID | N | M = 0x7C
        //   VLE(42) = 0x2A
        //   wireexpr.id VLE(7) = 0x07
        //   wireexpr.suffix_len VLE(3) = 0x03
        //   wireexpr.suffix bytes = "abc"
        //   Query.header = 0x03
        let composite = build_request_query(
            42,
            crate::wire_key::WireKey::from_parts(7, Some("abc")).expect("a key"),
        )
        .unwrap();
        let composite_wire = composite.wire();
        let mut composite_expected = vec![
            0x7C, // MID | N | M
            0x2A, 0x07, 0x03,
        ];
        composite_expected.extend_from_slice(b"abc");
        composite_expected.push(0x03); // Query MID
        assert_eq!(
            composite_wire, composite_expected,
            "Request(Query) composite-case wire bytes must match zenoh-pico reference"
        );

        // Case 3 — literal (rid=42, id=0 + suffix "demo/test"):
        //   Request.header = MID | N | M = 0x7C
        //   VLE(42) = 0x2A
        //   wireexpr.id VLE(0) = 0x00
        //   wireexpr.suffix_len VLE(9) = 0x09
        //   wireexpr.suffix bytes = "demo/test"
        //   Query.header = 0x03
        let literal = build_request_query(
            42,
            crate::wire_key::WireKey::literal("demo/test").expect("a literal key"),
        )
        .unwrap();
        let literal_wire = literal.wire();
        let mut literal_expected = vec![0x7C, 0x2A, 0x00, 0x09];
        literal_expected.extend_from_slice(b"demo/test");
        literal_expected.push(0x03); // Query MID
        assert_eq!(
            literal_wire, literal_expected,
            "Request(Query) literal-case wire bytes must match zenoh-pico reference"
        );
    }

    /// R121j-1a — Wire-byte regression gate for
    /// `build_request_query_with_consolidation`. The layered helper
    /// flips Q_C(0x20) on the Query header and appends a 1-byte
    /// consolidation value after the header byte. Three vectors lock
    /// the three transmitted modes (NONE / MONOTONIC / LATEST); the
    /// AUTO/DEFAULT case stays the responsibility of plain
    /// [`build_request_query`] (no Q_C, no extra byte).
    ///
    /// R311y837 — THE THREE VALUES MOVED, AND THE NAME MOVED WITH THEM. They
    /// were pinned to zenoh-pico's numbering; a stock zenohd and a stock
    /// zenoh-pico were then each MEASURED writing this field for the same
    /// logical mode (`wz-integration-tests/tests/query_consolidation_wire_byte_divergence.rs`)
    /// and they disagreed — 3 against 2. wz follows zenoh, so these vectors do
    /// too, and calling them "zenoh-pico compatible" would now be a false
    /// statement in a test name. See [`ConsolidationMode::wire_byte`] for why
    /// the divergence is pico's and what following zenoh costs.
    #[cfg(feature = "request-query")]
    #[test]
    fn build_request_query_with_consolidation_emits_zenoh_compatible_wire_bytes() {
        // Baseline shape derived from build_request_query alias case
        // (rid=42, mapping_id=7, no suffix): Request prefix bytes are
        // [0x5C, 0x2A, 0x07] (MID|M, VLE(42), VLE(7)). The Query
        // header changes from 0x03 to 0x23 (Q_C set) and the
        // consolidation byte follows.
        let cases: [(ConsolidationMode, u8); 3] = [
            (ConsolidationMode::None, 0x01),
            (ConsolidationMode::Monotonic, 0x02),
            (ConsolidationMode::Latest, 0x03),
        ];
        for (mode, expected_byte) in cases {
            let request = build_request_query_with_consolidation(
                42,
                crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
                mode,
            )
            .unwrap();
            let wire = request.wire();
            let expected = vec![
                0x5C,          // Request: MID 0x1C | M 0x40
                0x2A,          // VLE(rid=42)
                0x07,          // wireexpr.id VLE(7)
                0x23,          // Query: MID 0x03 | Q_C 0x20
                expected_byte, // consolidation byte
            ];
            assert_eq!(
                wire, expected,
                "Request(Query+consolidation) wire bytes for mode {mode:?} \
                 must match the ZENOH reference (zenoh-codec query.rs:38-44); \
                 the Q_C flag position is still pico's msg.c:402-413, only the \
                 VALUE numbering differs between the two upstreams",
            );
        }

        // Inner-arm sanity: Query.header carries Q_C set + consolidation
        // is Some(wire_byte) — matches the Optional-field shape that
        // the codegen produces from query.scxml's `sce:present-if`.
        let r = build_request_query_with_consolidation(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            ConsolidationMode::Monotonic,
        )
        .unwrap();
        match &r.body {
            RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(
                    q.header, 0x23,
                    "Query.header must carry MID(0x03) | Q_C(0x20)"
                );
                assert_eq!(q.consolidation, Some(0x02).into());
                assert!(
                    q.parameters_len.is_none() && q.parameters.is_none() && q.extensions.is_none(),
                    "consolidation-only layered helper must not set \
                     params or exts (those are separate helpers)",
                );
            }
            _ => panic!("expected CodecZenohQuery"),
        }
    }

    /// R121j-1b — Wire-byte regression gate for
    /// `build_request_query_with_parameters`. The layered helper
    /// flips Q_P(0x40) on the Query header and appends VLE(len) +
    /// bytes after the header byte. Three vectors lock the small-
    /// params, multi-byte VLE boundary, and max-size (256) cases.
    /// The Q_C bit (0x20) stays clear because this helper does not
    /// layer consolidation (separate concern).
    #[cfg(feature = "request-query")]
    #[test]
    fn build_request_query_with_parameters_emits_zenoh_pico_compatible_wire_bytes() {
        // Case 1 — small params (alias case, rid=42, mapping_id=7,
        // no suffix; params="k=v"). Wire:
        //   Request: [0x5C, 0x2A, 0x07]      (MID|M, VLE(42), VLE(7))
        //   Query:   [0x43, 0x03, b'k', b'=', b'v']
        //              (MID(0x03) | Q_P(0x40), VLE(len=3), 3 bytes)
        let small = build_request_query_with_parameters(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            b"k=v",
        )
        .unwrap();
        let small_wire = small.wire();
        let mut small_expected = vec![
            0x5C, // Request: MID 0x1C | M 0x40
            0x2A, // VLE(rid=42)
            0x07, // wireexpr.id VLE(7)
            0x43, // Query: MID(0x03) | Q_P(0x40)
            0x03, // VLE(params_len=3)
        ];
        small_expected.extend_from_slice(b"k=v");
        assert_eq!(
            small_wire, small_expected,
            "Request(Query+params) small-params wire bytes must match \
             zenoh-pico reference (msg.c:398-401, 426-428)",
        );

        // Case 2 — multi-byte VLE boundary on params_len (params
        // length=128 crosses the 7-bit VLE boundary; first byte =
        // 0x80, second byte = 0x01). Lock the VLE writer regression
        // on the parameters_len field specifically.
        let mid_params: Vec<u8> = (0u8..128).collect();
        let mid = build_request_query_with_parameters(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &mid_params,
        )
        .unwrap();
        let mid_wire = mid.wire();
        let mut mid_expected = vec![
            0x5C, 0x2A, 0x07, 0x43, 0x80, // VLE(128) low 7 + cont bit
            0x01, // VLE(128) high byte
        ];
        mid_expected.extend_from_slice(&mid_params);
        assert_eq!(
            mid_wire, mid_expected,
            "Request(Query+params) multi-byte VLE params_len wire bytes \
             must match zenoh-pico reference",
        );

        // Case 3 — at max-size (256 bytes). VLE(256) = 0x80 0x02.
        let max_params: Vec<u8> = (0..256).map(|i| (i % 251) as u8).collect();
        let max = build_request_query_with_parameters(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &max_params,
        )
        .unwrap();
        let max_wire = max.wire();
        let mut max_expected = vec![0x5C, 0x2A, 0x07, 0x43, 0x80, 0x02];
        max_expected.extend_from_slice(&max_params);
        assert_eq!(
            max_wire, max_expected,
            "Request(Query+params) max-size params wire bytes must match \
             zenoh-pico reference",
        );

        // Inner-arm sanity check.
        match &small.body {
            RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(q.header, 0x43, "Query.header MID | Q_P");
                assert_eq!(q.parameters_len, Some(3).into());
                assert_eq!(
                    q.parameters
                        .as_option()
                        .map(|p| p.as_bytes().into_inner().as_slice()),
                    Some(b"k=v".as_slice())
                );
                assert!(
                    q.consolidation.is_none() && q.extensions.is_none(),
                    "parameters-only helper must not set consolidation or exts",
                );
            }
            _ => panic!("expected CodecZenohQuery"),
        }
    }

    /// R311y77 — `build_request_query_with_meta` threads the QueryMetadata
    /// `parameters` slot onto the Query body's Q_P flag + params slice,
    /// byte-identical to the direct `build_request_query_with_parameters`
    /// helper. The composition proof for the
    /// QueryOptions.parameters -> QueryMetadata -> wire recovery-GET-selector
    /// path; empty parameters elide Q_P (the "Some(empty) = clear" contract).
    #[cfg(all(feature = "request-query", feature = "query-selector-parameters"))]
    #[test]
    fn build_request_query_with_meta_threads_parameters_to_q_p() {
        let meta = crate::metadata::QueryMetadata {
            parameters: Some(b"_sn=1..".to_vec()),
            ..Default::default()
        };
        let via_meta = build_request_query_with_meta(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &meta,
            crate::policy::QueryForm::DEFAULT,
        )
        .unwrap()
        .wire();
        let via_helper = build_request_query_with_parameters(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            b"_sn=1..",
        )
        .unwrap()
        .wire();
        assert_eq!(
            via_meta, via_helper,
            "QueryMetadata.parameters must thread onto Q_P byte-for-byte vs \
             the direct build_request_query_with_parameters helper",
        );
        // Empty parameters elide Q_P (the QueryMetadata "Some(empty) = clear"
        // contract) — byte-identical to the no-meta path.
        let empty = crate::metadata::QueryMetadata {
            parameters: Some(Vec::new()),
            ..Default::default()
        };
        let via_empty = build_request_query_with_meta(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &empty,
            crate::policy::QueryForm::DEFAULT,
        )
        .unwrap()
        .wire();
        let no_meta = build_request_query(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .unwrap()
        .wire();
        assert_eq!(
            via_empty, no_meta,
            "empty parameters must elide Q_P (no-meta parity)",
        );
    }

    /// Lent parameters and the reply-keyexpr-any flag asked beside them ride as one slot, and the
    /// flag alone rides after no parameters. A build that composes no parameters sends neither.
    /// Turned red by `build_query` reading the stated parameters without the flag, or by its mask
    /// leaving either in a build without the slot.
    #[cfg(feature = "request-query")]
    #[test]
    fn lent_parameters_and_the_any_flag_ride_as_one_slot() {
        for (stated, sent) in [
            (&b"a=1"[..], &b"a=1;_anyke"[..]),
            (&b""[..], &b"_anyke"[..]),
        ] {
            let parts = QueryParts {
                parameters: stated,
                anyke: true,
                ..QueryParts::PLAIN
            };
            let built = build_query(&parts).expect("a body");
            let direct = QueryBuilder::new()
                .parameters(sent)
                .build()
                .expect("a body");
            let bare = QueryBuilder::new().build().expect("a body");
            let expected = if PARAMETERS_RIDE { direct } else { bare };
            assert_eq!(
                built.try_as_borrowed().expect("a view").encode_to_vec(),
                expected.try_as_borrowed().expect("a view").encode_to_vec()
            );
        }
    }

    /// R311y551 — `build_request_query_with_meta` threads the QueryMetadata
    /// `qos` slot onto the Request outer QoS ext, byte-identical to a direct
    /// `RequestQueryBuilder::request_qos_typed`. The composition proof for the
    /// `z_get_options_t.{priority, congestion_control, is_express}` ->
    /// QueryOptions -> QueryMetadata -> wire path that did not exist before
    /// this round: the packer and the emitter were both built, and nothing
    /// joined them, so every request-side QoS knob in both C ABIs was accepted
    /// and dropped.
    ///
    /// Three claims, because a single equality would not separate them:
    /// (1) a NON-default QoS reaches the wire identically to the hand-built
    /// builder chain; (2) the DEFAULT byte is SUPPRESSED — an options-default
    /// `z_get` must be wire-identical to a no-options one, which is what makes
    /// the C ABI's defaults safe to always populate; (3) each of the three
    /// sub-fields moves the bytes ON ITS OWN, so a test that only ever set all
    /// three at once could not tell a working `priority` from a working
    /// `express` that happened to carry it.
    #[cfg(feature = "request-query")]
    #[test]
    fn build_request_query_with_meta_threads_qos_to_the_request_ext() {
        use crate::qos::{CongestionControl, Priority};
        use crate::sample::QosLevel;

        // (1) A non-default QoS is byte-identical to the direct builder chain.
        let qos = QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, true);
        let meta = crate::metadata::QueryMetadata {
            qos: Some(qos),
            ..Default::default()
        };
        let via_meta = build_request_query_with_meta(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &meta,
            crate::policy::QueryForm::DEFAULT,
        )
        .unwrap()
        .wire();
        let via_builder = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos_typed(Priority::RealTime, CongestionControl::Block, true)
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            via_meta, via_builder,
            "QueryMetadata.qos must thread onto the Request QoS ext byte-for-byte \
             vs a direct RequestQueryBuilder::request_qos_typed chain",
        );

        // The ext is really THERE — otherwise (1) would hold vacuously if the
        // builder had also dropped it. A no-QoS build must differ.
        let no_meta = build_request_query(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .unwrap()
        .wire();
        assert_ne!(
            via_meta, no_meta,
            "a non-default QoS must CHANGE the wire; equality here would mean \
             both arms dropped it and claim (1) proved nothing",
        );

        // (2) The DEFAULT byte is suppressed: zenoh-pico decodes an absent ext
        // as `_Z_N_QOS_DEFAULT` (_val = 5), so emitting it would make an
        // options-default query wire-differ from a no-options one.
        let default_meta = crate::metadata::QueryMetadata {
            qos: Some(QosLevel::DEFAULT),
            ..Default::default()
        };
        let via_default = build_request_query_with_meta(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &default_meta,
            crate::policy::QueryForm::DEFAULT,
        )
        .unwrap()
        .wire();
        assert_eq!(
            via_default, no_meta,
            "a DEFAULT QoS must elide the ext (no-meta parity), mirroring the \
             Push side's build_push_outer_extensions suppression",
        );

        // (3) Each sub-field moves the bytes on its own, starting from DEFAULT
        // so exactly one bit differs per arm.
        for (label, one) in [
            (
                "priority",
                QosLevel::DEFAULT.with_priority(Priority::RealTime),
            ),
            (
                "congestion",
                QosLevel::DEFAULT.with_congestion(CongestionControl::Block),
            ),
            ("express", QosLevel::DEFAULT.with_express(true)),
        ] {
            let single = crate::metadata::QueryMetadata {
                qos: Some(one),
                ..Default::default()
            };
            let wire = build_request_query_with_meta(
                42,
                crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
                &single,
                crate::policy::QueryForm::DEFAULT,
            )
            .unwrap()
            .wire();
            assert_ne!(
                wire, no_meta,
                "the {label} sub-field alone must reach the wire; if it does not, \
                 a three-field test would still pass on the other two",
            );
        }
    }

    /// R311y250 — `build_request_query_with_meta` threads the QueryMetadata
    /// `value` slot onto the Query body VALUE ext (0x03), byte-identical to a
    /// direct `RequestQueryBuilder::query_value`. The composition proof for the
    /// QueryOptions.payload/encoding -> QueryMetadata.value -> wire path; a
    /// fully-empty value elides the ext (build()'s `.body` predicate, so
    /// `Some((default, empty))` is no-meta parity — the "Some(empty) = clear"
    /// contract the sibling `attachment` / `parameters` slots also honour).
    #[cfg(all(feature = "request-query", feature = "query-value", feature = "alloc"))]
    #[test]
    fn build_request_query_with_meta_threads_value_to_ext_0x03() {
        use crate::sample::EncodingHint;
        let enc = EncodingHint {
            packed_id: 0,
            schema: None,
        };
        let meta = crate::metadata::QueryMetadata {
            value: Some((enc.clone(), b"q-value".to_vec())),
            ..Default::default()
        };
        let via_meta = build_request_query_with_meta(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &meta,
            crate::policy::QueryForm::DEFAULT,
        )
        .unwrap()
        .wire();
        let via_builder = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .query_value(b"q-value", enc)
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            via_meta, via_builder,
            "QueryMetadata.value must thread onto the value ext (0x03) \
             byte-for-byte vs the direct RequestQueryBuilder::query_value",
        );
        // A fully-empty value (empty payload + zero encoding) elides the ext
        // (build()'s `.body` predicate) — byte-identical to the no-meta path.
        let empty = crate::metadata::QueryMetadata {
            value: Some((
                EncodingHint {
                    packed_id: 0,
                    schema: None,
                },
                Vec::new(),
            )),
            ..Default::default()
        };
        let via_empty = build_request_query_with_meta(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &empty,
            crate::policy::QueryForm::DEFAULT,
        )
        .unwrap()
        .wire();
        let no_meta = build_request_query(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .unwrap()
        .wire();
        assert_eq!(
            via_empty, no_meta,
            "fully-empty value must elide the value ext (no-meta parity)",
        );
    }

    #[cfg(feature = "request-query")]
    #[test]
    #[should_panic(expected = "QueryBuilder::parameters requires a non-empty params slice")]
    fn build_request_query_with_parameters_rejects_empty_slice() {
        let _ = build_request_query_with_parameters(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            b"",
        );
    }

    #[cfg(feature = "request-query")]
    #[test]
    #[should_panic(expected = "exceeds the Query codec's max-size (256)")]
    fn build_request_query_with_parameters_rejects_over_max_size() {
        let over: Vec<u8> = vec![0u8; REQUEST_QUERY_PARAMETERS_MAX_LEN + 1];
        let _ = build_request_query_with_parameters(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &over,
        );
    }

    /// R121j-1c — Wire-byte regression gate for
    /// `build_request_query_with_attachment`. The layered helper
    /// flips Q_Z(0x80) on the Query header and appends a single
    /// ext_entry with header 0x45 (ENC_ZBUF | ext_id=0x05) and an
    /// ExtZbuf body carrying VLE(len) + bytes. Three vectors lock
    /// the small-attachment, multi-byte VLE boundary (won't hit at
    /// max-size 32, but small-vs-byte-256 differs in single-byte
    /// VLE only here), and at-max (32-byte) cases. The Q_C / Q_P
    /// bits stay clear because this helper is attachment-only.
    #[cfg(all(feature = "request-query", feature = "query-attachment"))]
    #[test]
    fn build_request_query_with_attachment_emits_zenoh_pico_compatible_wire_bytes() {
        // Case 1 — small attachment (alias case, rid=42, mapping_id=7,
        // no suffix; attachment = b"hi").
        //   Request: [0x5C, 0x2A, 0x07]      (MID|M, VLE(42), VLE(7))
        //   Query:   [0x83]                  (MID(0x03) | Q_Z(0x80))
        //   ExtEntry header: [0x45]          (ENC_ZBUF(0x40) | id(0x05))
        //   ExtZbuf: [0x02, b'h', b'i']      (VLE(2), bytes)
        let small = build_request_query_with_attachment(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            b"hi",
        )
        .unwrap();
        let small_wire = small.wire();
        let mut small_expected = vec![
            0x5C, // Request: MID 0x1C | M 0x40
            0x2A, // VLE(rid=42)
            0x07, // wireexpr.id VLE(7)
            0x83, // Query: MID(0x03) | Q_Z(0x80)
            0x45, // ExtEntry: ENC_ZBUF | id_attachment
            0x02, // ExtZbuf.value_len VLE(2)
        ];
        small_expected.extend_from_slice(b"hi");
        assert_eq!(
            small_wire, small_expected,
            "Request(Query+attachment) small-attachment wire bytes must \
             match zenoh-pico reference (msg.c:446-448)",
        );

        // Case 2 — at-max attachment (32 bytes, all-distinct sequence
        // 0..32). VLE(32) = 0x20 (single byte, fits in 7 bits).
        let max_attach: Vec<u8> = (0u8..32).collect();
        let max = build_request_query_with_attachment(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &max_attach,
        )
        .unwrap();
        let max_wire = max.wire();
        let mut max_expected = vec![
            0x5C, 0x2A, 0x07, 0x83, // Query header with Q_Z
            0x45, // ExtEntry header
            0x20, // VLE(32) single byte
        ];
        max_expected.extend_from_slice(&max_attach);
        assert_eq!(
            max_wire, max_expected,
            "Request(Query+attachment) max-size (32-byte) attachment wire \
             bytes must match zenoh-pico reference",
        );

        // Inner-arm sanity: Query.header carries Q_Z; extensions vec
        // has exactly one entry with the expected ext_id + ZBuf body.
        match &small.body {
            RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(q.header, 0x83, "Query.header MID(0x03) | Q_Z(0x80)");
                let exts = q
                    .extensions
                    .as_option()
                    .expect("Q_Z set → extensions vec must be Some");
                assert_eq!(exts.len(), 1, "single attachment ext only");
                assert_eq!(
                    exts[0].header, 0x45,
                    "ExtEntry.header = ENC_ZBUF(0x40) | id_attachment(0x05)"
                );
                match &exts[0].body {
                    // An attachment's identity is no arm's: it is read by its encoding, a ZBuf.
                    crate::wire::parts::QueryExtEntryOwnedVariant::Default(arm) => {
                        let wz_codecs::query_ext_body::QueryExtBodyVariantIn::CodecZenohExtZbuf(z) =
                            &arm.body().body
                        else {
                            panic!("an attachment is a plain ZBuf");
                        };
                        assert_eq!(z.value.as_slice(), b"hi".as_slice());
                    }
                    _ => panic!("attachment ext body must be a ZBuf"),
                }
                assert!(
                    q.consolidation.is_none() && q.parameters.is_none(),
                    "attachment-only helper must not set consolidation or params",
                );
            }
            _ => panic!("expected CodecZenohQuery"),
        }
    }

    #[cfg(all(feature = "request-query", feature = "query-attachment"))]
    #[test]
    #[should_panic(
        expected = "QueryBuilder::query_attachment requires a non-empty attachment slice"
    )]
    fn build_request_query_with_attachment_rejects_empty_slice() {
        let _ = build_request_query_with_attachment(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            b"",
        );
    }

    /// A8c-1 — under `alloc` a query attachment LARGER than the 32-byte
    /// no_std ExtZbuf bound (`QUERY_EXT_ZBUF_MAX_LEN`) builds intact: the
    /// carrier is an unbounded `Vec` (matching zenoh's query `ZBytes`), so a
    /// storage `AlignmentQuery` — which exceeds 32 bytes for a Diff /
    /// Intervals / Events — rides whole. The R121j-1c hard cap was relaxed to
    /// `no_std`-only; this replaces its `should_panic` test (under `alloc` the
    /// assert is gone, so the build succeeds and carries the full payload).
    #[cfg(all(
        feature = "request-query",
        feature = "query-attachment",
        feature = "alloc"
    ))]
    #[test]
    fn build_request_query_with_attachment_carries_over_32_under_alloc() {
        let big: Vec<u8> = (0..200u32).map(|i| (i % 251) as u8).collect();
        assert!(
            big.len() > QUERY_EXT_ZBUF_MAX_LEN,
            "exceeds the no_std ExtZbuf bound"
        );
        let req = build_request_query_with_attachment(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &big,
        )
        .expect("an over-32 attachment builds under alloc (unbounded carrier)");
        match &req.body {
            RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(q.header & 0x80, 0x80, "Q_Z set (ext chain present)");
                let exts = q.extensions.as_option().expect("ext chain present");
                let att = crate::attachment::decode_attachment_ext(
                    exts,
                    crate::attachment::ATTACHMENT_EXT_ID_QUERY,
                )
                .expect("query attachment ext (id 0x05) present");
                assert_eq!(att, big.as_slice(), "the full 200-byte attachment survived");
            }
            _ => panic!("expected CodecZenohQuery"),
        }
    }

    /// R311y248 — the COMPOSED Query body ext chain: when a query carries a
    /// VALUE (0x03) + source_info (0x01) + attachment (0x05) together, the exts
    /// emit in zenoh-pico's `_z_query_encode` order (value -> info -> attachment,
    /// message.c:433-448) with the chain-continuation Z bit set on every entry
    /// but the last, and the Q_Z (0x80) header flag set. The value ext is
    /// emitted FIRST despite its higher id — the composition invariant a
    /// value-alone test cannot catch. The setters are called in a DIFFERENT
    /// order (source_info, attachment, value) to prove `build()` re-orders to
    /// pico's canonical chain regardless of call order.
    #[cfg(all(
        feature = "request-query",
        feature = "query-value",
        feature = "query-source-info",
        feature = "query-attachment",
        feature = "alloc"
    ))]
    #[test]
    fn build_request_query_composed_exts_emit_value_source_info_attachment_in_order() {
        use crate::sample::{EncodingHint, SourceInfo};
        let req = RequestQueryBuilder::new(
            9,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
        )
        .query_source_info(SourceInfo::new(&[0xAA], 1, 2))
        .query_attachment(b"att")
        .query_value(
            b"val",
            EncodingHint {
                packed_id: 0,
                schema: None,
            },
        )
        .build()
        .expect("composed query builds");
        match &req.body {
            RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(q.header & 0x80, 0x80, "Q_Z set (ext chain present)");
                let exts = q
                    .extensions
                    .as_option()
                    .map(core::ops::Deref::deref)
                    .expect("ext chain present");
                assert_eq!(exts.len(), 3, "value + source_info + attachment");
                // pico emit order: value(0x03) -> source_info(0x01) ->
                // attachment(0x05), regardless of the setter call order above.
                assert_eq!(exts[0].ext_id(), 0x03, "value ext emitted FIRST");
                assert_eq!(exts[1].ext_id(), 0x01, "source_info ext SECOND");
                assert_eq!(exts[2].ext_id(), 0x05, "attachment ext THIRD");
                // Chain Z bit: set on every entry but the last (terminator).
                assert_eq!(exts[0].header & 0x80, 0x80, "value: Z set (more follows)");
                assert_eq!(
                    exts[1].header & 0x80,
                    0x80,
                    "source_info: Z set (more follows)"
                );
                assert_eq!(
                    exts[2].header & 0x80,
                    0x00,
                    "attachment: Z clear (terminator)"
                );
            }
            _ => panic!("expected CodecZenohQuery"),
        }
    }

    /// R311y248 — the empty-value guard: `query_value(b"", <zero encoding>)`
    /// emits NO value ext, matching zenoh-pico's `.body` predicate
    /// (`_z_bytes_check(payload) || _z_encoding_check(encoding)` — both false
    /// for an empty payload + default encoding). A spurious `0x43 || VLE(1) ||
    /// 0x00` would diverge from pico byte-for-byte.
    #[cfg(all(feature = "request-query", feature = "query-value", feature = "alloc"))]
    #[test]
    fn query_value_empty_payload_default_encoding_emits_no_ext() {
        use crate::sample::EncodingHint;
        let req = RequestQueryBuilder::new(
            9,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
        )
        .query_value(
            b"",
            EncodingHint {
                packed_id: 0,
                schema: None,
            },
        )
        .build()
        .expect("builds");
        match &req.body {
            RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(q.header & 0x80, 0x00, "Q_Z clear — no ext chain");
                assert!(
                    q.extensions.is_none(),
                    "no value ext emitted for a fully-empty value"
                );
            }
            _ => panic!("expected CodecZenohQuery"),
        }
    }

    /// R311y248 — an encoding-only value (empty payload but a NON-default
    /// encoding) DOES emit the value ext (pico `_z_encoding_check` true), so a
    /// querier can attach a content-type with no bytes.
    #[cfg(all(feature = "request-query", feature = "query-value", feature = "alloc"))]
    #[test]
    fn query_value_empty_payload_nondefault_encoding_emits_ext() {
        use crate::sample::EncodingHint;
        // packed_id = 5 << 1 = 0x0A: id 5, no schema flag (non-default id).
        let req = RequestQueryBuilder::new(
            9,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
        )
        .query_value(
            b"",
            EncodingHint {
                packed_id: 0x0A,
                schema: None,
            },
        )
        .build()
        .expect("builds");
        match &req.body {
            RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(q.header & 0x80, 0x80, "Q_Z set — value ext present");
                let exts = q
                    .extensions
                    .as_option()
                    .map(core::ops::Deref::deref)
                    .expect("ext chain present");
                assert_eq!(exts.len(), 1);
                assert_eq!(exts[0].ext_id(), 0x03, "the encoding-only value ext");
            }
            _ => panic!("expected CodecZenohQuery"),
        }
    }

    /// R121j-1d — Wire-byte regression gate for
    /// `build_request_query_with_timeout_ms`. The Request-level Z bit
    /// (0x80) on the outer header signals the Request.extensions
    /// chain follows the wireexpr; the ExtEntry header (0x26 =
    /// ENC_ZINT | id_timeout) precedes the Query body. Three vectors
    /// lock single-byte VLE timeout (50ms), multi-byte VLE boundary
    /// (1000ms = 0xE8 0x07), and large VLE (2^32 ms = 5-byte VLE).
    /// The Query body's MID byte (0x03) stays at the tail, after the
    /// Request-level exts — mirrors the zenoh-pico encoder order
    /// (network.c:122-167: header / rid / wireexpr / exts loop /
    /// body switch).
    #[cfg(feature = "request-query")]
    #[test]
    fn build_request_query_with_timeout_ms_emits_zenoh_pico_compatible_wire_bytes() {
        // Case 1 — single-byte VLE timeout (50ms fits in 7 bits).
        // Alias case rid=42, mapping_id=7, no suffix.
        //   Request.header = MID(0x1C) | M(0x40) | N_Z(0x80) = 0xDC
        //   VLE(rid=42) = 0x2A
        //   wireexpr.id VLE(7) = 0x07
        //   ExtEntry.header = ENC_ZINT(0x20) | id_timeout(0x06) = 0x26
        //   ExtZint.value VLE(50) = 0x32
        //   Query.header = 0x03
        let small = build_request_query_with_timeout_ms(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            50,
        )
        .unwrap();
        let small_wire = small.wire();
        assert_eq!(
            small_wire,
            vec![
                0xDC, // Request: MID | M | N_Z
                0x2A, // VLE(rid=42)
                0x07, // wireexpr.id VLE(7)
                0x26, // ExtEntry: ENC_ZINT | id_timeout
                0x32, // ExtZint VLE(50)
                0x03, // Query.header (minimal)
            ],
            "Request(timeout=50ms,Query) wire bytes must match \
             zenoh-pico reference (network.c:122-167)",
        );

        // Case 2 — multi-byte VLE boundary (1000ms = 0xE8 0x07).
        let mid = build_request_query_with_timeout_ms(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            1000,
        )
        .unwrap();
        let mid_wire = mid.wire();
        assert_eq!(
            mid_wire,
            vec![
                0xDC, 0x2A, 0x07, 0x26, 0xE8, // VLE(1000) low 7 + cont
                0x07, // VLE(1000) high
                0x03,
            ],
            "Request(timeout=1000ms,Query) wire bytes must match \
             zenoh-pico reference",
        );

        // Case 3 — large VLE (2^32 = 0x1_0000_0000 = 5-byte VLE in
        // base-128: 0x80 0x80 0x80 0x80 0x10).
        let large = build_request_query_with_timeout_ms(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            1u64 << 32,
        )
        .unwrap();
        let large_wire = large.wire();
        assert_eq!(
            large_wire,
            vec![
                0xDC, 0x2A, 0x07, 0x26, 0x80, 0x80, 0x80, 0x80, 0x10, // VLE(2^32)
                0x03,
            ],
            "Request(timeout=2^32 ms,Query) wire bytes must match \
             zenoh-pico reference",
        );

        // Inner-arm sanity: Request.extensions has 1 entry with ZInt
        // body; Query body is minimal-shape (no Q_C / Q_P / Q_Z).
        match &small.body {
            RequestOwnedVariant::CodecZenohQuery(q) => {
                assert_eq!(q.header, 0x03, "Query.header minimal (no Q flags)");
                assert!(q.consolidation.is_none());
                assert!(q.parameters.is_none());
                assert!(q.extensions.is_none(), "no Q-level exts");
            }
            _ => panic!("expected CodecZenohQuery"),
        }
        let req_exts = small
            .extensions
            .as_option()
            .expect("N_Z set → Request.extensions must be Some");
        assert_eq!(req_exts.len(), 1, "single Request-level ext");
        assert_eq!(
            req_exts[0].header, 0x26,
            "Request ExtEntry.header = ENC_ZINT(0x20) | id_timeout(0x06)"
        );
        match &req_exts[0].body {
            ExtEntryOwnedVariant::CodecZenohExtZint(zi) => {
                assert_eq!(zi.value, 50);
            }
            _ => panic!("timeout ext body must be CodecZenohExtZint"),
        }
    }

    #[cfg(feature = "request-query")]
    #[test]
    #[should_panic(
        expected = "RequestQueryBuilder::request_timeout_ms requires a non-zero timeout"
    )]
    fn build_request_query_with_timeout_ms_rejects_zero() {
        let _ = build_request_query_with_timeout_ms(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            0,
        );
    }

    /// R121j-1e — Wire-byte regression gate for
    /// `build_request_query_with_target`. The target ext sets M=1
    /// (mandatory marker) on the ExtEntry.header, distinct from
    /// timeout / qos / budget which leave M clear. Two vectors lock
    /// the two transmitted target values (All=1 / AllComplete=2);
    /// BEST_MATCHING (0) is not representable in [`QueryTarget`] —
    /// the encoder predicate clears the ext on default, so absence
    /// of this helper's wire bytes is the BEST_MATCHING signal.
    #[cfg(feature = "request-query")]
    #[test]
    fn build_request_query_with_target_emits_zenoh_pico_compatible_wire_bytes() {
        // Alias case rid=42, mapping_id=7, no suffix. For both target
        // values the wire shape differs only in the ExtZint body
        // (1 byte) since target ∈ {1, 2} both fit in single-byte VLE.
        //   Request.header = MID(0x1C) | M(0x40) | N_Z(0x80) = 0xDC
        //   ExtEntry.header = ENC_ZINT(0x20) | M(0x10) | id_target(0x04) = 0x34
        let cases: [(QueryTarget, u8); 2] =
            [(QueryTarget::All, 0x01), (QueryTarget::AllComplete, 0x02)];
        for (target, target_byte) in cases {
            let request = build_request_query_with_target(
                42,
                crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
                target,
            )
            .unwrap();
            let wire = request.wire();
            assert_eq!(
                wire,
                vec![
                    0xDC,        // Request: MID | M | N_Z
                    0x2A,        // VLE(rid=42)
                    0x07,        // wireexpr.id VLE(7)
                    0x34,        // ExtEntry: ENC_ZINT | M | id_target
                    target_byte, // VLE(target_enum_value)
                    0x03,        // Query.header (minimal)
                ],
                "Request(target={target:?},Query) wire bytes must match \
                 zenoh-pico reference (network.c:138-143)",
            );
        }

        // Inner-arm sanity check on the All case.
        let r = build_request_query_with_target(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            QueryTarget::All,
        )
        .unwrap();
        let req_exts = r
            .extensions
            .as_option()
            .expect("N_Z set → Request.extensions must be Some");
        assert_eq!(req_exts.len(), 1);
        assert_eq!(
            req_exts[0].header, 0x34,
            "Request ExtEntry.header = ENC_ZINT(0x20) | M(0x10) | id_target(0x04)"
        );
        assert!(
            (req_exts[0].header & 0x10) != 0,
            "target ext MUST set the mandatory marker bit (M=1, 0x10) — peers \
             without target awareness reject the frame on unknown M-bit exts"
        );
        match &req_exts[0].body {
            ExtEntryOwnedVariant::CodecZenohExtZint(zi) => {
                assert_eq!(zi.value, 1);
            }
            _ => panic!("target ext body must be CodecZenohExtZint"),
        }
    }

    /// R121j-2a — Composition smoke test: two Query-layer settings
    /// (consolidation + parameters) applied via the builder produce
    /// wire bytes consistent with both layers. The two-layer shape
    /// is what the old one-shot helpers CANNOT produce because each
    /// resets the Query body's optional fields.
    #[cfg(feature = "request-query")]
    #[test]
    fn request_query_builder_composes_consolidation_and_parameters() {
        // rid=42, mapping_id=7, no suffix.
        // Layers: consolidation=Monotonic, params=b"k=v".
        //   Request.header = MID(0x1C) | M(0x40) = 0x5C  (no N, no N_Z)
        //   VLE(rid=42) = 0x2A
        //   wireexpr Local: id=7 → 0x07
        //   Query.header = MID(0x03) | Q_C(0x20) | Q_P(0x40) = 0x63
        //   consolidation byte = 0x02 (Monotonic, ZENOH numbering — R311y837)
        //   parameters_len VLE = 0x03
        //   "k=v" 3 bytes
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .consolidation(ConsolidationMode::Monotonic)
        .parameters(b"k=v")
        .build()
        .unwrap();
        let wire = request.wire();
        let mut expected = vec![
            0x5C, // Request: MID | M
            0x2A, // VLE(rid=42)
            0x07, // wireexpr.id VLE(7)
            0x63, // Query: MID | Q_C | Q_P
            0x02, // consolidation = Monotonic
            0x03, // parameters_len VLE(3)
        ];
        expected.extend_from_slice(b"k=v");
        assert_eq!(
            wire, expected,
            "Composed (consolidation + parameters) wire must carry both \
             layers — the regression that pre-R121j-2a one-shot \
             helpers couldn't express",
        );
    }

    /// R121j-2a — Composition full-stack: all 5 currently-exposed
    /// builder layers applied together. Verifies (1) Request-level
    /// ext ordering (target first, then timeout per zenoh-pico
    /// network.c:122-167), (2) Z chain-continuation bit on the
    /// intermediate target ext, (3) all three Query-layer flag bits
    /// (Q_C / Q_P / Q_Z) set together, (4) the attachment ext sits at
    /// the Query level (after Query.consolidation + parameters), not
    /// at the Request level.
    #[cfg(all(feature = "request-query", feature = "query-attachment"))]
    #[test]
    fn request_query_builder_composes_all_five_layers() {
        // rid=42, mapping_id=7, no suffix.
        // Layers: consolidation=Latest, params=b"k=v", q_attachment=b"at",
        //         req_target=All, req_timeout_ms=1000.
        //   Request.header = MID(0x1C) | M(0x40) | N_Z(0x80) = 0xDC
        //   VLE(rid=42) = 0x2A
        //   wireexpr Local: id=7 → 0x07
        //   Request ext 1: target (ENC_ZINT|M|id_target=0x34) | Z(0x80) = 0xB4
        //   ExtZint VLE(All=1) = 0x01
        //   Request ext 2: timeout (ENC_ZINT|id_timeout=0x26), no Z = 0x26
        //   ExtZint VLE(1000) = 0xE8 0x07
        //   Query.header = MID(0x03) | Q_C(0x20) | Q_P(0x40) | Q_Z(0x80) = 0xE3
        //   consolidation = Latest = 0x03 (ZENOH numbering — R311y837)
        //   parameters_len VLE(3) = 0x03
        //   "k=v"
        //   Q-attachment ext: header (ENC_ZBUF|id_attachment=0x45), no Z = 0x45
        //   ExtZbuf VLE(2) = 0x02
        //   "at"
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .consolidation(ConsolidationMode::Latest)
        .parameters(b"k=v")
        .query_attachment(b"at")
        .request_target(QueryTarget::All)
        .request_timeout_ms(1000)
        .build()
        .unwrap();
        let wire = request.wire();
        let mut expected = vec![
            0xDC, // Request: MID | M | N_Z
            0x2A, // VLE(rid=42)
            0x07, // wireexpr.id VLE(7)
            // Request-level ext chain: target(Z=1) → timeout(last)
            0xB4, // ENC_ZINT | M | id_target | Z(chain)
            0x01, // VLE(target=All=1)
            0x26, // ENC_ZINT | id_timeout, Z=0 (last)
            0xE8, 0x07, // VLE(timeout_ms=1000)
            // Query body
            0xE3, // Query: MID | Q_C | Q_P | Q_Z
            0x03, // consolidation = Latest
            0x03, // parameters_len VLE(3)
        ];
        expected.extend_from_slice(b"k=v");
        expected.extend_from_slice(&[
            0x45, // Q-attachment ext: ENC_ZBUF | id_attachment, Z=0
            0x02, // VLE(attachment_len=2)
        ]);
        expected.extend_from_slice(b"at");
        assert_eq!(
            wire, expected,
            "Five-layer composed wire must carry all settings — \
             verifies Request-level ext ordering + Z chain bit on \
             intermediate entry + all three Q-flag bits + Q-attachment \
             positioning",
        );

        // Inner-arm sanity.
        let req_exts = request
            .extensions
            .as_option()
            .expect("N_Z set → Request.extensions must be Some");
        assert_eq!(req_exts.len(), 2, "target + timeout exts");
        assert_eq!(
            req_exts[0].header & 0x80,
            0x80,
            "target ext must carry Z chain-continuation bit (more follows)",
        );
        assert_eq!(
            req_exts[1].header & 0x80,
            0x00,
            "timeout ext must NOT carry Z (it is the last entry)",
        );
    }

    /// R121j-1f — RequestQueryBuilder.request_qos emits a single
    /// Request-level ext at the head of the chain (qos → tstamp →
    /// target → budget → timeout) with header ENC_ZINT(0x20) |
    /// id_qos(0x01) and no M flag (qos is informational).
    #[cfg(feature = "request-query")]
    #[test]
    fn request_query_builder_request_qos_emits_first_ext_with_no_m_flag() {
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos(0x05) // priority=5, no nodrop, no express
        .build()
        .unwrap();
        let req_exts = request
            .extensions
            .as_option()
            .expect("N_Z set → Request.extensions must be Some");
        assert_eq!(req_exts.len(), 1, "only qos ext was set");
        assert_eq!(
            req_exts[0].header,
            0x20 | 0x01,
            "qos ext header = ENC_ZINT(0x20) | id_qos(0x01); no M, no Z (last)",
        );
        match &req_exts[0].body {
            ExtEntryOwnedVariant::CodecZenohExtZint(zint) => {
                assert_eq!(
                    zint.value, 0x05,
                    "qos packed byte 0x05 lifts into ZINT VLE value verbatim"
                );
            }
            _ => panic!("qos ext body must be CodecZenohExtZint"),
        }
        assert_eq!(
            request.header & 0x80,
            0x80,
            "qos setter must flip N_Z(0x80) on Request.header (exts present)",
        );
    }

    /// R121j-1f — request_qos composes with request_target +
    /// request_timeout_ms in the correct zenoh-pico encode order:
    /// qos comes first (with Z-chain continuation), target next
    /// (with Z-chain continuation), timeout last (no Z).
    #[cfg(feature = "request-query")]
    #[test]
    fn request_query_builder_request_qos_target_timeout_chain_order_matches_zenoh_pico() {
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos(0x05)
        .request_target(QueryTarget::All)
        .request_timeout_ms(1000)
        .build()
        .unwrap();
        let req_exts = request
            .extensions
            .as_option()
            .expect("3 Request-level exts set → extensions must be Some");
        assert_eq!(req_exts.len(), 3, "qos + target + timeout");
        // qos first: ENC_ZINT | id_qos(1), Z continuation set
        assert_eq!(
            req_exts[0].header,
            0x80 | 0x20 | 0x01,
            "qos ext at index 0 must carry Z continuation (more follows)"
        );
        // target second: ENC_ZINT | M | id_target(4), Z continuation set
        assert_eq!(
            req_exts[1].header,
            0x80 | 0x20 | 0x10 | 0x04,
            "target ext at index 1 must carry M(0x10) + Z continuation"
        );
        // timeout last: ENC_ZINT | id_timeout(6), no Z
        assert_eq!(
            req_exts[2].header,
            0x20 | 0x06,
            "timeout ext at index 2 (last) must NOT carry Z"
        );
    }

    /// The timestamp stack is the last Request extension (upstream's codec writes it after the
    /// timeout), alone or after the others, with the chain's `Z` bits and the Request's `N_Z` right,
    /// and a stack set through the metadata reaches the Request as the builder sets it.
    #[cfg(all(feature = "request-query", feature = "pubsub-ts-stack"))]
    #[test]
    fn the_timestamp_stack_is_the_last_request_extension() {
        use crate::metadata::QueryMetadata;
        use crate::ts_stack::{point, read_ts_stack, TsStack, TS_STACK_EXT_HEADER};

        let mut stack = TsStack::new(point::SEND | point::RECEIVE);
        stack.record(point::SEND, vec![1, 2, 3], false);

        let alone = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_ts_stack(&stack)
        .build()
        .unwrap();
        let exts = alone
            .extensions
            .as_option()
            .expect("the stack is an extension");
        assert_eq!(exts.len(), 1);
        assert_eq!(exts[0].header & 0x7f, TS_STACK_EXT_HEADER);
        assert_eq!(exts[0].header & 0x80, 0, "the last extension has no Z");
        assert_eq!(
            alone.header & 0x80,
            0x80,
            "the Request says it has extensions"
        );
        assert_eq!(read_ts_stack(exts.iter()), Some(stack.clone()));

        let after_all = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos(0x0D)
        .request_target(QueryTarget::All)
        .request_timeout_ms(1000)
        .request_ts_stack(&stack)
        .build()
        .unwrap();
        let exts = after_all.extensions.as_option().expect("four extensions");
        assert_eq!(exts.len(), 4, "qos, target, timeout and the stack");
        assert_eq!(exts[2].header & 0x7f, 0x20 | TIMEOUT_EXT_ID);
        assert_eq!(
            exts[2].header & 0x80,
            0x80,
            "the timeout is followed by the stack"
        );
        assert_eq!(exts[3].header & 0x7f, TS_STACK_EXT_HEADER);
        assert_eq!(exts[3].header & 0x80, 0);
        assert_eq!(read_ts_stack(exts.iter()), Some(stack.clone()));

        // Through the metadata: the one-shot builder threads it, and a metadata that holds only a
        // stack is not empty, so that the sender does not take the no-metadata path.
        let meta = QueryMetadata {
            ts_stack: Some(stack.clone()),
            ..Default::default()
        };
        assert!(!meta.is_empty());
        let built = build_request_query_with_meta(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &meta,
            crate::policy::QueryForm::DEFAULT,
        )
        .unwrap();
        let exts = built.extensions.as_option().expect("the stack");
        assert_eq!(read_ts_stack(exts.iter()), Some(stack));
        let none = build_request_query_with_meta(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            &QueryMetadata::default(),
            crate::policy::QueryForm::DEFAULT,
        )
        .unwrap();
        assert!(none.extensions.is_none());
    }

    /// R121j-1g — RequestQueryBuilder.request_budget emits a single
    /// Request-level ext between target and timeout (per zenoh-pico
    /// _z_request_encode order) with header ENC_ZINT(0x20) |
    /// id_budget(0x05) and no M flag.
    #[cfg(feature = "request-query")]
    #[test]
    fn request_query_builder_request_budget_emits_ext_between_target_and_timeout() {
        // Solo case: only budget set. Ext at index 0 (chain head), no
        // Z (it is the only ext, hence the last).
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_budget(0x1234_5678)
        .build()
        .unwrap();
        let req_exts = request
            .extensions
            .as_option()
            .expect("budget setter must populate exts");
        assert_eq!(req_exts.len(), 1, "only budget ext was set");
        assert_eq!(
            req_exts[0].header,
            0x20 | 0x05,
            "budget ext header = ENC_ZINT(0x20) | id_budget(0x05); no M, no Z (last)",
        );
        match &req_exts[0].body {
            ExtEntryOwnedVariant::CodecZenohExtZint(zint) => {
                assert_eq!(
                    zint.value, 0x1234_5678,
                    "budget u32 widens into u64 ZINT value verbatim"
                );
            }
            _ => panic!("budget ext body must be CodecZenohExtZint"),
        }

        // Chain-order case: qos + target + budget + timeout. Position
        // must be qos[0]->target[1]->budget[2]->timeout[3] per
        // zenoh-pico _z_request_encode at network.c:126-155. Z
        // continuation set on indices 0/1/2, clear on index 3.
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos(0x05)
        .request_target(QueryTarget::All)
        .request_budget(100)
        .request_timeout_ms(1000)
        .build()
        .unwrap();
        let req_exts = request.extensions.as_option().expect("4 exts set");
        assert_eq!(req_exts.len(), 4, "qos + target + budget + timeout");
        assert_eq!(req_exts[0].header & 0x07, 0x01, "index 0: qos id");
        assert_eq!(req_exts[1].header & 0x07, 0x04, "index 1: target id");
        assert_eq!(
            req_exts[2].header & 0x07,
            0x05,
            "index 2: budget id (between target and timeout)"
        );
        assert_eq!(
            req_exts[3].header & 0x07,
            0x06,
            "index 3: timeout id (last)"
        );
        assert_eq!(
            req_exts[3].header & 0x80,
            0x00,
            "timeout last → Z must be clear"
        );
        assert_eq!(
            req_exts[2].header & 0x80,
            0x80,
            "budget at index 2 → Z must be set (timeout follows)"
        );
    }

    /// R121j-1g — request_budget rejects zero (mirrors zenoh-pico's
    /// ext_budget = budget != 0 encoder predicate at
    /// vendor/zenoh-pico/src/protocol/definitions/network.c:26).
    #[cfg(feature = "request-query")]
    #[test]
    #[should_panic(expected = "RequestQueryBuilder::request_budget requires a non-zero budget")]
    fn request_query_builder_budget_rejects_zero() {
        let _ = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_budget(0)
        .build()
        .unwrap();
    }

    /// R121j-tstamp — request_tstamp emits one Request-level ext at
    /// the position between qos and target (qos → tstamp → target →
    /// budget → timeout) with header ENC_ZBUF(0x40) | id_tstamp(0x02)
    /// and NO M flag. The ext body is an ExtZbuf carrying the
    /// `Timestamp::encode_to_vec()` output verbatim.
    #[cfg(feature = "request-query")]
    #[test]
    fn request_query_builder_request_tstamp_solo_emits_ext_with_no_m_flag() {
        // Solo case: only tstamp set. time=42, zid=[0xab, 0xcd] keeps
        // both VLE fields single-byte so the body bytes are auditable
        // without an online VLE encoder: [VLE(42), VLE(2), 0xab, 0xcd]
        // = [0x2a, 0x02, 0xab, 0xcd], len=4.
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_tstamp(42, &[0xab, 0xcd])
        .build()
        .unwrap();
        let req_exts = request
            .extensions
            .as_option()
            .expect("N_Z set → Request.extensions must be Some");
        assert_eq!(req_exts.len(), 1, "only tstamp ext was set");
        assert_eq!(
            req_exts[0].header,
            0x40 | 0x02,
            "tstamp ext header = ENC_ZBUF(0x40) | id_tstamp(0x02); no M, no Z (last)",
        );
        match &req_exts[0].body {
            ExtEntryOwnedVariant::CodecZenohExtZbuf(zbuf) => {
                assert_eq!(
                    zbuf.value_len, 4,
                    "Timestamp encode = VLE(42)+VLE(2)+zid[2] = 4 bytes"
                );
                assert_eq!(
                    zbuf.value.as_slice(),
                    [0x2a, 0x02, 0xab, 0xcd].as_slice(),
                    "Timestamp body: VLE(time=42)=0x2a, VLE(zid_len=2)=0x02, zid=[0xab,0xcd]",
                );
            }
            _ => panic!("tstamp ext body must be CodecZenohExtZbuf"),
        }
        assert_eq!(
            request.header & 0x80,
            0x80,
            "tstamp setter must flip N_Z(0x80) on Request.header (exts present)",
        );
    }

    /// R121j-tstamp — chain position vs zenoh-pico encode order:
    /// qos[0] → tstamp[1] → target[2] → budget[3] → timeout[4], with
    /// Z chain-continuation on indices 0..=3 and Z clear on index 4.
    /// The five-ext sequence pins the entire Request-level ext chain
    /// against `_z_request_encode` at network.c:126-155.
    #[cfg(feature = "request-query")]
    #[test]
    fn request_query_builder_full_chain_emits_zenoh_pico_encode_order() {
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos(0x05)
        .request_tstamp(7, &[0x01])
        .request_target(QueryTarget::All)
        .request_budget(100)
        .request_timeout_ms(1000)
        .build()
        .unwrap();
        let req_exts = request.extensions.as_option().expect("5 exts set");
        assert_eq!(
            req_exts.len(),
            5,
            "qos + tstamp + target + budget + timeout"
        );
        assert_eq!(req_exts[0].header & 0x07, 0x01, "index 0: qos id");
        assert_eq!(req_exts[1].header & 0x07, 0x02, "index 1: tstamp id");
        assert_eq!(req_exts[2].header & 0x07, 0x04, "index 2: target id");
        assert_eq!(req_exts[3].header & 0x07, 0x05, "index 3: budget id");
        assert_eq!(req_exts[4].header & 0x07, 0x06, "index 4: timeout id");
        // Encoding kind bits (bits 5-6: 0x20 = ZINT, 0x40 = ZBUF).
        assert_eq!(req_exts[0].header & 0x60, 0x20, "qos uses ENC_ZINT");
        assert_eq!(req_exts[1].header & 0x60, 0x40, "tstamp uses ENC_ZBUF");
        assert_eq!(req_exts[2].header & 0x60, 0x20, "target uses ENC_ZINT");
        assert_eq!(req_exts[3].header & 0x60, 0x20, "budget uses ENC_ZINT");
        assert_eq!(req_exts[4].header & 0x60, 0x20, "timeout uses ENC_ZINT");
        // M flag (bit 4): set on target only (M=1 per zenoh-pico),
        // clear on qos / tstamp / budget / timeout.
        assert_eq!(req_exts[0].header & 0x10, 0x00, "qos: M clear");
        assert_eq!(
            req_exts[1].header & 0x10,
            0x00,
            "tstamp: M clear (non-mandatory per zenoh-pico)"
        );
        assert_eq!(req_exts[2].header & 0x10, 0x10, "target: M set");
        assert_eq!(req_exts[3].header & 0x10, 0x00, "budget: M clear");
        assert_eq!(req_exts[4].header & 0x10, 0x00, "timeout: M clear");
        // Z chain-continuation: set on 0..=3, clear on 4.
        assert_eq!(req_exts[0].header & 0x80, 0x80, "qos: Z set (more follows)");
        assert_eq!(req_exts[1].header & 0x80, 0x80, "tstamp: Z set");
        assert_eq!(req_exts[2].header & 0x80, 0x80, "target: Z set");
        assert_eq!(req_exts[3].header & 0x80, 0x80, "budget: Z set");
        assert_eq!(req_exts[4].header & 0x80, 0x00, "timeout: Z clear (last)");
    }

    /// R121j-tstamp — request_tstamp rejects an empty zid (mirrors
    /// zenoh-pico's `_z_id_encode_as_slice` at message.c:58-70 which
    /// returns `_Z_ERR_MESSAGE_ZENOH_UNKNOWN` on len=0).
    #[cfg(feature = "request-query")]
    #[test]
    #[should_panic(expected = "RequestQueryBuilder::request_tstamp requires a non-empty zid")]
    fn request_query_builder_tstamp_rejects_empty_zid() {
        let _ = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_tstamp(0, &[])
        .build()
        .unwrap();
    }

    /// R121j-tstamp — request_tstamp rejects zid longer than the
    /// zenoh `_z_id_t` 16-byte capacity (`_Z_ID_LENGTH = 16` at
    /// vendor/zenoh-pico/include/zenoh-pico/protocol/core.h).
    #[cfg(feature = "request-query")]
    #[test]
    #[should_panic(expected = "exceeds zenoh _Z_ID_LENGTH (16)")]
    fn request_query_builder_tstamp_rejects_zid_over_16_bytes() {
        let _ = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_tstamp(0, &[0u8; 17])
        .build()
        .unwrap();
    }

    /// R121j-1h — request_qos_typed packs `(Priority, CongestionControl,
    /// express)` into the wire byte exactly as zenoh-pico's
    /// `_z_n_qos_create` at network.h:84-89 produces:
    /// `(express << 4) | (nodrop << 3) | priority`. Verifies the byte
    /// then delegates to the same storage as request_qos so the chain
    /// emit path stays uniform — same Z chain-continuation / index
    /// semantics as the raw setter.
    #[cfg(feature = "request-query")]
    #[test]
    fn request_qos_typed_packs_per_zenoh_pico_z_n_qos_create_layout() {
        // Drop + Background priority + no express: priority=7 → low 3
        // bits = 0b111; congestion Drop → nodrop=0; express=false →
        // bit4=0. Expected packed byte = 0x07.
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos_typed(Priority::Background, CongestionControl::Drop, false)
        .build()
        .unwrap();
        let req_exts = request.extensions.as_option().expect("qos ext present");
        match &req_exts[0].body {
            ExtEntryOwnedVariant::CodecZenohExtZint(zint) => {
                assert_eq!(zint.value, 0x07, "Background(7) + Drop + !express = 0x07");
            }
            _ => panic!("qos body must be ExtZint"),
        }

        // Block + RealTime + express: priority=1 (bits 0-2 = 0b001),
        // nodrop=1 (bit 3 = 0b1000), express=1 (bit 4 = 0b10000).
        // Expected packed byte = 0x10 | 0x08 | 0x01 = 0x19.
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos_typed(Priority::RealTime, CongestionControl::Block, true)
        .build()
        .unwrap();
        let req_exts = request.extensions.as_option().expect("qos ext present");
        match &req_exts[0].body {
            ExtEntryOwnedVariant::CodecZenohExtZint(zint) => {
                assert_eq!(
                    zint.value, 0x19,
                    "RealTime(1) + Block + express = 0x10|0x08|0x01"
                );
            }
            _ => panic!("qos body must be ExtZint"),
        }

        // Default (Data priority, Drop, !express): priority=5
        // (0b101), nodrop=0, express=0 → 0x05. Sanity check that the
        // default-aligned values produce a clean low-bits byte.
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos_typed(Priority::Data, CongestionControl::Drop, false)
        .build()
        .unwrap();
        let req_exts = request.extensions.as_option().expect("qos ext present");
        match &req_exts[0].body {
            ExtEntryOwnedVariant::CodecZenohExtZint(zint) => {
                assert_eq!(zint.value, 0x05, "Data(5) + Drop + !express = 0x05");
            }
            _ => panic!("qos body must be ExtZint"),
        }
    }

    // R311ec — the pure Priority::wire_byte / CongestionControl::wire_bit
    // test moved to wz-session-core::qos alongside the migrated types
    // (the session-core base test run covers it). The
    // RequestQueryBuilder qos-composition tests stay here — they
    // exercise the builder, not the enums, and use the re-exported types.

    /// R121j-1h — request_qos_typed composes with request_target +
    /// request_timeout_ms identically to the raw request_qos setter
    /// (Z chain-continuation bits, ext order). Pins that the typed
    /// wrapper is purely a packing convenience over the raw setter.
    #[cfg(feature = "request-query")]
    #[test]
    fn request_qos_typed_composes_with_chain_identically_to_raw_qos() {
        let typed = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos_typed(Priority::RealTime, CongestionControl::Block, true)
        .request_target(QueryTarget::All)
        .request_timeout_ms(1000)
        .build()
        .unwrap();
        let raw = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_qos(0x19) // same packed byte as the typed call
        .request_target(QueryTarget::All)
        .request_timeout_ms(1000)
        .build()
        .unwrap();
        assert_eq!(
            typed.wire(),
            raw.wire(),
            "typed and raw qos setters must produce byte-identical wire emit",
        );
    }

    /// R121j-2a — Per-setter validation flows through to the builder.
    /// Mirrors the one-shot helper rejection tests; the builder is
    /// where the panic actually fires now.
    #[cfg(feature = "request-query")]
    #[test]
    #[should_panic(expected = "QueryBuilder::parameters requires a non-empty params slice")]
    fn request_query_builder_parameters_rejects_empty() {
        let _ = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .parameters(b"")
        .build()
        .unwrap();
    }

    #[cfg(feature = "request-query")]
    #[test]
    #[should_panic(expected = "RequestQueryBuilder::request_timeout_ms")]
    fn request_query_builder_timeout_rejects_zero() {
        let _ = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .request_timeout_ms(0)
        .build()
        .unwrap();
    }
}

// R3048 -- the value of a Query sent through shared memory. A module of its own
// because the main `mod tests` gate knows no shared memory, and the bytes it asserts
// are not this tree's idea of the layout: they are what upstream's own writer put
// on the wire for `z_get_shm` (see `query::shm_value_tests`, which reads them).
#[cfg(all(
    test,
    feature = "request-query",
    feature = "codec-frame",
    feature = "transport-shm",
    feature = "query-attachment"
))]
mod shm_value_build_tests {
    use super::*;
    use crate::extshm::ShmDescriptor;
    use crate::sample::EncodingHint;
    use wz_codecs_test_support::TestWire;

    /// The value extension of the query `z_get_shm` sent through a router, from the
    /// marker to the last descriptor byte: the marker (`0x84`: unit, identifier 4,
    /// more to follow), the value (`0x43`: ZBuf, identifier 3, last) declaring 1026
    /// bytes, a default encoding, one slice of kind `SHM_PTR` and its seven-byte
    /// descriptor for a buffer of 1024 bytes in metadata segment 20338, slot 0,
    /// generation 0.
    const UPSTREAMS_VALUE: [u8; 15] = [
        0x84, 0x43, 0x82, 0x08, 0x00, 0x01, 0x01, 0x07, 0x80, 0x08, 0xf2, 0x9e, 0x01, 0x00, 0x00,
    ];

    const DESCRIPTOR: ShmDescriptor = ShmDescriptor {
        data_len: 1024,
        metadata_id: 20338,
        metadata_index: 0,
        generation: 0,
    };

    fn default_encoding() -> EncodingHint {
        EncodingHint {
            packed_id: 0,
            schema: None,
        }
    }

    fn query_of(request: &mut RequestOwned) -> &mut crate::wire::parts::QueryOwned {
        match &mut request.body {
            RequestOwnedVariant::CodecZenohQuery(q) => q,
            _ => panic!("a Query builder builds a Query body"),
        }
    }

    /// THE POINT: the extension bytes are the ones upstream's writer produces,
    /// declared length included. It is the whole of what a receiver that follows
    /// upstream reads, and it is compared against bytes kept from upstream and not
    /// against a re-derivation of the layout.
    #[test]
    fn the_value_is_the_bytes_upstream_writes() {
        let mut request = build_request_query(
            1,
            crate::wire_key::WireKey::literal("demo/example/**").expect("a literal key"),
        )
        .unwrap();
        attach_query_value_shm(query_of(&mut request), &default_encoding(), &DESCRIPTOR).unwrap();
        let wire = request.wire();
        assert!(
            wire.ends_with(&UPSTREAMS_VALUE),
            "the Query ends with upstream's value extension: {wire:02x?}"
        );
    }

    /// The marker and the value come before an attachment already in the chain,
    /// and the continuation flags are over the whole chain: the marker and the value
    /// say more follows, the attachment is last. The generated codec reads it back
    /// and the walk finds the attachment where it was.
    #[test]
    fn an_attachment_stays_after_the_value_and_the_chain_is_flagged_end_to_end() {
        let mut request = RequestQueryBuilder::new(
            1,
            crate::wire_key::WireKey::literal("demo/example/**").expect("a literal key"),
        )
        .query_attachment(b"hi")
        .build()
        .unwrap();
        attach_query_value_shm(query_of(&mut request), &default_encoding(), &DESCRIPTOR).unwrap();
        let wire = request.wire();
        let mut tail = UPSTREAMS_VALUE.to_vec();
        tail[1] |= 0x80; // the value is no longer the last of the chain
        tail.extend_from_slice(&[0x45, 0x02, b'h', b'i']);
        assert!(wire.ends_with(&tail), "{wire:02x?}");

        let mut messages = crate::network_message::parse_frame_payload(&wire).unwrap();
        let crate::network_message::NetworkMessage::Request(parsed) = messages.pop().unwrap()
        else {
            panic!("a Request");
        };
        let RequestOwnedVariant::CodecZenohQuery(query) = &parsed.body else {
            panic!("a Query body");
        };
        let exts = query
            .extensions
            .as_option()
            .map(core::ops::Deref::deref)
            .expect("the chain survives");
        assert_eq!(crate::ext_view::query_value_payload_len(exts), 1024);
        assert_eq!(
            crate::attachment::decode_attachment_ext(
                exts,
                crate::attachment::ATTACHMENT_EXT_ID_QUERY
            ),
            Some(&b"hi"[..]),
            "the attachment after the value is read as its own entry"
        );
    }

    /// An encoding other than the default is declared in the length and written in
    /// front of the slices: the length is the encoding's bytes plus one plus the
    /// buffer's, so a receiver that checks it against the encoding is satisfied.
    #[test]
    fn a_schema_bearing_encoding_is_in_the_declared_length() {
        let encoding = EncodingHint {
            packed_id: 0x0B, // id 5, schema flag set
            schema: Some("json".into()),
        };
        let encoded = encoding
            .to_codec()
            .expect("the schema is within its bound")
            .encode_to_vec();
        let encoding_len = encoded.len();
        let mut request = build_request_query(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .unwrap();
        attach_query_value_shm(query_of(&mut request), &encoding, &DESCRIPTOR).unwrap();
        let wire = request.wire();
        let declared = (encoding_len + 1 + 1024) as u64;
        let mut expected = alloc::vec![0x84u8, 0x43];
        crate::vle::encode_vle_u64_into(&mut expected, declared);
        expected.extend_from_slice(&encoded);
        expected.extend_from_slice(&UPSTREAMS_VALUE[5..]);
        assert!(wire.ends_with(&expected), "{wire:02x?}");
    }

    // ---- the value of a Query a FORWARDER sends on ---------------------------------------------

    /// The descriptor of the reference a forwarder takes for ONE receiver: the same buffer, named
    /// by the reservation and not by the sender's descriptor.
    const FOR_A_RECEIVER: ShmDescriptor = ShmDescriptor {
        data_len: 1024,
        metadata_id: 7,
        metadata_index: 3,
        generation: 2,
    };

    fn relayed_descriptor(
        query: &mut crate::wire::parts::QueryOwned,
        descriptor: ShmDescriptor,
    ) -> usize {
        let mut offered = 0;
        relay_query_value_shm(query, |_| {
            offered += 1;
            Some(crate::put_payload::Relayed::Descriptor(
                crate::extshm::encode_shm_descriptor(&descriptor),
            ))
        })
        .expect("relayed");
        offered
    }

    /// A value sent on as a descriptor is the value the forwarder's own reference names, and
    /// nothing else of the Query moves: it is the Query that value would have been built with, byte
    /// for byte, declared length included.
    #[test]
    fn a_value_relayed_as_a_descriptor_is_the_query_built_with_that_descriptor() {
        let mut request = build_request_query(
            1,
            crate::wire_key::WireKey::literal("demo/example/**").expect("a literal key"),
        )
        .unwrap();
        attach_query_value_shm(query_of(&mut request), &default_encoding(), &DESCRIPTOR).unwrap();
        let offered = relayed_descriptor(query_of(&mut request), FOR_A_RECEIVER);
        assert_eq!(offered, 1, "the one shared-memory slice is offered once");

        let mut expected = build_request_query(
            1,
            crate::wire_key::WireKey::literal("demo/example/**").expect("a literal key"),
        )
        .unwrap();
        attach_query_value_shm(
            query_of(&mut expected),
            &default_encoding(),
            &FOR_A_RECEIVER,
        )
        .unwrap();
        assert_eq!(request.wire(), expected.wire());
    }

    /// A value sent on as bytes is the PLAIN value, the one a peer that reads no shared memory
    /// reads: the marker is gone, the entry is the encoding and the bytes, and the Query is the one
    /// a plain value would have been built with, byte for byte.
    #[cfg(feature = "query-value")]
    #[test]
    fn a_value_relayed_as_bytes_is_the_plain_value_a_peer_without_shared_memory_reads() {
        let chunk = alloc::vec![0x5au8; 1024];
        let mut request = build_request_query(
            1,
            crate::wire_key::WireKey::literal("demo/example/**").expect("a literal key"),
        )
        .unwrap();
        attach_query_value_shm(query_of(&mut request), &default_encoding(), &DESCRIPTOR).unwrap();
        relay_query_value_shm(query_of(&mut request), |_| {
            Some(crate::put_payload::Relayed::Bytes(chunk.clone()))
        })
        .expect("relayed");

        let expected = RequestQueryBuilder::new(
            1,
            crate::wire_key::WireKey::literal("demo/example/**").expect("a literal key"),
        )
        .query_value(&chunk, default_encoding())
        .build()
        .unwrap();
        assert_eq!(request.wire(), expected.wire());
        assert_eq!(
            query_value_shm_descriptors(query_of(&mut request)).len(),
            0,
            "no descriptor is left"
        );
    }

    /// The same, with an attachment in the chain and an encoding that carries a schema: the
    /// attachment stays and is flagged last, the value goes in front of it as a plain value does,
    /// and the schema is written once, in front of the bytes.
    #[cfg(feature = "query-value")]
    #[test]
    fn the_rest_of_the_chain_and_the_encoding_survive_a_value_relayed_as_bytes() {
        let encoding = EncodingHint {
            packed_id: 0x0B, // id 5, schema flag set
            schema: Some("json".into()),
        };
        let chunk = alloc::vec![0x21u8; 1024];
        let mut request = RequestQueryBuilder::new(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .query_attachment(b"hi")
        .build()
        .unwrap();
        attach_query_value_shm(query_of(&mut request), &encoding, &DESCRIPTOR).unwrap();
        relay_query_value_shm(query_of(&mut request), |_| {
            Some(crate::put_payload::Relayed::Bytes(chunk.clone()))
        })
        .expect("relayed");

        let expected = RequestQueryBuilder::new(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .query_attachment(b"hi")
        .query_value(&chunk, encoding)
        .build()
        .unwrap();
        assert_eq!(request.wire(), expected.wire());
    }

    /// A slice the forwarder holds nothing for fails the Query and leaves it as it was: nothing is
    /// sent in its place.
    #[test]
    fn a_value_with_a_slice_nobody_holds_is_refused_and_unchanged() {
        let mut request = build_request_query(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .unwrap();
        attach_query_value_shm(query_of(&mut request), &default_encoding(), &DESCRIPTOR).unwrap();
        let before = request.wire();
        let refused = relay_query_value_shm(query_of(&mut request), |_| None);
        assert_eq!(refused, Err(crate::put_payload::RelayFault::Unrelayable));
        assert_eq!(request.wire(), before);
    }

    /// A Query with no value, and a Query whose value is bytes, are not touched and ask nobody:
    /// nearly every Query is one of the two.
    #[cfg(feature = "query-value")]
    #[test]
    fn a_query_with_no_shared_memory_in_it_is_left_alone_and_asks_nobody() {
        let ask_nobody = |_: &[u8]| -> Option<crate::put_payload::Relayed> {
            panic!("no slice of shared memory was named")
        };
        let mut bare = build_request_query(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .unwrap();
        let before = bare.wire();
        relay_query_value_shm(query_of(&mut bare), ask_nobody).expect("relayed");
        assert_eq!(bare.wire(), before);

        let mut plain = RequestQueryBuilder::new(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .query_value(b"plain", default_encoding())
        .build()
        .unwrap();
        let before = plain.wire();
        relay_query_value_shm(query_of(&mut plain), ask_nobody).expect("relayed");
        assert_eq!(plain.wire(), before);
    }

    /// The descriptors a forwarder holds a chunk for are the slices of the value, in order.
    #[test]
    fn the_descriptors_of_a_value_are_those_of_its_slices() {
        let mut request = build_request_query(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .unwrap();
        assert!(query_value_shm_descriptors(query_of(&mut request)).is_empty());
        attach_query_value_shm(query_of(&mut request), &default_encoding(), &DESCRIPTOR).unwrap();
        let descriptors = query_value_shm_descriptors(query_of(&mut request));
        assert_eq!(descriptors.len(), 1);
        assert_eq!(
            crate::extshm::decode_shm_descriptor(descriptors[0]),
            Some(DESCRIPTOR)
        );
    }

    /// A Query that already carries a value is refused and left as it was: two
    /// values are two extensions at one identifier.
    #[cfg(feature = "query-value")]
    #[test]
    fn a_query_that_already_has_a_value_is_refused_and_unchanged() {
        let mut request = RequestQueryBuilder::new(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .query_value(b"plain", default_encoding())
        .build()
        .unwrap();
        let before = request.wire();
        let refused =
            attach_query_value_shm(query_of(&mut request), &default_encoding(), &DESCRIPTOR);
        assert!(refused.is_err(), "two values in one chain are refused");
        assert_eq!(request.wire(), before, "and the Query is as it was");
    }

    /// The value is told by its identity, `0x43`, and not by the id field
    /// (`commons/zenoh-codec/src/zenoh/query.rs` @
    /// `ext::QueryBodyType::SID | ext::QueryBodyType::VID => {`): a ZBuf of id 3
    /// with the mandatory bit set is another extension, so it is no value for
    /// the shared-memory one to contradict, and it is not the value that
    /// `query_value_shm_descriptors` looks for either.
    #[test]
    fn an_extension_of_the_values_id_is_not_a_value() {
        use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
        use wz_codecs::ext_zbuf::ExtZbufOwned;
        let mut request = build_request_query(
            1,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
        )
        .unwrap();
        let query = query_of(&mut request);
        // A ZBuf of id 3 with the mandatory bit set: an identity no arm names, read as plain.
        let lookalike =
            crate::ext_view::query_ext_from_generic(ExtEntryOwned::<crate::wire::WireStorage> {
                header: 0x53,
                body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                    value_len: 1,
                    value: crate::wire::wire_bytes(&[0xAB]).unwrap(),
                }),
            })
            .expect("a ZBuf of an identity no arm names is an entry of the Query's chain");
        query.extensions = Some(
            query_chain(alloc::vec![lookalike]).unwrap_or_else(|_| panic!("the chain builds")),
        )
        .into();
        attach_query_value_shm(query, &default_encoding(), &DESCRIPTOR)
            .expect("an extension that only shares the id is not a value to refuse");
        assert_eq!(query_value_shm_descriptors(query).len(), 1);
    }
}
