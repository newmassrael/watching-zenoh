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

#[cfg(all(feature = "storage-profile", feature = "alloc"))]
use crate::declare_ext_qos::QOS_EXT_HEADER;
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
use crate::lent_layout::{chained, Layout};
#[cfg(all(feature = "pubsub-qos", feature = "storage-profile"))]
use sce_forge_runtime::codec::Bounded;
use sce_forge_runtime::codec::CodecError;
#[cfg(all(feature = "pubsub-qos", feature = "storage-profile"))]
use wz_codecs::ext_zint::ExtZint;
#[cfg(all(feature = "pubsub-qos", feature = "storage-profile"))]
use wz_codecs::lent::{ExtEntry, ExtEntryVariant};
use wz_codecs::lent::{MsgPut, Push, PushVariant, Wireexpr, WireexprLocal, WireexprVariant};
use wz_codecs::msg_put::MsgPutExtensionsHas0x12;

/// The `N` flag of the Push header: a keyexpr suffix rides inline.
const FLAG_PUSH_N: u8 = 0x20;

/// The `M` flag of the Push header: the key is in the sender's mapping (`WireexprLocal`), as every
/// Put composed here names it. Its writer writes the flag from the arm, so the header that carries
/// it is the header the bytes carry.
const FLAG_PUSH_M: u8 = 0x40;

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

/// The bytes of [`put_with_qos`] laid out next in `out`, without composing the codec's lent `Push`
/// and walking its variants: the Push header, the key (the id, and a suffix with its length),
/// the QoS extension when it rides, the Put header, the payload's length and the payload, laid
/// out from the Put's parts (`lay_push`). The two are the same
/// bytes for every input (see the equality test), and it refuses what [`put_with_qos`] refuses,
/// with the same `LengthOutOfRange` and nothing laid out. It is [`write_publication`]
/// for a Put with no body field.
///
/// Out of line: a send hands its writer to the link as a `dyn Fn`, whose vtable holds the
/// closure twice (its call and its by-value shim), and each held this writer inlined.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(never)]
pub fn write_plain_put(
    out: &mut Layout<'_>,
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    value: &crate::byte_run::RunRef<'_>,
    qos: crate::sample::QosLevel,
) -> Result<(), CodecError> {
    #[cfg(test)]
    WRITER_RUNS.with(|runs| runs.set(runs.get() + 1));
    lay_push(out, mapping_id, suffix, true, value, qos, &BodyParts::NONE)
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
pub fn publication_len<'m>(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    kind: crate::sample::SampleKind,
    value: &crate::byte_run::RunRef<'_>,
    meta: impl Into<crate::metadata::SentMeta<'m>>,
) -> Option<usize> {
    let put = kind == crate::sample::SampleKind::Put;
    let sent = meta.into();
    let meta = sent.whole();
    let body = BodyParts::of(put, sent);
    if !body.is_plain() || body.has_stack() {
        return None;
    }
    let qos = meta.qos.unwrap_or(crate::sample::QosLevel::DEFAULT);
    let len = plain_push_len(mapping_id, suffix, put, value, qos);
    #[cfg(feature = "group-link-once")]
    if let Some(number) = body.number().filter(|_| len != 0) {
        return Some(
            len.saturating_add(1)
                .saturating_add(vle_len(u64::from(number))),
        );
    }
    Some(len)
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
/// (`routing-namespace`). A build without it sends every publication from its parts, so a sender
/// that reads this links no owned form of one.
pub const LENT_PUBLICATION_MAY_DECLINE: bool =
    <DeclinedPublications as crate::session_tables::Presence>::KEPT;

/// [`LENT_PUBLICATION_MAY_DECLINE`] as a kind: what a sender keeps of a publication its link
/// declined is a value of it (`crate::session_tables::Presence::Record`), so a build whose sends
/// decline none has no such value, nothing to drop of one, and no arm that would send it.
#[cfg(feature = "routing-namespace")]
pub type DeclinedPublications = crate::session_tables::Present;
/// [`LENT_PUBLICATION_MAY_DECLINE`] as a kind, of which a build that declines no publication
/// keeps none.
#[cfg(not(feature = "routing-namespace"))]
pub type DeclinedPublications = crate::session_tables::Absent;

/// The body fields of a publication the build writes, read from its metadata under the build's
/// feature for each, as the owned builders read them (`push_build`'s gated fields and its body
/// extension chain).
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
struct BodyParts<'m> {
    timestamp: Option<&'m crate::sample::TimestampHint>,
    /// A Put's alone: a Del has no encoding.
    encoding: Option<crate::sample::EncodingRef<'m>>,
    source_info: Option<&'m crate::sample::SourceInfo>,
    /// The extension's id, which a Put and a Del number apart, and the bytes.
    attachment: Option<(u8, &'m [u8])>,
    /// The metadata whose timestamp stack and number ride the outer chain after the QoS, read where
    /// they lie; `None` for a write that gives neither.
    #[cfg(any(feature = "pubsub-ts-stack", feature = "group-link-once"))]
    outer: Option<crate::metadata::SentMeta<'m>>,
}

#[cfg(all(feature = "storage-profile", feature = "alloc"))]
impl<'m> BodyParts<'m> {
    /// No body field: a plain Put, or a Del with nothing beside its key.
    const NONE: Self = Self {
        timestamp: None,
        encoding: None,
        source_info: None,
        attachment: None,
        #[cfg(any(feature = "pubsub-ts-stack", feature = "group-link-once"))]
        outer: None,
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
    fn read(
        put: bool,
        timestamp: Option<&'m crate::sample::TimestampHint>,
        encoding: Option<crate::sample::EncodingRef<'m>>,
        source_info: Option<&'m crate::sample::SourceInfo>,
        attachment: Option<&'m [u8]>,
    ) -> Self {
        Self {
            #[cfg(feature = "pubsub-timestamp")]
            timestamp,
            #[cfg(not(feature = "pubsub-timestamp"))]
            timestamp: None,
            // No message carries the default one.
            #[cfg(feature = "pubsub-encoding")]
            encoding: encoding.filter(|encoding| put && !encoding.is_default()),
            #[cfg(not(feature = "pubsub-encoding"))]
            encoding: None,
            #[cfg(feature = "pubsub-source-info")]
            source_info,
            #[cfg(not(feature = "pubsub-source-info"))]
            source_info: None,
            #[cfg(feature = "pubsub-attachment")]
            attachment: attachment.map(|bytes| {
                let id = if put {
                    crate::attachment::ATTACHMENT_EXT_ID_PUSH
                } else {
                    crate::attachment::ATTACHMENT_EXT_ID_DEL
                };
                (id, bytes)
            }),
            #[cfg(not(feature = "pubsub-attachment"))]
            attachment: None,
            #[cfg(any(feature = "pubsub-ts-stack", feature = "group-link-once"))]
            outer: None,
        }
    }

    /// The fields of a publication's metadata, with the timestamp stack it starts and its number.
    fn of(put: bool, sent: crate::metadata::SentMeta<'m>) -> Self {
        let meta = sent.whole();
        Self {
            #[cfg(any(feature = "pubsub-ts-stack", feature = "group-link-once"))]
            outer: Some(sent),
            ..Self::read(
                put,
                meta.timestamp,
                meta.encoding,
                meta.source_info,
                meta.attachment,
            )
        }
    }

    /// The fields of a write of a declared entity, read where they lie: it starts no timestamp
    /// stack, which lies before the body.
    fn of_write(body: &'m crate::publish_options::WriteBody<'_>) -> Self {
        Self::read(
            body.kind == crate::sample::SampleKind::Put,
            body.timestamp.as_ref(),
            body.encoding,
            body.source_info.as_ref(),
            body.attachment,
        )
    }

    /// Whether a field of the body, or a Put's (`put`) payload `value`, is past its protocol bound:
    /// a payload's and an attachment's `u32`, a schema past 255, and a timestamp whose id names no
    /// clock. Asked before the first byte of the Push is written.
    fn refused(&self, put: bool, value: &crate::byte_run::RunRef<'_>) -> bool {
        self.timestamp
            .is_some_and(|stamp| !stamp.zid.names_a_clock())
            || self
                .attachment
                .is_some_and(|(_, bytes)| past_u32(bytes.len()))
            || self
                .encoding
                .filter(|_| put)
                .and_then(|encoding| encoding.schema)
                .is_some_and(|schema| schema.len() > SCHEMA_MAX)
            || (put && past_u32(value.len()))
    }

    /// The timestamp stack the publication starts, on the outer chain after the QoS.
    #[cfg(feature = "pubsub-ts-stack")]
    fn stack(&self) -> Option<&'m crate::ts_stack::TsStack> {
        self.outer.and_then(|sent| sent.whole().ts_stack.as_ref())
    }

    /// The number of a publication sent both on a link and to a group, last on the outer chain.
    #[cfg(feature = "group-link-once")]
    fn number(&self) -> Option<u32> {
        self.outer.and_then(crate::metadata::SentMeta::way_number)
    }

    /// Whether a timestamp stack rides the outer chain.
    fn has_stack(&self) -> bool {
        #[cfg(feature = "pubsub-ts-stack")]
        {
            self.stack().is_some()
        }
        #[cfg(not(feature = "pubsub-ts-stack"))]
        {
            false
        }
    }
}

/// A Put or a Del with the metadata its publisher gave it, laid out next in `out` from the caller's
/// own text, bytes and metadata: the bytes of the owned builders
/// ([`crate::push_build::build_push_literal_with_meta`] and its aliased and Del twins) once
/// encoded, with no codec message built on a heap (see the equality test). The key is
/// `(mapping_id, suffix)` as [`write_plain_put`] takes it. Each field rides under the build's
/// feature for it, as the owned builders gate them: the timestamp, a Put's encoding, the source
/// info and the attachment in the body, a QoS byte other than the default on the outer chain.
/// What the owned builders refuse is refused with `LengthOutOfRange`, nothing laid out:
/// a key past the protocol's `u16` length, a Put's payload past its `u32` length, and a field
/// past its bound. The timestamp stack a publication starts rides after the QoS.
///
/// Its number rides unless the way it is written for leaves it out ([`crate::metadata::SentMeta`]).
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(always)]
pub fn write_publication<'m>(
    out: &mut Layout<'_>,
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    kind: crate::sample::SampleKind,
    value: &crate::byte_run::RunRef<'_>,
    meta: impl Into<crate::metadata::SentMeta<'m>>,
) -> Result<(), CodecError> {
    write_sent(out, mapping_id, suffix, kind, value, meta.into())
}

