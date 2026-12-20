// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Fixed-memory step S9e -- a reply written as the codec's BORROWED `Response`,
//! straight from the parts its queryable described it by.
//!
//! A queryable describes a reply with every field borrowed ([`ReplyParts`]) and it is
//! written where it is made (`crate::reply_pass::ReplyPass`). Sending it the way the heap
//! profile does means building a `QueryReply` (a `String`,
//! and a `Vec` per field), then the owned `ResponseOwned` out of that (a second copy of
//! all of it), then encoding that: two heap objects whose only job is to be encoded and
//! dropped. [`ResponseWriter`] takes the
//! description and writes the `Response` the
//! owned path writes, byte for byte, with the text and the payload read where they lie
//! and the few bytes it has to make (the body of the responder and the source-info
//! extensions) in arrays of its own.
//!
//! What it mirrors, and where each choice is: the envelope is
//! `crate::response_build::build_response_reply` /
//! `build_response_err` of a literal key (the keyexpr inline, the `N` flag), the extensions on
//! it are `stamp_envelope_extensions` (the QoS entry unless it is the default, then the
//! responder, the chain bits set on every entry but the last), the Reply body is
//! `ResponseReplyBuilder::build` (timestamp, encoding, then the source-info and the
//! attachment extensions, each behind the feature that gates it there) and the Err body
//! is `ResponseErrBuilder::build`. The module's tests hold the equality for every
//! combination the parts can describe.
//!
//! The bytes are laid out by this module's one body until the codec writes a chain's known
//! extensions from typed fields (SCE request SR30): each extension is written from the field of
//! the description that states it, its `Z` bit set while another is left, as zenoh-pico's
//! `_z_response_encode` and `_z_push_body_encode` write them, with no list of entries made and
//! taken apart again. The tests hold these bytes to the owned builder's and to the codec's
//! generated writer over the same reply in its parts (`codec_parts`); the codec's writer takes
//! the body's place when it writes typed extensions (size register step `codec-tx-W`).
//!
//! A reply the owned path panics on (an empty keyexpr, a responder identity of no
//! bytes) is REFUSED here with a
//! [`ResponseRefusal`], which is what a node with no
//! allocator and no unwinding can do about a malformed reply: the drain skips it, as it
//! skips a reply whose bounded field overflows on the heap profile.

use sce_forge_runtime::codec::{CodecError, SceSink};
use wz_codecs::wire_const;

use crate::byte_run::ReplyRun;
use crate::declare_ext_qos::QOS_EXT_HEADER;
use crate::ext_header::{ext_identity, EXT_ENC_ZBUF};
use crate::lent_layout::{chained, IdentityBody, Layout};
use crate::reply_stage::{PartsBody, PartsKind, ReplyParts};
use crate::sample::QosLevel;

/// Whether a transmit buffer that hands out no window can be written: only the fragment window of
/// `transport-fragmentation` is one. Elsewhere its branch folds away, and no reply is written
/// into a sink in turn on the transmit path.
const WINDOWLESS_REACHABLE: bool = cfg!(feature = "transport-fragmentation");

/// The Reply body's header: `_Z_MID_Z_REPLY`, with no consolidation and no
/// extension of its own (they ride the Put or Del inside it).
const REPLY_HEADER: u8 = 0x04;

/// The Err body's header: `_Z_MID_Z_ERR`.
#[cfg(feature = "query-reply-err")]
const ERR_HEADER: u8 = 0x05;

/// A Put's header, and a Del's.
const PUT_HEADER: u8 = 0x01;
const DEL_HEADER: u8 = 0x02;

/// The responder identity extension of the `Response` envelope:
/// `zextzbuf!(0x3, false)`, ENC_ZBUF with no `M` flag.
const RESPONDER_EXT_HEADER: u8 = ext_identity(0x03, false, EXT_ENC_ZBUF);

/// How a reply names its key on the wire: an id, the rest of the key after it, and whether the id
/// is of the sender's space (the envelope's `M` bit). The literal is the id 0 and the whole key.
#[derive(Clone, Copy)]
struct KeyName<'a> {
    id: crate::wire_id::ExprId,
    suffix: Option<&'a str>,
    sender_mapping: bool,
}

/// Why a reply cannot be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseRefusal {
    /// The reply names no keyexpr. A literal reply carries its key inline, and the
    /// owned builder refuses a reply with none; an Err alone goes with none
    /// (`ReplyParts::is_keyless_err`).
    EmptyKeyexpr,
    /// The responder identity's zid is empty or longer than 16 bytes, which the wire
    /// cannot hold: the refusal of an identity, never a truncated one.
    ResponderIdentity,
}

/// An Err's own encoding, when it names one: the id, and the schema's bytes when it has one.
#[cfg(feature = "query-reply-err")]
type ErrEncoding<'a> = Option<(u32, Option<&'a [u8]>)>;

/// A reply, ready to encode: the description it borrows and the two extension
/// bodies it makes. `encode` builds the codec's `Response` over both for the length of
/// one call, so nothing the record holds outlives the slot it is written into.
pub struct ResponseWriter<'a> {
    parts: ReplyParts<'a>,
    responder: IdentityBody,
    // Held only under `reply-source-info`, the feature that puts the extension on the wire.
    #[cfg(feature = "reply-source-info")]
    source_info: IdentityBody,
    // How a link that shares key ids with its peer names the reply's key; the literal elsewhere.
    #[cfg(feature = "shared-key-ids")]
    key: crate::shared_key_ids::ReplyKey<'a>,
}

impl<'a> ResponseWriter<'a> {
    /// The writer for `parts`, or the refusal of a reply the wire cannot carry.
    pub fn new(parts: ReplyParts<'a>) -> Result<Self, ResponseRefusal> {
        if parts.keyexpr.is_empty() && !parts.is_keyless_err() {
            return Err(ResponseRefusal::EmptyKeyexpr);
        }
        let responder = match parts.responder {
            Some((zid, eid)) => {
                if !(1..=16).contains(&zid.len()) {
                    return Err(ResponseRefusal::ResponderIdentity);
                }
                IdentityBody::new(zid, eid, None).map_err(|_| ResponseRefusal::ResponderIdentity)?
            }
            None => IdentityBody::NONE,
        };
        Ok(Self {
            #[cfg(feature = "reply-source-info")]
            source_info: Self::source_info_body(&parts),
            parts,
            responder,
            #[cfg(feature = "shared-key-ids")]
            key: crate::shared_key_ids::ReplyKey::Literal,
        })
    }

    /// The writer naming the reply's key as `key` says: the request's id and rest, in the space
    /// the reply's `M` bit names, when the link's key ids mirror the query's form; the literal
    /// otherwise. The bytes are those the owned reply carries once
    /// [`crate::response_build::set_response_keyexpr_aliased`] has named its key so.
    ///
    /// A key past the literal's bound stays the literal, which both paths refuse, as the owned
    /// reply is refused before its key is named: a shorter rest does not make it sendable.
    #[cfg(feature = "shared-key-ids")]
    pub fn naming(mut self, key: crate::shared_key_ids::ReplyKey<'a>) -> Self {
        // An Err that names no key names none by any id either.
        if !self.parts.keyexpr.is_empty() && self.parts.keyexpr.len() <= usize::from(u16::MAX) {
            self.key = key;
        }
        self
    }

