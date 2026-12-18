// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A literal-keyexpr `Put` as the codec's BORROWED `Push`, composed over the
//! caller's own `&str` and `&[u8]` with nothing built on a heap.
//!
//! `crate::push_build::build_push_literal` makes the codec's OWNED mirror of the
//! message (a copy of the keyexpr and a copy of the payload), which exists to be
//! encoded and dropped: the borrowed view is what owns `encode`
//! (`try_as_borrowed`), and a send that has the text and the bytes in hand needs
//! nothing in between. The unicast lend-only send has composed it this way since
//! fixed-memory step S4 (`send_push_literal_qos`); the multicast TX of a build with
//! no allocator (`multicast_tx::MulticastTxPut`) is the second caller, and
//! the composition is here so that the two cannot disagree about a byte.
//!
//! The bytes are `build_push_literal`'s: the header is the Push MID with the `M`
//! flag of the `WireexprLocal` arm and the `N` flag, as its bytes carry them, the
//! keyexpr is `id == 0` with the suffix inline, there is no extension, and the body
//! is the bare Put header, no optional field, then the payload.

#[cfg(any(
    all(feature = "pubsub-qos", feature = "storage-profile"),
    all(feature = "storage-profile", feature = "alloc")
))]
use sce_forge_runtime::codec::Bounded;
use sce_forge_runtime::codec::CodecError;
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
use sce_forge_runtime::codec::{Bytes, FrameSlice, SceSink};
#[cfg(all(feature = "pubsub-qos", feature = "storage-profile"))]
use wz_codecs::ext_zint::ExtZint;
#[cfg(all(feature = "pubsub-qos", feature = "storage-profile"))]
use wz_codecs::lent::{ExtEntry, ExtEntryVariant};
use wz_codecs::lent::{MsgPut, Push, PushVariant, Wireexpr, WireexprLocal, WireexprVariant};
use wz_codecs::msg_put::MsgPutExtensionsHas0x12;
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
use wz_codecs::{
    encoding::EncodingParts,
    ext_entry::{ExtEntryParts, ExtEntryPartsBody},
    ext_zbuf::ExtZbufParts,
    ext_zint::ExtZintParts,
    msg_del::MsgDelParts,
    msg_put::MsgPutParts,
    push::{PushEnvelopeParts, PushWire},
    timestamp::TimestampParts,
    wireexpr::{WireexprParts, WireexprPartsBody},
    wireexpr_local::WireexprLocalParts,
};

#[cfg(all(feature = "storage-profile", feature = "alloc"))]
use crate::declare_ext_qos::QOS_EXT_HEADER;
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
use crate::lent_layout::Layout;

/// The `N` flag of the Push header: a keyexpr suffix rides inline.
const FLAG_PUSH_N: u8 = 0x20;

/// The `M` flag of the Push header: the key is in the sender's mapping (`WireexprLocal`), as every
/// Put composed here names it. Its writer writes the flag from the arm, so the header that carries
/// it is the header the bytes carry.
const FLAG_PUSH_M: u8 = 0x40;

/// The `Z` flag of the Push header: an outer extension chain follows the key expression.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const FLAG_PUSH_Z: u8 = 0x80;

use crate::codec_owned::sent_suffix as suffix_field;

/// The inline-layout Put that carries `value`, with no timestamp, no encoding and no
/// extension: `LengthOutOfRange` for a payload past the protocol's `u32` length.
fn plain_put(value: &[u8]) -> Result<MsgPut<'_>, CodecError> {
    Ok(MsgPut {
        header: PUT_HEADER,
        payload_len: Some(value.len() as u64).into(),
        extensions_has_0x12: MsgPutExtensionsHas0x12::NotHas0x12 {
            extensions: None,
            payload: crate::codec_owned::sent(value)?,
        },
        ..MsgPut::default()
    })
}

/// A Put's header with no timestamp, no encoding and no extension: the payload
/// follows its length.
const PUT_HEADER: u8 = 0x01;

/// The `Push` that carries `value` to the literal keyexpr `keyexpr_suffix`,
/// borrowing both for `'a`. `LengthOutOfRange` for a key past the protocol's `u16`
/// length or a payload past its `u32` length, which is not sent.
pub fn literal_put<'a>(keyexpr_suffix: &'a str, value: &'a [u8]) -> Result<Push<'a>, CodecError> {
    Ok(Push {
        header: wz_codecs::wire_const::N_MID_PUSH | FLAG_PUSH_M | FLAG_PUSH_N,
        keyexpr: Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Some(keyexpr_suffix.len() as u64).into(),
                suffix: Some(suffix_field(keyexpr_suffix)?).into(),
            }),
        },
        extensions: Default::default(),
        body: PushVariant::CodecZenohMsgPut(plain_put(value)?),
    })
}

/// The `Push` that deletes the literal keyexpr `keyexpr_suffix`, borrowing it for `'a`: the
/// `Push` and `MsgDel` headers `crate::push_build::build_push_del_literal` writes, with no
/// owned mirror, for a session with no allocator. Refused as [`literal_put`] refuses a key.
#[cfg(not(feature = "alloc"))]
pub fn literal_del(keyexpr_suffix: &str) -> Result<Push<'_>, CodecError> {
    Ok(Push {
        header: wz_codecs::wire_const::N_MID_PUSH | FLAG_PUSH_M | FLAG_PUSH_N,
        keyexpr: Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Some(keyexpr_suffix.len() as u64).into(),
                suffix: Some(suffix_field(keyexpr_suffix)?).into(),
            }),
        },
        extensions: Default::default(),
        body: PushVariant::CodecZenohMsgDel(wz_codecs::lent::MsgDel {
            // The Del's MID, with no timestamp and no extension.
            header: 0x02,
            ..wz_codecs::lent::MsgDel::default()
        }),
    })
}

/// The bytes [`literal_del`] encodes to, for the reason [`literal_put_len`] gives, and zero
/// for a Del it refuses, as [`literal_put_len`] counts a refused Put.
#[cfg(not(feature = "alloc"))]
#[inline(never)]
pub fn literal_del_len(keyexpr_suffix: &str) -> usize {
    literal_del(keyexpr_suffix).map_or(0, |push| wz_codecs::push::PushWire::measure(&push).len())
}

/// The bytes [`literal_put`] encodes to for the same arguments: what a sender asks a link to
/// lend for it, since a `Push` has no size constant (its payload's bound is upstream's u32
/// length). Its own frame, not inlined, so the `Push` it counts is on the stack only while it
/// counts and the sender's frame does not carry it beside the one its encoder builds.
///
/// A Put [`literal_put`] refuses counts as zero: the encoder that follows refuses it with the
/// same error, and the dispatch reports that refusal.
#[cfg(feature = "tx-lend-only")]
#[inline(never)]
pub fn literal_put_len(keyexpr_suffix: &str, value: &[u8]) -> usize {
    literal_put(keyexpr_suffix, value)
        .map_or(0, |push| wz_codecs::push::PushWire::measure(&push).len())
}

/// [`literal_put`] carrying `qos` on the Push's outer extension chain, exactly where
/// `crate::push_build::build_push_literal_with_meta` puts it: one ext, id `0x01`, a
/// `ZINT` body, and the Push header's `Z` bit. The DEFAULT byte rides no extension, so a
/// plain publish stays wire-identical to the metadata-stripped baseline (pico's
/// `has_qos_ext = msg->_qos._val != _Z_N_QOS_DEFAULT._val`), and a build without
/// `pubsub-qos` carries none, as the owned builder does.
///
/// The chain is a fixed-capacity vector on the stack, so a Put with QoS is composed over the
/// caller's own text and bytes with nothing built on a heap; the owned builder costs three
/// allocations and a copy of each input per message, to be encoded once and dropped.
///
/// `QosLevel` lives in `sample`, which only a build with a storage profile has, so this and the
/// three composers below are absent without one.
#[cfg(feature = "storage-profile")]
pub fn literal_put_with_qos<'a>(
    keyexpr_suffix: &'a str,
    value: &'a [u8],
    qos: crate::sample::QosLevel,
) -> Result<Push<'a>, CodecError> {
    put_with_qos(0, Some(keyexpr_suffix), value, qos)
}

/// The same Put on a keyexpr the sender declared: `mapping_id`, then `suffix` when the key
/// is the declaration with something appended
/// (`crate::push_build::build_push_aliased_with_meta`'s bytes). With no suffix the Push
/// header's `N` flag is clear and the wire carries the id alone, which is what makes an
/// aliased publish cheaper to send and to read than the literal key it stands for.
///
/// `mapping_id` is not zero: that id is the literal key's.
#[cfg(feature = "storage-profile")]
pub fn aliased_put_with_qos<'a>(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&'a str>,
    value: &'a [u8],
    qos: crate::sample::QosLevel,
) -> Result<Push<'a>, CodecError> {
    debug_assert!(mapping_id != 0, "id 0 is the literal key, not an alias");
    put_with_qos(mapping_id, suffix, value, qos)
}