/// The one body of [`write_publication`]. Out of line for the reason [`write_plain_put`] is.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(never)]
fn write_sent(
    out: &mut Layout<'_>,
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    kind: crate::sample::SampleKind,
    value: &crate::byte_run::RunRef<'_>,
    sent: crate::metadata::SentMeta<'_>,
) -> Result<(), CodecError> {
    let put = kind == crate::sample::SampleKind::Put;
    lay_push(
        out,
        mapping_id,
        suffix,
        put,
        value,
        sent.whole().qos.unwrap_or(crate::sample::QosLevel::DEFAULT),
        &BodyParts::of(put, sent),
    )
}

/// `meta` as a publication of these parts is sent with it on a way whose frames hold `mtu` bytes:
/// without its number, where the number would cost the way a frame
/// ([`crate::frame_encode::costs_a_frame`]). A way that leaves the number out has its copy told as
/// one of a session that gives none is, so each way judges its own copy alone.
#[cfg(all(
    feature = "group-link-once",
    feature = "storage-profile",
    feature = "alloc"
))]
#[inline(never)]
pub fn numbered_within<'p>(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    kind: crate::sample::SampleKind,
    value: &crate::byte_run::RunRef<'_>,
    meta: &'p crate::metadata::PushMetadata<'p>,
    mtu: usize,
) -> crate::metadata::SentMeta<'p> {
    let Some(number) = meta.way_number else {
        return meta.into();
    };
    let len = publication_len(mapping_id, suffix, kind, value, meta).unwrap_or_else(|| {
        crate::tx_buf::encoded_len(crate::tx_buf::WireWriter::new(&|out: &mut Layout<'_>| {
            write_publication(out, mapping_id, suffix, kind, value, meta)
        }))
    });
    let more = vle_len(u64::from(number)).saturating_add(1);
    if crate::frame_encode::costs_a_frame(len, more, mtu) {
        crate::metadata::SentMeta::unnumbered(meta)
    } else {
        meta.into()
    }
}

/// The bytes of a key's suffix at most: its length is the protocol's `u16`.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const SUFFIX_MAX: usize = u16::MAX as usize;

/// The bytes of an encoding's schema at most: its length is the protocol's `u8`.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const SCHEMA_MAX: usize = u8::MAX as usize;

/// The `T` bit of a Put's and a Del's header: a timestamp follows.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const FLAG_BODY_T: u8 = 0x20;

/// Whether a length is past the protocol's `u32`, the bound of a payload, an attachment and an
/// extension's body.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
fn past_u32(len: usize) -> bool {
    u32::try_from(len).is_err()
}

/// The one layout of a Push of a Put (`put`) or a Del from its parts, each extension written from
/// the field that states it, its `Z` bit set while another is left: the envelope (the key, then
/// the QoS and the timestamp stack) and the body (its header, the timestamp, a Put's encoding, the
/// source info and the attachment, and a Put's payload). `LengthOutOfRange`, with nothing laid
/// out, for a field past its protocol bound: the key's `u16` length, a payload's and an
/// attachment's `u32`, a schema past 255, and for a timestamp whose id names no clock.
///
/// Written by hand until the codec writes a chain's known extensions from typed fields (SCE request
/// SR30), as zenoh-pico's `_z_push_encode` and `_z_push_body_encode` write them; the codec's writer
/// replaces it then (size register step `codec-tx-W`), and the tests that hold these bytes to the
/// owned builders', which are the generated codec's, hold that writer.
// In line, so what lays the body out does not lie under what the envelope was laid out with.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(always)]
fn lay_push(
    out: &mut Layout<'_>,
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    put: bool,
    value: &crate::byte_run::RunRef<'_>,
    qos: crate::sample::QosLevel,
    body: &BodyParts<'_>,
) -> Result<(), CodecError> {
    lay_envelope(out, mapping_id, suffix, put, value, qos, body)?;
    lay_fields(out, put, body);
    if put {
        out.zbuf_run(value);
    }
    Ok(())
}

/// The envelope of the Push [`lay_push`] lays out, and every refusal of the Push.
// Out of line, so the count, the store into a slot and the store in turn are one compiled body.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(never)]
fn lay_envelope(
    out: &mut Layout<'_>,
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&str>,
    put: bool,
    value: &crate::byte_run::RunRef<'_>,
    qos: crate::sample::QosLevel,
    body: &BodyParts<'_>,
) -> Result<(), CodecError> {
    // Every refusal comes before the first byte, so a sink in turn holds nothing of a refused Push,
    // in the order the owned builders refuse them.
    #[cfg(feature = "pubsub-ts-stack")]
    let stack_bytes = body.stack().map(crate::ts_stack::TsStack::encode);
    #[cfg(feature = "pubsub-ts-stack")]
    let stack = stack_bytes.as_deref();
    #[cfg(not(feature = "pubsub-ts-stack"))]
    let stack: Option<&[u8]> = None;
    if suffix.is_some_and(|text| text.len() > SUFFIX_MAX)
        || stack.is_some_and(|stack| past_u32(stack.len()))
        || body.refused(put, value)
    {
        return Err(CodecError::LengthOutOfRange);
    }

    // The envelope: the key in the sender's space (`M`), its suffix when one rides (`N`), then
    // the QoS unless it is the default byte, the timestamp stack and the number.
    let with_qos = qos_rides(qos);
    let mut left = usize::from(with_qos).saturating_add(usize::from(stack.is_some()));
    #[cfg(feature = "group-link-once")]
    {
        left = left.saturating_add(usize::from(body.number().is_some()));
    }
    let mut header = wz_codecs::wire_const::N_MID_PUSH | FLAG_PUSH_M;
    if suffix.is_some() {
        header |= FLAG_PUSH_N;
    }
    out.byte(chained(header, left));
    out.vle(u64::from(mapping_id));
    if let Some(text) = suffix {
        out.zbuf(text.as_bytes());
    }
    if with_qos {
        left = left.saturating_sub(1);
        out.byte(chained(QOS_EXT_HEADER, left));
        out.vle(u64::from(qos.raw));
    }
    #[cfg(feature = "pubsub-ts-stack")]
    if let Some(stack) = stack {
        left = left.saturating_sub(1);
        out.byte(chained(crate::ts_stack::TS_STACK_EXT_HEADER, left));
        out.zbuf(stack);
    }
    #[cfg(feature = "group-link-once")]
    if let Some(number) = body.number() {
        left = left.saturating_sub(1);
        out.byte(chained(crate::way_number::WAY_NUMBER_EXT_HEADER, left));
        out.vle(u64::from(number));
    }
    let _ = left;
    Ok(())
}

/// The body of a Push before a Put's payload: its header, the timestamp, a Put's encoding, the source
/// info and the attachment. The one writer of it, after an envelope `lay_push` wrote, after one a
/// [`PutHead`] kept, and for an entity that keeps it laid ([`lay_put_fields`]), for a body none of
/// them refuses (`BodyParts::refused`).
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(never)]
fn lay_fields(out: &mut Layout<'_>, put: bool, body: &BodyParts<'_>) {
    #[cfg(feature = "pubsub-source-info")]
    let source_info = body.source_info;
    #[cfg(not(feature = "pubsub-source-info"))]
    let source_info: Option<&crate::sample::SourceInfo> = None;
    // A Del carries no encoding.
    let encoding = body.encoding.filter(|_| put);
    let mut left =
        usize::from(source_info.is_some()).saturating_add(usize::from(body.attachment.is_some()));
    let mut header = if put { PUT_HEADER } else { DEL_HEADER };
    if body.timestamp.is_some() {
        header |= FLAG_BODY_T;
    }
    if encoding.is_some() {
        header |= wz_codecs::wire_const::FLAG_Z_PUT_E;
    }
    out.byte(chained(header, left));
    if let Some(stamp) = body.timestamp {
        out.vle(stamp.time);
        out.zbuf(stamp.zid_prefix());
    }
    if let Some(encoding) = encoding {
        // The id's low bit is the schema's flag.
        out.vle(u64::from(
            (encoding.packed_id & !1) | u32::from(encoding.schema.is_some()),
        ));
        if let Some(schema) = encoding.schema {
            out.zbuf(schema);
        }
    }
    if let Some(info) = source_info {
        left = left.saturating_sub(1);
        out.byte(chained(crate::ext_header::body_eid::SOURCE_INFO, left));
        out.source(info);
    }
    // The attachment is last, under the id of the arm it rides.
    if let Some((id, bytes)) = body.attachment {
        out.byte(crate::ext_header::EXT_ENC_ZBUF | id);
        out.zbuf(bytes);
    }
}