    /// How the reply names its key on the wire.
    fn key_name(&self) -> KeyName<'a> {
        #[cfg(feature = "shared-key-ids")]
        if let crate::shared_key_ids::ReplyKey::Mirrored {
            id,
            suffix,
            sender_mapping,
        } = self.key
        {
            return KeyName {
                id,
                suffix,
                sender_mapping,
            };
        }
        // An Err that names no key is id 0 and no text, as zenoh-pico's empty key
        // (`vendor/zenoh-pico/include/zenoh-pico/protocol/core.h` @ `_z_wireexpr_t expr = {0};`).
        KeyName {
            id: 0,
            suffix: (!self.parts.keyexpr.is_empty()).then_some(self.parts.keyexpr),
            sender_mapping: true,
        }
    }

    /// The source-info extension's body, when the reply carries one that names a source
    /// (a `Default::default()` one has no zid and is skipped, as the owned builder skips
    /// it) and the build emits it.
    #[cfg(feature = "reply-source-info")]
    fn source_info_body(parts: &ReplyParts<'a>) -> IdentityBody {
        match &parts.kind {
            PartsKind::Reply {
                source_info: Some(info),
                ..
            } if !info.zid_prefix().is_empty() => {
                // A zid of 1 to 16 bytes and two `u32`s always fit the array.
                IdentityBody::new(info.zid_prefix(), info.eid, Some(info.sn))
                    .unwrap_or(IdentityBody::NONE)
            }
            _ => IdentityBody::NONE,
        }
    }
    /// Encode the `Response` into any sink, in turn: the bytes the codec's generated writer writes
    /// for the reply's parts. A transmit sink is written through [`Self::encode_tx`], which stores a
    /// reply in one window.
    pub fn encode<K: SceSink<Error = CodecError>>(&self, sink: &mut K) -> Result<(), CodecError> {
        let mut out = Layout::in_turn(sink);
        self.write_layout(&mut out)?;
        out.finish()
    }

    /// [`Self::encode`] into a transmit sink, which can hand out a window: the reply's bytes are
    /// stored where they go (`lent_layout::store_tx`), into the whole room of a slot with no count
    /// of them first, or into a window of the counted length of a buffer without one. A buffer that
    /// hands out no window, the fragment window, is written in turn.
    pub fn encode_tx<B: crate::tx_buf::TxBuf<Error = CodecError>>(
        &self,
        sink: &mut crate::tx_buf::TxSink<'_, B>,
    ) -> Result<(), CodecError> {
        // Every buffer of a build without fragmentation hands out a window.
        crate::lent_layout::store_tx(
            sink,
            WINDOWLESS_REACHABLE,
            &|out: &mut Layout<'_>| -> Result<(), CodecError> { self.write_layout(out) },
        )
    }

    /// The bytes [`Self::encode_tx`] writes for this reply, its writer run into a count with
    /// nothing written: the size a session asks its link to lend for it. A reply past a protocol
    /// bound is refused with the error [`Self::encode_tx`] refuses it with.
    pub fn encoded_len(&self) -> Result<usize, CodecError> {
        let mut out = Layout::count();
        self.write_layout(&mut out)?;
        Ok(out.counted())
    }

    /// [`Self::encoded_len`] of a reply the tests know to be within its bounds.
    #[cfg(all(test, feature = "alloc"))]
    fn direct_len(&self) -> usize {
        self.encoded_len().unwrap_or(0)
    }

    /// The reply's bytes into `out`, each extension written from the field that states it: the
    /// envelope (its key, then the QoS, the responder and the timestamp stack, last as upstream's
    /// codec writes it (`commons/zenoh-codec/src/network/response.rs` @
    /// `if let Some(ts_stack) = ext_ts_stack.as_ref() {`)) and the arm it holds, a Reply's Put or
    /// Del or an Err. `LengthOutOfRange`, with nothing laid out, for a field past its protocol
    /// bound: the key's `u16` length, a schema's `u8`, a payload's and an attachment's `u32`, a
    /// timestamp's identity of more than 16 bytes.
    ///
    /// The one body of the reply's bytes, for its count, its window and its sink alike: out of
    /// line, so no caller holds a copy of it. Written by hand until the codec writes typed
    /// extensions (module doc); the codec's writer replaces it then.
    #[inline(never)]
    fn write_layout(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        let parts = &self.parts;
        let name = self.key_name();
        // Every refusal comes before the first byte, so a sink in turn holds nothing of a refused
        // reply.
        if name.suffix.is_some_and(|suffix| suffix.len() > SUFFIX_MAX) {
            return Err(CodecError::LengthOutOfRange);
        }
        #[cfg(feature = "pubsub-ts-stack")]
        let stack_bytes = parts.ts_stack.map(crate::ts_stack::TsStack::encode);
        #[cfg(feature = "pubsub-ts-stack")]
        let stack = stack_bytes.as_deref();
        #[cfg(not(feature = "pubsub-ts-stack"))]
        let stack: Option<&[u8]> = None;
        if stack.is_some_and(|stack| past_u32(stack.len())) {
            return Err(CodecError::LengthOutOfRange);
        }
        let arm = match &parts.kind {
            PartsKind::Reply {
                body,
                encoding,
                timestamp,
                attachment,
                source_info: _,
            } => Arm::Reply(self.reply_body(body, *encoding, *timestamp, *attachment)?),
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err { encoding, payload } => Arm::Err(ErrBody::checked(*encoding, payload)?),
        };

        let qos = (parts.qos != QosLevel::DEFAULT).then_some(parts.qos.raw);
        let mut left = usize::from(qos.is_some())
            .saturating_add(usize::from(parts.responder.is_some()))
            .saturating_add(usize::from(stack.is_some()));
        let mut header = wire_const::N_MID_RESPONSE;
        if name.suffix.is_some() {
            header |= wire_const::FLAG_N_N;
        }
        if name.sender_mapping {
            header |= FLAG_M;
        }
        out.byte(chained(header, left));
        out.vle(u64::from(parts.rid));
        out.vle(u64::from(name.id));
        if let Some(suffix) = name.suffix {
            out.zbuf(suffix.as_bytes());
        }
        if let Some(qos) = qos {
            left = left.saturating_sub(1);
            out.byte(chained(QOS_EXT_HEADER, left));
            out.vle(u64::from(qos));
        }
        if parts.responder.is_some() {
            left = left.saturating_sub(1);
            out.byte(chained(RESPONDER_EXT_HEADER, left));
            out.zbuf(self.responder.value());
        }
        #[cfg(feature = "pubsub-ts-stack")]
        if let Some(stack) = stack {
            out.byte(crate::ts_stack::TS_STACK_EXT_HEADER);
            out.zbuf(stack);
        }
        match arm {
            Arm::Reply(reply) => reply.write(out),
            #[cfg(feature = "query-reply-err")]
            Arm::Err(err) => err.write(out),
        }
        Ok(())
    }

    /// A Reply's body, its fields checked against their bounds, each only in a build that writes
    /// it, as the owned builder gates it: the value's timestamp, its encoding (a Put's only), the
    /// source info and the attachment. The descriptor of a buffer of shared memory is the heap
    /// profile's to take: a reply of this build goes out as the buffer's bytes, which is what a
    /// face that cannot map the segment is owed.
    fn reply_body<'r>(
        &'r self,
        body: &PartsBody<'r>,
        encoding: Option<crate::reply_stage::ReplyEncoding<'r>>,
        timestamp: Option<crate::reply_stage::TimestampParts<'r>>,
        attachment: Option<ReplyRun<'r>>,
    ) -> Result<ReplyBody<'r>, CodecError> {
        let payload = body.payload();
        #[cfg(feature = "pubsub-timestamp")]
        let timestamp = timestamp.map(|stamp| (stamp.time, stamp.zid));
        #[cfg(not(feature = "pubsub-timestamp"))]
        let timestamp: Option<(u64, &[u8])> = {
            let _ = timestamp;
            None
        };
        // An encoding is a Put's only: a Del has no slot for it.
        #[cfg(feature = "pubsub-encoding")]
        let encoding = encoding.filter(|_| payload.is_some());
        #[cfg(not(feature = "pubsub-encoding"))]
        let encoding: Option<crate::reply_stage::ReplyEncoding<'_>> = {
            let _ = encoding;
            None
        };
        #[cfg(not(feature = "pubsub-attachment"))]
        let attachment: Option<ReplyRun<'_>> = {
            let _ = attachment;
            None
        };
        #[cfg(feature = "reply-source-info")]
        let source_info = Some(self.source_info.value()).filter(|info| !info.is_empty());
        #[cfg(not(feature = "reply-source-info"))]
        let source_info: Option<&[u8]> = None;
        if payload.is_some_and(|payload| past_u32(payload.len()))
            || timestamp.is_some_and(|(_, zid)| zid.len() > TIMESTAMP_ZID_MAX)
            || encoding
                .and_then(|encoding| encoding.schema)
                .is_some_and(|schema| schema.len() > SCHEMA_MAX)
            || attachment.is_some_and(|attachment| past_u32(attachment.len()))
        {
            return Err(CodecError::LengthOutOfRange);
        }
        Ok(ReplyBody {
            payload,
            timestamp,
            encoding,
            source_info,
            attachment,
        })
    }
}

/// The bytes of a key's suffix at most: its length is the protocol's `u16`.
const SUFFIX_MAX: usize = u16::MAX as usize;

/// The bytes of a timestamp's identity at most.
const TIMESTAMP_ZID_MAX: usize = 16;

/// The bytes of an encoding's schema at most: its length is the protocol's `u8`.
const SCHEMA_MAX: usize = u8::MAX as usize;

/// The `M` bit of a `Response`'s header: the key's id is of the sender's mapping.
const FLAG_M: u8 = 0x40;

/// The `T` bit of a Put's and a Del's header: a timestamp follows.
const FLAG_T: u8 = 0x20;

/// Whether a length is past the protocol's `u32`, the bound of a payload, an attachment and an
/// extension's body.
fn past_u32(len: usize) -> bool {
    u32::try_from(len).is_err()
}

/// The arm of a reply's `Response`, checked: what is written after the envelope.
enum Arm<'r> {
    /// A Reply, which holds the Put or the Del.
    Reply(ReplyBody<'r>),
    /// An Err.
    #[cfg(feature = "query-reply-err")]
    Err(ErrBody<'r>),
}

/// A Reply's body, each field within its bound and present only where the build writes it.
struct ReplyBody<'r> {
    /// The Put's payload; none for a Del.
    payload: Option<ReplyRun<'r>>,
    /// The value's time and the identity of its clock.
    timestamp: Option<(u64, &'r [u8])>,
    /// The value's encoding, a Put's only.
    encoding: Option<crate::reply_stage::ReplyEncoding<'r>>,
    /// The source info's identity body.
    source_info: Option<&'r [u8]>,
    /// The attachment.
    attachment: Option<ReplyRun<'r>>,
}

impl ReplyBody<'_> {
    /// The Reply's header, then the Put or the Del: its header, the timestamp, the encoding, the
    /// source info and the attachment extensions, and a Put's payload.
    fn write(&self, out: &mut Layout<'_>) {
        out.byte(REPLY_HEADER);
        let is_put = self.payload.is_some();
        let mut left = usize::from(self.source_info.is_some())
            .saturating_add(usize::from(self.attachment.is_some()));
        let mut header = if is_put { PUT_HEADER } else { DEL_HEADER };
        if self.timestamp.is_some() {
            header |= FLAG_T;
        }
        if self.encoding.is_some() {
            header |= wire_const::FLAG_Z_PUT_E;
        }
        out.byte(chained(header, left));
        if let Some((time, zid)) = self.timestamp {
            out.vle(time);
            out.zbuf(zid);
        }
        if let Some(encoding) = &self.encoding {
            // The id's low bit is the schema's flag.
            out.vle(u64::from(
                (encoding.packed_id & !1) | u32::from(encoding.schema.is_some()),
            ));
            if let Some(schema) = &encoding.schema {
                out.zbuf_run(&schema.as_put());
            }
        }
        if let Some(info) = self.source_info {
            left = left.saturating_sub(1);
            out.byte(chained(crate::ext_header::body_eid::SOURCE_INFO, left));
            out.zbuf(info);
        }
        if let Some(attachment) = &self.attachment {
            // The attachment is under the id of the arm it rides.
            out.byte(if is_put {
                crate::ext_header::body_eid::PUT_ATTACHMENT
            } else {
                crate::ext_header::body_eid::DEL_ATTACHMENT
            });
            out.zbuf_run(&attachment.as_put());
        }
        if let Some(payload) = &self.payload {
            out.zbuf_run(&payload.as_put());
        }
    }
}