/// The one composition behind [`literal_put_with_qos`] and [`aliased_put_with_qos`]: a Put on
/// `(mapping_id, suffix)`, the `N` flag set exactly when a suffix rides. Refused as
/// [`literal_put`] is.
#[cfg(feature = "storage-profile")]
pub fn put_with_qos<'a>(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&'a str>,
    value: &'a [u8],
    qos: crate::sample::QosLevel,
) -> Result<Push<'a>, CodecError> {
    // Mutated only when the QoS extension can ride (`pubsub-qos`).
    #[allow(unused_mut)]
    let mut push = Push {
        header: wz_codecs::wire_const::N_MID_PUSH
            | FLAG_PUSH_M
            | if suffix.is_some() { FLAG_PUSH_N } else { 0 },
        keyexpr: Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: mapping_id,
                suffix_len: suffix.map(|text| text.len() as u64).into(),
                suffix: suffix.map(suffix_field).transpose()?.into(),
            }),
        },
        extensions: Default::default(),
        body: PushVariant::CodecZenohMsgPut(plain_put(value)?),
    };
    #[cfg(feature = "pubsub-qos")]
    if qos != crate::sample::QosLevel::DEFAULT {
        // One extension: no `Z` bit on it, which only says another follows.
        push.extensions = Some(Bounded::one(ExtEntry {
            // ENC_ZINT(0x20) | id_qos(0x01); no `M`, qos is informational.
            header: 0x20 | 0x01,
            body: ExtEntryVariant::CodecZenohExtZint(ExtZint {
                value: u64::from(qos.raw),
            }),
        }))
        .into();
        // The Push header says an outer chain follows.
        push.header |= 0x80;
    }
    #[cfg(not(feature = "pubsub-qos"))]
    let _ = qos;
    Ok(push)
}

/// The bytes of [`put_with_qos`] stored into `sink`, without composing the codec's lent `Push`
/// and walking its variants: the Push header, the key (the id, and a suffix with its length),
/// the QoS extension when it rides, the Put header, the payload's length and the payload, laid
/// out by the codec's generated writer from the Put's parts (`lay_push`). The two are the same
/// bytes for every input (see the equality test), and it refuses what [`put_with_qos`] refuses,
/// with the same `LengthOutOfRange` and nothing kept in the sink. It is [`write_publication`]
/// for a Put with no body field.
///
/// Out of line: a send hands its writer to the link as a `dyn Fn`, whose vtable holds the
/// closure twice (its call and its by-value shim), and each held this writer inlined.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(never)]
pub fn write_plain_put(
    sink: &mut crate::tx_buf::TxSink<'_>,
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    value: &crate::byte_run::RunRef<'_>,
    qos: crate::sample::QosLevel,
) -> Result<(), CodecError> {
    #[cfg(test)]
    WRITER_RUNS.with(|runs| runs.set(runs.get() + 1));
    store_push(sink, mapping_id, suffix, true, value, qos, &BodyParts::NONE)
}

/// The bytes [`write_plain_put`] writes for the same arguments, worked out from the parts with
/// nothing written: what a send asks its link to lend, so the Put is written once, into the slot,
/// and not first into a sink that only counts. Zero for a Put the writer refuses, which the encode
/// that follows refuses with the same error.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
pub fn plain_put_len(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    value: &crate::byte_run::RunRef<'_>,
    qos: crate::sample::QosLevel,
) -> usize {
    plain_push_len(mapping_id, suffix, true, value, qos)
}

/// The bytes [`write_publication`] writes for the same arguments, worked out from the parts with
/// nothing written, for a publication that carries no body field and starts no timestamp stack
/// (the plain Put or Del a stream of samples sends): `Some` of that length, zero for one the
/// writer refuses, as [`plain_put_len`] counts a refused Put. `None` where a field rides, whose
/// length is the writer's to count.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
pub fn publication_len(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    kind: crate::sample::SampleKind,
    value: &crate::byte_run::RunRef<'_>,
    meta: &crate::metadata::PushMetadata,
) -> Option<usize> {
    let put = kind == crate::sample::SampleKind::Put;
    let body = BodyParts::of(put, meta);
    if !body.is_plain() || body.has_stack() {
        return None;
    }
    let qos = meta.qos.unwrap_or(crate::sample::QosLevel::DEFAULT);
    Some(plain_push_len(mapping_id, suffix, put, value, qos))
}

/// The bytes `lay_push` lays out for a Put (`put`) or a Del with no body field, worked out from
/// the parts; zero for one it refuses.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
fn plain_push_len(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    put: bool,
    value: &crate::byte_run::RunRef<'_>,
    qos: crate::sample::QosLevel,
) -> usize {
    if refuses(suffix, put, value) {
        return 0;
    }
    // Saturating, not checked: the parts are a slice's length and a few bytes of fields, which no
    // address space holds past `usize`, and a length that did saturate is one no link lends.
    // The Push header and the key's id, then the suffix with its length when one rides.
    let mut len = vle_len(u64::from(mapping_id)).saturating_add(1);
    if let Some(text) = suffix {
        len = len
            .saturating_add(vle_len(text.len() as u64))
            .saturating_add(text.len());
    }
    // The QoS extension's header and its value.
    if qos_rides(qos) {
        len = len
            .saturating_add(1)
            .saturating_add(vle_len(u64::from(qos.raw)));
    }
    // The body's header, then a Put's payload with its length; a Del carries none.
    len = len.saturating_add(1);
    if put {
        len = len
            .saturating_add(vle_len(value.len() as u64))
            .saturating_add(value.len());
    }
    len
}

/// Whether `lay_push` refuses a Put (`put`) or a Del on `suffix` with no body field: a key
/// past the protocol's `u16` length, or a Put's payload past its `u32` length.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
fn refuses(suffix: Option<&str>, put: bool, value: &crate::byte_run::RunRef<'_>) -> bool {
    suffix.is_some_and(|text| text.len() > usize::from(u16::MAX))
        || (put && u32::try_from(value.len()).is_err())
}

/// Whether the QoS extension rides a plain Put: `pubsub-qos` is built and the byte is not the
/// default one.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
fn qos_rides(qos: crate::sample::QosLevel) -> bool {
    #[cfg(feature = "pubsub-qos")]
    {
        qos != crate::sample::QosLevel::DEFAULT
    }
    #[cfg(not(feature = "pubsub-qos"))]
    {
        let _ = qos;
        false
    }
}

// How many bytes `SceSink::write_vle_u64` writes a value in: the codec crate's one count.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
use wz_codecs::vle::zint_len as vle_len;

/// A Del's header with no timestamp and no extension.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const DEL_HEADER: u8 = 0x02;

/// Whether a send of a publication from its borrowed parts (`write_publication`) may decline it
/// and leave it to the owned message: a session that rewrites the keys it originates
/// (`routing-namespace`), and the network counters, which classify a publication by its owned
/// message (`transport-stats`). A build with neither sends every publication from its parts, so a
/// sender that reads this links no owned form of one.
pub const LENT_PUBLICATION_MAY_DECLINE: bool =
    <DeclinedPublications as crate::session_tables::Presence>::KEPT;

/// [`LENT_PUBLICATION_MAY_DECLINE`] as a kind: what a sender keeps of a publication its link
/// declined is a value of it (`crate::session_tables::Presence::Record`), so a build whose sends
/// decline none has no such value, nothing to drop of one, and no arm that would send it.
#[cfg(any(feature = "routing-namespace", feature = "transport-stats"))]
pub type DeclinedPublications = crate::session_tables::Present;
/// [`LENT_PUBLICATION_MAY_DECLINE`] as a kind, of which a build that declines no publication
/// keeps none.
#[cfg(not(any(feature = "routing-namespace", feature = "transport-stats")))]
pub type DeclinedPublications = crate::session_tables::Absent;

/// The body fields of a publication the build writes, read from its metadata under the build's
/// feature for each, as the owned builders read them (`push_build`'s gated fields and its body
/// extension chain).
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
struct BodyParts<'m> {
    timestamp: Option<&'m crate::sample::TimestampHint>,
    /// A Put's alone: a Del has no encoding.
    encoding: Option<crate::sample::EncodingRef<'m>>,
    /// Absent where the info names no source, which the owned builder leaves out too.
    source_info: Option<&'m crate::sample::SourceInfo>,
    /// The extension's id, which a Put and a Del number apart, and the bytes.
    attachment: Option<(u8, &'m [u8])>,
    /// The timestamp stack the publication starts, on the outer chain after the QoS.
    #[cfg(feature = "pubsub-ts-stack")]
    stack: Option<&'m crate::ts_stack::TsStack>,
}

#[cfg(all(feature = "storage-profile", feature = "alloc"))]
impl<'m> BodyParts<'m> {
    /// No body field: a plain Put, or a Del with nothing beside its key.
    const NONE: Self = Self {
        timestamp: None,
        encoding: None,
        source_info: None,
        attachment: None,
        #[cfg(feature = "pubsub-ts-stack")]
        stack: None,
    };

    /// Whether no body field rides: a publication whose length is worked out from its parts.
    fn is_plain(&self) -> bool {
        self.timestamp.is_none()
            && self.encoding.is_none()
            && self.source_info.is_none()
            && self.attachment.is_none()
    }

    #[cfg_attr(
        not(all(
            feature = "pubsub-timestamp",
            feature = "pubsub-encoding",
            feature = "pubsub-source-info",
            feature = "pubsub-attachment"
        )),
        allow(unused_variables)
    )]
    fn of(put: bool, meta: &'m crate::metadata::PushMetadata) -> Self {
        Self {
            #[cfg(feature = "pubsub-timestamp")]
            timestamp: meta.timestamp,
            #[cfg(not(feature = "pubsub-timestamp"))]
            timestamp: None,
            #[cfg(feature = "pubsub-encoding")]
            encoding: meta.encoding.filter(|_| put),
            #[cfg(not(feature = "pubsub-encoding"))]
            encoding: None,
            #[cfg(feature = "pubsub-source-info")]
            source_info: meta
                .source_info
                .as_ref()
                .filter(|info| !info.zid_prefix().is_empty()),
            #[cfg(not(feature = "pubsub-source-info"))]
            source_info: None,
            #[cfg(feature = "pubsub-attachment")]
            attachment: meta.attachment.map(|bytes| {
                let id = if put {
                    crate::attachment::ATTACHMENT_EXT_ID_PUSH
                } else {
                    crate::attachment::ATTACHMENT_EXT_ID_DEL
                };
                (id, bytes)
            }),
            #[cfg(not(feature = "pubsub-attachment"))]
            attachment: None,
            #[cfg(feature = "pubsub-ts-stack")]
            stack: meta.ts_stack.as_ref(),
        }
    }

    /// Whether a timestamp stack rides the outer chain.
    fn has_stack(&self) -> bool {
        #[cfg(feature = "pubsub-ts-stack")]
        {
            self.stack.is_some()
        }
        #[cfg(not(feature = "pubsub-ts-stack"))]
        {
            false
        }
    }
}

