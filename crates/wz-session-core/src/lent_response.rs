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
//! owned path writes, byte for byte, with the text and the payload read where they lie.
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
use crate::lent_layout::{chained, Layout};
#[cfg(feature = "query-reply-err")]
use crate::reply_stage::ErrParts;
use crate::reply_stage::{AnswerParts, PartsKind, ReplyParts, WireReply};
use crate::sample::QosLevel;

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
    /// (`WireReply::is_keyless_err`).
    EmptyKeyexpr,
    /// The responder identity's zid is empty or longer than 16 bytes, which the wire
    /// cannot hold: the refusal of an identity, never a truncated one.
    ResponderIdentity,
}

/// An Err's own encoding, when it names one: the id, and the schema's bytes when it has one.
#[cfg(all(test, feature = "alloc", feature = "query-reply-err"))]
type ErrEncoding<'a> = Option<(u32, Option<&'a [u8]>)>;

/// A reply, ready to encode: its form on the wire, over the description it borrows.
pub struct ResponseWriter<'a> {
    reply: WireReply<'a>,
    // How a link that shares key ids with its peer names the reply's key; the literal elsewhere.
    #[cfg(feature = "shared-key-ids")]
    key: crate::shared_key_ids::ReplyKey<'a>,
}

impl<'a> ResponseWriter<'a> {
    /// The writer for `parts` as they are, or the refusal of a reply the wire cannot carry.
    pub fn new(parts: &'a ReplyParts<'a>) -> Result<Self, ResponseRefusal> {
        Self::on_wire(WireReply::of(parts))
    }

    /// The writer for `reply`, or the refusal of a reply the wire cannot carry.
    pub fn on_wire(reply: WireReply<'a>) -> Result<Self, ResponseRefusal> {
        if let Some(refusal) = Self::refusal(&reply) {
            return Err(refusal);
        }
        Ok(Self {
            reply,
            #[cfg(feature = "shared-key-ids")]
            key: crate::shared_key_ids::ReplyKey::Literal,
        })
    }

    /// [`Self::on_wire`] of a reply whose key is named as `key` says: the request's id and rest, in
    /// the space the reply's `M` bit names, when the link's key ids mirror the query's form; the
    /// literal otherwise. The bytes are those the owned reply carries once
    /// [`crate::response_build::set_response_keyexpr_aliased`] has named its key so.
    ///
    /// `key` is not asked for an Err that names no key, which names none by any id either, nor for a
    /// key past the literal's bound, which stays the literal both paths refuse, as the owned reply
    /// is refused before its key is named: a shorter rest does not make it sendable.
    #[cfg(feature = "shared-key-ids")]
    pub fn on_wire_by(
        reply: WireReply<'a>,
        key: impl FnOnce() -> crate::shared_key_ids::ReplyKey<'a>,
    ) -> Result<Self, ResponseRefusal> {
        if let Some(refusal) = Self::refusal(&reply) {
            return Err(refusal);
        }
        let named = !reply.keyexpr.is_empty() && reply.keyexpr.len() <= SUFFIX_MAX;
        Ok(Self {
            reply,
            key: if named {
                key()
            } else {
                crate::shared_key_ids::ReplyKey::Literal
            },
        })
    }