/// Name the key of the Push whose `len` bytes begin `out`, which names it by an id alone, by its whole
/// `text` instead, the bytes [`write_plain_put`] and [`write_publication`] write for a literal: how
/// many they are, or `None`, the bytes then of no use, where `out` has no room for them, the Push
/// names a suffix, or the text is past the protocol's bound.
#[cfg(all(
    feature = "session-unicast",
    feature = "storage-profile",
    feature = "alloc"
))]
pub(crate) fn name_whole(out: &mut [u8], len: usize, text: &str) -> Option<usize> {
    let header = *out.first()?;
    if header & FLAG_PUSH_N != 0 || text.len() > SUFFIX_MAX {
        return None;
    }
    let id_ends = out.get(1..len)?.iter().position(|byte| byte & 0x80 == 0)?;
    // Past the header and the id.
    let rest = id_ends.saturating_add(2);
    let head = whole_name_len(text);
    let whole = len.saturating_sub(rest).saturating_add(head);
    if whole > out.len() {
        return None;
    }
    out.copy_within(rest..len, head);
    crate::tx_buf::over_slice(out.get_mut(..head)?, |out| {
        out.byte(header | FLAG_PUSH_N);
        out.vle(0);
        out.zbuf(text.as_bytes());
        Ok(())
    })
    .ok()?;
    Some(whole)
}

/// The bytes of a Push's header and of its key named by its whole `text`.
#[cfg(all(
    feature = "session-unicast",
    feature = "storage-profile",
    feature = "alloc"
))]
pub(crate) fn whole_name_len(text: &str) -> usize {
    vle_len(text.len() as u64)
        .saturating_add(text.len())
        .saturating_add(2)
}

/// Whether a write may be sent of its body's bytes alone ([`KeptBody::Laid`]): not in a build whose
/// links judge a write or count it, which read its fields.
///
/// [`KeptBody::Laid`]: crate::publish_options::KeptBody::Laid
pub const SENDS_LAID_BODIES: bool = cfg!(not(any(wz_egress_gate, feature = "transport-stats")));

/// The bytes [`lay_put_fields`] writes at most beside its encoding's schema and its attachment: the header; an encoding's id and its schema's length; the source's
/// extension header, its length, its flags, a zid, an entity id and a sequence number; and the
/// attachment's extension header and its length.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
pub const PUT_FIELDS_MAX: usize = 1 + (5 + 2) + (1 + 1 + 1 + 16 + 5 + 5) + (1 + 5);

/// Where [`lay_put_fields`] laid a body: how many bytes, and where its encoding's schema starts among
/// them, zero for a body with none. An attachment is the last of them.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaidFields {
    pub len: usize,
    pub schema_at: usize,
}

/// Lay the body of a Put with `body`'s fields into `into`, all of it before the payload's length, for
/// an entity whose puts copy it ([`KeptBody::Laid`]) and which reads its schema and its attachment
/// back from there. `None` for a body with a timestamp, which is each put's own, for a field past its
/// bound, as [`write_publication`] refuses it, for one of those two that the build writes none of, and
/// where `into` has no room for them.
///
/// [`KeptBody::Laid`]: crate::publish_options::KeptBody::Laid
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
pub fn lay_put_fields(
    into: &mut [u8],
    body: &crate::publish_options::WriteBody<'_>,
) -> Option<LaidFields> {
    let parts = BodyParts::of_write(body);
    if body.timestamp.is_some()
        || parts.refused(true, &crate::byte_run::RunRef::EMPTY)
        || parts.encoding.is_some() != body.encoding.is_some_and(|encoding| !encoding.is_default())
        || parts.attachment.is_some() != body.attachment.is_some()
    {
        return None;
    }
    let mut out = Layout::window(into);
    lay_fields(&mut out, true, &parts);
    // After the header, the encoding's id and its schema's length.
    let schema_at = parts.encoding.and_then(|encoding| {
        let schema = vle_len(encoding.schema?.len() as u64);
        let id = vle_len(u64::from(encoding.packed_id | 1));
        Some(schema.saturating_add(id).saturating_add(1))
    });
    Some(LaidFields {
        len: out.stored().ok()?,
        schema_at: schema_at.unwrap_or(0),
    })
}

#[cfg(all(test, feature = "storage-profile", feature = "alloc"))]
std::thread_local! {
    /// How many times [`write_plain_put`] ran on this thread: what a test of how often a Put is
    /// written counts, here and in `session_actions`'s lent frame tests.
    pub(crate) static WRITER_RUNS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    /// How many Puts a [`PutHead`] laid in one run on this thread.
    pub(crate) static HEAD_RUNS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The bytes of a plain Put on a key a declaration names whole, up to the payload's length: what
/// [`write_plain_put`] writes before that length for `(mapping_id, None, qos)`, made once, when a
/// publisher's plain way is stated, and anew for a write that states levels of its own
/// (`Self::laid`), so a put copies the head and writes only the length and the payload, and a write
/// with fields in its body copies all of the head but its last byte, the Put's header, and writes
/// the body. The room is the longest such head: the header, a three-byte id, the QoS extension's
/// header and its two-byte value, and the Put's header.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PutHead {
    bytes: [u8; PUT_HEAD_ROOM],
    len: u8,
    id: crate::wire_id::ExprId,
    qos: crate::sample::QosLevel,
}

/// A publisher's head judged once to write every plain Put on its key over a link
/// (`PushParts::kept_head`), which each send of such a Put writes as it is (`send_kept`), its form
/// not asked again. Made in this crate alone, where the form is judged.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeptHead(pub(crate) PutHead);

#[cfg(all(feature = "storage-profile", feature = "alloc"))]
impl KeptHead {
    /// This head for a Put that states the QoS byte `qos` of its own, `None` for one that states
    /// none: on the same declaration, laid by the one layout every head is. It stays a head judged:
    /// what the judgement reads of the QoS is that the head carries the Put's.
    #[must_use]
    pub fn riding(self, qos: Option<crate::sample::QosLevel>) -> Self {
        let qos = qos.unwrap_or(crate::sample::QosLevel::DEFAULT);
        Self(PutHead::laid(self.0.id, qos))
    }
}

/// The room of a [`PutHead`].
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const PUT_HEAD_ROOM: usize = 8;

// Every part at its longest fits: the header, the id, the QoS extension's header and its value, and
// the Put's header.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const _: () = assert!(
    3 + (short_vle(crate::wire_id::ExprId::MAX).1 + short_vle(0xff).1) as usize == PUT_HEAD_ROOM
);

/// A head's bytes joined in a word, the first the lowest, and how many they are.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[derive(Clone, Copy)]
struct HeadWord {
    bytes: u64,
    len: u8,
}

#[cfg(all(feature = "storage-profile", feature = "alloc"))]
impl HeadWord {
    const EMPTY: Self = Self { bytes: 0, len: 0 };

    /// These and after them the `len` bytes of `value`.
    #[inline(always)]
    fn then(self, (value, len): (u32, u8)) -> Self {
        let at = u32::from(self.len).wrapping_mul(u8::BITS);
        Self {
            bytes: self.bytes | u64::from(value).wrapping_shl(at),
            len: self.len.wrapping_add(len),
        }
    }
}

/// `value` as a VLE, its bytes joined in a word the first the lowest, and how many they are.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
#[inline(always)]
const fn short_vle(value: u16) -> (u32, u8) {
    let value = value as u32;
    let low = value & 0x7f;
    let middle = (value >> 7 & 0x7f) << 8;
    match value {
        0..=0x7f => (value, 1),
        0x80..=0x3fff => (low | 0x80 | middle, 2),
        _ => (low | 0x80 | middle | 0x8000 | value >> 14 << 16, 3),
    }
}

/// The first payload length whose VLE takes three bytes, which a [`PutHead`] lays apart from its
/// word.
#[cfg(all(feature = "storage-profile", feature = "alloc"))]
const PUT_RUN_MAX: usize = 1 << 14;

#[cfg(all(feature = "storage-profile", feature = "alloc"))]
impl PutHead {
    /// The head of a plain Put on declaration `mapping_id` with `qos`; `None` for the id `0`,
    /// which is the literal key, whose text a head does not hold.
    pub fn new(mapping_id: crate::wire_id::ExprId, qos: crate::sample::QosLevel) -> Option<Self> {
        (mapping_id != 0).then(|| Self::laid(mapping_id, qos))
    }

    /// The head of a plain Put on `key` with `qos`: `None` for a key an id does not name whole,
    /// whose text, or the rest of it after the id, a head does not hold.
    pub fn on(key: crate::wire_key::WireKey<'_>, qos: crate::sample::QosLevel) -> Option<Self> {
        match key {
            crate::wire_key::WireKey::Id(id) => Self::new(id.get(), qos),
            _ => None,
        }
    }