/// A Put or a Del with the metadata its publisher gave it, stored into `sink` from the caller's
/// own text, bytes and metadata: the bytes of the owned builders
/// ([`crate::push_build::build_push_literal_with_meta`] and its aliased and Del twins) once
/// encoded, with no codec message built on a heap (see the equality test). The key is
/// `(mapping_id, suffix)` as [`write_plain_put`] takes it. Each field rides under the build's
/// feature for it, as the owned builders gate them: the timestamp, a Put's encoding, the source
/// info and the attachment in the body, a QoS byte other than the default on the outer chain.
/// What the owned builders refuse is refused with `LengthOutOfRange`, nothing kept in the sink:
/// a key past the protocol's `u16` length, a Put's payload past its `u32` length, and a field
/// past its bound. The timestamp stack a publication starts rides after the QoS.
///
/// Out of line for the reason [`write_plain_put`] is.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(never)]
pub fn write_publication(
    sink: &mut crate::tx_buf::TxSink<'_>,
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    kind: crate::sample::SampleKind,
    value: &crate::byte_run::RunRef<'_>,
    meta: &crate::metadata::PushMetadata,
) -> Result<(), CodecError> {
    let put = kind == crate::sample::SampleKind::Put;
    store_push(
        sink,
        mapping_id,
        suffix,
        put,
        value,
        meta.qos.unwrap_or(crate::sample::QosLevel::DEFAULT),
        &BodyParts::of(put, meta),
    )
}

/// A Push of a Put (`put`) or a Del laid out from its parts (`lay_push`) and stored into
/// `sink` where its buffer offers room (`lent_layout::store_tx`); a buffer that hands
/// out no window (a count of a transmit buffer, the fragment window) is written in turn.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
fn store_push(
    sink: &mut crate::tx_buf::TxSink<'_>,
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    put: bool,
    value: &crate::byte_run::RunRef<'_>,
    qos: crate::sample::QosLevel,
    body: &BodyParts<'_>,
) -> Result<(), CodecError> {
    crate::lent_layout::store_tx(sink, true, &|out: &mut Layout<'_>| {
        lay_push(out, mapping_id, suffix, put, value, qos, body)
    })
}

/// The entries a Push's outer chain holds at most: the QoS, then the timestamp stack.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const OUTER_ENTRIES: usize = 2;

/// The entries a Put's or a Del's chain holds at most: the source info, then the attachment.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const BODY_ENTRIES: usize = 2;

/// The one layout of a Push of a Put (`put`) or a Del from its parts: the envelope as the codec's
/// `PushEnvelopeParts` and the body as a `MsgPutParts` or a `MsgDelParts`, written by the entry
/// of `PushWire` for that arm into `out`, which derives each header's flags and each entry's
/// chain bit from what the parts hold. `LengthOutOfRange`,
/// with nothing laid out, for a field past its protocol bound: the key's `u16` length, a
/// payload's and an attachment's `u32`, a timestamp's identity past 16 bytes, a schema past 255.
///
/// Out of line, so the count, the store into a slot and the store in turn are one compiled body,
/// and each arm's generated writer is compiled once, over the layout, for every sender of a Push;
/// the writer of the arm a tag no arm names is read as is called by no sender and compiled nowhere.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(never)]
fn lay_push(
    out: &mut Layout<'_>,
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    put: bool,
    value: &crate::byte_run::RunRef<'_>,
    qos: crate::sample::QosLevel,
    body: &BodyParts<'_>,
) -> Result<(), CodecError> {
    // The key: the id in the sender's space (the `M` flag), and the suffix when one rides (the
    // `N` flag), held here for the parts to lend it.
    let suffix = suffix.map(suffix_field).transpose()?;
    let local = WireexprLocalParts {
        id: mapping_id,
        suffix: suffix.as_ref().map(Bounded::lent).into(),
    };
    let keyexpr = WireexprParts {
        body: WireexprPartsBody::WireexprLocal(local),
    };
    // The outer chain: the QoS unless it is the default byte, then the timestamp stack.
    let qos_body = ExtZintParts {
        value: u64::from(qos.raw),
    };
    let qos_entry = qos_rides(qos).then_some(ExtEntryParts {
        header: QOS_EXT_HEADER,
        body: ExtEntryPartsBody::CodecZenohExtZint(qos_body),
    });
    // The stack's body is described as its bytes: a field of the codec is a slice, and the
    // stack is a list of interceptions held apart.
    #[cfg(feature = "pubsub-ts-stack")]
    let stack_bytes = body.stack.map(crate::ts_stack::TsStack::encode);
    #[cfg(feature = "pubsub-ts-stack")]
    let stack_body: Option<Bytes<'_, 4294967295>> = stack_bytes
        .as_deref()
        .map(crate::codec_owned::sent)
        .transpose()?;
    #[cfg(feature = "pubsub-ts-stack")]
    let stack_entry = stack_body.as_ref().map(|stack| ExtEntryParts {
        header: crate::ts_stack::TS_STACK_EXT_HEADER,
        body: ExtEntryPartsBody::CodecZenohExtZbuf(ExtZbufParts {
            value: Bounded::lent(stack),
        }),
    });
    #[cfg(not(feature = "pubsub-ts-stack"))]
    let stack_entry = None;
    let mut outer =
        crate::lent_layout::EntrySlots::new([crate::lent_layout::UNUSED_ENTRY; OUTER_ENTRIES]);
    outer.push(qos_entry);
    outer.push(stack_entry);
    let stamp_zid: Option<Bytes<'_, 16>> = body
        .timestamp
        .map(|stamp| crate::codec_owned::sent(stamp.zid_prefix()))
        .transpose()?;
    let timestamp = || {
        body.timestamp
            .zip(stamp_zid.as_ref())
            .map(|(stamp, zid)| TimestampParts {
                time: stamp.time,
                zid: Bounded::lent(zid),
            })
    };
    // The body's chain: the source info, then the attachment.
    #[cfg(feature = "pubsub-source-info")]
    let identity = body
        .source_info
        .map(|info| {
            crate::lent_layout::IdentityBody::new(info.zid_prefix(), info.eid, Some(info.sn))
        })
        .transpose()?;
    #[cfg(feature = "pubsub-source-info")]
    let source_info: Option<Bytes<'_, 4294967295>> = identity
        .as_ref()
        .map(|identity| crate::codec_owned::sent(identity.value()))
        .transpose()?;
    #[cfg(feature = "pubsub-source-info")]
    let source_info_entry = source_info.as_ref().map(|source_info| ExtEntryParts {
        header: crate::ext_header::body_eid::SOURCE_INFO,
        body: ExtEntryPartsBody::CodecZenohExtZbuf(ExtZbufParts {
            value: Bounded::lent(source_info),
        }),
    });
    #[cfg(not(feature = "pubsub-source-info"))]
    let source_info_entry = None;
    let attachment = body
        .attachment
        .map(|(id, bytes)| {
            let bytes: Bytes<'_, 4294967295> = crate::codec_owned::sent(bytes)?;
            Ok::<_, CodecError>((id, bytes))
        })
        .transpose()?;
    let attachment_entry = attachment.as_ref().map(|(id, attachment)| ExtEntryParts {
        header: crate::ext_header::EXT_ENC_ZBUF | *id,
        body: ExtEntryPartsBody::CodecZenohExtZbuf(ExtZbufParts {
            value: Bounded::lent(attachment),
        }),
    });
    let mut chain =
        crate::lent_layout::EntrySlots::new([crate::lent_layout::UNUSED_ENTRY; BODY_ENTRIES]);
    chain.push(source_info_entry);
    chain.push(attachment_entry);
    let envelope = PushEnvelopeParts {
        // The flags its writer writes: `M` for the sender's space, `N` when a suffix rides, `Z`
        // when the outer chain holds an entry.
        header: wz_codecs::wire_const::N_MID_PUSH
            | FLAG_PUSH_M
            | if suffix.is_some() { FLAG_PUSH_N } else { 0 }
            | if outer.is_empty() { 0 } else { FLAG_PUSH_Z },
        keyexpr,
        // A chain of no entry is none: the bounds of a chain hold one entry or more.
        extensions: Bounded::new(FrameSlice::new(outer.as_slice())).into(),
    };
    if put {
        let schema: Option<Bytes<'_, 255>> = body
            .encoding
            .and_then(|encoding| encoding.schema)
            .map(crate::codec_owned::sent)
            .transpose()?;
        let encoding = body.encoding.map(|encoding| EncodingParts {
            packed_id: encoding.packed_id,
            schema: schema.as_ref().map(Bounded::lent).into(),
        });
        let mut held_payload = None;
        let payload = crate::byte_run::frame_run::<4294967295>(value, &mut held_payload)?;
        let message = MsgPutParts {
            header: PUT_HEADER,
            timestamp: timestamp().into(),
            encoding: encoding.into(),
            extensions_has_0x12: MsgPutExtensionsHas0x12::NotHas0x12 {
                // `None` for a chain of no entry.
                extensions: sce_forge_runtime::codec::Chain::new(chain.as_slice()),
                payload,
            },
        };
        let Ok(()) = PushWire::encode_codec_zenoh_msg_put(&envelope, &message, out);
    } else {
        // A Del carries no encoding.
        let message = MsgDelParts {
            header: DEL_HEADER,
            timestamp: timestamp().into(),
            extensions: Bounded::new(FrameSlice::new(chain.as_slice())).into(),
        };
        let Ok(()) = PushWire::encode_codec_zenoh_msg_del(&envelope, &message, out);
    }
    Ok(())
}