/// An Err's body, its schema and its payload within their bounds.
#[cfg(feature = "query-reply-err")]
struct ErrBody<'r> {
    encoding: ErrEncoding<'r>,
    payload: &'r [u8],
}

#[cfg(feature = "query-reply-err")]
impl<'r> ErrBody<'r> {
    /// The body, or `LengthOutOfRange` for a schema or a payload past its bound.
    fn checked(encoding: ErrEncoding<'r>, payload: &'r [u8]) -> Result<Self, CodecError> {
        if encoding
            .and_then(|(_, schema)| schema)
            .is_some_and(|schema| schema.len() > SCHEMA_MAX)
            || past_u32(payload.len())
        {
            return Err(CodecError::LengthOutOfRange);
        }
        Ok(Self { encoding, payload })
    }

    /// The Err's header, its encoding, its id packed with the schema bit as
    /// `ResponseErrBuilder::encoding` packs it, and its payload.
    fn write(&self, out: &mut Layout<'_>) {
        let header = if self.encoding.is_some() {
            ERR_HEADER | wire_const::FLAG_Z_ERR_E
        } else {
            ERR_HEADER
        };
        out.byte(header);
        if let Some((id, schema)) = self.encoding {
            out.vle(u64::from(id.wrapping_shl(1) | u32::from(schema.is_some())));
            if let Some(schema) = schema {
                out.zbuf(schema);
            }
        }
        out.zbuf(self.payload);
    }
}

/// The reply described in the codec's parts and written by the codec's generated writer: what the
/// tests hold the hand-laid body to, and what they hold the codec's writer to once it takes that
/// body's place (size register step `codec-tx-W`).
#[cfg(all(test, feature = "alloc"))]
mod codec_parts {
    use super::*;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::{Bounded, Bytes, FrameSlice};
    use wz_codecs::ext_entry::{ExtEntryParts, ExtEntryPartsBody};
    use wz_codecs::ext_zbuf::ExtZbufParts;
    use wz_codecs::ext_zint::ExtZintParts;
    use wz_codecs::response::{ResponseEnvelopeParts, ResponseWire};
    use wz_codecs::wireexpr::{WireexprParts, WireexprPartsBody};
    use wz_codecs::wireexpr_local::WireexprLocalParts;
    use wz_codecs::wireexpr_nonlocal::WireexprNonlocalParts;

    /// The `Response` envelope header of a reply that names its keyexpr inline:
    /// `N_MID_RESPONSE | N` (a suffix follows the id). The `M` flag derives from the
    /// `Local` arm at encode time, and `Z` is added when the envelope carries
    /// extensions.
    const RESPONSE_HEADER: u8 = wire_const::N_MID_RESPONSE | wire_const::FLAG_N_N;