    /// [`Self::new`] for a declaration's id: the bytes `lay_push` lays before the length of a Put
    /// with no field in its body, joined in one word, as each write that states levels of its own
    /// makes its head anew. The word is the longest head's, eight bytes.
    // Out of line: a Put of its entity's own QoS, which is sent the head as kept, holds none of it.
    #[inline(never)]
    fn laid(mapping_id: crate::wire_id::ExprId, qos: crate::sample::QosLevel) -> Self {
        // A byte that rides no extension is sent as the default one, which is what the send then
        // reads its congestion control and conduit from.
        let qos = if qos_rides(qos) {
            qos
        } else {
            crate::sample::QosLevel::DEFAULT
        };
        let rides = qos_rides(qos);
        let header = chained(
            wz_codecs::wire_const::N_MID_PUSH | FLAG_PUSH_M,
            usize::from(rides),
        );
        let mut head = HeadWord::EMPTY
            .then((u32::from(header), 1))
            .then(short_vle(mapping_id));
        if rides {
            head = head
                .then((u32::from(QOS_EXT_HEADER), 1))
                .then(short_vle(u16::from(qos.raw)));
        }
        let HeadWord { bytes, len } = head.then((u32::from(PUT_HEADER), 1));
        Self {
            bytes: bytes.to_le_bytes(),
            len,
            id: mapping_id,
            qos,
        }
    }

    /// The head's bytes as one word and how many of them are the head's, for a holder that keeps a
    /// head in words ([`Self::of_words`]).
    pub(crate) fn words(&self) -> (u64, u8) {
        (u64::from_ne_bytes(self.bytes), self.len)
    }

    /// The head [`Self::words`], [`Self::id`] and [`Self::qos`] read, made again.
    #[inline(always)]
    pub(crate) fn of_words(
        bytes: u64,
        len: u8,
        id: crate::wire_id::ExprId,
        qos: crate::sample::QosLevel,
    ) -> Self {
        Self {
            bytes: bytes.to_ne_bytes(),
            len,
            id,
            qos,
        }
    }

    /// The declaration the head names its key by.
    pub fn id(&self) -> crate::wire_id::ExprId {
        self.id
    }

    /// The QoS byte of the Put, the default one when it carries none.
    pub fn qos(&self) -> crate::sample::QosLevel {
        self.qos
    }

    /// The bytes [`Self::write`] writes for `value`.
    pub fn len_with(&self, value: &crate::byte_run::RunRef<'_>) -> usize {
        let len = value.len();
        usize::from(self.len)
            .saturating_add(vle_len(len as u64))
            .saturating_add(len)
    }

    /// The Put carrying `value` next in `out`: the head, the payload's length and the payload in one
    /// run, whose room is asked for once, the bytes [`write_plain_put`] writes for the head's key and
    /// QoS. A window with less room refuses it. A payload past the protocol's `u32` length is
    /// refused with `LengthOutOfRange` before a byte is written, as that writer refuses it.
    #[inline(always)]
    pub fn write(
        &self,
        out: &mut Layout<'_>,
        value: &crate::byte_run::RunRef<'_>,
    ) -> Result<(), CodecError> {
        if value.flat().is_some_and(|flat| self.write_run(out, flat)) {
            return Ok(());
        }
        // A payload of pieces, a Put shorter than the head's word or past two bytes of length, and
        // a sink, which is handed each store.
        write_plain_put(out, self.id, None, value, self.qos)
    }

    /// The Put or the Del `body` says next in `out`: the envelope the head keeps and the body
    /// [`write_publication`] writes for the same fields, by the same writer, so the bytes are that
    /// writer's for the head's key and QoS. A field past its bound is refused with
    /// `LengthOutOfRange` before a byte is written, as that writer refuses it.
    #[inline(never)]
    pub fn write_body(
        &self,
        out: &mut Layout<'_>,
        value: &crate::byte_run::RunRef<'_>,
        body: &crate::publish_options::WriteBody<'_>,
    ) -> Result<(), CodecError> {
        let put = body.kind == crate::sample::SampleKind::Put;
        let body = BodyParts::of_write(body);
        if body.refused(put, value) {
            return Err(CodecError::LengthOutOfRange);
        }
        // The head's last byte is the header of a Put with no field, in whose place the body's own
        // is written.
        self.write_envelope(out);
        lay_fields(out, put, &body);
        if put {
            out.zbuf_run(value);
        }
        Ok(())
    }

    /// The Put whose body was laid before as `laid` ([`lay_put_fields`]) next in `out`: the
    /// envelope, that body, and the payload with its length. A payload past the protocol's `u32`
    /// length is refused with `LengthOutOfRange` before a byte is written.
    pub fn write_laid(
        &self,
        out: &mut Layout<'_>,
        laid: &[u8],
        value: &crate::byte_run::RunRef<'_>,
    ) -> Result<(), CodecError> {
        if past_u32(value.len()) {
            return Err(CodecError::LengthOutOfRange);
        }
        self.write_envelope(out);
        out.bytes(laid);
        out.zbuf_run(value);
        Ok(())
    }

    /// The bytes [`Self::write_laid`] writes for `laid` and `value`.
    pub fn len_laid(&self, laid: &[u8], value: &crate::byte_run::RunRef<'_>) -> usize {
        // The laid body's header is in the place of the head's last byte.
        self.len_with(value)
            .saturating_add(laid.len())
            .saturating_sub(1)
    }

    /// The bytes before a Put's body, which are the head without its last byte.
    #[inline(always)]
    fn write_envelope(&self, out: &mut Layout<'_>) {
        let envelope = usize::from(self.len).saturating_sub(1);
        out.bytes(self.bytes.get(..envelope).unwrap_or_default());
    }