#[cfg(all(test, feature = "storage-profile", feature = "alloc"))]
std::thread_local! {
    /// How many times [`write_plain_put`] ran on this thread: what a test of how often a Put is
    /// written counts, here and in `session_actions`'s lent frame tests.
    pub(crate) static WRITER_RUNS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The bytes of a plain Put on a key a declaration names whole, up to the payload's length: what
/// [`write_plain_put`] writes before that length for `(mapping_id, None, qos)`, laid out by that
/// writer's layout once, when a publisher's plain way is stated, so a put copies the head and writes only
/// the length and the payload. The room is the longest such head: the header, a three-byte id,
/// the QoS extension's header and its two-byte value, and the Put's header.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PutHead {
    bytes: [u8; PUT_HEAD_ROOM],
    len: u8,
    id: crate::wire_id::ExprId,
    qos: crate::sample::QosLevel,
}

/// The room of a [`PutHead`].
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const PUT_HEAD_ROOM: usize = 8;

/// The room a [`PutHead`] and the length of a payload take together: the head's eight bytes and
/// the room an integer is encoded in, which a `u32`'s five bytes fill only in part.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const PUT_ROOM: usize = PUT_HEAD_ROOM + wz_codecs::vle::VLE_LEN;

#[cfg(all(feature = "storage-profile", feature = "alloc"))]
impl PutHead {
    /// The head of a plain Put on declaration `mapping_id` with `qos`; `None` for the id `0`,
    /// which is the literal key, whose text a head does not hold.
    pub fn new(mapping_id: crate::wire_id::ExprId, qos: crate::sample::QosLevel) -> Option<Self> {
        if mapping_id == 0 {
            return None;
        }
        // A byte that rides no extension is sent as the default one, which is what the send then
        // reads its congestion control and conduit from.
        let qos = if qos_rides(qos) {
            qos
        } else {
            crate::sample::QosLevel::DEFAULT
        };
        // The Push's one layout of the Put with no payload: its last byte is the payload's
        // length, zero, and what comes before it is the head, so the head is no second
        // statement of the Put. A head past the room leaves the window short and is no head.
        let mut laid = [0u8; PUT_HEAD_ROOM + 1];
        let mut out = Layout::window(&mut laid);
        lay_push(
            &mut out,
            mapping_id,
            None,
            true,
            &crate::byte_run::RunRef::EMPTY,
            qos,
            &BodyParts::NONE,
        )
        .ok()?;
        let left = out.left()?;
        let head_len = laid.len().checked_sub(left)?.checked_sub(1)?;
        let mut bytes = [0u8; PUT_HEAD_ROOM];
        bytes
            .get_mut(..head_len)?
            .copy_from_slice(laid.get(..head_len)?);
        Some(Self {
            bytes,
            len: u8::try_from(head_len).ok()?,
            id: mapping_id,
            qos,
        })
    }

    /// The declaration the head names its key by.
    pub fn id(&self) -> crate::wire_id::ExprId {
        self.id
    }

    /// The QoS byte of the Put, the default one when it carries none.
    pub fn qos(&self) -> crate::sample::QosLevel {
        self.qos
    }

    /// The head as three words, for a holder that keeps it where no lock orders its reads
    /// (`crate::filter_verdicts::PreparedPuts`): its bytes, then its length, its QoS byte and its
    /// declaration in one word.
    #[cfg(feature = "codec-push")]
    pub(crate) fn to_words(self) -> [u32; 3] {
        let [a, b, c, d, e, f, g, h] = self.bytes;
        [
            u32::from_le_bytes([a, b, c, d]),
            u32::from_le_bytes([e, f, g, h]),
            u32::from(self.len)
                | u32::from(self.qos.raw).wrapping_shl(8)
                | u32::from(self.id).wrapping_shl(16),
        ]
    }

    /// The head [`Self::to_words`] wrote; `None` for words no head writes: a length past the
    /// room, or the declaration `0`, the literal key, whose text a head does not hold.
    #[cfg(feature = "codec-push")]
    pub(crate) fn from_words(words: [u32; 3]) -> Option<Self> {
        let [low, high, facts] = words;
        let len = (facts & 0xFF) as u8;
        let id = facts.wrapping_shr(16) as crate::wire_id::ExprId;
        if usize::from(len) > PUT_HEAD_ROOM || id == 0 {
            return None;
        }
        let [a, b, c, d] = low.to_le_bytes();
        let [e, f, g, h] = high.to_le_bytes();
        Some(Self {
            bytes: [a, b, c, d, e, f, g, h],
            len,
            id,
            qos: crate::sample::QosLevel::from_raw((facts.wrapping_shr(8) & 0xFF) as u8),
        })
    }

    /// Whether this is the head of a Put on `key`: the head's declaration with nothing after it.
    pub fn names(&self, key: crate::wire_key::WireKey<'_>) -> bool {
        matches!(key, crate::wire_key::WireKey::Id(id) if id.get() == self.id)
    }

    /// The bytes [`Self::write`] writes for `value`.
    pub fn len_with(&self, value: &crate::byte_run::RunRef<'_>) -> usize {
        usize::from(self.len)
            .saturating_add(vle_len(value.len() as u64))
            .saturating_add(value.len())
    }

    /// The Put carrying `value` into `sink`: the head and the payload's length in one write, then
    /// the payload, the bytes [`write_plain_put`] writes for the head's key and QoS. A payload past
    /// the protocol's `u32` length is refused with `LengthOutOfRange` before a byte is written, as
    /// that writer refuses it.
    pub fn write<S: SceSink>(
        &self,
        sink: &mut S,
        value: &crate::byte_run::RunRef<'_>,
    ) -> Result<(), CodecError>
    where
        CodecError: From<S::Error>,
    {
        let mut out = [0u8; PUT_ROOM];
        let front = self.write_front(&mut out, value)?;
        sink.write_bytes(out.get(..front).unwrap_or(&out))?;
        // Each piece where it lies, as the codec writes a walked run; the first refusal ends it.
        let mut written = Ok(());
        value.each(&mut |piece| {
            if written.is_ok() {
                written = sink.write_bytes(piece);
            }
        });
        written.map_err(CodecError::from)
    }

    /// [`Self::write`] into the sink a send writes its message with: the whole Put laid into the
    /// room the buffer has left ([`Self::lay`]), or, where the buffer has none that holds it,
    /// written as [`Self::write`] writes it. The same bytes either way.
    ///
    /// # Errors
    ///
    /// As [`Self::write`].
    #[cfg(all(feature = "session-unicast", feature = "codec-push"))]
    pub(crate) fn write_to(
        &self,
        sink: &mut crate::tx_buf::TxSink<'_>,
        value: &crate::byte_run::RunRef<'_>,
    ) -> Result<(), CodecError> {
        if sink.lay_rest(|room| self.lay(room, 0, value).ok()) {
            return Ok(());
        }
        self.write(sink, value)
    }

    /// The Put carrying `value` into `room` from `at`: where it ends. The room of the longest head
    /// and length is asked once, so each store of them lands where it lies, with no buffer between.
    ///
    /// # Errors
    ///
    /// `BufferOverflow` for a room that does not hold that much from `at`, or the Put, and
    /// `LengthOutOfRange` for a payload past the protocol's `u32` length. What was written of
    /// `room` is then no message.
    // One body for every send that lays a whole Put, at rest or into a buffer's rest: each of
    // them calls it, and none holds a copy.
    #[cfg(all(feature = "session-unicast", feature = "codec-push"))]
    #[inline(never)]
    pub(crate) fn lay(
        &self,
        room: &mut [u8],
        at: usize,
        value: &crate::byte_run::RunRef<'_>,
    ) -> Result<usize, CodecError> {
        let front = room
            .get_mut(at..)
            .and_then(<[u8]>::first_chunk_mut)
            .ok_or(CodecError::BufferOverflow)?;
        let payload = at.saturating_add(self.write_front(front, value)?);
        let end = payload.saturating_add(value.len());
        value.copy_into(
            room.get_mut(payload..end)
                .ok_or(CodecError::BufferOverflow)?,
        );
        Ok(end)
    }