    /// The arm a reply's `Response` holds, in the codec's parts: what the entry of that arm writes
    /// after the envelope.
    enum ArmParts<'r> {
        /// A Reply, which holds the Put or the Del.
        Reply(&'r wz_codecs::reply::ReplyParts<'r>),
        /// An Err.
        #[cfg(feature = "query-reply-err")]
        Err(&'r wz_codecs::err::ErrParts<'r>),
    }

    /// An integer-valued extension entry.
    const fn zint_entry<'a>(header: u8, body: ExtZintParts) -> ExtEntryParts<'a> {
        ExtEntryParts {
            header,
            body: ExtEntryPartsBody::CodecZenohExtZint(body),
        }
    }

    /// A reply's encoding's schema as the codec's schema field, whose bound is the protocol's `u8`
    /// length: `LengthOutOfRange` past it, so a reply with such a schema is refused and not sent
    /// with another encoding.
    #[cfg(feature = "query-reply-err")]
    fn schema_bytes<const MAX: usize>(schema: &[u8]) -> Result<Bytes<'_, MAX>, CodecError> {
        crate::codec_owned::sent(schema)
    }

    impl<'a> ResponseWriter<'a> {
        /// The reply as the codec's parts form of a `Response`, its envelope and its arm, handed to
        /// `write`: the one description of its bytes, which the entry of `ResponseWire` for that arm
        /// writes.
        /// `LengthOutOfRange`, before `write` is called, for a field past its protocol bound: the
        /// keyexpr's `u16` length, a schema's `u8`, a payload's and an attachment's `u32`, a
        /// timestamp's identity of more than 16 bytes.
        fn with_parts<R>(
            &self,
            write: impl FnOnce(&ResponseEnvelopeParts<'_>, ArmParts<'_>) -> R,
        ) -> Result<R, CodecError> {
            match &self.parts.kind {
                PartsKind::Reply {
                    body,
                    encoding,
                    timestamp,
                    attachment,
                    source_info: _,
                } => self.with_reply_parts(body, *encoding, *timestamp, *attachment, write),
                #[cfg(feature = "query-reply-err")]
                PartsKind::Err { encoding, payload } => {
                    self.with_err_parts(*encoding, payload, write)
                }
            }
        }

        /// The `Response` envelope of `arm`, handed to `write` with it: the key as the reply names
        /// it, and the envelope's extensions, the QoS unless it is the default, then the responder,
        /// then the timestamp stack of an instrumented reply, last as upstream's codec writes it
        /// (`commons/zenoh-codec/src/network/response.rs` @
        /// `if let Some(ts_stack) = ext_ts_stack.as_ref() {`).
        fn with_envelope<R>(
            &self,
            arm: ArmParts<'_>,
            write: impl FnOnce(&ResponseEnvelopeParts<'_>, ArmParts<'_>) -> R,
        ) -> Result<R, CodecError> {
            let parts = &self.parts;
            let qos = ExtZintParts {
                value: u64::from(parts.qos.raw),
            };
            let responder: Bytes<'_, 4294967295> =
                crate::codec_owned::sent(self.responder.value())?;
            let qos_entry =
                (parts.qos != QosLevel::DEFAULT).then_some(zint_entry(QOS_EXT_HEADER, qos));
            let responder_entry = parts.responder.is_some().then_some(ExtEntryParts {
                header: RESPONDER_EXT_HEADER,
                body: ExtEntryPartsBody::CodecZenohExtZbuf(ExtZbufParts {
                    value: Bounded::lent(&responder),
                }),
            });
            // The stack's body is described as its bytes: a field of the codec is a slice, and the
            // stack is a list of interceptions held apart.
            #[cfg(feature = "pubsub-ts-stack")]
            let stack_bytes = parts.ts_stack.map(crate::ts_stack::TsStack::encode);
            #[cfg(feature = "pubsub-ts-stack")]
            let stack: Option<Bytes<'_, 4294967295>> = stack_bytes
                .as_deref()
                .map(crate::codec_owned::sent)
                .transpose()?;
            // Each entry's chain bit is the codec's to write: its writer sets it on every entry but the
            // last.
            let mut chain: Vec<ExtEntryParts<'_>> = Vec::new();
            chain.extend(qos_entry);
            chain.extend(responder_entry);
            #[cfg(feature = "pubsub-ts-stack")]
            chain.extend(stack.as_ref().map(|stack| ExtEntryParts {
                header: crate::ts_stack::TS_STACK_EXT_HEADER,
                body: ExtEntryPartsBody::CodecZenohExtZbuf(ExtZbufParts {
                    value: Bounded::lent(stack),
                }),
            }));
            let name = self.key_name();
            let suffix = name
                .suffix
                .map(crate::codec_owned::sent_suffix)
                .transpose()?;
            let local;
            let nonlocal;
            let keyexpr = WireexprParts {
                body: if name.sender_mapping {
                    local = WireexprLocalParts {
                        id: name.id,
                        suffix: suffix.as_ref().map(Bounded::lent).into(),
                    };
                    WireexprPartsBody::WireexprLocal(local)
                } else {
                    nonlocal = WireexprNonlocalParts {
                        id: name.id,
                        suffix: suffix.as_ref().map(Bounded::lent).into(),
                    };
                    WireexprPartsBody::WireexprNonlocal(nonlocal)
                },
            };
            let envelope = ResponseEnvelopeParts {
                // The codec sets the `Z` flag from the chain and the `M` flag from the key's arm.
                header: RESPONSE_HEADER,
                request_id: parts.rid,
                keyexpr,
                // A chain of no entry is none: the bounds of a chain hold one entry or more.
                extensions: Bounded::new(FrameSlice::new(chain.as_slice())).into(),
            };
            Ok(write(&envelope, arm))
        }

        /// The Reply body: a Put or a Del, with the value's timestamp and encoding (each
        /// behind the feature the owned builder gates it on) and the source-info and
        /// attachment extensions, in that order, with the attachment under the id of the
        /// arm it rides. `LengthOutOfRange` for a field past its protocol bound.
        fn with_reply_parts<R>(
            &self,
            body: &PartsBody<'a>,
            encoding: Option<crate::reply_stage::ReplyEncoding<'a>>,
            timestamp: Option<crate::reply_stage::TimestampParts<'a>>,
            attachment: Option<ReplyRun<'a>>,
            write: impl FnOnce(&ResponseEnvelopeParts<'_>, ArmParts<'_>) -> R,
        ) -> Result<R, CodecError> {
            use wz_codecs::msg_del::MsgDelParts;
            use wz_codecs::msg_put::{MsgPutExtensionsHas0x12, MsgPutParts};
            use wz_codecs::reply::{ReplyParts as CodecReplyParts, ReplyPartsBody};
            // The descriptor of a buffer of shared memory is the heap profile's to take: a reply of
            // this build goes out as the buffer's bytes, which is what a face that cannot map the
            // segment is owed.
            let payload: Option<ReplyRun<'a>> = body.payload();
            // Only the encoding (a Put's) and the attachment's extension id read it.
            #[cfg(any(feature = "pubsub-encoding", feature = "pubsub-attachment"))]
            let is_put = payload.is_some();
            #[cfg(not(feature = "pubsub-timestamp"))]
            let _ = timestamp;
            #[cfg(not(feature = "pubsub-attachment"))]
            let _ = attachment;
            #[cfg(not(feature = "pubsub-encoding"))]
            let _ = encoding;

            #[cfg(feature = "pubsub-timestamp")]
            let stamp_zid: Option<Bytes<'_, 16>> = timestamp
                .map(|ts| crate::codec_owned::sent(ts.zid))
                .transpose()?;
            #[cfg(feature = "pubsub-timestamp")]
            let timestamp = || {
                timestamp.zip(stamp_zid.as_ref()).map(|(ts, zid)| {
                    wz_codecs::timestamp::TimestampParts {
                        time: ts.time,
                        zid: Bounded::lent(zid),
                    }
                })
            };
            #[cfg(not(feature = "pubsub-timestamp"))]
            let timestamp = || None::<wz_codecs::timestamp::TimestampParts<'_>>;

            // An encoding is a Put's only: a Del has no slot for it.
            #[cfg(feature = "pubsub-encoding")]
            let encoding = encoding.filter(|_| is_put);
            #[cfg(feature = "pubsub-encoding")]
            let schema_bytes = encoding
                .and_then(|e| e.schema)
                .map(|schema| schema.to_vec());
            #[cfg(feature = "pubsub-encoding")]
            let schema: Option<Bytes<'_, 255>> = schema_bytes
                .as_deref()
                .map(crate::codec_owned::sent)
                .transpose()?;
            #[cfg(feature = "pubsub-encoding")]
            let encoding = encoding.map(|e| wz_codecs::encoding::EncodingParts {
                packed_id: e.packed_id,
                schema: schema.as_ref().map(Bounded::lent).into(),
            });
            #[cfg(not(feature = "pubsub-encoding"))]
            let encoding: Option<wz_codecs::encoding::EncodingParts<'_>> = None;

            // The body's extension chain: the source info, then the attachment.
            #[cfg(feature = "reply-source-info")]
            let source_info: Bytes<'_, 4294967295> =
                crate::codec_owned::sent(self.source_info.value())?;
            #[cfg(feature = "pubsub-attachment")]
            let attachment_bytes = attachment.map(|attachment| attachment.to_vec());
            #[cfg(feature = "pubsub-attachment")]
            let attachment: Option<Bytes<'_, 4294967295>> = attachment_bytes
                .as_deref()
                .map(crate::codec_owned::sent)
                .transpose()?;
            // The entries a build carries: the source info, then the attachment.
            #[cfg(feature = "reply-source-info")]
            let source_info_entry =
                (!self.source_info.value().is_empty()).then_some(ExtEntryParts {
                    header: crate::ext_header::body_eid::SOURCE_INFO,
                    body: ExtEntryPartsBody::CodecZenohExtZbuf(ExtZbufParts {
                        value: Bounded::lent(&source_info),
                    }),
                });
            #[cfg(not(feature = "reply-source-info"))]
            let source_info_entry = None;
            #[cfg(feature = "pubsub-attachment")]
            let attachment_entry = attachment.as_ref().map(|attachment| ExtEntryParts {
                header: if is_put {
                    crate::ext_header::body_eid::PUT_ATTACHMENT
                } else {
                    crate::ext_header::body_eid::DEL_ATTACHMENT
                },
                body: ExtEntryPartsBody::CodecZenohExtZbuf(ExtZbufParts {
                    value: Bounded::lent(attachment),
                }),
            });
            #[cfg(not(feature = "pubsub-attachment"))]
            let attachment_entry = None;
            let mut chain: Vec<ExtEntryParts<'_>> = Vec::new();
            chain.extend(source_info_entry);
            chain.extend(attachment_entry);
            // The codec derives the `T`, `E` and `Z` flags of a Put's and a Del's header from what
            // the value holds, and a chain of no entry is none.
            let payload_bytes = payload.map(|payload| payload.to_vec());
            let payload: Option<Bytes<'_, 4294967295>> = payload_bytes
                .as_deref()
                .map(crate::codec_owned::sent)
                .transpose()?;
            let put;
            let del;
            let inner = match &payload {
                Some(bytes) => {
                    put = MsgPutParts {
                        header: PUT_HEADER,
                        timestamp: timestamp().into(),
                        encoding: encoding.into(),
                        // The reply's chain holds the source info and the attachment, never the
                        // shared-memory marker, so the Put is inline.
                        extensions_has_0x12: MsgPutExtensionsHas0x12::NotHas0x12 {
                            // `None` for a chain of no entry; the entries here are never the
                            // marker's kind, so a chain of one or more is always held.
                            extensions: sce_forge_runtime::codec::Chain::new(chain.as_slice()),
                            payload: Bounded::lent(bytes),
                        },
                    };
                    ReplyPartsBody::CodecZenohMsgPut(put)
                }
                None => {
                    del = MsgDelParts {
                        header: DEL_HEADER,
                        timestamp: timestamp().into(),
                        extensions: Bounded::new(FrameSlice::new(chain.as_slice())).into(),
                    };
                    ReplyPartsBody::CodecZenohMsgDel(del)
                }
            };
            let reply = CodecReplyParts {
                header: REPLY_HEADER,
                consolidation: Default::default(),
                extensions: Default::default(),
                body: inner,
            };
            self.with_envelope(ArmParts::Reply(&reply), write)
        }

        /// The Err body: the payload, and the error's own encoding when it names one, its id
        /// packed with the schema bit as `ResponseErrBuilder::encoding` packs it.
        ///
        /// The codec derives the `E` and `Z` flags of the header from what the value holds.
        #[cfg(feature = "query-reply-err")]
        fn with_err_parts<R>(
            &self,
            encoding: ErrEncoding<'_>,
            payload: &[u8],
            write: impl FnOnce(&ResponseEnvelopeParts<'_>, ArmParts<'_>) -> R,
        ) -> Result<R, CodecError> {
            let held_schema = encoding
                .and_then(|(_, schema)| schema)
                .map(schema_bytes)
                .transpose()?;
            let encoding = encoding.map(|(id, schema)| wz_codecs::encoding::EncodingParts {
                packed_id: id.wrapping_shl(1) | u32::from(schema.is_some()),
                schema: held_schema.as_ref().map(Bounded::lent).into(),
            });
            let payload: Bytes<'_, 4294967295> = crate::codec_owned::sent(payload)?;
            let err = wz_codecs::err::ErrParts {
                header: ERR_HEADER,
                encoding: encoding.into(),
                extensions: Default::default(),
                payload: Bounded::lent(&payload),
            };
            self.with_envelope(ArmParts::Err(&err), write)
        }
    }

    /// The codec's generated writer of the whole `Response` into any sink of the codec: the tests'
    /// reading of the same parts through the writer of a value that holds its arm as a choice, and
    /// through another output than the layout, which each arm's entry is held to.
    impl ResponseWriter<'_> {
        pub(crate) fn encode_generic<S: SceSink>(&self, sink: &mut S) -> Result<(), CodecError>
        where
            CodecError: From<S::Error>,
        {
            use wz_codecs::response::{ResponseParts, ResponsePartsBody};
            self.with_parts(|envelope, arm| {
                let response = ResponseParts {
                    header: envelope.header,
                    request_id: envelope.request_id,
                    keyexpr: envelope.keyexpr.clone(),
                    extensions: envelope.extensions.clone(),
                    body: match arm {
                        ArmParts::Reply(reply) => ResponsePartsBody::CodecZenohReply(reply.clone()),
                        #[cfg(feature = "query-reply-err")]
                        ArmParts::Err(err) => ResponsePartsBody::CodecZenohErr(err.clone()),
                    },
                };
                ResponseWire::encode_form(&response, sink)
            })?
            .map_err(CodecError::from)
        }
    }
}