    /// Why the wire cannot carry `reply`, whatever its lengths.
    fn refusal(reply: &WireReply<'_>) -> Option<ResponseRefusal> {
        if reply.keyexpr.is_empty() && !reply.is_keyless_err() {
            return Some(ResponseRefusal::EmptyKeyexpr);
        }
        reply
            .parts
            .responder
            .is_some_and(|(zid, _)| !(1..=16).contains(&zid.len()))
            .then_some(ResponseRefusal::ResponderIdentity)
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
            suffix: (!self.reply.keyexpr.is_empty()).then_some(self.reply.keyexpr),
            sender_mapping: true,
        }
    }

    /// Encode the `Response` into any sink, in turn: the bytes the codec's generated writer writes
    /// for the reply's parts.
    pub fn encode<K: SceSink<Error = CodecError>>(&self, sink: &mut K) -> Result<(), CodecError> {
        let mut turn = |bytes: &[u8]| sink.write_bytes(bytes);
        let mut out = Layout::in_turn(crate::tx_buf::InTurn::new(&mut turn));
        self.write_wire(&mut out)?;
        out.finish()
    }

    /// The bytes the reply is written as, its writer run into a count with nothing written: the
    /// size a session asks its link to lend for it. A reply past a protocol bound is refused with
    /// the error its write is refused with.
    pub fn encoded_len(&self) -> Result<usize, CodecError> {
        let mut out = Layout::count();
        self.write_wire(&mut out)?;
        Ok(out.counted())
    }

    /// [`Self::encoded_len`] of a reply the tests know to be within its bounds.
    #[cfg(all(test, feature = "alloc"))]
    fn direct_len(&self) -> usize {
        self.encoded_len().unwrap_or(0)
    }

    /// The body after the envelope, its fields checked against their bounds. A Reply's are each
    /// held only in a build that writes it, as the owned builder gates it: the value's timestamp,
    /// its encoding (a Put's only), the source info and the attachment. The descriptor of a buffer
    /// of shared memory is the heap profile's to take: a reply of this build goes out as the
    /// buffer's bytes, which is what a face that cannot map the segment is owed.
    fn reply_body(&self) -> Result<ReplyBody<'_>, CodecError> {
        let body = match self.reply.kind {
            PartsKind::Reply {
                answer:
                    AnswerParts {
                        body,
                        encoding,
                        attachment,
                        source_info,
                        ..
                    },
                ..
            } => {
                let payload = body.payload();
                ReplyBody {
                    header: if payload.is_some() {
                        PUT_HEADER
                    } else {
                        DEL_HEADER
                    },
                    payload,
                    timestamp: self
                        .reply
                        .kind
                        .timestamp()
                        .filter(|_| cfg!(feature = "pubsub-timestamp")),
                    // An encoding is a Put's only: a Del has no slot for it.
                    encoding: encoding.filter(|encoding| {
                        cfg!(feature = "pubsub-encoding")
                            && payload.is_some()
                            && !encoding.is_default()
                    }),
                    source_info: source_info.filter(|_| cfg!(feature = "reply-source-info")),
                    attachment: attachment.filter(|_| cfg!(feature = "pubsub-attachment")),
                }
            }
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err {
                error: ErrParts { encoding, payload },
            } => ReplyBody {
                header: ERR_HEADER,
                payload: Some(ReplyRun::of(payload)),
                timestamp: None,
                // Its id packed with the schema bit as `ResponseErrBuilder::encoding` packs it.
                encoding: encoding
                    .map(|(id, schema)| crate::reply_stage::ReplyEncoding {
                        packed_id: id.wrapping_shl(1),
                        schema: schema.map(ReplyRun::of),
                    })
                    .filter(|encoding| !encoding.is_default()),
                source_info: None,
                attachment: None,
            },
        };
        if body.payload.is_some_and(|payload| past_u32(payload.len()))
            || body.timestamp.is_some_and(|stamp| {
                stamp.zid.len() > TIMESTAMP_ZID_MAX || !crate::sample::names_a_clock(stamp.zid)
            })
            || body
                .encoding
                .and_then(|encoding| encoding.schema)
                .is_some_and(|schema| schema.len() > SCHEMA_MAX)
            || body
                .attachment
                .is_some_and(|attachment| past_u32(attachment.len()))
        {
            return Err(CodecError::LengthOutOfRange);
        }
        Ok(body)
    }
}