    /// The Put carrying `flat` in one run of the window: the head and a length of one or two VLE
    /// bytes as one word, stored whole, and the payload over what of the word is past them. Whether
    /// the layout is answered: not where the length does not fit the word beside the head, where the
    /// Put is shorter than the word, and where the layout is a sink. A layout that would keep nothing
    /// of the Put, a count or a window too short for it, is told its length ([`Layout::passes`]).
    #[inline(always)]
    fn write_run(&self, out: &mut Layout<'_>, flat: &[u8]) -> bool {
        let head_len = usize::from(self.len);
        let len = flat.len();
        let (length, length_len) = if len < 0x80 {
            (len, 1)
        } else {
            (
                (len & 0x7f) | 0x80 | (len.wrapping_shr(7).wrapping_shl(8)),
                2,
            )
        };
        let front_len = head_len.saturating_add(length_len);
        let size = front_len.saturating_add(len);
        if len >= PUT_RUN_MAX || front_len > PUT_HEAD_ROOM || size < PUT_HEAD_ROOM {
            return false;
        }
        let Some(run) = out.run(size) else {
            return out.passes(size);
        };
        #[cfg(test)]
        HEAD_RUNS.with(|runs| runs.set(runs.get().saturating_add(1)));
        let word = u64::from_le_bytes(self.bytes)
            | (length as u64).wrapping_shl(u32::from(self.len).wrapping_mul(8));
        if let Some(front) = run.first_chunk_mut() {
            *front = word.to_le_bytes();
        }
        if let Some(to) = run.get_mut(front_len..) {
            if to.len() == flat.len() {
                to.copy_from_slice(flat);
            }
        }
        true
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::push_build::build_push_literal;

    /// The write of an entity that carries what `meta` does after its key.
    #[cfg(feature = "storage-profile")]
    fn write_of<'a>(
        kind: crate::sample::SampleKind,
        meta: &crate::metadata::PushMetadata<'a>,
    ) -> crate::publish_options::WriteBody<'a> {
        crate::publish_options::WriteBody {
            kind,
            timestamp: meta.timestamp.cloned(),
            encoding: meta.encoding,
            source_info: meta.source_info.cloned(),
            attachment: meta.attachment,
        }
    }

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
                    crate::tx_buf::over_vec(&mut want, |out| {
                        write_plain_put(out, id, None, &crate::byte_run::RunRef::of(payload), qos)
                    })
                    .expect("a Vec grows");
                    let mut got = alloc::vec::Vec::new();
                    crate::tx_buf::over_vec(&mut got, |out| {
                        head.write(out, &crate::byte_run::RunRef::of(payload))
                    })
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

    /// A Push named by an id, named by its whole text where it lies, is the bytes the direct writer
    /// writes for the literal: for ids of every VLE width and texts of one and two bytes of length;
    /// one the room is a byte short for, and one that names a suffix, are refused. Turned red by an
    /// id's bytes left behind, or by a header without its `N` flag.
    #[cfg(all(feature = "session-unicast", feature = "storage-profile"))]
    #[test]
    fn a_push_named_whole_where_it_lies_is_the_literals_bytes() {
        let value = crate::byte_run::RunRef::of(&[7u8; 40]);
        let long = "k".repeat(200);
        for raw in [0x1a_u8, crate::sample::QosLevel::DEFAULT.raw] {
            let qos = crate::sample::QosLevel::from_raw(raw);
            let write = |out: &mut [u8], id, suffix: Option<&str>| {
                crate::tx_buf::over_slice(out, |out| write_plain_put(out, id, suffix, &value, qos))
                    .expect("it fits")
            };
            for id in [1u16, 127, 128, 16_384, 65_535] {
                for text in ["a", "home/room", long.as_str()] {
                    let mut want = [0u8; 300];
                    let whole = write(&mut want, 0, Some(text));
                    let mut got = [0u8; 300];
                    let len = write(&mut got, id, None);
                    let mut short = got;
                    assert_eq!(name_whole(&mut got, len, text), Some(whole), "id {id}");
                    assert_eq!(got.get(..whole), want.get(..whole), "id {id}, {text}");
                    let room = short.get_mut(..whole - 1).expect("shorter than the room");
                    assert_eq!(name_whole(room, len, text), None, "a byte short");
                }
            }
            let mut suffixed = [0u8; 300];
            let len = write(&mut suffixed, 9, Some("tail"));
            assert_eq!(name_whole(&mut suffixed, len, "a"), None, "a suffix");
        }
    }

    /// A Put laid from its head into a window is what the direct writer lays there, and a window one
    /// byte short is refused with none of it: for the ids and QoS bytes a head differs by, and each
    /// payload length up to the first of two VLE bytes and beside the first of three, in one slice
    /// and in two. Turned red by a front word that covers a payload byte, a length laid beside the head's last byte, or a
    /// front laid before the room of the whole Put is asked for.
    #[test]
    fn a_put_laid_from_its_head_fills_its_window_or_leaves_it() {
        use crate::byte_run::{Pieces, Rest, RunRef};
        let bytes: alloc::vec::Vec<u8> = (0..16_384u32).map(|n| (n % 251) as u8 + 1).collect();
        let mut compared = 0usize;
        for id in [1u16, 127, 128, 16_384, 65_535] {
            for raw in [0x05u8, 0x1a, 0xff, crate::sample::QosLevel::DEFAULT.raw] {
                let qos = crate::sample::QosLevel::from_raw(raw);
                let head = PutHead::new(id, qos).expect("an id that is not the literal's");
                for len in (0..=130).chain([300, 16_383, 16_384]) {
                    let payload = &bytes[..len];
                    let (first, second) = payload.split_at(len / 3);
                    let pieces = Pieces(core::slice::from_ref(&second));
                    let rest = Rest::walked(&pieces);
                    let split = RunRef::along(first, &rest).expect("a put's run lends its rest");
                    let whole = RunRef::of(payload);
                    let mut want = alloc::vec![0u8; head.len_with(&whole)];
                    let laid = crate::tx_buf::over_slice(&mut want, |out| {
                        write_plain_put(out, id, None, &whole, qos)
                    });
                    assert_eq!(laid, Ok(want.len()), "the direct writer's");
                    for value in [&whole, &split] {
                        let ran = HEAD_RUNS.with(core::cell::Cell::get);
                        let mut got = alloc::vec![0u8; want.len()];
                        let laid =
                            crate::tx_buf::over_slice(&mut got, |out| head.write(out, value));
                        assert_eq!(laid, Ok(want.len()));
                        assert_eq!(got, want, "id {id} qos {raw:#04x} {len} payload bytes");
                        let mut roomy = alloc::vec![0u8; want.len() + 9];
                        let laid =
                            crate::tx_buf::over_slice(&mut roomy, |out| head.write(out, value));
                        assert_eq!(laid, Ok(want.len()));
                        assert_eq!(roomy[..want.len()], want[..], "in a longer window");
                        assert_eq!(roomy[want.len()..], [0; 9], "nothing after the Put");
                        let mut short = alloc::vec![0u8; want.len() - 1];
                        let laid =
                            crate::tx_buf::over_slice(&mut short, |out| head.write(out, value));
                        assert_eq!(laid, Err(CodecError::BufferOverflow));
                        assert!(
                            HEAD_RUNS.with(core::cell::Cell::get) == ran
                                || short.iter().all(|byte| *byte == 0),
                            "none of a put laid in one run"
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 5 * 4 * 134 * 2);
    }

    /// A layout that would keep nothing of a Put its head lays in one run is told its length, and
    /// neither writer runs: a window one byte short, which is refused with nothing laid, and a count.
    /// A Put of pieces, and one shorter than the head's word, are the direct writer's to refuse and
    /// to count, and a sink is written each byte. Turned red by a refusal that lays a long Put out to
    /// count it, whose answer is the same and which every full batch pays.
    #[test]
    fn a_put_no_layout_keeps_is_not_laid_out() {
        use crate::byte_run::{Pieces, Rest, RunRef};
        let bytes = [0x5au8; 1024];
        let qos = crate::sample::QosLevel::DEFAULT;
        let head = PutHead::new(1, qos).expect("a declared key");
        let (first, second) = bytes.split_at(8);
        let pieces = Pieces(core::slice::from_ref(&second));
        let rest = Rest::walked(&pieces);
        let split = RunRef::along(first, &rest).expect("a put's run lends its rest");
        let ran = || (WRITER_RUNS.with(|n| n.get()), HEAD_RUNS.with(|n| n.get()));
        for (value, direct) in [
            (&RunRef::of(&bytes), 0),
            (&RunRef::of(&bytes[..1]), 1),
            (&split, 1),
        ] {
            let len = head.len_with(value);
            let before = ran();
            let mut short = alloc::vec![0u8; len - 1];
            assert_eq!(
                crate::tx_buf::over_slice(&mut short, |out| head.write(out, value)),
                Err(CodecError::BufferOverflow)
            );
            assert_eq!(ran(), (before.0 + direct, before.1), "a short window");
            if direct == 0 {
                assert!(short.iter().all(|byte| *byte == 0), "nothing laid");
            }
            let before = ran();
            let mut count = Layout::count();
            assert_eq!(head.write(&mut count, value), Ok(()));
            assert_eq!(count.counted(), len);
            assert_eq!(ran(), (before.0 + direct, before.1), "a count");
            let before = ran();
            let mut in_turn = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut in_turn, |out| head.write(out, value))
                .expect("a Vec grows");
            assert_eq!(ran(), (before.0 + 1, before.1), "a sink is written the Put");
            let mut plain = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut plain, |out| write_plain_put(out, 1, None, value, qos))
                .expect("a Vec grows");
            assert_eq!(in_turn, plain, "each of its bytes");
        }
    }

    /// A window too short for a Put counts it as the direct writer does, whatever lies in the
    /// window before it: the bytes laid out so far come to the same, and each refuses. Turned red
    /// by a refusal that counts the payload alone, or the bytes past the window's end alone.
    #[test]
    fn a_put_past_its_window_is_counted_as_the_direct_writer_counts_it() {
        use crate::byte_run::{Pieces, Rest, RunRef};
        use sce_forge_runtime::codec::SceSink;
        let bytes = [0x5au8; 200];
        let qos = crate::sample::QosLevel::DEFAULT;
        let head = PutHead::new(1, qos).expect("a declared key");
        let (first, second) = bytes.split_at(8);
        let pieces = Pieces(core::slice::from_ref(&second));
        let rest = Rest::walked(&pieces);
        let split = RunRef::along(first, &rest).expect("a put's run lends its rest");
        for value in [&RunRef::of(&bytes), &split] {
            let len = head.len_with(value);
            let laid = |headed: bool, room: usize| {
                let mut window = alloc::vec![0u8; room];
                let mut out = Layout::window(&mut window);
                out.byte(0x11);
                let answer = if headed {
                    head.write(&mut out, value)
                } else {
                    write_plain_put(&mut out, 1, None, value, qos)
                };
                (answer, out.position(), out.stored())
            };
            for room in 1..=len {
                let refused = (Ok(()), 1 + len, Err(CodecError::BufferOverflow));
                assert_eq!(laid(false, room), refused, "CONTROL: {room} of {len}");
                assert_eq!(laid(true, room), refused, "{room} of {len}");
            }
        }
    }

    /// A payload past the protocol's `u32` length is refused with `LengthOutOfRange` by a window
    /// too short for it, a count and a sink, as the direct writer refuses it, and none is told a
    /// length. Turned red by a layout told the length before the length is judged.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_payload_past_the_protocols_length_is_refused_before_it_is_counted() {
        use crate::byte_run::{Pieces, Rest, RunRef};
        // One block handed again and again: a payload longer than the test takes memory for.
        let block = alloc::vec![0u8; 1 << 20];
        let blocks = alloc::vec![block.as_slice(); 1 << 12];
        let pieces = Pieces(&blocks);
        let rest = Rest::walked(&pieces);
        let value = RunRef::along(b"v", &rest).expect("a put's run lends its rest");
        assert!(u32::try_from(value.len()).is_err(), "CONTROL: past a u32");
        let head = PutHead::new(1, crate::sample::QosLevel::DEFAULT).expect("a declared key");
        let mut short = [0u8; 16];
        let mut stores = 0usize;
        let mut on = |_: &[u8]| {
            stores += 1;
            Ok(())
        };
        for mut out in [
            Layout::window(&mut short),
            Layout::count(),
            Layout::in_turn(crate::tx_buf::InTurn::new(&mut on)),
        ] {
            assert_eq!(
                head.write(&mut out, &value),
                Err(CodecError::LengthOutOfRange)
            );
            assert_eq!(out.counted(), 0, "told no length");
        }
        assert_eq!(short, [0; 16]);
        assert_eq!(stores, 0);
    }

    /// The one run reaches from a put as long as its word to a front that fills it: a byte shorter,
    /// or a front a byte longer, is the direct writer's. Turned red by either bound moved, which
    /// leaves the bytes the same.
    #[cfg(feature = "pubsub-qos")]
    #[test]
    fn a_heads_one_run_starts_and_ends_with_its_word() {
        use crate::byte_run::RunRef;
        let bytes = [0x5au8; 128];
        // The id, the QoS byte, the head's length, and what the direct writer runs for a payload.
        for (id, raw, head_len, len, direct) in [
            (
                1u16,
                crate::sample::QosLevel::DEFAULT.raw,
                3u8,
                3usize,
                1usize,
            ),
            (1, crate::sample::QosLevel::DEFAULT.raw, 3, 4, 0),
            (128, 0x1a, 6, 128, 0),
            (65_535, 0x1a, 7, 127, 0),
            (65_535, 0x1a, 7, 128, 1),
        ] {
            let head = PutHead::new(id, crate::sample::QosLevel::from_raw(raw))
                .expect("an id that is not the literal's");
            assert_eq!(head.len, head_len, "the head of id {id}, qos {raw:#04x}");
            let value = RunRef::of(&bytes[..len]);
            let mut out = alloc::vec![0u8; head.len_with(&value)];
            let before = WRITER_RUNS.with(core::cell::Cell::get);
            let laid = crate::tx_buf::over_slice(&mut out, |out| head.write(out, &value));
            assert_eq!(laid, Ok(out.len()));
            let ran = WRITER_RUNS.with(core::cell::Cell::get) - before;
            assert_eq!(ran, direct, "id {id}, qos {raw:#04x}, {len} payload bytes");
        }
    }

    /// A flat payload goes down behind its head in one run, with no run of the direct writer, to the
    /// last length of two VLE bytes; the first of three, and a payload of pieces, are the direct
    /// writer's. Turned red by a run that ends at a shorter length, whose bytes are the same and
    /// which only makes every longer put dearer.
    #[test]
    fn a_flat_payload_goes_down_in_one_run_to_the_last_two_byte_length() {
        use crate::byte_run::{Pieces, Rest, RunRef};
        let bytes = alloc::vec![0x5au8; PUT_RUN_MAX];
        let head = PutHead::new(1, crate::sample::QosLevel::DEFAULT).expect("a declared key");
        let direct = |value: &RunRef<'_>| {
            let runs = || WRITER_RUNS.with(core::cell::Cell::get);
            let mut out = alloc::vec![0u8; head.len_with(value)];
            let before = runs();
            let laid = crate::tx_buf::over_slice(&mut out, |out| head.write(out, value));
            assert_eq!(laid, Ok(out.len()));
            runs() - before
        };
        for len in [8, 64, 127, 128, 1024, PUT_RUN_MAX - 1] {
            assert_eq!(direct(&RunRef::of(&bytes[..len])), 0, "{len} bytes");
        }
        assert_eq!(
            direct(&RunRef::of(&bytes)),
            1,
            "a length of three VLE bytes"
        );
        let (first, second) = bytes[..1024].split_at(8);
        let pieces = Pieces(core::slice::from_ref(&second));
        let rest = Rest::walked(&pieces);
        let split = RunRef::along(first, &rest).expect("a put's run lends its rest");
        assert_eq!(direct(&split), 1, "a payload of pieces");
    }

    /// A key has a head where an id names it whole, and that id's: neither the literal nor a key
    /// with a rest after its id has one. Turned red by a head made for a key it does not say whole
    /// (`PutHead::on`).
    #[test]
    fn a_key_an_id_names_whole_alone_has_a_head() {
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
        let head = PutHead::on(under("demo/x", 7, "demo/x"), qos);
        assert_eq!(head, PutHead::new(7, qos), "by its declaration");
        assert_eq!(
            PutHead::on(under("demo/x/y", 7, "demo/x"), qos),
            None,
            "a suffix after it"
        );
        let literal = crate::named_key::NamedKey::literal("demo/x").expect("a key");
        assert_eq!(PutHead::on(literal.wire(), qos), None, "the literal");
    }

    /// A kept head laid for a Put's own QoS writes what the direct writer writes for the head's
    /// declaration and that QoS, and what the default one takes for a Put that states none, whatever
    /// the QoS it was kept with. Turned red by a head that keeps a byte of the QoS it was kept with,
    /// or that names another declaration.
    #[test]
    fn a_kept_head_rides_by_a_puts_own_qos() {
        use crate::sample::QosLevel;
        let written = |lay: &dyn Fn(&mut Layout<'_>) -> Result<(), CodecError>| {
            let mut bytes = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut bytes, lay).expect("a Vec grows");
            bytes
        };
        let payload = crate::byte_run::RunRef::of(b"payload");
        for id in [1u16, 127, 128, 16_384, 65_535] {
            for kept in [0x05u8, 0x1a, QosLevel::DEFAULT.raw] {
                let kept = PutHead::new(id, QosLevel::from_raw(kept)).map(KeptHead);
                let kept = kept.expect("an id that is not the literal's");
                for own in (0..=u8::MAX)
                    .map(QosLevel::from_raw)
                    .map(Some)
                    .chain([None])
                {
                    let head = kept.riding(own);
                    let qos = own.unwrap_or(QosLevel::DEFAULT);
                    assert_eq!(
                        written(&|out| head.0.write(out, &payload).map(|_| ())),
                        written(&|out| write_plain_put(out, id, None, &payload, qos)),
                        "id {id}, kept as {kept:?}, ridden by {own:?}"
                    );
                }
            }
        }
    }

    /// A Put sent with its body's bytes laid before is the Put its fields make, over any head, and
    /// says its own length; the schema and the attachment are read back where they were laid, and
    /// the longest fields fit the room their most is. Turned red by a header the laid body does not
    /// start with, by a length that counts the head's last byte, by a schema looked for elsewhere, or
    /// by a most short of a field.
    #[test]
    fn a_put_of_a_laid_body_is_the_put_of_its_fields() {
        use crate::publish_options::WriteBody;
        use crate::sample::{EncodingRef, QosLevel, SampleKind, SourceInfo};
        let none = WriteBody::of_kind(SampleKind::Put);
        let schema = [b's'; SCHEMA_MAX];
        let attachment = [b'a'; 200];
        let typed = |packed_id, schema| Some(EncodingRef { packed_id, schema });
        let source = Some(SourceInfo::new(&[7; 16], u32::MAX, u32::MAX));
        let bodies = [
            none.clone(),
            WriteBody {
                encoding: typed(6, None),
                ..none.clone()
            },
            WriteBody {
                encoding: typed(u32::MAX, Some(&schema[..])),
                source_info: source.clone(),
                attachment: Some(&attachment),
                ..none.clone()
            },
            WriteBody {
                encoding: typed(9, Some(b"x")),
                ..none.clone()
            },
            WriteBody {
                source_info: source,
                ..none.clone()
            },
            WriteBody {
                attachment: Some(b""),
                ..none.clone()
            },
        ];
        for body in &bodies {
            let kept = BodyParts::of_write(body);
            let writes_all = kept.encoding.is_some() == body.encoding.is_some()
                && kept.attachment.is_some() == body.attachment.is_some();
            let bytes = body.encoding.and_then(|encoding| encoding.schema);
            let most = PUT_FIELDS_MAX
                + bytes.map_or(0, <[u8]>::len)
                + body.attachment.map_or(0, <[u8]>::len);
            let mut room = alloc::vec![0u8; most];
            let laid = lay_put_fields(&mut room, body);
            assert_eq!(laid.is_some(), writes_all, "{body:?}");
            let Some(laid) = laid else { continue };
            if let Some(schema) = bytes {
                assert_eq!(&room[laid.schema_at..][..schema.len()], schema, "{body:?}");
            }
            let run = &room[..laid.len];
            assert!(run.ends_with(body.attachment.unwrap_or_default()));
            for qos in [QosLevel::DEFAULT, QosLevel::from_raw(0x1a)] {
                let head = PutHead::new(300, qos).expect("a declared id");
                for payload in [&b""[..], &[1; 300]] {
                    let value = crate::byte_run::RunRef::of(payload);
                    let written = |lay: &dyn Fn(&mut Layout<'_>) -> Result<(), CodecError>| {
                        let mut bytes = alloc::vec::Vec::new();
                        crate::tx_buf::over_vec(&mut bytes, lay).expect("a Vec grows");
                        bytes
                    };
                    let whole = written(&|out| head.write_laid(out, run, &value));
                    let said = written(&|out| head.write_body(out, &value, body));
                    assert_eq!(whole, said, "{body:?}");
                    assert_eq!(head.len_laid(run, &value), whole.len(), "{body:?}");
                }
            }
        }
    }

    /// A Put that states the default encoding, id 0 with no schema, is the bytes of one that states
    /// none, from its parts, from the owned builders and from a body laid before; one whose id or
    /// schema is another than the default's is not (CONTROL). Turned red by a field written for the
    /// default, which zenoh and zenoh-pico leave out of a message.
    #[test]
    fn a_put_of_the_default_encoding_is_the_put_that_states_none() {
        use crate::metadata::PushMetadata;
        use crate::publish_options::WriteBody;
        use crate::push_build::build_push_aliased_with_meta;
        use crate::sample::{EncodingRef, SampleKind};
        let bytes = |encoding: Option<EncodingRef<'_>>| {
            let meta = PushMetadata {
                encoding,
                ..PushMetadata::default()
            };
            let value = crate::byte_run::RunRef::of(b"v");
            let mut lent = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut lent, |out| {
                write_publication(out, 5, None, SampleKind::Put, &value, &meta)
            })
            .expect("a Vec grows");
            let owned = build_push_aliased_with_meta(5, None, b"v", &meta)
                .expect("within the bounds")
                .try_as_borrowed()
                .expect("the owned Push has a view")
                .encode_to_vec();
            let body = WriteBody {
                encoding,
                ..WriteBody::of_kind(SampleKind::Put)
            };
            let mut room = [0u8; PUT_FIELDS_MAX + 1];
            let laid = lay_put_fields(&mut room, &body).map(|laid| room[..laid.len].to_vec());
            (lent, owned, laid)
        };
        let typed = |packed_id, schema| Some(EncodingRef { packed_id, schema });
        let none = bytes(None);
        assert!(none.2.is_some(), "a plain body is laid");
        assert_eq!(bytes(typed(0, None)), none);
        for other in [typed(1 << 1, None), typed(1, Some(&b"s"[..]))] {
            let other = bytes(other);
            assert_eq!(other.0, other.1, "CONTROL: the owned builder's");
            let differs = cfg!(feature = "pubsub-encoding");
            assert_eq!(other.0 != none.0, differs, "CONTROL");
            assert_eq!(other.2.is_some(), differs, "CONTROL: laid");
            assert_ne!(other.2, none.2, "CONTROL");
        }
    }

    /// A body whose bytes are no Put's to copy is laid nowhere: one stamped, one with a schema past
    /// its bound, and one past the room. Turned red by a refusal not asked.
    #[test]
    fn a_body_with_no_bytes_to_copy_is_not_laid() {
        use crate::publish_options::WriteBody;
        use crate::sample::{EncodingRef, SampleKind, TimestampHint};
        let none = WriteBody::of_kind(SampleKind::Put);
        let mut room = [0u8; PUT_FIELDS_MAX + SCHEMA_MAX + 1];
        let long = [b's'; SCHEMA_MAX + 1];
        let schema = |schema| WriteBody {
            encoding: Some(EncodingRef {
                packed_id: 1,
                schema: Some(schema),
            }),
            ..none.clone()
        };
        let stamped = WriteBody {
            timestamp: TimestampHint::new(42, &[7; 16]),
            ..none.clone()
        };
        assert_eq!(lay_put_fields(&mut room, &stamped), None);
        assert_eq!(lay_put_fields(&mut room, &schema(&long)), None);
        assert_eq!(lay_put_fields(&mut room[..4], &schema(b"utf8")), None);
        let fits = lay_put_fields(&mut room, &schema(b"utf8"));
        assert_eq!(fits.is_some(), cfg!(feature = "pubsub-encoding"), "CONTROL");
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
            sce_forge_runtime::codec::SceSink::write_vle_u64(
                &mut sce_forge_runtime::codec::VecSink::new(&mut bytes),
                value,
            )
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
                        crate::tx_buf::over_vec(&mut got, |out| {
                            write_plain_put(
                                out,
                                id,
                                suffix,
                                &crate::byte_run::RunRef::of(payload),
                                qos,
                            )
                        })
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
                        crate::tx_buf::over_vec(&mut written, |out| {
                            write_plain_put(
                                out,
                                id,
                                suffix,
                                &crate::byte_run::RunRef::of(payload),
                                qos,
                            )
                        })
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
        let counted = match crate::tx_buf::over_vec(&mut written, |out| {
            write_plain_put(out, 3, Some(&past), &crate::byte_run::RunRef::of(b"x"), qos)
        }) {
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
        crate::tx_buf::over_vec(&mut written, |out| {
            write_plain_put(
                out,
                0,
                Some("demo/thr"),
                &crate::byte_run::RunRef::of(b"payload"),
                qos,
            )
        })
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
            match crate::tx_buf::over_vec(&mut written, |out| {
                write_publication(
                    out,
                    id,
                    suffix,
                    kind,
                    &crate::byte_run::RunRef::of(payload),
                    meta,
                )
            }) {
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

        let pieces = Pieces(&[&b"cd"[..], &b"e"[..]]);
        let rest = Rest::walked(&pieces);
        let walked = RunRef::along(b"ab", &rest).expect("a put's run lends its rest (PUT_REST)");
        let whole = RunRef::of(b"abcde");
        let qos = QosLevel::from_raw(0x05);
        let plain = |value: &RunRef<'_>| {
            let mut out = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut out, |out| {
                write_plain_put(out, 3, Some("k"), value, qos)
            })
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
            crate::tx_buf::over_vec(&mut out, |out| {
                write_publication(out, 3, Some("k"), SampleKind::Put, value, &meta)
            })
            .expect("a publication");
            out
        };
        assert_eq!(publication(&walked), publication(&whole), "publication");
        let head = PutHead::new(3, qos).expect("a declaration's head");
        let headed = |value: &RunRef<'_>| {
            let mut out = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut out, |out| head.write(out, value)).expect("a Vec grows");
            out
        };
        assert_eq!(headed(&walked), headed(&whole), "from the head");
        assert_eq!(head.len_with(&walked), headed(&whole).len());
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
            crate::tx_buf::over_vec(&mut got, |out| write_plain_put(
                out,
                3,
                Some(&past),
                &crate::byte_run::RunRef::of(b"x"),
                qos,
            ))
            .err(),
            refused
        );
        assert!(got.is_empty(), "nothing of a refused Put is written");
        assert!(literal_put(&at, b"x").is_ok());
        crate::tx_buf::over_vec(&mut got, |out| {
            write_plain_put(out, 3, Some(&at), &crate::byte_run::RunRef::of(b"x"), qos)
        })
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
        #[cfg(feature = "transport-stats")]
        let mut sizes = alloc::collections::BTreeSet::new();
        let (mut shortest, mut longest) = (usize::MAX, 0usize);
        for fields in 0u8..64 {
            let stamp = TimestampHint::new(0x1234_5678_9abc, &[7; 16]).unwrap();
            let encoded = EncodingHint {
                packed_id: 42 << 1,
                schema: (fields & 4 != 0).then(|| b"text/plain;x".to_vec()),
            };
            let source = SourceInfo::new(&[0xa1, 0xa2, 0xa3], 0x5150, 9001);
            let meta = PushMetadata {
                timestamp: (fields & 1 != 0).then_some(&stamp),
                encoding: (fields & 2 != 0).then(|| encoded.view()),
                source_info: (fields & 8 != 0).then_some(&source),
                attachment: (fields & 16 != 0).then_some(&[3u8; 200] as &[u8]),
                qos: (fields & 32 != 0).then(|| QosLevel::from_raw(0x1a)),
                // A publication starts no timestamp stack; a build with the slot states it empty.
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: None,
                #[cfg(feature = "group-link-once")]
                way_number: None,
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
                        crate::tx_buf::over_vec(&mut got, |out| {
                            write_publication(
                                out,
                                id,
                                suffix,
                                kind,
                                &crate::byte_run::RunRef::of(payload),
                                &meta,
                            )
                        })
                        .expect("a Vec grows");
                        assert_eq!(
                            got,
                            want,
                            "fields {fields:#08b} id {id} suffix {suffix:?} {kind:?} {} bytes",
                            payload.len()
                        );
                        // The network counters class the parts as the owned Push of them.
                        #[cfg(feature = "transport-stats")]
                        {
                            let class = crate::network_message::publication_stats_class(
                                id,
                                suffix,
                                kind,
                                payload.len(),
                                &meta,
                                |_| None,
                            );
                            assert_eq!(
                                class,
                                crate::network_message::push_stats_class(&owned, |_| None),
                                "fields {fields:#08b} id {id} suffix {suffix:?} {kind:?} {} bytes",
                                payload.len()
                            );
                            sizes.insert(class.payload.expect("a data message").pl_bytes);
                        }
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
        // And the attachment is counted where the build writes it, and nowhere else.
        #[cfg(all(feature = "transport-stats", feature = "pubsub-attachment"))]
        assert!(sizes.into_iter().eq([0, 130, 200, 330]));
        #[cfg(all(feature = "transport-stats", not(feature = "pubsub-attachment")))]
        assert!(sizes.into_iter().eq([0, 130]));
        #[cfg(not(any(
            feature = "pubsub-timestamp",
            feature = "pubsub-encoding",
            feature = "pubsub-source-info",
            feature = "pubsub-attachment",
            feature = "pubsub-qos"
        )))]
        assert_eq!(shortest, longest);
    }

    /// A write laid after the envelope its publisher's head keeps is the direct writer's bytes for the
    /// head's key and QoS: a Put and a Del, with every combination of a timestamp, an encoding with
    /// and without a schema, a source info and an attachment, for a payload of none, in one piece
    /// and in two, and for a QoS byte that rides and the one that does not. A Put with no field is
    /// the one the head writes alone. Turned red by a body whose header is written beside the
    /// head's own, by a field laid otherwise than `lay_body` lays it, or by a Del that keeps the
    /// head's Put header.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_write_with_a_body_after_its_head_is_the_direct_writers_bytes() {
        use crate::byte_run::{Pieces, Rest, RunRef};
        use crate::metadata::PushMetadata;
        use crate::sample::{EncodingHint, QosLevel, SampleKind, SourceInfo, TimestampHint};

        let pieces = Pieces(&[&[9u8; 100], &[8u8; 30]]);
        let rest = Rest::walked(&pieces);
        let values = [
            RunRef::EMPTY,
            RunRef::of(b"v"),
            RunRef::along(b"ab", &rest).expect("a put's run lends its rest"),
        ];
        let mut compared = 0usize;
        for fields in 0u8..32 {
            let stamp = TimestampHint::new(0x1234_5678_9abc, &[7; 16]).unwrap();
            let encoded = EncodingHint {
                packed_id: 42 << 1,
                schema: (fields & 4 != 0).then(|| b"text/plain;x".to_vec()),
            };
            let source = SourceInfo::new(&[0xa1, 0xa2, 0xa3], 0x5150, 9001);
            for qos in [QosLevel::DEFAULT, QosLevel::from_raw(0x1a)] {
                let meta = PushMetadata {
                    timestamp: (fields & 1 != 0).then_some(&stamp),
                    encoding: (fields & 2 != 0).then(|| encoded.view()),
                    source_info: (fields & 8 != 0).then_some(&source),
                    attachment: (fields & 16 != 0).then_some(&[3u8; 200] as &[u8]),
                    qos: Some(qos),
                    #[cfg(feature = "pubsub-ts-stack")]
                    ts_stack: None,
                    #[cfg(feature = "group-link-once")]
                    way_number: None,
                };
                for id in [5u16, 300] {
                    let head = PutHead::new(id, qos).expect("a declared id");
                    for value in &values {
                        for kind in [SampleKind::Put, SampleKind::Del] {
                            let mut want = alloc::vec::Vec::new();
                            crate::tx_buf::over_vec(&mut want, |out| {
                                write_publication(out, id, None, kind, value, &meta)
                            })
                            .expect("a Vec grows");
                            let mut got = alloc::vec::Vec::new();
                            crate::tx_buf::over_vec(&mut got, |out| {
                                head.write_body(out, value, &write_of(kind, &meta))
                            })
                            .expect("a Vec grows");
                            let case = alloc::format!("fields {fields:#07b} id {id} {kind:?}");
                            assert_eq!(got, want, "{case}, {} bytes", value.len());
                            if fields == 0 && kind == SampleKind::Put {
                                let mut alone = alloc::vec::Vec::new();
                                crate::tx_buf::over_vec(&mut alone, |out| head.write(out, value))
                                    .expect("a Vec grows");
                                assert_eq!(got, alone, "{case}: the head's own Put");
                            }
                            compared += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(compared, 32 * 2 * 2 * 3 * 2);
    }

    /// What the owned builders refuse the writer refuses before it writes a byte, and what they
    /// build it writes: a key past the protocol's `u16` length and a schema past 255, the schema
    /// refused only in a build that carries the field, and so a timestamp whose id names no clock,
    /// which no peer can read. An id past 16 bytes is no hint at all: it cannot be made, so neither
    /// builder is handed one.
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
        let (unnamed, empty) = (
            TimestampHint::new(1, &[0; 16]).unwrap(),
            TimestampHint::default(),
        );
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
        let cases: [(Option<&str>, PushMetadata, bool); 6] = [
            (Some(past.as_str()), PushMetadata::default(), true),
            (Some("k"), stamped(&stamp_at), false),
            (
                Some("k"),
                stamped(&unnamed),
                cfg!(feature = "pubsub-timestamp"),
            ),
            (
                Some("k"),
                stamped(&empty),
                cfg!(feature = "pubsub-timestamp"),
            ),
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
            let written = crate::tx_buf::over_vec(&mut got, |out| {
                write_publication(
                    out,
                    3,
                    suffix,
                    SampleKind::Put,
                    &crate::byte_run::RunRef::of(b"x"),
                    &meta,
                )
            });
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
            // The same body after a kept head is refused alike.
            #[cfg(feature = "storage-profile")]
            if suffix == Some("k") {
                let head = PutHead::new(3, crate::sample::QosLevel::DEFAULT).expect("an id");
                let mut got = alloc::vec::Vec::new();
                let written = crate::tx_buf::over_vec(&mut got, |out| {
                    head.write_body(
                        out,
                        &crate::byte_run::RunRef::of(b"x"),
                        &write_of(SampleKind::Put, &meta),
                    )
                });
                assert_eq!(written.is_err(), refused, "after a kept head");
                assert_eq!(got.is_empty(), refused, "after a kept head");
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
        use crate::tx_buf::over_slice;

        let mut compared = 0usize;
        for suffix in [None, Some("demo/thr")] {
            for raw in [0x05u8, 0x1a] {
                let qos = QosLevel::from_raw(raw);
                let meta = PushMetadata {
                    qos: Some(qos),
                    ..PushMetadata::default()
                };
                let mut plain = alloc::vec::Vec::new();
                crate::tx_buf::over_vec(&mut plain, |out| {
                    write_plain_put(
                        out,
                        3,
                        suffix,
                        &crate::byte_run::RunRef::of(b"payload"),
                        qos,
                    )
                })
                .expect("plain");
                let mut publication = alloc::vec::Vec::new();
                crate::tx_buf::over_vec(&mut publication, |out| {
                    write_publication(
                        out,
                        3,
                        suffix,
                        SampleKind::Put,
                        &crate::byte_run::RunRef::of(b"payload"),
                        &meta,
                    )
                })
                .expect("publication");
                assert_eq!(publication, plain, "{suffix:?} {raw:#04x}");
                // The same Put over the bytes of a record, and one a record has no room for.
                let alone = |out: &mut Layout<'_>| {
                    write_publication(
                        out,
                        3,
                        suffix,
                        SampleKind::Put,
                        &crate::byte_run::RunRef::of(b"payload"),
                        &meta,
                    )
                };
                let mut storage = [0u8; 64];
                assert_eq!(over_slice(&mut storage, alone), Ok(plain.len()));
                assert_eq!(storage[..plain.len()], plain[..], "the Put alone");
                assert_eq!(
                    over_slice(&mut storage[..plain.len() - 1], alone),
                    Err(CodecError::BufferOverflow)
                );
                compared += 1;
            }
        }
        assert_eq!(compared, 4);
    }

    /// The flag a sender reads to keep its owned send is the build's: a build with no key
    /// rewriting declines no publication, a timestamp stack or the network counters or not.
    #[test]
    fn a_publication_is_declined_only_where_the_build_reads_its_owned_form() {
        assert_eq!(
            LENT_PUBLICATION_MAY_DECLINE,
            cfg!(feature = "routing-namespace")
        );
    }

    /// A publication sent both ways carries its number last on the outer chain, the owned builders'
    /// bytes, with the QoS and without, a Put and a Del, and its length is the one worked out from
    /// its parts; with no number it is the bytes of a publication of no number, whatever the build.
    /// Turned red by a number written in another place, a chain whose `Z` bits disagree with the
    /// owned one, a length that leaves the number out, and a number laid out where none is given.
    #[cfg(feature = "group-link-once")]
    #[test]
    fn a_numbered_publication_is_the_owned_builders_bytes_and_its_length() {
        use crate::metadata::PushMetadata;
        use crate::push_build::{build_push_aliased_with_meta, build_push_del_literal_with_meta};
        use crate::sample::{QosLevel, SampleKind};
        let written = |id, suffix, kind, meta: &PushMetadata<'_>| {
            let value = crate::byte_run::RunRef::of(b"value");
            let mut got = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut got, |out| {
                write_publication(out, id, suffix, kind, &value, meta)
            })
            .expect("a Vec grows");
            assert_eq!(
                publication_len(id, suffix, kind, &value, meta),
                Some(got.len()),
                "{meta:?}"
            );
            got
        };
        for qos in [None, Some(QosLevel::from_raw(0x1a))] {
            for number in [0, 127, 128, u32::MAX] {
                let meta = PushMetadata {
                    qos,
                    way_number: Some(number),
                    ..PushMetadata::default()
                };
                let cases: [(u16, Option<&str>, SampleKind); 2] = [
                    (5, Some("tail"), SampleKind::Put),
                    (0, Some("demo/ways"), SampleKind::Del),
                ];
                for (id, suffix, kind) in cases {
                    let owned = if id == 0 {
                        build_push_del_literal_with_meta("demo/ways", &meta)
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
                    let got = written(id, suffix, kind, &meta);
                    assert_eq!(got, want, "{qos:?} {number} {id} {kind:?}");
                    let plain = written(
                        id,
                        suffix,
                        kind,
                        &PushMetadata {
                            qos,
                            ..PushMetadata::default()
                        },
                    );
                    let added = got.len().saturating_sub(plain.len());
                    assert!((2..=crate::way_number::WAY_NUMBER_MOST_BYTES).contains(&added));
                }
            }
        }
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
                crate::tx_buf::over_vec(&mut got, |out| {
                    write_publication(
                        out,
                        id,
                        suffix,
                        kind,
                        &crate::byte_run::RunRef::of(b"value"),
                        &meta,
                    )
                })
                .expect("a Vec grows");
                assert_eq!(got, want, "{qos:?} {id} {kind:?}");
                compared += 1;
            }
        }
        assert_eq!(compared, 4);
    }
}