/// The writer against the owned path it replaces: the same bytes for every reply the
/// parts can describe, and the refusals. Each side is built from the same `ReplyParts`,
/// the owned one through `QueryReply::from_parts` and `into_response` (the route the
/// heap profile takes), and the number of rows compared is asserted, so a writer that
/// always wrote the same message would be caught by the first row that differs and not
/// pass an empty loop.
#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::declare_ext_qos::QOS_DECLARE;
    use crate::query::QueryReply;
    use crate::reply_stage::{EncodingParts, TimestampParts};
    use crate::sample::SourceInfo;
    use crate::tx_buf::TxBuf as _;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::SliceSink;

    /// The bytes the owned path writes for `parts`.
    fn owned_bytes(parts: &ReplyParts<'_>) -> Vec<u8> {
        let response = QueryReply::from_parts(parts)
            .into_response()
            .expect("the owned response is built");
        let view = response.try_as_borrowed().expect("a view");
        view.encode_to_vec()
    }

    /// The bytes the writer writes for `parts`.
    fn lent_bytes(parts: ReplyParts<'_>) -> Vec<u8> {
        let writer = ResponseWriter::new(parts).expect("the reply is writable");
        let mut buffer = [0u8; 1024];
        let mut sink = SliceSink::new(&mut buffer);
        writer.encode(&mut sink).expect("the buffer holds it");
        let len = sink.position();
        assert_eq!(
            writer.encoded_len(),
            Ok(len),
            "the count is the bytes written"
        );
        buffer[..len].to_vec()
    }

    #[test]
    fn a_reply_is_written_as_the_owned_path_writes_it() {
        let source = SourceInfo::new(&[7u8; 4], 3, 9);
        let attachments: [Option<&[u8]>; 2] = [None, Some(b"att")];
        let encodings: [Option<EncodingParts<'_>>; 3] = [
            None,
            Some(EncodingParts {
                packed_id: 10 << 1,
                schema: None,
            }),
            Some(EncodingParts {
                packed_id: (5 << 1) | 1,
                schema: Some(&b"v=1"[..]),
            }),
        ];
        let stamps: [Option<TimestampParts<'_>>; 2] = [
            None,
            Some(TimestampParts {
                time: 123_456_789,
                zid: &[0xAB; 8],
            }),
        ];
        let responders: [Option<(&[u8], u32)>; 3] =
            [None, Some((&[1, 2, 3, 4], 5)), Some((&[9u8; 16], 300))];
        let sources: [Option<&SourceInfo>; 2] = [None, Some(&source)];
        let bodies: [PartsBody<'_>; 3] = [
            PartsBody::Put(crate::byte_run::ReplyRun::of(b"hello")),
            PartsBody::Put(crate::byte_run::ReplyRun::of(b"")),
            PartsBody::Del,
        ];
        let mut compared = 0usize;
        for body in bodies {
            for qos in [QosLevel::DEFAULT, QOS_DECLARE] {
                for responder in responders {
                    for encoding in encodings {
                        for timestamp in stamps {
                            for attachment in attachments {
                                for source_info in sources {
                                    let parts = ReplyParts {
                                        rid: 7,
                                        keyexpr: "demo/a",
                                        responder,
                                        qos,
                                        #[cfg(feature = "pubsub-ts-stack")]
                                        ts_stack: None,
                                        kind: PartsKind::Reply {
                                            body,
                                            encoding: encoding
                                                .map(crate::reply_stage::ReplyEncoding::of),
                                            timestamp,
                                            attachment: attachment.map(ReplyRun::of),
                                            source_info,
                                        },
                                    };
                                    assert_eq!(
                                        lent_bytes(parts),
                                        owned_bytes(&parts),
                                        "qos {qos:?}, responder {responder:?}, encoding \
                                         {encoding:?}, timestamp {timestamp:?}, attachment \
                                         {attachment:?}, source {:?}",
                                        source_info.is_some(),
                                    );
                                    compared += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(compared, 3 * 2 * 3 * 3 * 2 * 2 * 2, "the matrix ran whole");
    }

    /// The direct path writes the bytes the codec's own encoder writes, for payloads either side of
    /// every length a VLE changes width at.
    #[test]
    fn the_plain_reply_is_written_directly_and_as_the_codec_writes_it() {
        let big = [0xA5u8; 1000];
        let mut taken = 0usize;
        for rid in [0u32, 1, 127, 128, 16_384, 1 << 28, u32::MAX] {
            for keyexpr in ["a", "demo/status/node-0001", &"k".repeat(200)] {
                for payload_len in [0usize, 1, 127, 128, 255, 1000] {
                    for with_encoding in [false, true] {
                        for (del, qos) in [
                            (false, QosLevel::DEFAULT),
                            (true, QosLevel::DEFAULT),
                            (false, QOS_DECLARE),
                            (true, QOS_DECLARE),
                        ] {
                            let encoding = with_encoding.then_some(EncodingParts {
                                packed_id: (5 << 1) | 1,
                                schema: Some(&b"v=1"[..]),
                            });
                            let parts = ReplyParts {
                                rid,
                                keyexpr,
                                responder: None,
                                qos,
                                #[cfg(feature = "pubsub-ts-stack")]
                                ts_stack: None,
                                kind: PartsKind::Reply {
                                    body: if del {
                                        PartsBody::Del
                                    } else {
                                        PartsBody::Put(crate::byte_run::ReplyRun::of(
                                            &big[..payload_len],
                                        ))
                                    },
                                    encoding: encoding.map(crate::reply_stage::ReplyEncoding::of),
                                    timestamp: None,
                                    attachment: None,
                                    source_info: None,
                                },
                            };
                            let writer = ResponseWriter::new(parts).expect("writable");
                            let mut generic = [0u8; 2048];
                            let mut sink = SliceSink::new(&mut generic);
                            writer.encode_generic(&mut sink).expect("fits");
                            let generic_len = sink.position();
                            // The bytes through a window of a slice buffer, of one held to a
                            // budget, and of a vector, against the codec's own encoder.
                            assert_eq!(writer.direct_len(), generic_len, "the measure");
                            assert_eq!(writer.encoded_len(), Ok(generic_len), "the count");
                            let mut storage = [0u8; 2048];
                            let mut slice = crate::tx_buf::SliceTxBuf::new(&mut storage);
                            let mut tx = crate::tx_buf::TxSink::over(&mut slice);
                            writer.encode_tx(&mut tx).expect("fits");
                            assert_eq!(slice_bytes(&slice), &generic[..generic_len], "window");
                            let mut storage = [0u8; 4096];
                            let mut slice = crate::tx_buf::SliceTxBuf::new(&mut storage);
                            slice.hold_to(2048);
                            let mut tx = crate::tx_buf::TxSink::over(&mut slice);
                            writer.encode_tx(&mut tx).expect("fits");
                            assert_eq!(slice_bytes(&slice), &generic[..generic_len], "held");
                            let mut vector: Vec<u8> = Vec::new();
                            let mut tx = crate::tx_buf::TxSink::over(&mut vector);
                            writer.encode_tx(&mut tx).expect("grows");
                            assert_eq!(vector, &generic[..generic_len], "vector");
                            taken += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(taken, 7 * 3 * 6 * 2 * 4, "the matrix ran whole");
    }

    fn slice_bytes<B: crate::tx_buf::TxBuf + ?Sized>(buf: &B) -> &[u8] {
        buf.as_slice()
    }

    /// A reply that does not fit is refused whole, by the window path as by the append path: the
    /// buffer keeps the prefix it had and nothing of the reply.
    #[test]
    fn a_reply_that_does_not_fit_is_refused_whole() {
        let parts = ReplyParts {
            rid: 7,
            keyexpr: "demo/status",
            responder: None,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            kind: PartsKind::Reply {
                body: PartsBody::Put(crate::byte_run::ReplyRun::of(&[1u8; 40])),
                encoding: None,
                timestamp: None,
                attachment: None,
                source_info: None,
            },
        };
        let writer = ResponseWriter::new(parts).expect("writable");
        let whole = writer.direct_len();
        for room in [0, 1, whole - 1] {
            let mut storage = [0u8; 256];
            let mut slice = crate::tx_buf::SliceTxBuf::new(&mut storage[..room]);
            let mut tx = crate::tx_buf::TxSink::over(&mut slice);
            assert_eq!(writer.encode_tx(&mut tx), Err(CodecError::BufferOverflow));
            assert_eq!(slice.len(), 0, "room {room}: nothing of it is kept");
            let mut storage = [0u8; 256];
            let mut slice = crate::tx_buf::SliceTxBuf::new(&mut storage);
            slice.hold_to(room);
            let mut tx = crate::tx_buf::TxSink::over(&mut slice);
            assert_eq!(writer.encode_tx(&mut tx), Err(CodecError::BufferOverflow));
            assert_eq!(slice.len(), 0, "held to {room}: nothing of it is kept");
            assert!(
                storage[room..].iter().all(|b| *b == 0),
                "held to {room}: nothing was written past the budget"
            );
        }
        let mut storage = [0u8; 256];
        let mut slice = crate::tx_buf::SliceTxBuf::new(&mut storage[..whole]);
        let mut tx = crate::tx_buf::TxSink::over(&mut slice);
        writer.encode_tx(&mut tx).expect("exactly fits");
        assert_eq!(slice.len(), whole);
    }

    /// A reply with a field past its protocol bound is refused with `LengthOutOfRange` by the
    /// direct path and by the codec's encoder alike, and nothing of it reaches the buffer; the
    /// same reply at the bound is written.
    #[test]
    fn a_reply_past_a_protocol_bound_is_refused_by_both_paths() {
        fn refused(keyexpr: &str, encoding: Option<EncodingParts<'_>>) -> Option<CodecError> {
            let parts = ReplyParts {
                rid: 1,
                keyexpr,
                responder: None,
                qos: QosLevel::DEFAULT,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: None,
                kind: PartsKind::Reply {
                    body: PartsBody::Put(crate::byte_run::ReplyRun::of(b"x")),
                    encoding: encoding.map(crate::reply_stage::ReplyEncoding::of),
                    timestamp: None,
                    attachment: None,
                    source_info: None,
                },
            };
            let writer = ResponseWriter::new(parts).expect("writable");
            let mut vector: Vec<u8> = Vec::new();
            let mut tx = crate::tx_buf::TxSink::over(&mut vector);
            let direct = writer.encode_tx(&mut tx).err();
            assert!(vector.is_empty(), "nothing of a refused reply is kept");
            let mut room = [0u8; 16];
            let mut sink = SliceSink::new(&mut room);
            let generic = writer.encode_generic(&mut sink).err();
            assert_eq!(direct, generic, "both paths answer alike");
            assert_eq!(
                writer.encoded_len().err(),
                direct,
                "the count refuses it alike"
            );
            direct
        }
        let past_key = "k".repeat(usize::from(u16::MAX) + 1);
        assert_eq!(refused(&past_key, None), Some(CodecError::LengthOutOfRange));
        #[cfg(feature = "pubsub-encoding")]
        {
            let past_schema = alloc::vec![b's'; usize::from(u8::MAX) + 1];
            let encoding = EncodingParts {
                packed_id: (5 << 1) | 1,
                schema: Some(past_schema.as_slice()),
            };
            assert_eq!(
                refused("demo/a", Some(encoding)),
                Some(CodecError::LengthOutOfRange)
            );
        }
        let at_key = "k".repeat(usize::from(u16::MAX));
        let parts = ReplyParts {
            rid: 1,
            keyexpr: &at_key,
            responder: None,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            kind: PartsKind::Reply {
                body: PartsBody::Put(crate::byte_run::ReplyRun::of(b"x")),
                encoding: None,
                timestamp: None,
                attachment: None,
                source_info: None,
            },
        };
        let writer = ResponseWriter::new(parts).expect("writable");
        let mut vector: Vec<u8> = Vec::new();
        let mut tx = crate::tx_buf::TxSink::over(&mut vector);
        writer
            .encode_tx(&mut tx)
            .expect("a key at the bound is written");
        assert_eq!(vector.len(), writer.direct_len());
    }

    /// A reply whose payload, attachment and schema each lie across chunks, as a sample a cache
    /// keeps in a chain of chunks is answered, is written whole where it lies: the bytes of the
    /// same reply with each part in one slice, and the count of them; a schema across chunks past
    /// its `u8` bound is refused as one in a slice is. Turned red by a part along a chain written
    /// by its first slice alone (`Layout::zbuf_run`), or refused as past its bound, which leaves such
    /// a sample answered by an Err in its place.
    #[cfg(all(
        feature = "advanced-cache",
        feature = "pubsub-encoding",
        feature = "pubsub-attachment"
    ))]
    #[test]
    fn a_reply_whose_parts_lie_across_chunks_is_written_whole() {
        use crate::byte_run::laid_in_chunks;
        use crate::reply_stage::ReplyEncoding;
        fn reply<'r>(
            payload: ReplyRun<'r>,
            schema: ReplyRun<'r>,
            attachment: ReplyRun<'r>,
        ) -> ReplyParts<'r> {
            ReplyParts {
                rid: 7,
                keyexpr: "demo/kept",
                responder: Some((&[1, 2, 3, 4], 5)),
                qos: QosLevel::DEFAULT,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: None,
                kind: PartsKind::Reply {
                    body: PartsBody::Put(payload),
                    encoding: Some(ReplyEncoding {
                        packed_id: (5 << 1) | 1,
                        schema: Some(schema),
                    }),
                    timestamp: None,
                    attachment: Some(attachment),
                    source_info: None,
                },
            }
        }
        let payload: Vec<u8> = (0u8..40).collect();
        let (schema, attachment) = (&b"text/plain;v=1"[..], &b"ATTACHED"[..]);
        let mut spans = [[0u8; 512]; 4];
        let [p, s, a, past] = &mut spans;
        let chained_payload = laid_in_chunks(p, 3, &payload).expect("a chain");
        let chained_schema = laid_in_chunks(s, 2, schema).expect("a chain");
        let chained_attachment = laid_in_chunks(a, 3, attachment).expect("a chain");
        let across = reply(
            chained_payload.run(),
            chained_schema.run(),
            chained_attachment.run(),
        );
        assert!(
            [
                chained_payload.run(),
                chained_schema.run(),
                chained_attachment.run()
            ]
            .iter()
            .all(|run| run.flat().is_none()),
            "CONTROL: each part lies across chunks"
        );
        let flat = reply(
            ReplyRun::of(&payload),
            ReplyRun::of(schema),
            ReplyRun::of(attachment),
        );
        assert_eq!(
            lent_bytes(across),
            lent_bytes(flat),
            "the reply across chunks is the reply in one slice"
        );
        let past_schema = alloc::vec![b's'; usize::from(u8::MAX) + 1];
        let chained_past = laid_in_chunks(past, 100, &past_schema).expect("a chain");
        let refused = reply(
            ReplyRun::of(&payload),
            chained_past.run(),
            ReplyRun::of(attachment),
        );
        assert_eq!(
            ResponseWriter::new(refused)
                .expect("writable")
                .encoded_len(),
            Err(CodecError::LengthOutOfRange),
            "a schema across chunks past its bound is refused"
        );
    }

    /// A reply whose parts carry a timestamp stack is written with it, the last extension of its
    /// envelope, as the owned path writes it: after the QoS and the responder or alone, on a Reply
    /// and on an Err, for a stack with an interception and for one with none. Turned red by
    /// `ResponseWriter::write_layout` leaving the stack out of the envelope, or writing it ahead of
    /// another extension.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn a_reply_with_a_timestamp_stack_is_written_as_the_owned_path_writes_it() {
        use crate::ts_stack::{point, TsStack};
        let mut recorded = TsStack::new(point::SEND | point::RECEIVE);
        assert!(recorded.record(point::SEND, alloc::vec![1, 2, 3, 4, 5, 6, 7, 8, 9], false));
        let unrecorded = TsStack::new(point::RECEIVE);
        let kinds = [
            PartsKind::Reply {
                body: PartsBody::Put(crate::byte_run::ReplyRun::of(b"hello")),
                encoding: None,
                timestamp: None,
                attachment: None,
                source_info: None,
            },
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err {
                encoding: None,
                payload: b"boom",
            },
        ];
        let responders: [Option<(&[u8], u32)>; 2] = [None, Some((&[1, 2, 3, 4], 5))];
        let mut compared = 0usize;
        for stack in [&recorded, &unrecorded] {
            for qos in [QosLevel::DEFAULT, QOS_DECLARE] {
                for responder in responders {
                    for kind in kinds.iter().copied() {
                        let parts = ReplyParts {
                            rid: 7,
                            keyexpr: "demo/a",
                            responder,
                            qos,
                            ts_stack: Some(stack),
                            kind,
                        };
                        let lent = lent_bytes(parts);
                        assert_eq!(
                            lent,
                            owned_bytes(&parts),
                            "qos {qos:?}, responder {responder:?}, stack {stack:?}"
                        );
                        let bare = lent_bytes(ReplyParts {
                            ts_stack: None,
                            ..parts
                        });
                        assert_eq!(
                            lent.len(),
                            bare.len() + 2 + stack.encoded_len(),
                            "the stack rides as one extension: its header, its length, its body"
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 2 * 2 * 2 * kinds.len(), "the matrix ran whole");
    }

    #[cfg(feature = "query-reply-err")]
    #[test]
    fn an_err_is_written_as_the_owned_path_writes_it() {
        let encodings: [ErrEncoding<'_>; 3] = [None, Some((5, None)), Some((5, Some(&b"s"[..])))];
        let responders: [Option<(&[u8], u32)>; 2] = [None, Some((&[1, 2, 3, 4], 5))];
        let mut compared = 0usize;
        for encoding in encodings {
            for qos in [QosLevel::DEFAULT, QOS_DECLARE] {
                for responder in responders {
                    for payload in [&b"boom"[..], &b""[..]] {
                        let parts = ReplyParts {
                            rid: 300,
                            keyexpr: "demo/err",
                            responder,
                            qos,
                            #[cfg(feature = "pubsub-ts-stack")]
                            ts_stack: None,
                            kind: PartsKind::Err { encoding, payload },
                        };
                        assert_eq!(
                            lent_bytes(parts),
                            owned_bytes(&parts),
                            "encoding {encoding:?}, qos {qos:?}, responder {responder:?}"
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 3 * 2 * 2 * 2);
    }

    /// An Err under `reply-err-key` = `empty` names no key: the header carries `M` and not `N`,
    /// the id 0 follows the request id and nothing of the query's key does; the lent and the owned
    /// paths write the same bytes, and what it saves is the key's length and its text. The QoS the
    /// build sends an Err at follows the key: none for the query's, here the default, and under
    /// `data-block` zenoh-pico's entry, the data priority blocking and not express
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_n_qos_t qos = _z_n_qos_make(false, true, Z_PRIORITY_DEFAULT);`). A Reply keeps its key
    /// under either value, and one with no key is still refused. Turned red by
    /// `ReplyParts::with_err_form` leaving the key or the query's QoS, a writer that refuses an Err
    /// with none, or a key written as an empty text.
    #[cfg(feature = "query-reply-err")]
    #[test]
    fn an_err_under_the_empty_key_names_no_key() {
        use crate::policy::ErrForm;
        use crate::policy::{ReplyErrKey, ReplyErrQos};
        let key = "demo/err";
        let parts = ReplyParts {
            rid: 300,
            keyexpr: key,
            responder: None,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            kind: PartsKind::Err {
                encoding: None,
                payload: b"boom",
            },
        };
        for qos in [ReplyErrQos::DataBlock, ReplyErrQos::Query] {
            let (more, entry): (u8, &[u8]) =
                if crate::policy_binding::in_build(qos) == ReplyErrQos::DataBlock {
                    (0x80, &[0x21, 0x0D])
                } else {
                    (0, &[])
                };
            let keyed = parts.with_err_form(ErrForm {
                key: ReplyErrKey::QueryKey,
                qos,
            });
            assert_eq!(keyed.keyexpr, key);
            assert!(!keyed.is_keyless_err());
            let keyless = parts.with_err_form(ErrForm {
                key: ReplyErrKey::Empty,
                qos,
            });
            assert!(keyless.is_keyless_err());
            let with_key = lent_bytes(keyed);
            let without = lent_bytes(keyless);
            assert_eq!(
                without,
                owned_bytes(&keyless),
                "the owned path writes the same"
            );
            assert_eq!(
                with_key[0],
                0x1B | crate::wireexpr_build::MAPPING_FLAG
                    | crate::wireexpr_build::NAMED_FLAG
                    | more
            );
            assert_eq!(
                without[0],
                0x1B | crate::wireexpr_build::MAPPING_FLAG | more
            );
            assert_eq!(
                &without[1..4],
                &[0xAC, 0x02, 0x00],
                "the request id, then the id 0"
            );
            assert_eq!(
                &without[4..4 + entry.len()],
                entry,
                "the QoS the Err goes at, {qos:?}"
            );
            assert_eq!(
                with_key.len() - without.len(),
                1 + key.len(),
                "the key's length and its text"
            );
            assert_eq!(
                with_key[5 + key.len()..],
                without[4..],
                "the Err after the key is the same"
            );
        }
        let reply = ReplyParts {
            kind: PartsKind::Reply {
                body: PartsBody::Put(crate::byte_run::ReplyRun::of(b"ok")),
                encoding: None,
                timestamp: None,
                attachment: None,
                source_info: None,
            },
            ..parts
        };
        assert_eq!(
            reply
                .with_err_form(ErrForm {
                    key: ReplyErrKey::Empty,
                    qos: ReplyErrQos::Query,
                })
                .keyexpr,
            key
        );
        assert!(
            ResponseWriter::new(ReplyParts {
                keyexpr: "",
                ..reply
            })
            .err()
                == Some(ResponseRefusal::EmptyKeyexpr),
            "a Reply with no key is refused"
        );
    }

    /// The bytes the direct path writes for `parts` against the codec's own encoder, through a window
    /// of a slice buffer; the measure equals the length written.
    fn direct_matches_generic(parts: ReplyParts<'_>) {
        let writer = ResponseWriter::new(parts).expect("writable");
        let mut generic = [0u8; 2048];
        let mut sink = SliceSink::new(&mut generic);
        writer.encode_generic(&mut sink).expect("fits");
        let generic_len = sink.position();
        assert_eq!(writer.direct_len(), generic_len, "the measure");
        assert_eq!(writer.encoded_len(), Ok(generic_len), "the count");
        let mut storage = [0u8; 2048];
        let mut slice = crate::tx_buf::SliceTxBuf::new(&mut storage);
        let mut tx = crate::tx_buf::TxSink::over(&mut slice);
        writer.encode_tx(&mut tx).expect("fits");
        assert_eq!(slice_bytes(&slice), &generic[..generic_len]);
    }

    /// The responder's identity rides the envelope beside the QoS, and the direct path writes it:
    /// the chain flag on each extension but the last, the zid at either end of its lengths, an
    /// entity id past the width of a byte, for a Put with and without an encoding and for a Del.
    #[test]
    fn a_responder_is_written_directly_and_as_the_codec_writes_it() {
        let big = [0xA5u8; 1000];
        let responders: [Option<(&[u8], u32)>; 4] = [
            None,
            Some((&[1], 0)),
            Some((&[1, 2, 3, 4], 5)),
            Some((&[9u8; 16], 300)),
        ];
        let mut taken = 0usize;
        for responder in responders {
            for qos in [QosLevel::DEFAULT, QOS_DECLARE] {
                for payload_len in [0usize, 1, 127, 128, 1000] {
                    for (del, with_encoding) in [(false, false), (false, true), (true, false)] {
                        let encoding = with_encoding.then_some(EncodingParts {
                            packed_id: (5 << 1) | 1,
                            schema: Some(&b"v=1"[..]),
                        });
                        direct_matches_generic(ReplyParts {
                            rid: 7,
                            keyexpr: "demo/a",
                            responder,
                            qos,
                            #[cfg(feature = "pubsub-ts-stack")]
                            ts_stack: None,
                            kind: PartsKind::Reply {
                                body: if del {
                                    PartsBody::Del
                                } else {
                                    PartsBody::Put(crate::byte_run::ReplyRun::of(
                                        &big[..payload_len],
                                    ))
                                },
                                encoding: encoding.map(crate::reply_stage::ReplyEncoding::of),
                                timestamp: None,
                                attachment: None,
                                source_info: None,
                            },
                        });
                        taken += 1;
                    }
                }
            }
        }
        assert_eq!(taken, 4 * 2 * 5 * 3, "the matrix ran whole");
    }

    /// A reply that carries a timestamp, an attachment or a source info is written by the direct
    /// layout too, through a window and through a sink in turn, as the codec's encoder writes it,
    /// and counted alike, for a Put with and without an encoding and for a Del. Turned red by parts
    /// that put an extra out of the owned builder's order (`ReplyBody::write`: the source info
    /// before the attachment), leave one out or chain the last, or put an attachment under the
    /// other body's id.
    #[test]
    fn a_reply_with_its_extras_is_written_directly_and_as_the_codec_writes_it() {
        let source = SourceInfo::new(&[7u8; 4], 3, 9);
        let long_source = SourceInfo::new(&[2u8; 16], u32::MAX, 300);
        let big = [0x3Cu8; 300];
        let stamps: [Option<TimestampParts<'_>>; 3] = [
            None,
            Some(TimestampParts {
                time: 0,
                zid: &[0x01],
            }),
            Some(TimestampParts {
                time: u64::MAX,
                zid: &[0xAB; 16],
            }),
        ];
        let attachments: [Option<&[u8]>; 3] = [None, Some(b"a"), Some(&big)];
        let sources: [Option<&SourceInfo>; 3] = [None, Some(&source), Some(&long_source)];
        let encodings: [Option<EncodingParts<'_>>; 2] = [
            None,
            Some(EncodingParts {
                packed_id: (5 << 1) | 1,
                schema: Some(&b"v=1"[..]),
            }),
        ];
        let bodies: [PartsBody<'_>; 3] = [
            PartsBody::Put(crate::byte_run::ReplyRun::of(b"answer")),
            PartsBody::Put(crate::byte_run::ReplyRun::of(b"")),
            PartsBody::Del,
        ];
        let mut taken = 0usize;
        for body in bodies {
            for encoding in encodings {
                for timestamp in stamps {
                    for attachment in attachments {
                        for source_info in sources {
                            let parts = ReplyParts {
                                rid: 129,
                                keyexpr: "demo/extras",
                                responder: Some((&[1, 2, 3, 4], 5)),
                                qos: QOS_DECLARE,
                                #[cfg(feature = "pubsub-ts-stack")]
                                ts_stack: None,
                                kind: PartsKind::Reply {
                                    body,
                                    encoding: encoding.map(crate::reply_stage::ReplyEncoding::of),
                                    timestamp,
                                    attachment: attachment.map(ReplyRun::of),
                                    source_info,
                                },
                            };
                            direct_matches_generic(parts);
                            let writer = ResponseWriter::new(parts).expect("writable");
                            let mut generic = [0u8; 2048];
                            let mut reference = SliceSink::new(&mut generic);
                            writer.encode_generic(&mut reference).expect("fits");
                            let generic_len = reference.position();
                            let mut through = [0u8; 2048];
                            let mut sink = SliceSink::new(&mut through);
                            writer.encode(&mut sink).expect("fits");
                            let through_len = sink.position();
                            assert_eq!(
                                &through[..through_len],
                                &generic[..generic_len],
                                "a sink in turn"
                            );
                            taken += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(taken, 3 * 2 * 3 * 3 * 3, "the matrix ran whole");
    }

    /// An Err is written directly too: its header with the encoding flag, the encoding, and its
    /// payload, for every payload length a VLE changes width at, with the QoS and the responder.
    #[cfg(feature = "query-reply-err")]
    #[test]
    fn an_err_is_written_directly_and_as_the_codec_writes_it() {
        let big = [0x5Au8; 1000];
        let encodings: [ErrEncoding<'_>; 3] =
            [None, Some((5, None)), Some((70_000, Some(&b"v=1"[..])))];
        let responders: [Option<(&[u8], u32)>; 2] = [None, Some((&[1, 2, 3, 4], 5))];
        let mut taken = 0usize;
        for encoding in encodings {
            for qos in [QosLevel::DEFAULT, QOS_DECLARE] {
                for responder in responders {
                    for payload_len in [0usize, 1, 127, 128, 1000] {
                        direct_matches_generic(ReplyParts {
                            rid: 300,
                            keyexpr: "demo/err",
                            responder,
                            qos,
                            #[cfg(feature = "pubsub-ts-stack")]
                            ts_stack: None,
                            kind: PartsKind::Err {
                                encoding,
                                payload: &big[..payload_len],
                            },
                        });
                        taken += 1;
                    }
                }
            }
        }
        assert_eq!(taken, 3 * 2 * 2 * 5, "the matrix ran whole");
    }

    #[test]
    fn a_reply_the_wire_cannot_carry_is_refused_not_cut() {
        let kind = PartsKind::Reply {
            body: PartsBody::Put(crate::byte_run::ReplyRun::of(b"x")),
            encoding: None,
            timestamp: None,
            attachment: None,
            source_info: None,
        };
        let parts = |keyexpr, responder| ReplyParts {
            rid: 1,
            keyexpr,
            responder,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            kind,
        };
        assert!(matches!(
            ResponseWriter::new(parts("", None)),
            Err(ResponseRefusal::EmptyKeyexpr)
        ));
        assert!(matches!(
            ResponseWriter::new(parts("demo/a", Some((&[], 1)))),
            Err(ResponseRefusal::ResponderIdentity)
        ));
        assert!(matches!(
            ResponseWriter::new(parts("demo/a", Some((&[0u8; 17], 1)))),
            Err(ResponseRefusal::ResponderIdentity)
        ));
        assert!(ResponseWriter::new(parts("demo/a", Some((&[0u8; 16], 1)))).is_ok());
    }

    /// A reply named by the request's id and rest, in either space, is written as the owned reply
    /// is once `set_response_keyexpr_aliased` has named its key so: by the codec's encoder, by the
    /// transmit path (the direct writer for a plain reply), and counted alike. The literal is the
    /// CONTROL. A key past the literal's bound is refused by both sides whatever it is named by.
    ///
    /// Turned red by a direct writer that writes the literal whatever the key (`write_layout`'s
    /// header and key bytes), by a measure that counts the literal (`direct_len`), or by a
    /// `naming` that keeps no key.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn a_mirrored_key_is_written_as_the_owned_reply_names_it() {
        use crate::shared_key_ids::ReplyKey;
        let keys = [
            ReplyKey::Literal,
            ReplyKey::Mirrored {
                id: 43,
                suffix: Some("/x"),
                sender_mapping: false,
            },
            ReplyKey::Mirrored {
                id: 43,
                suffix: Some("/x"),
                sender_mapping: true,
            },
            ReplyKey::Mirrored {
                id: 300,
                suffix: None,
                sender_mapping: false,
            },
            ReplyKey::Mirrored {
                id: 7,
                suffix: None,
                sender_mapping: true,
            },
        ];
        let stamps: [Option<TimestampParts<'_>>; 2] = [
            None,
            Some(TimestampParts {
                time: 123_456_789,
                zid: &[0xAB; 8],
            }),
        ];
        let responders: [Option<(&[u8], u32)>; 2] = [None, Some((&[1, 2, 3, 4], 5))];
        let mut compared = 0usize;
        for key in keys {
            for body in [
                PartsBody::Put(crate::byte_run::ReplyRun::of(b"answer")),
                PartsBody::Del,
            ] {
                for timestamp in stamps {
                    for responder in responders {
                        for qos in [QosLevel::DEFAULT, QOS_DECLARE] {
                            let parts = ReplyParts {
                                rid: 9,
                                keyexpr: "lab/q/x",
                                responder,
                                qos,
                                #[cfg(feature = "pubsub-ts-stack")]
                                ts_stack: None,
                                kind: PartsKind::Reply {
                                    body,
                                    encoding: None,
                                    timestamp,
                                    attachment: None,
                                    source_info: None,
                                },
                            };
                            let mut owned = QueryReply::from_parts(&parts)
                                .into_response()
                                .expect("the owned response is built");
                            if let ReplyKey::Mirrored {
                                id,
                                suffix,
                                sender_mapping,
                            } = key
                            {
                                crate::response_build::set_response_keyexpr_aliased(
                                    &mut owned,
                                    id,
                                    suffix,
                                    sender_mapping,
                                )
                                .expect("the key is named");
                            }
                            let expected = owned.try_as_borrowed().expect("a view").encode_to_vec();
                            let writer = ResponseWriter::new(parts).expect("writable").naming(key);
                            let mut buffer = [0u8; 1024];
                            let mut sink = SliceSink::new(&mut buffer);
                            writer.encode(&mut sink).expect("the buffer holds it");
                            let len = sink.position();
                            assert_eq!(&buffer[..len], expected.as_slice(), "{key:?}: encoder");
                            assert_eq!(writer.encoded_len(), Ok(len), "{key:?}: the count");
                            let mut vector: Vec<u8> = Vec::new();
                            let mut tx = crate::tx_buf::TxSink::over(&mut vector);
                            writer.encode_tx(&mut tx).expect("grows");
                            assert_eq!(vector, expected, "{key:?}: transmit path");
                            compared += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(compared, 5 * 2 * 2 * 2 * 2, "the matrix ran whole");

        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let parts = ReplyParts {
            rid: 9,
            keyexpr: &past,
            responder: None,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            kind: PartsKind::Reply {
                body: PartsBody::Put(crate::byte_run::ReplyRun::of(b"x")),
                encoding: None,
                timestamp: None,
                attachment: None,
                source_info: None,
            },
        };
        assert!(
            QueryReply::from_parts(&parts).into_response().is_err(),
            "CONTROL: the owned reply refuses the key"
        );
        let writer = ResponseWriter::new(parts)
            .expect("writable")
            .naming(ReplyKey::Mirrored {
                id: 43,
                suffix: Some("/x"),
                sender_mapping: false,
            });
        assert_eq!(writer.encoded_len(), Err(CodecError::LengthOutOfRange));
    }

    /// A transmit buffer that hands out no window is written in turn by the one layout, the codec's
    /// bytes, in a build that can meet one (`transport-fragmentation`); elsewhere such a buffer is
    /// refused whole. A buffer whose room runs out part way answers its refusal. Turned red by an
    /// in-turn path that writes another layout than the window's, or that drops the sink's refusal.
    #[test]
    fn a_buffer_that_hands_out_no_window_is_written_in_turn() {
        /// A buffer of `.1` bytes at most that hands out no window.
        struct NoWindow(Vec<u8>, usize);
        impl crate::tx_buf::TxBuf for NoWindow {
            type Error = CodecError;
            fn len(&self) -> usize {
                self.0.len()
            }
            fn as_slice(&self) -> &[u8] {
                &self.0
            }
            fn truncate(&mut self, len: usize) {
                self.0.truncate(len);
            }
            fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
                if self.0.len() + bytes.len() > self.1 {
                    return Err(CodecError::BufferOverflow);
                }
                self.0.extend_from_slice(bytes);
                Ok(())
            }
        }
        let kinds = [
            PartsKind::Reply {
                body: PartsBody::Put(crate::byte_run::ReplyRun::of(b"in turn")),
                encoding: None,
                timestamp: None,
                attachment: None,
                source_info: None,
            },
            PartsKind::Reply {
                body: PartsBody::Del,
                encoding: None,
                timestamp: None,
                attachment: None,
                source_info: None,
            },
        ];
        let mut compared = 0usize;
        for kind in kinds {
            for responder in [None, Some((&[1u8, 2, 3, 4][..], 5))] {
                let parts = ReplyParts {
                    rid: 300,
                    keyexpr: "demo/in/turn",
                    responder,
                    qos: QOS_DECLARE,
                    #[cfg(feature = "pubsub-ts-stack")]
                    ts_stack: None,
                    kind,
                };
                let writer = ResponseWriter::new(parts).expect("writable");
                let mut generic = [0u8; 256];
                let mut reference = SliceSink::new(&mut generic);
                writer.encode_generic(&mut reference).expect("fits");
                let len = reference.position();
                assert_eq!(writer.direct_len(), len, "the count");
                let mut buf = NoWindow(Vec::new(), 1024);
                let mut tx = crate::tx_buf::TxSink::over(&mut buf);
                let written = writer.encode_tx(&mut tx);
                if WINDOWLESS_REACHABLE {
                    written.expect("written in turn");
                    assert_eq!(buf.0, &generic[..len], "{responder:?}");
                } else {
                    assert_eq!(written, Err(CodecError::BufferOverflow));
                }
                let mut short = NoWindow(Vec::new(), len - 1);
                let mut tx = crate::tx_buf::TxSink::over(&mut short);
                assert_eq!(writer.encode_tx(&mut tx), Err(CodecError::BufferOverflow));
                compared += 1;
            }
        }
        assert_eq!(compared, 2 * 2);
    }
}