impl ResponseWriter<'_> {
    /// The reply's bytes into `out`, each extension written from the field that states it: the
    /// envelope (its key, then the QoS, the responder and the timestamp stack, last as upstream's
    /// codec writes it (`commons/zenoh-codec/src/network/response.rs` @
    /// `if let Some(ts_stack) = ext_ts_stack.as_ref() {`)) and the arm it holds, a Reply's Put or
    /// Del or an Err. `LengthOutOfRange`, with nothing laid out, for a field past its protocol
    /// bound: the key's `u16` length, a schema's `u8`, a payload's and an attachment's `u32`, a
    /// timestamp's identity of more than 16 bytes, and for a timestamp whose id names no clock.
    ///
    /// The one body of the reply's bytes, for its count, its window and its sink alike: out of
    /// line, so no caller holds a copy of it. Written by hand until the codec writes typed
    /// extensions (module doc); the codec's writer replaces it then.
    #[inline(never)]
    pub fn write_wire(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        let parts = self.reply.parts;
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
        let body = self.reply_body()?;

        let qos = (self.reply.qos != QosLevel::DEFAULT).then_some(self.reply.qos.raw);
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
        if let Some((zid, eid)) = parts.responder {
            left = left.saturating_sub(1);
            out.byte(chained(RESPONDER_EXT_HEADER, left));
            out.identity(zid, &[eid]);
        }
        #[cfg(feature = "pubsub-ts-stack")]
        if let Some(stack) = stack {
            out.byte(crate::ts_stack::TS_STACK_EXT_HEADER);
            out.zbuf(stack);
        }
        body.write(out);
        Ok(())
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

// A body's encoding is flagged by the one bit, whichever of the two it is.
#[cfg(feature = "query-reply-err")]
const _: () = assert!(wire_const::FLAG_Z_ERR_E == wire_const::FLAG_Z_PUT_E);

/// The `T` bit of a Put's and a Del's header: a timestamp follows.
const FLAG_T: u8 = 0x20;

/// Whether a length is past the protocol's `u32`, the bound of a payload, an attachment and an
/// extension's body.
fn past_u32(len: usize) -> bool {
    u32::try_from(len).is_err()
}

/// What is written after the envelope, a Reply's Put or Del or an Err: each field within its bound
/// and present only where the build writes it.
struct ReplyBody<'r> {
    /// The header of the Put, the Del or the Err, without its flags.
    header: u8,
    /// The Put's payload or the Err's; none for a Del.
    payload: Option<ReplyRun<'r>>,
    /// The value's time and the identity of its clock.
    timestamp: Option<crate::reply_stage::TimestampParts<'r>>,
    /// The value's encoding, a Put's or an Err's.
    encoding: Option<crate::reply_stage::ReplyEncoding<'r>>,
    /// The source info, of one that names its source.
    source_info: Option<&'r crate::sample::SourceInfo>,
    /// The attachment.
    attachment: Option<ReplyRun<'r>>,
}