    /// What the Put carrying `value` starts with, the head and the payload's length, into the
    /// first bytes of `out`: how many they are. The bytes of `out` after them are not kept.
    ///
    /// # Errors
    ///
    /// `LengthOutOfRange`, with nothing written, for a payload past the protocol's `u32` length.
    #[inline(always)]
    fn write_front(
        &self,
        out: &mut [u8; PUT_ROOM],
        value: &crate::byte_run::RunRef<'_>,
    ) -> Result<usize, CodecError> {
        let length = u32::try_from(value.len()).map_err(|_| CodecError::LengthOutOfRange)?;
        let head_len = usize::from(self.len);
        // All eight bytes are stored, which is one store, and the length lies over those past the
        // head.
        if let Some(to) = out.first_chunk_mut() {
            *to = self.bytes;
        }
        let length_len = out
            .get_mut(head_len..)
            .and_then(<[u8]>::first_chunk_mut)
            .map_or(0, |rest| {
                wz_codecs::vle::encode_zint(rest, u64::from(length))
            });
        Ok(head_len.saturating_add(length_len))
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::push_build::build_push_literal;

    /// A Put composed here carries the header its own bytes carry: a literal, and an alias with
    /// and without a suffix. Turned red by a composition whose header leaves out a flag its key's
    /// writer writes, the `M` flag of a key in the sender's mapping among them.
    #[test]
    fn a_composed_put_carries_the_header_its_bytes_carry() {
        let read_back = |push: &Push<'_>| {
            let bytes = push.encode_to_vec();
            let view = wz_codecs::push::PushView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&bytes),
            )
            .expect("its own bytes decode");
            view.header
        };
        let literal = literal_put("demo/test", b"v").expect("a literal put");
        assert_eq!(read_back(&literal), literal.header, "literal");
        #[cfg(feature = "storage-profile")]
        for suffix in [None, Some("tail")] {
            let aliased = aliased_put_with_qos(7, suffix, b"v", crate::sample::QosLevel::DEFAULT)
                .expect("an aliased put");
            assert_eq!(
                read_back(&aliased),
                aliased.header,
                "alias, suffix {suffix:?}"
            );
        }
    }

    /// A Put written from its head is the Put the direct writer writes for the head's key and QoS:
    /// for ids of every VLE width, QoS bytes that ride and the one that does not, and payloads
    /// whose lengths take one, two and three VLE bytes; and the length it states is what it
    /// writes. Turned red by a head that differs from the writer's in a byte, or by a payload
    /// length written another way.
    #[test]
    fn a_put_written_from_its_head_is_the_direct_writers_bytes() {
        let mut compared = 0usize;
        for id in [1u16, 127, 128, 300, 16_383, 16_384, 65_535] {
            for raw in [
                0x05u8,
                0x1a,
                0x00,
                0xff,
                crate::sample::QosLevel::DEFAULT.raw,
            ] {
                let qos = crate::sample::QosLevel::from_raw(raw);
                let head = PutHead::new(id, qos).expect("an id that is not the literal's");
                for payload in [
                    &b""[..],
                    &b"x"[..],
                    &[7u8; 127][..],
                    &[9u8; 300][..],
                    &[1u8; 20_000][..],
                ] {
                    let mut want = alloc::vec::Vec::new();
                    write_plain_put(
                        &mut crate::tx_buf::TxSink::new(&mut want),
                        id,
                        None,
                        &crate::byte_run::RunRef::of(payload),
                        qos,
                    )
                    .expect("a Vec grows");
                    let mut got = alloc::vec::Vec::new();
                    head.write(
                        &mut sce_forge_runtime::codec::VecSink::new(&mut got),
                        &crate::byte_run::RunRef::of(payload),
                    )
                    .expect("a Vec grows");
                    assert_eq!(
                        got,
                        want,
                        "id {id} qos {raw:#04x} {} payload bytes",
                        payload.len()
                    );
                    assert_eq!(
                        head.len_with(&crate::byte_run::RunRef::of(payload)),
                        got.len(),
                        "the stated length"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 7 * 5 * 5);
    }

    /// A Put written to a sink from its head is the bytes its head writes: laid whole into the
    /// room a slot has left where that room holds it, written where it holds the Put but not the
    /// room of the longest head, and refused where it does not hold the Put. Turned red by a lay
    /// that differs from the write in a byte, writes in front of the slot's end, keeps more than
    /// the Put, or refuses a Put the slot holds.
    #[cfg(all(
        feature = "session-unicast",
        feature = "codec-push",
        feature = "transport-tx-lend"
    ))]
    #[test]
    fn a_put_written_to_a_sink_is_its_heads_bytes_laid_or_not() {
        let head = PutHead::new(300, crate::sample::QosLevel::DEFAULT).expect("a declared id");
        let payload = &crate::byte_run::RunRef::of(b"value");
        let mut want = alloc::vec![1u8];
        head.write(
            &mut sce_forge_runtime::codec::VecSink::new(&mut want),
            payload,
        )
        .expect("a Vec grows");
        assert!(
            want.len() < PUT_ROOM,
            "the exact slot holds less than the longest head"
        );
        for capacity in [want.len() + PUT_ROOM, want.len()] {
            let mut storage = [0u8; 64];
            let mut slot = crate::tx_buf::SliceTxBuf::new(&mut storage[..capacity]);
            {
                let mut sink = crate::tx_buf::TxSink::new(&mut slot);
                sce_forge_runtime::codec::SceSink::write_u8(&mut sink, 1).expect("room");
                head.write_to(&mut sink, payload)
                    .expect("the slot holds the Put");
            }
            assert_eq!(
                crate::tx_buf::TxBuf::as_slice(&slot),
                &want[..],
                "room {capacity}"
            );
        }
        let mut storage = [0u8; 64];
        let mut slot = crate::tx_buf::SliceTxBuf::new(&mut storage[..want.len() - 2]);
        let refused = head.write_to(&mut crate::tx_buf::TxSink::new(&mut slot), payload);
        assert_eq!(refused, Err(CodecError::BufferOverflow));
    }

    /// The literal key has no head, and a head names its own declaration alone: not that
    /// declaration with a suffix after it, not another declaration, not the literal. Turned red by
    /// a head that would be written for a key it does not name.
    #[test]
    fn a_head_names_its_own_declaration_alone() {
        fn under(
            text: &'static str,
            id: u16,
            literal: &'static str,
        ) -> crate::wire_key::WireKey<'static> {
            let id = crate::wire_key::MappedId::new(id).expect("not zero");
            crate::named_key::NamedKey::under(text, crate::named_key::Prefix::of(id, literal))
                .expect("a key under its declaration")
                .wire()
        }
        let qos = crate::sample::QosLevel::DEFAULT;
        assert_eq!(PutHead::new(0, qos), None, "the literal key has no head");
        let head = PutHead::new(7, qos).expect("a declared id");
        assert_eq!(head.id(), 7);
        assert!(head.names(under("demo/x", 7, "demo/x")));
        assert!(
            !head.names(under("demo/x/y", 7, "demo/x")),
            "a suffix after it"
        );
        assert!(
            !head.names(under("demo/x", 8, "demo/x")),
            "another declaration"
        );
        let literal = crate::named_key::NamedKey::literal("demo/x").expect("a key");
        assert!(!head.names(literal.wire()), "the literal");
    }

    /// The QoS byte a head states is the one its Put carries: a byte that rides its extension is
    /// kept, and without `pubsub-qos` no extension rides, so it is the default one. Turned red by a
    /// head whose send would read a congestion control its bytes do not carry.
    #[test]
    fn a_heads_qos_is_the_byte_its_put_carries() {
        let riding = crate::sample::QosLevel::from_raw(0x1a);
        let head = PutHead::new(7, riding).expect("a declared id");
        #[cfg(feature = "pubsub-qos")]
        assert_eq!(head.qos(), riding);
        #[cfg(not(feature = "pubsub-qos"))]
        assert_eq!(head.qos(), crate::sample::QosLevel::DEFAULT);
        let plain = PutHead::new(7, crate::sample::QosLevel::DEFAULT).expect("a declared id");
        assert_eq!(plain.qos(), crate::sample::QosLevel::DEFAULT);
    }

    /// The worked-out length of a VLE is the bytes the codec's writer writes, at the edges of
    /// every width: one byte up to seven bits, one more for each seven after, and nine past 56.
    #[test]
    fn a_vle_length_is_the_bytes_the_codec_writes() {
        let mut edges = alloc::vec![0u64, 1, u64::MAX];
        for bits in (7..64).step_by(7) {
            edges.push((1u64 << bits) - 1);
            edges.push(1u64 << bits);
        }
        for value in edges {
            let mut bytes = alloc::vec::Vec::new();
            sce_forge_runtime::codec::VecSink::new(&mut bytes)
                .write_vle_u64(value)
                .expect("a Vec grows");
            assert_eq!(vle_len(value), bytes.len(), "the length of {value:#x}");
        }
    }

    /// The direct writer and the codec's encoder write the same bytes: for a literal key and
    /// for an id, with and without a suffix, for the default QoS byte and for others, and for
    /// payloads whose lengths take one, two and three VLE bytes. Under Miri the axes are one
    /// value of each VLE width (`crate::test_axes`): the equivalence is the native run's proof.
    #[test]
    fn the_direct_writer_is_the_codecs_bytes() {
        use crate::test_axes::{across_widths, first_of};
        let mut compared = 0usize;
        let mut skipped = 0usize;
        // The ids reach every VLE width an `ExprId` takes, the three-byte one included.
        let ids = across_widths(&[0u16, 1, 127, 128, 300, 16_383, 16_384, 65_535], u64::from);
        let suffixes = first_of(&[
            None,
            Some("a"),
            Some("test/thr"),
            Some("a/much/longer/key/x"),
        ]);
        let raws = first_of(&[0x05u8, 0x1a, 0x00, 0xff]);
        let payloads = across_widths(
            &[
                &b""[..],
                &b"x"[..],
                &[7u8; 127][..],
                &[9u8; 300][..],
                &[1u8; 20_000][..],
            ],
            |payload| payload.len() as u64,
        );
        for &id in &ids {
            for &suffix in &suffixes {
                if id == 0 && suffix.is_none() {
                    skipped += 1;
                    continue;
                }
                for &raw in &raws {
                    let qos = crate::sample::QosLevel::from_raw(raw);
                    for &payload in &payloads {
                        let mut want = alloc::vec::Vec::new();
                        put_with_qos(id, suffix, payload, qos)
                            .expect("within the bounds")
                            .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut want))
                            .expect("a Vec grows");
                        let mut got = alloc::vec::Vec::new();
                        write_plain_put(
                            &mut crate::tx_buf::TxSink::new(&mut got),
                            id,
                            suffix,
                            &crate::byte_run::RunRef::of(payload),
                            qos,
                        )
                        .expect("a Vec grows");
                        assert_eq!(
                            got,
                            want,
                            "id {id} suffix {suffix:?} qos {raw:#04x} {} payload bytes",
                            payload.len()
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(
            compared,
            (ids.len() * suffixes.len() - skipped) * raws.len() * payloads.len()
        );
        assert!(compared > 0);
    }

    /// The borrowed composition and the owned builder it replaces put the same bytes on
    /// the wire, for the keyexprs and payloads a Put can carry, the empty ones included.
    #[test]
    fn the_borrowed_put_is_the_owned_builders_bytes() {
        let keyexprs = [
            "a",
            "demo/mc",
            "a/very/long/keyexpr/that/needs/more/than/a/byte",
        ];
        let payloads: [&[u8]; 4] = [b"", b"x", b"hello", &[7u8; 300]];
        let mut compared = 0usize;
        for keyexpr in keyexprs {
            for payload in payloads {
                let owned = build_push_literal(keyexpr, payload).expect("a literal Put builds");
                let mut want = alloc::vec::Vec::new();
                owned
                    .try_as_borrowed()
                    .expect("the owned Put has a view")
                    .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut want))
                    .expect("a Vec grows");
                let mut got = alloc::vec::Vec::new();
                literal_put(keyexpr, payload)
                    .expect("within the bounds")
                    .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut got))
                    .expect("a Vec grows");
                assert_eq!(
                    got,
                    want,
                    "keyexpr {keyexpr:?}, {} payload bytes",
                    payload.len()
                );
                compared += 1;
            }
        }
        assert_eq!(compared, keyexprs.len() * payloads.len());
    }

    /// With QoS the borrowed composition and the owned metadata builder put the same bytes
    /// on the wire: the DEFAULT byte rides no extension, and every other byte rides the
    /// outer chain with the Push header's `Z` bit, across the priorities, the congestion
    /// controls and the express bit a publisher sets.
    #[test]
    fn the_borrowed_put_with_qos_is_the_owned_builders_bytes() {
        use crate::metadata::PushMetadata;
        use crate::push_build::build_push_literal_with_meta;
        use crate::sample::QosLevel;

        let mut qos_bytes: alloc::vec::Vec<u8> = (0..=0x1f).collect();
        qos_bytes.push(QosLevel::DEFAULT.raw);
        let payloads: [&[u8]; 3] = [b"", b"x", &[9u8; 700]];
        let mut compared = 0usize;
        let mut with_extension = 0usize;
        for raw in qos_bytes {
            let qos = QosLevel::from_raw(raw);
            for payload in payloads {
                let meta = PushMetadata {
                    qos: Some(qos),
                    ..PushMetadata::default()
                };
                let owned = build_push_literal_with_meta("demo/qos/key", payload, &meta)
                    .expect("a literal Put with QoS builds");
                let mut want = alloc::vec::Vec::new();
                owned
                    .try_as_borrowed()
                    .expect("the owned Put has a view")
                    .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut want))
                    .expect("a Vec grows");
                let mut got = alloc::vec::Vec::new();
                literal_put_with_qos("demo/qos/key", payload, qos)
                    .expect("within the bounds")
                    .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut got))
                    .expect("a Vec grows");
                assert_eq!(
                    got,
                    want,
                    "qos byte {raw:#04x}, {} payload bytes",
                    payload.len()
                );
                if owned.extensions.is_some() {
                    with_extension += 1;
                }
                compared += 1;
            }
        }
        assert!(compared > 0);
        // The control: the extension really rides for the non-default bytes, so the
        // equality above is not two empty chains agreeing.
        #[cfg(feature = "pubsub-qos")]
        assert!(
            with_extension > 0 && with_extension < compared,
            "some bytes carry an extension and the DEFAULT one does not: {with_extension} of {compared}"
        );
        #[cfg(not(feature = "pubsub-qos"))]
        assert_eq!(with_extension, 0);
    }

    /// A key named by an id and an empty suffix is the id alone (`WireKey::from_parts`, which every
    /// `NamedKey` a Put names is made by), so its Put carries no `N` flag and no suffix, borrowed
    /// and owned alike, as zenoh writes it
    /// (`commons/zenoh-codec/src/network/push.rs` @ `if wire_expr.has_suffix() {`). The CONTROL is
    /// the Put on the id alone. Turned red by a key that keeps an empty suffix
    /// (`WireKey::from_parts` reading `Some("")` as text).
    #[test]
    fn an_empty_suffix_is_put_as_the_id_alone() {
        use crate::metadata::PushMetadata;
        use crate::push_build::build_push_aliased_with_meta;
        use crate::sample::QosLevel;

        let lent = |suffix| {
            let mut bytes = alloc::vec::Vec::new();
            aliased_put_with_qos(7, suffix, b"x", QosLevel::DEFAULT)
                .expect("within the bounds")
                .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut bytes))
                .expect("a Vec grows");
            bytes
        };
        let key = crate::wire_key::WireKey::from_parts(7, Some("")).expect("an id");
        let mut owned = alloc::vec::Vec::new();
        build_push_aliased_with_meta(key.id(), key.suffix(), b"x", &PushMetadata::default())
            .expect("an aliased Put builds")
            .try_as_borrowed()
            .expect("the owned Put has a view")
            .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut owned))
            .expect("a Vec grows");
        assert_eq!(
            lent(None)[0] & 0x20,
            0,
            "CONTROL: the Put on the id alone has no N"
        );
        assert_eq!(lent(key.suffix()), lent(None), "the borrowed Put");
        assert_eq!(owned, lent(None), "the owned Put");
    }

    /// An aliased Put, with and without a suffix and with and without QoS, is the owned
    /// aliased builder's bytes: the `N` flag rides exactly when a suffix does, and the id is
    /// written as the key.
    #[test]
    fn the_borrowed_aliased_put_is_the_owned_builders_bytes() {
        use crate::metadata::PushMetadata;
        use crate::push_build::build_push_aliased_with_meta;
        use crate::sample::QosLevel;

        let mut compared = 0usize;
        for id in [1u16, 7, 127, 128, 300, 65_535] {
            for suffix in [None, Some("tail"), Some("a/longer/suffix/than/one")] {
                for raw in [QosLevel::DEFAULT.raw, 0x11, 0x1a] {
                    for payload in [&b""[..], &b"x"[..], &[5u8; 400][..]] {
                        let qos = QosLevel::from_raw(raw);
                        let meta = PushMetadata {
                            qos: Some(qos),
                            ..PushMetadata::default()
                        };
                        let owned = build_push_aliased_with_meta(id, suffix, payload, &meta)
                            .expect("an aliased Put builds");
                        let mut want = alloc::vec::Vec::new();
                        owned
                            .try_as_borrowed()
                            .expect("the owned Put has a view")
                            .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut want))
                            .expect("a Vec grows");
                        let mut got = alloc::vec::Vec::new();
                        aliased_put_with_qos(id, suffix, payload, qos)
                            .expect("within the bounds")
                            .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut got))
                            .expect("a Vec grows");
                        assert_eq!(
                            got,
                            want,
                            "id {id}, suffix {suffix:?}, qos {raw:#04x}, {} payload bytes",
                            payload.len()
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 6 * 3 * 3 * 3);
    }

    /// The length a send asks its link for is the bytes the writer writes, for a literal key and
    /// for an id, with and without a suffix, with and without the QoS extension, and for payloads
    /// whose lengths take one, two and three VLE bytes; and zero for a Put the writer refuses. The encoder the send hands its link is the writer itself, so with
    /// the same length the link lends the same room and the same bytes are written into it, into
    /// a batch or a frame of their own. Under Miri the axes are one value of each VLE width
    /// (`crate::test_axes`): the agreement on every combination is the native run's proof.
    #[test]
    fn the_worked_out_length_is_the_counted_one() {
        use crate::test_axes::{across_widths, first_of};
        let long = "k".repeat(200);
        let mut compared = 0usize;
        let ids = across_widths(&[0u16, 1, 127, 128, 16_383, 16_384, 65_535], u64::from);
        let suffixes = first_of(&[
            None,
            Some(""),
            Some("a"),
            Some("demo/thr"),
            Some(long.as_str()),
        ]);
        let raws = first_of(&[crate::sample::QosLevel::DEFAULT.raw, 0x00, 0x05, 0x1a, 0xff]);
        let payloads = across_widths(
            &[
                &b""[..],
                &b"x"[..],
                &[7u8; 127][..],
                &[7u8; 128][..],
                &[9u8; 16_383][..],
                &[9u8; 16_384][..],
            ],
            |payload| payload.len() as u64,
        );
        for &id in &ids {
            for &suffix in &suffixes {
                for &raw in &raws {
                    let qos = crate::sample::QosLevel::from_raw(raw);
                    for &payload in &payloads {
                        let mut written = alloc::vec::Vec::new();
                        write_plain_put(
                            &mut crate::tx_buf::TxSink::new(&mut written),
                            id,
                            suffix,
                            &crate::byte_run::RunRef::of(payload),
                            qos,
                        )
                        .expect("a Vec grows");
                        let len =
                            plain_put_len(id, suffix, &crate::byte_run::RunRef::of(payload), qos);
                        assert_eq!(
                            len,
                            written.len(),
                            "id {id} suffix {suffix:?} qos {raw:#04x} {} payload bytes",
                            payload.len()
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(
            compared,
            ids.len() * suffixes.len() * raws.len() * payloads.len()
        );
        assert!(compared > 0);
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let qos = crate::sample::QosLevel::DEFAULT;
        let mut written = alloc::vec::Vec::new();
        let counted = match write_plain_put(
            &mut crate::tx_buf::TxSink::new(&mut written),
            3,
            Some(&past),
            &crate::byte_run::RunRef::of(b"x"),
            qos,
        ) {
            Ok(()) => written.len(),
            Err(_) => 0,
        };
        assert_eq!(counted, 0, "a refused Put is no bytes");
        assert_eq!(
            plain_put_len(3, Some(&past), &crate::byte_run::RunRef::of(b"x"), qos),
            counted
        );
    }

    /// Working out a Put's length runs its writer no times, so a plain put is written once, into
    /// the slot. The CONTROL is a store, counted by the same seam.
    #[test]
    fn working_out_a_puts_length_runs_its_writer_no_times() {
        let qos = crate::sample::QosLevel::DEFAULT;
        let runs = || WRITER_RUNS.with(core::cell::Cell::get);
        let before = runs();
        let len = plain_put_len(
            0,
            Some("demo/thr"),
            &crate::byte_run::RunRef::of(b"payload"),
            qos,
        );
        assert_eq!(runs(), before, "no run of the writer to learn the length");
        let mut written = alloc::vec::Vec::new();
        write_plain_put(
            &mut crate::tx_buf::TxSink::new(&mut written),
            0,
            Some("demo/thr"),
            &crate::byte_run::RunRef::of(b"payload"),
            qos,
        )
        .expect("within the bounds");
        assert_eq!(
            runs(),
            before + 1,
            "CONTROL: a store is a run of the writer"
        );
        assert_eq!(len, written.len());
    }

    /// The length a group's publication is pushed with, worked out from its parts, is the bytes its
    /// writer writes: a Put and a Del, on a literal key and on ids of each VLE width, with and
    /// without a suffix, with QoS bytes that ride and the one that does not, and payloads whose
    /// lengths take one, two and three VLE bytes; zero for a key the writer refuses; and `None`,
    /// the writer's own count, where a body field the build writes rides. Turned red by a worked-out
    /// length that differs from the written one in a byte (`plain_push_len`), or by one given for a
    /// publication whose field it does not count (`publication_len`).
    #[test]
    fn a_publications_worked_out_length_is_the_written_one() {
        use crate::metadata::PushMetadata;
        use crate::sample::{QosLevel, SampleKind};
        let counted = |id: crate::wire_id::ExprId,
                       suffix: Option<&str>,
                       kind: SampleKind,
                       payload: &[u8],
                       meta: &PushMetadata<'_>| {
            let mut written = alloc::vec::Vec::new();
            match write_publication(
                &mut crate::tx_buf::TxSink::new(&mut written),
                id,
                suffix,
                kind,
                &crate::byte_run::RunRef::of(payload),
                meta,
            ) {
                Ok(()) => written.len(),
                Err(_) => 0,
            }
        };
        let mut compared = 0usize;
        for kind in [SampleKind::Put, SampleKind::Del] {
            for id in [0u16, 1, 128, 16_384] {
                for suffix in [None, Some("a"), Some("demo/thr")] {
                    for raw in [QosLevel::DEFAULT.raw, 0x05, 0x1a] {
                        let meta = PushMetadata {
                            qos: Some(QosLevel::from_raw(raw)),
                            ..PushMetadata::default()
                        };
                        for payload in [&b""[..], &b"x"[..], &[7u8; 128][..], &[9u8; 16_384][..]] {
                            let len = publication_len(
                                id,
                                suffix,
                                kind,
                                &crate::byte_run::RunRef::of(payload),
                                &meta,
                            )
                            .expect("no body field rides");
                            assert_eq!(
                                len,
                                counted(id, suffix, kind, payload, &meta),
                                "{kind:?} id {id} suffix {suffix:?} qos {raw:#04x} {} bytes",
                                payload.len()
                            );
                            assert!(len > 0);
                            compared += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(compared, 2 * 4 * 3 * 3 * 4);
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let plain = PushMetadata::default();
        for kind in [SampleKind::Put, SampleKind::Del] {
            assert_eq!(
                publication_len(
                    3,
                    Some(&past),
                    kind,
                    &crate::byte_run::RunRef::of(b"x"),
                    &plain
                ),
                Some(0),
                "a key past its bound, refused by the writer"
            );
            assert_eq!(counted(3, Some(&past), kind, b"x", &plain), 0);
        }
        let attached = PushMetadata {
            attachment: Some(&b"att"[..]),
            ..PushMetadata::default()
        };
        let len = publication_len(
            7,
            None,
            SampleKind::Put,
            &crate::byte_run::RunRef::of(b"x"),
            &attached,
        );
        assert_eq!(
            len.is_none(),
            cfg!(feature = "pubsub-attachment"),
            "an attachment the build writes is the writer's to count"
        );
        if let Some(len) = len {
            assert_eq!(len, counted(7, None, SampleKind::Put, b"x", &attached));
        }
    }

    /// A Put whose payload lies in pieces is the Put of their bytes in one slice, written plain,
    /// as a publication and from its publisher's head (into a sink and into a room), each with
    /// the length worked out for it. Turned red by a writer that writes the first piece alone, a
    /// length that counts it alone, or a lay that leaves a piece out.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_put_of_pieces_is_the_put_of_their_bytes() {
        use crate::byte_run::{Pieces, Rest, RunRef};
        use crate::metadata::PushMetadata;
        use crate::sample::{QosLevel, SampleKind};
        use crate::tx_buf::TxSink;

        let pieces = Pieces(&[&b"cd"[..], &b"e"[..]]);
        let rest = Rest::walked(&pieces);
        let Some(walked) = RunRef::along(b"ab", &rest) else {
            // A build whose run is its slice has no put of pieces to write.
            return;
        };
        let whole = RunRef::of(b"abcde");
        let qos = QosLevel::from_raw(0x05);
        let plain = |value: &RunRef<'_>| {
            let mut out = alloc::vec::Vec::new();
            write_plain_put(&mut TxSink::new(&mut out), 3, Some("k"), value, qos)
                .expect("a plain put");
            out
        };
        assert_eq!(plain(&walked), plain(&whole), "plain");
        assert_eq!(
            plain_put_len(3, Some("k"), &walked, qos),
            plain(&whole).len()
        );
        let meta = PushMetadata {
            qos: Some(qos),
            ..PushMetadata::default()
        };
        let publication = |value: &RunRef<'_>| {
            let mut out = alloc::vec::Vec::new();
            write_publication(
                &mut TxSink::new(&mut out),
                3,
                Some("k"),
                SampleKind::Put,
                value,
                &meta,
            )
            .expect("a publication");
            out
        };
        assert_eq!(publication(&walked), publication(&whole), "publication");
        let head = PutHead::new(3, qos).expect("a declaration's head");
        let headed = |value: &RunRef<'_>| {
            let mut out = alloc::vec::Vec::new();
            head.write(&mut sce_forge_runtime::codec::VecSink::new(&mut out), value)
                .expect("a Vec grows");
            out
        };
        assert_eq!(headed(&walked), headed(&whole), "from the head");
        assert_eq!(head.len_with(&walked), headed(&whole).len());
        #[cfg(wz_rest_puts)]
        {
            let laid = |value: &RunRef<'_>| {
                let mut room = [0u8; 64];
                let end = head.lay(&mut room, 2, value).expect("a room that holds it");
                room[..end].to_vec()
            };
            assert_eq!(laid(&walked), laid(&whole), "laid in a room");
        }
    }

    /// A key past the protocol's `u16` length is refused with `LengthOutOfRange` by every
    /// composer and by the direct writer, which writes nothing of it; a key at the bound is
    /// written.
    #[test]
    fn a_key_past_its_protocol_bound_is_refused_and_one_at_the_bound_is_not() {
        let qos = crate::sample::QosLevel::DEFAULT;
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let at = "k".repeat(usize::from(u16::MAX));
        let refused = Some(CodecError::LengthOutOfRange);
        assert_eq!(literal_put(&past, b"x").err(), refused);
        assert_eq!(literal_put_with_qos(&past, b"x", qos).err(), refused);
        assert_eq!(
            aliased_put_with_qos(3, Some(&past), b"x", qos).err(),
            refused
        );
        let mut got = alloc::vec::Vec::new();
        assert_eq!(
            write_plain_put(
                &mut crate::tx_buf::TxSink::new(&mut got),
                3,
                Some(&past),
                &crate::byte_run::RunRef::of(b"x"),
                qos,
            )
            .err(),
            refused
        );
        assert!(got.is_empty(), "nothing of a refused Put is written");
        assert!(literal_put(&at, b"x").is_ok());
        write_plain_put(
            &mut crate::tx_buf::TxSink::new(&mut got),
            3,
            Some(&at),
            &crate::byte_run::RunRef::of(b"x"),
            qos,
        )
        .expect("a key at the bound is written");
        assert!(!got.is_empty());
    }

    /// A publication with metadata written from its parts is the owned builders' bytes: a Put and
    /// a Del, on a literal key and on an id with and without a suffix, with every combination of
    /// a timestamp, an encoding with and without a schema, a source info, an attachment and a QoS
    /// byte, each as far as the build carries it.
    #[test]
    fn a_publication_written_from_its_parts_is_the_owned_builders_bytes() {
        use crate::metadata::PushMetadata;
        use crate::push_build::{
            build_push_aliased_with_meta, build_push_del_aliased_with_meta,
            build_push_del_literal_with_meta, build_push_literal_with_meta,
        };
        use crate::sample::{EncodingHint, QosLevel, SampleKind, SourceInfo, TimestampHint};

        let keys: [(u16, Option<&str>); 4] = [
            (0, Some("demo/meta/key")),
            (5, None),
            (5, Some("tail")),
            (300, Some("a/longer/suffix")),
        ];
        let payloads: [&[u8]; 2] = [b"", &[9u8; 130]];
        let mut compared = 0usize;
        let (mut shortest, mut longest) = (usize::MAX, 0usize);
        for fields in 0u8..64 {
            let stamp = TimestampHint::new(0x1234_5678_9abc, &[7; 16]).unwrap();
            let encoded = EncodingHint {
                packed_id: 42 << 1,
                schema: (fields & 4 != 0).then(|| b"text/plain;x".to_vec()),
            };
            let meta = PushMetadata {
                timestamp: (fields & 1 != 0).then_some(&stamp),
                encoding: (fields & 2 != 0).then(|| encoded.view()),
                source_info: (fields & 8 != 0)
                    .then(|| SourceInfo::new(&[0xa1, 0xa2, 0xa3], 0x5150, 9001)),
                attachment: (fields & 16 != 0).then_some(&[3u8; 200] as &[u8]),
                qos: (fields & 32 != 0).then(|| QosLevel::from_raw(0x1a)),
                // A publication starts no timestamp stack; a build with the slot states it empty.
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: None,
            };
            for (id, suffix) in keys {
                for kind in [SampleKind::Put, SampleKind::Del] {
                    for payload in payloads {
                        let put = kind == SampleKind::Put;
                        let owned = if id == 0 {
                            let key = suffix.expect("a literal key");
                            if put {
                                build_push_literal_with_meta(key, payload, &meta)
                            } else {
                                build_push_del_literal_with_meta(key, &meta)
                            }
                        } else if put {
                            build_push_aliased_with_meta(id, suffix, payload, &meta)
                        } else {
                            build_push_del_aliased_with_meta(id, suffix, &meta)
                        }
                        .expect("within the bounds");
                        let mut want = alloc::vec::Vec::new();
                        owned
                            .try_as_borrowed()
                            .expect("the owned Push has a view")
                            .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut want))
                            .expect("a Vec grows");
                        let mut got = alloc::vec::Vec::new();
                        write_publication(
                            &mut crate::tx_buf::TxSink::new(&mut got),
                            id,
                            suffix,
                            kind,
                            &crate::byte_run::RunRef::of(payload),
                            &meta,
                        )
                        .expect("a Vec grows");
                        assert_eq!(
                            got,
                            want,
                            "fields {fields:#08b} id {id} suffix {suffix:?} {kind:?} {} bytes",
                            payload.len()
                        );
                        if id == 0 && put && payload.is_empty() {
                            shortest = shortest.min(got.len());
                            longest = longest.max(got.len());
                        }
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 64 * 4 * 2 * 2);
        // The control: the fields really ride in a build that carries them, so the equality above
        // is not two bare messages agreeing.
        #[cfg(feature = "pubsub-attachment")]
        assert!(longest >= shortest + 200, "{shortest} to {longest}");
        #[cfg(not(any(
            feature = "pubsub-timestamp",
            feature = "pubsub-encoding",
            feature = "pubsub-source-info",
            feature = "pubsub-attachment",
            feature = "pubsub-qos"
        )))]
        assert_eq!(shortest, longest);
    }

    /// What the owned builders refuse the writer refuses before it writes a byte, and what they
    /// build it writes: a key past the protocol's `u16` length and a schema past 255, the schema
    /// refused only in a build that carries the field. A timestamp's id past 16 bytes is no hint
    /// at all: it cannot be made, so neither builder is handed one.
    #[test]
    fn a_publication_the_owned_builders_refuse_is_refused_with_nothing_written() {
        use crate::metadata::PushMetadata;
        use crate::push_build::build_push_aliased_with_meta;
        use crate::sample::{EncodingHint, SampleKind, TimestampHint};

        let past = "k".repeat(usize::from(u16::MAX) + 1);
        assert!(
            TimestampHint::new(1, &[1; 17]).is_none(),
            "an id past 16 bytes is no timestamp"
        );
        let stamp_at = TimestampHint::new(1, &[1; 16]).unwrap();
        let encoding = |len: usize| EncodingHint {
            packed_id: 2,
            schema: Some(alloc::vec![b's'; len]),
        };
        let (encoding_past, encoding_at) = (encoding(256), encoding(255));
        let stamped = |hint| PushMetadata {
            timestamp: Some(hint),
            ..PushMetadata::default()
        };
        let encoded = |hint| PushMetadata {
            encoding: Some(hint),
            ..PushMetadata::default()
        };
        let cases: [(Option<&str>, PushMetadata, bool); 4] = [
            (Some(past.as_str()), PushMetadata::default(), true),
            (Some("k"), stamped(&stamp_at), false),
            (
                Some("k"),
                encoded(encoding_past.view()),
                cfg!(feature = "pubsub-encoding"),
            ),
            (Some("k"), encoded(encoding_at.view()), false),
        ];
        for (suffix, meta, refused) in cases {
            let owned = build_push_aliased_with_meta(3, suffix, b"x", &meta);
            assert_eq!(owned.is_err(), refused, "the owned builder");
            let mut got = alloc::vec::Vec::new();
            let written = write_publication(
                &mut crate::tx_buf::TxSink::new(&mut got),
                3,
                suffix,
                SampleKind::Put,
                &crate::byte_run::RunRef::of(b"x"),
                &meta,
            );
            if refused {
                assert_eq!(written, Err(CodecError::LengthOutOfRange));
                assert!(
                    got.is_empty(),
                    "nothing of a refused publication is written"
                );
            } else {
                assert_eq!(written, Ok(()));
                assert!(!got.is_empty());
            }
        }
    }

    /// A Put with no body field is stored by `write_publication` as the plain writer stores it, and
    /// either is stored whole into the room of a slot, which keeps the Put alone, or not at all
    /// into a slot it does not fit. Turned red by a store that keeps the room a slot handed out
    /// past the Put, or keeps the part of a Put that fits.
    #[test]
    fn a_plain_publication_is_stored_whole_into_a_slot_or_not_at_all() {
        use crate::metadata::PushMetadata;
        use crate::sample::{QosLevel, SampleKind};
        use crate::tx_buf::TxSink;

        let mut compared = 0usize;
        for suffix in [None, Some("demo/thr")] {
            for raw in [0x05u8, 0x1a] {
                let qos = QosLevel::from_raw(raw);
                let meta = PushMetadata {
                    qos: Some(qos),
                    ..PushMetadata::default()
                };
                let mut plain = alloc::vec::Vec::new();
                write_plain_put(
                    &mut TxSink::new(&mut plain),
                    3,
                    suffix,
                    &crate::byte_run::RunRef::of(b"payload"),
                    qos,
                )
                .expect("plain");
                let mut publication = alloc::vec::Vec::new();
                write_publication(
                    &mut TxSink::new(&mut publication),
                    3,
                    suffix,
                    SampleKind::Put,
                    &crate::byte_run::RunRef::of(b"payload"),
                    &meta,
                )
                .expect("publication");
                assert_eq!(publication, plain, "{suffix:?} {raw:#04x}");
                // A slot is a buffer a lending build writes.
                #[cfg(feature = "transport-tx-lend")]
                {
                    use crate::tx_buf::{SliceTxBuf, TxBuf};
                    let mut storage = [0u8; 64];
                    let mut slot = SliceTxBuf::new(&mut storage);
                    write_publication(
                        &mut TxSink::new(&mut slot),
                        3,
                        suffix,
                        SampleKind::Put,
                        &crate::byte_run::RunRef::of(b"payload"),
                        &meta,
                    )
                    .expect("the slot holds it");
                    assert_eq!(slot.as_slice(), &plain[..], "the Put alone");
                    let mut short = [0u8; 8];
                    let mut slot = SliceTxBuf::new(&mut short);
                    assert_eq!(
                        write_plain_put(
                            &mut TxSink::new(&mut slot),
                            3,
                            suffix,
                            &crate::byte_run::RunRef::of(b"payload"),
                            qos
                        ),
                        Err(CodecError::BufferOverflow)
                    );
                    assert_eq!(slot.len(), 0, "nothing of a Put that does not fit");
                }
                compared += 1;
            }
        }
        assert_eq!(compared, 4);
    }

    /// The flag a sender reads to keep its owned send is the build's: a build with no key
    /// rewriting and no network counters declines no publication, a timestamp stack or not.
    #[test]
    fn a_publication_is_declined_only_where_the_build_reads_its_owned_form() {
        assert_eq!(
            LENT_PUBLICATION_MAY_DECLINE,
            cfg!(feature = "routing-namespace") || cfg!(feature = "transport-stats")
        );
    }

    /// A publication that starts a timestamp stack carries it on the outer chain after the QoS,
    /// the owned builders' bytes, with the QoS and without. Turned red by a stack written in
    /// another place or form, or a chain whose `Z` bits disagree with the owned one.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn a_publication_starting_a_timestamp_stack_is_the_owned_builders_bytes() {
        use crate::metadata::PushMetadata;
        use crate::push_build::{build_push_aliased_with_meta, build_push_del_literal_with_meta};
        use crate::sample::{QosLevel, SampleKind};
        use crate::ts_stack::{point, TsStack};
        let mut stack = TsStack::new(point::SEND | point::ROUTE);
        assert!(stack.record(point::SEND, alloc::vec![1, 2, 3, 4], false));
        assert_eq!(stack.encode().len(), stack.encoded_len());
        let mut compared = 0usize;
        for qos in [None, Some(QosLevel::from_raw(0x1a))] {
            let meta = PushMetadata {
                qos,
                ts_stack: Some(stack.clone()),
                ..PushMetadata::default()
            };
            let cases: [(u16, Option<&str>, SampleKind); 2] = [
                (5, Some("tail"), SampleKind::Put),
                (0, Some("demo/ts"), SampleKind::Del),
            ];
            for (id, suffix, kind) in cases {
                let owned = if id == 0 {
                    build_push_del_literal_with_meta("demo/ts", &meta)
                } else {
                    build_push_aliased_with_meta(id, suffix, b"value", &meta)
                }
                .expect("built");
                let mut want = alloc::vec::Vec::new();
                owned
                    .try_as_borrowed()
                    .expect("the owned Push has a view")
                    .encode(&mut sce_forge_runtime::codec::VecSink::new(&mut want))
                    .expect("a Vec grows");
                let mut got = alloc::vec::Vec::new();
                write_publication(
                    &mut crate::tx_buf::TxSink::new(&mut got),
                    id,
                    suffix,
                    kind,
                    &crate::byte_run::RunRef::of(b"value"),
                    &meta,
                )
                .expect("a Vec grows");
                assert_eq!(got, want, "{qos:?} {id} {kind:?}");
                compared += 1;
            }
        }
        assert_eq!(compared, 4);
    }
}