impl ReplyBody<'_> {
    /// The Reply's header, which an Err has none of, then the Put, the Del or the Err: its header,
    /// the timestamp, the encoding, the source info and the attachment extensions, and the payload.
    fn write(&self, out: &mut Layout<'_>) {
        let is_put = self.header == PUT_HEADER;
        if is_put || self.header == DEL_HEADER {
            out.byte(REPLY_HEADER);
        }
        let mut left = usize::from(self.source_info.is_some())
            .saturating_add(usize::from(self.attachment.is_some()));
        let mut header = self.header;
        if self.timestamp.is_some() {
            header |= FLAG_T;
        }
        if self.encoding.is_some() {
            header |= wire_const::FLAG_Z_PUT_E;
        }
        out.byte(chained(header, left));
        if let Some(stamp) = self.timestamp {
            out.vle(stamp.time);
            out.zbuf(stamp.zid);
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
            out.source(info);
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

/// The reply described in the codec's parts and written by the codec's generated writer: what the
/// tests hold the hand-laid body to, and what they hold the codec's writer to once it takes that
/// body's place (size register step `codec-tx-W`).
#[cfg(all(test, feature = "alloc"))]
mod codec_parts {
    use super::*;
    use crate::reply_stage::PartsBody;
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

    /// The body of an identity extension, each number written by the codec's own VLE, apart from the
    /// layout's (`Layout::identity`).
    fn identity_bytes(zid: &[u8], eid: u32, sn: Option<u32>) -> Vec<u8> {
        let mut body = alloc::vec![((zid.len() as u8) - 1) << 4];
        body.extend_from_slice(zid);
        let mut sink = sce_forge_runtime::codec::VecSink::new(&mut body);
        for number in core::iter::once(eid).chain(sn) {
            let Ok(()) = sink.write_vle_u64(u64::from(number));
        }
        body
    }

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
            match self.reply.kind {
                PartsKind::Reply {
                    answer:
                        AnswerParts {
                            body,
                            encoding,
                            attachment,
                            ..
                        },
                    ..
                } => self.with_reply_parts(
                    body,
                    *encoding,
                    self.reply.kind.timestamp(),
                    *attachment,
                    write,
                ),
                #[cfg(feature = "query-reply-err")]
                PartsKind::Err {
                    error: ErrParts { encoding, payload },
                } => self.with_err_parts(*encoding, payload, write),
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
            let parts = self.reply.parts;
            let qos = ExtZintParts {
                value: u64::from(self.reply.qos.raw),
            };
            let responder_bytes = parts
                .responder
                .map(|(zid, eid)| identity_bytes(zid, eid, None))
                .unwrap_or_default();
            let responder: Bytes<'_, 4294967295> =
                crate::codec_owned::sent(responder_bytes.as_slice())?;
            let qos_entry =
                (self.reply.qos != QosLevel::DEFAULT).then_some(zint_entry(QOS_EXT_HEADER, qos));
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
                .map(|ts| {
                    if !crate::sample::names_a_clock(ts.zid) {
                        return Err(CodecError::LengthOutOfRange);
                    }
                    crate::codec_owned::sent(ts.zid)
                })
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
            let source_info_bytes = match *self.reply.kind {
                PartsKind::Reply {
                    answer:
                        AnswerParts {
                            source_info: Some(info),
                            ..
                        },
                    ..
                } => identity_bytes(info.zid(), info.eid(), Some(info.sn())),
                _ => Vec::new(),
            };
            #[cfg(feature = "reply-source-info")]
            let source_info: Bytes<'_, 4294967295> =
                crate::codec_owned::sent(source_info_bytes.as_slice())?;
            #[cfg(feature = "pubsub-attachment")]
            let attachment_bytes = attachment.map(|attachment| attachment.to_vec());
            #[cfg(feature = "pubsub-attachment")]
            let attachment: Option<Bytes<'_, 4294967295>> = attachment_bytes
                .as_deref()
                .map(crate::codec_owned::sent)
                .transpose()?;
            // The entries a build carries: the source info, then the attachment.
            #[cfg(feature = "reply-source-info")]
            let source_info_entry = (!source_info_bytes.is_empty()).then_some(ExtEntryParts {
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
    use crate::reply_stage::{EncodingParts, PartsBody, TimestampParts};
    use crate::sample::SourceInfo;
    use crate::tx_buf::{over_slice, over_vec};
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
        let writer = ResponseWriter::new(&parts).expect("the reply is writable");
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
                                            answer: &AnswerParts::stated(
                                                body,
                                                encoding.map(crate::reply_stage::ReplyEncoding::of),
                                                timestamp,
                                                attachment.map(ReplyRun::of),
                                                source_info,
                                            ),
                                            stamp: None,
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
                                    answer: &AnswerParts::stated(
                                        if del {
                                            PartsBody::Del
                                        } else {
                                            PartsBody::Put(crate::byte_run::ReplyRun::of(
                                                &big[..payload_len],
                                            ))
                                        },
                                        encoding.map(crate::reply_stage::ReplyEncoding::of),
                                        None,
                                        None,
                                        None,
                                    ),
                                    stamp: None,
                                },
                            };
                            let writer = ResponseWriter::new(&parts).expect("writable");
                            let mut generic = [0u8; 2048];
                            let mut sink = SliceSink::new(&mut generic);
                            writer.encode_generic(&mut sink).expect("fits");
                            let generic_len = sink.position();
                            // The bytes through a window of a record, and appended to a vector,
                            // against the codec's own encoder.
                            assert_eq!(writer.direct_len(), generic_len, "the measure");
                            assert_eq!(writer.encoded_len(), Ok(generic_len), "the count");
                            let mut storage = [0u8; 2048];
                            let len = over_slice(&mut storage, |out| writer.write_wire(out));
                            assert_eq!(len, Ok(generic_len));
                            assert_eq!(storage[..generic_len], generic[..generic_len], "window");
                            let mut vector: Vec<u8> = Vec::new();
                            over_vec(&mut vector, |out| writer.write_wire(out)).expect("grows");
                            assert_eq!(vector, &generic[..generic_len], "vector");
                            taken += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(taken, 7 * 3 * 6 * 2 * 4, "the matrix ran whole");
    }

    /// A reply that does not fit is refused, one byte short as with no room at all, and stores
    /// nothing past its room; one that ends where its room does is written.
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
                answer: &AnswerParts::put(&[1u8; 40]),
                stamp: None,
            },
        };
        let writer = ResponseWriter::new(&parts).expect("writable");
        let whole = writer.direct_len();
        for room in [0, 1, whole - 1] {
            let mut storage = [0u8; 256];
            assert_eq!(
                over_slice(&mut storage[..room], |out| writer.write_wire(out)),
                Err(CodecError::BufferOverflow)
            );
            assert!(
                storage[room..].iter().all(|b| *b == 0),
                "held to {room}: nothing was written past the room"
            );
        }
        let mut storage = [0u8; 256];
        assert_eq!(
            over_slice(&mut storage[..whole], |out| writer.write_wire(out)),
            Ok(whole),
            "exactly fits"
        );
    }

    /// A reply with a field past its protocol bound, or a timestamp whose id names no clock, is
    /// refused with `LengthOutOfRange` by the direct path and by the codec's encoder alike, and
    /// nothing of it reaches the buffer; the same reply at the bound is written.
    #[test]
    fn a_reply_past_a_protocol_bound_is_refused_by_both_paths() {
        fn refused(
            keyexpr: &str,
            encoding: Option<EncodingParts<'_>>,
            timestamp: Option<TimestampParts<'_>>,
        ) -> Option<CodecError> {
            let parts = ReplyParts {
                rid: 1,
                keyexpr,
                responder: None,
                qos: QosLevel::DEFAULT,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: None,
                kind: PartsKind::Reply {
                    answer: &AnswerParts::stated(
                        PartsBody::Put(crate::byte_run::ReplyRun::of(b"x")),
                        encoding.map(crate::reply_stage::ReplyEncoding::of),
                        timestamp,
                        None,
                        None,
                    ),
                    stamp: None,
                },
            };
            let writer = ResponseWriter::new(&parts).expect("writable");
            let mut vector: Vec<u8> = Vec::new();
            let direct = over_vec(&mut vector, |out| writer.write_wire(out)).err();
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
        assert_eq!(
            refused(&past_key, None, None),
            Some(CodecError::LengthOutOfRange)
        );
        #[cfg(feature = "pubsub-timestamp")]
        for len in [0, 1, 15, 16] {
            let zid = &[0; 16][..len];
            assert_eq!(
                refused("demo/a", None, Some(TimestampParts { time: 1, zid })),
                Some(CodecError::LengthOutOfRange),
                "a timestamp whose id names no clock: {zid:?}"
            );
        }
        #[cfg(feature = "pubsub-encoding")]
        {
            let past_schema = alloc::vec![b's'; usize::from(u8::MAX) + 1];
            let encoding = EncodingParts {
                packed_id: (5 << 1) | 1,
                schema: Some(past_schema.as_slice()),
            };
            assert_eq!(
                refused("demo/a", Some(encoding), None),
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
                answer: &AnswerParts::put(b"x"),
                stamp: None,
            },
        };
        let writer = ResponseWriter::new(&parts).expect("writable");
        let mut vector: Vec<u8> = Vec::new();
        over_vec(&mut vector, |out| writer.write_wire(out)).expect("a key at the bound is written");
        assert_eq!(vector.len(), writer.direct_len());
    }

    /// A reply whose parts carry a timestamp stack is written with it, the last extension of its
    /// envelope, as the owned path writes it: after the QoS and the responder or alone, on a Reply
    /// and on an Err, for a stack with an interception and for one with none. Turned red by
    /// `ResponseWriter::write_wire` leaving the stack out of the envelope, or writing it ahead of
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
                answer: &AnswerParts::put(b"hello"),
                stamp: None,
            },
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err {
                error: &ErrParts {
                    encoding: None,
                    payload: b"boom",
                },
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

    /// A reply that states the default encoding, id 0 with no schema, is the bytes of one that states
    /// none, a Put's and an Err's, by the writer and by the owned path; one whose id or schema is
    /// another than the default's is not (CONTROL). Turned red by a field written for the default,
    /// which zenoh and zenoh-pico leave out of a message.
    #[test]
    fn a_reply_of_the_default_encoding_is_the_reply_that_states_none() {
        let bytes = |kind: PartsKind<'_>| {
            let parts = ReplyParts {
                rid: 7,
                keyexpr: "demo/a",
                responder: None,
                qos: QosLevel::DEFAULT,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: None,
                kind,
            };
            (lent_bytes(parts), owned_bytes(&parts))
        };
        let put = |encoding: Option<EncodingParts<'_>>| {
            bytes(PartsKind::Reply {
                answer: &AnswerParts::stated(
                    PartsBody::Put(crate::byte_run::ReplyRun::of(b"hello")),
                    encoding.map(crate::reply_stage::ReplyEncoding::of),
                    None,
                    None,
                    None,
                ),
                stamp: None,
            })
        };
        let typed = |packed_id, schema| Some(EncodingParts { packed_id, schema });
        assert_eq!(put(typed(0, None)), put(None), "a Put");
        for other in [typed(1 << 1, None), typed(1, Some(&b"s"[..]))] {
            let differs = cfg!(feature = "pubsub-encoding");
            assert_eq!(put(other) != put(None), differs, "CONTROL: {other:?}");
        }
        #[cfg(feature = "query-reply-err")]
        {
            let err = |encoding: ErrEncoding<'_>| {
                bytes(PartsKind::Err {
                    error: &ErrParts {
                        encoding,
                        payload: b"boom",
                    },
                })
            };
            assert_eq!(err(Some((0, None))), err(None), "an Err");
            for other in [Some((1, None)), Some((0, Some(&b"s"[..])))] {
                assert_ne!(err(other), err(None), "CONTROL: {other:?}");
            }
        }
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
                            kind: PartsKind::Err {
                                error: &ErrParts { encoding, payload },
                            },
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
                error: &ErrParts {
                    encoding: None,
                    payload: b"boom",
                },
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
                ..ErrForm::default()
            });
            assert_eq!(keyed.keyexpr, key);
            assert!(!WireReply::of(&keyed).is_keyless_err());
            let keyless = parts.with_err_form(ErrForm {
                key: ReplyErrKey::Empty,
                qos,
                ..ErrForm::default()
            });
            assert!(WireReply::of(&keyless).is_keyless_err());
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
                answer: &AnswerParts::put(b"ok"),
                stamp: None,
            },
            ..parts
        };
        assert_eq!(
            reply
                .with_err_form(ErrForm {
                    key: ReplyErrKey::Empty,
                    qos: ReplyErrQos::Query,
                    ..ErrForm::default()
                })
                .keyexpr,
            key
        );
        assert!(
            ResponseWriter::new(&ReplyParts {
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
        let writer = ResponseWriter::new(&parts).expect("writable");
        let mut generic = [0u8; 2048];
        let mut sink = SliceSink::new(&mut generic);
        writer.encode_generic(&mut sink).expect("fits");
        let generic_len = sink.position();
        assert_eq!(writer.direct_len(), generic_len, "the measure");
        assert_eq!(writer.encoded_len(), Ok(generic_len), "the count");
        let mut storage = [0u8; 2048];
        let len = over_slice(&mut storage, |out| writer.write_wire(out));
        assert_eq!(len, Ok(generic_len));
        assert_eq!(storage[..generic_len], generic[..generic_len]);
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
                                answer: &AnswerParts::stated(
                                    if del {
                                        PartsBody::Del
                                    } else {
                                        PartsBody::Put(crate::byte_run::ReplyRun::of(
                                            &big[..payload_len],
                                        ))
                                    },
                                    encoding.map(crate::reply_stage::ReplyEncoding::of),
                                    None,
                                    None,
                                    None,
                                ),
                                stamp: None,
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
                                    answer: &AnswerParts::stated(
                                        body,
                                        encoding.map(crate::reply_stage::ReplyEncoding::of),
                                        timestamp,
                                        attachment.map(ReplyRun::of),
                                        source_info,
                                    ),
                                    stamp: None,
                                },
                            };
                            direct_matches_generic(parts);
                            let writer = ResponseWriter::new(&parts).expect("writable");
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
                                error: &ErrParts {
                                    encoding,
                                    payload: &big[..payload_len],
                                },
                            },
                        });
                        taken += 1;
                    }
                }
            }
        }
        assert_eq!(taken, 3 * 2 * 2 * 5, "the matrix ran whole");
    }

    /// How a link names a reply's key is asked once for a reply that names one, and not for an Err
    /// that names none nor for a reply the wire refuses. Turned red by an `on_wire_by` that asks
    /// before it refuses, or names the key of an Err that has none.
    #[cfg(all(feature = "shared-key-ids", feature = "query-reply-err"))]
    #[test]
    fn a_link_is_asked_how_it_names_a_key_only_where_the_reply_names_one() {
        let sample = PartsKind::Reply {
            answer: &AnswerParts::put(b"x"),
            stamp: None,
        };
        let err = PartsKind::Err {
            error: &ErrParts {
                encoding: None,
                payload: b"boom",
            },
        };
        let mut seen = Vec::new();
        for (kind, keyexpr) in [(sample, "demo/a"), (err, ""), (sample, "")] {
            let parts = ReplyParts::new(1, keyexpr, None, QosLevel::DEFAULT, kind);
            let mut asked = 0usize;
            let writer = ResponseWriter::on_wire_by(WireReply::of(&parts), || {
                asked += 1;
                crate::shared_key_ids::ReplyKey::Mirrored {
                    id: 3,
                    suffix: None,
                    sender_mapping: false,
                }
            });
            seen.push((asked, writer.map(|writer| writer.key_name().id).ok()));
        }
        assert_eq!(seen, [(1, Some(3)), (0, Some(0)), (0, None)]);
    }

    #[test]
    fn a_reply_the_wire_cannot_carry_is_refused_not_cut() {
        let kind = PartsKind::Reply {
            answer: &AnswerParts::put(b"x"),
            stamp: None,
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
            ResponseWriter::new(&parts("", None)),
            Err(ResponseRefusal::EmptyKeyexpr)
        ));
        assert!(matches!(
            ResponseWriter::new(&parts("demo/a", Some((&[], 1)))),
            Err(ResponseRefusal::ResponderIdentity)
        ));
        assert!(matches!(
            ResponseWriter::new(&parts("demo/a", Some((&[0u8; 17], 1)))),
            Err(ResponseRefusal::ResponderIdentity)
        ));
        assert!(ResponseWriter::new(&parts("demo/a", Some((&[0u8; 16], 1)))).is_ok());
    }

    /// A reply named by the request's id and rest, in either space, is written as the owned reply
    /// is once `set_response_keyexpr_aliased` has named its key so: by the codec's encoder, by the
    /// transmit path (the direct writer for a plain reply), and counted alike. The literal is the
    /// CONTROL. A key past the literal's bound is refused by both sides whatever it is named by.
    ///
    /// Turned red by a direct writer that writes the literal whatever the key (`write_wire`'s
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
                                    answer: &AnswerParts::stated(body, None, timestamp, None, None),
                                    stamp: None,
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
                            let writer = ResponseWriter::on_wire_by(WireReply::of(&parts), || key)
                                .expect("writable");
                            let mut buffer = [0u8; 1024];
                            let mut sink = SliceSink::new(&mut buffer);
                            writer.encode(&mut sink).expect("the buffer holds it");
                            let len = sink.position();
                            assert_eq!(&buffer[..len], expected.as_slice(), "{key:?}: encoder");
                            assert_eq!(writer.encoded_len(), Ok(len), "{key:?}: the count");
                            let mut vector: Vec<u8> = Vec::new();
                            over_vec(&mut vector, |out| writer.write_wire(out)).expect("grows");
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
                answer: &AnswerParts::put(b"x"),
                stamp: None,
            },
        };
        assert!(
            QueryReply::from_parts(&parts).into_response().is_err(),
            "CONTROL: the owned reply refuses the key"
        );
        let writer = ResponseWriter::on_wire_by(WireReply::of(&parts), || ReplyKey::Mirrored {
            id: 43,
            suffix: Some("/x"),
            sender_mapping: false,
        })
        .expect("writable");
        assert_eq!(writer.encoded_len(), Err(CodecError::LengthOutOfRange));
    }
}
