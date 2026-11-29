// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A `get` written straight into the slot its link lends, from the borrowed description of it
//! ([`GetParts`]): no owned `Request`, no `String`, no `Vec`, so a query is asked with nothing
//! allocated after the session opened, whatever it carries.
//!
//! The writer writes the bytes the owned builder (`request_build::RequestQueryBuilder`) writes
//! for the same description, which the module's tests hold for every combination of key, envelope
//! extension and body extension the description can state: the envelope's QoS, target and timeout,
//! and the Query's consolidation, parameters, value, source info and attachment, each only in a
//! build that composes it, as the owned builder reads them.
//!
//! It writes the bytes itself rather than describe them to the codec, as `lent_push` does for a
//! publication: the codec's form of a Query's value extension holds the encoding and the payload as
//! one slice, which the caller does not have without a copy. The timestamp stack a query starts is the
//! last envelope extension, written by its one writer (`ts_stack::TsStack::write`).
//!
//! [`GetParts`]: crate::query_parts::GetParts

use sce_forge_runtime::codec::{CodecError, SceSink};
use wz_codecs::vle::zint_len as vle_len;

use crate::declare_ext_qos::QOS_EXT_HEADER;
use crate::ext_header::{body_eid, ext_identity, EXT_ENC_Z64, EXT_FLAG_Z};
use crate::lent_layout::Layout;
use crate::query_mode::TARGET_EXT_ID;
use crate::query_parts::{GetParts, QueryParts};
use crate::reply_stage::EncodingParts;
use crate::request_routing_context::TIMEOUT_EXT_ID;
use crate::sample::{QosLevel, SourceInfo};
use crate::wireexpr_build::NAMED_FLAG;

/// `_Z_MID_N_REQUEST` with `M`: the key's id is in the sender's mapping, as the owned builder's
/// `Local` arm states it.
const REQUEST_HEADER: u8 = 0x1C | 0x40;

/// The Request header's flag that an extension chain follows the key.
const REQUEST_FLAG_Z: u8 = 0x80;

/// `_Z_MID_Z_QUERY`.
const QUERY_HEADER: u8 = 0x03;
/// The Query header's flags: a consolidation, parameters, an extension chain follow.
const QUERY_FLAG_C: u8 = 0x20;
const QUERY_FLAG_P: u8 = 0x40;
const QUERY_FLAG_Z: u8 = 0x80;

/// The envelope's target and timeout extensions, as the owned builder writes them: the target
/// mandatory, the timeout not.
const TARGET_HEADER: u8 = ext_identity(TARGET_EXT_ID, true, EXT_ENC_Z64);
const TIMEOUT_HEADER: u8 = ext_identity(TIMEOUT_EXT_ID, false, EXT_ENC_Z64);

/// The longest schema an encoding carries (the codec's bound on `Encoding::schema`).
const SCHEMA_MAX: usize = 255;

/// Whether the build composes each slot of the Query, as the owned builder's metadata path reads
/// them. Read as constants, so the writer is the same code in every build and leaves out what the
/// build does not compose.
const PARAMETERS_RIDE: bool = cfg!(feature = "query-selector-parameters");
const VALUE_RIDES: bool = cfg!(feature = "query-value");
const SOURCE_INFO_RIDES: bool = cfg!(feature = "query-source-info");
const ATTACHMENT_RIDES: bool = cfg!(feature = "query-attachment");

/// A `get`, ready to encode.
#[derive(Debug, Clone, Copy)]
pub struct RequestWriter<'a> {
    parts: GetParts<'a>,
}

impl<'a> RequestWriter<'a> {
    /// The writer for `parts`: every query a description states, its timestamp stack included.
    pub const fn new(parts: GetParts<'a>) -> Self {
        Self { parts }
    }

    /// The parts the writer writes, which the network counters read the get by.
    pub const fn parts(&self) -> &GetParts<'a> {
        &self.parts
    }

    /// The bytes the network counters charge the get's payload by: the payload of its value and
    /// its attachment, each as far as the build writes it, as the owned `Request` of the same
    /// parts carries them.
    #[cfg(feature = "transport-stats")]
    pub fn payload_len(&self) -> usize {
        let [value, _, attachment] = body_extensions(&self.parts.query);
        let value = match value {
            Some(BodyExtension::Value { payload, .. }) => payload.len(),
            _ => 0,
        };
        let attachment = match attachment {
            Some(BodyExtension::Attachment(bytes)) => bytes.len(),
            _ => 0,
        };
        value.saturating_add(attachment)
    }

    /// Encode the `Request` into `sink` in turn, by the one layout of a get (a transmit sink is
    /// written through [`Self::encode_tx`], which stores a get in the window its buffer lends).
    /// `LengthOutOfRange`, before a byte is written, for what the owned builder refuses: a key
    /// suffix past the protocol's `u16` length, parameters, a value or an attachment past its
    /// `u32` length, a schema past `SCHEMA_MAX`, and a source info whose id is not 1 to 16 bytes.
    pub fn encode(&self, sink: &mut dyn SceSink<Error = CodecError>) -> Result<(), CodecError> {
        let body = self.checked_body()?;
        let mut out = Layout::in_turn(sink);
        self.write_layout(&body, &mut out);
        out.finish()
    }

    /// [`Self::encode`] into a transmit sink: the get's bytes stored where they go, into the whole
    /// room of a buffer with an end (a slot) with no count of them first, or into a window of the
    /// counted length of one without; a buffer that hands out no window is written in turn by the
    /// same layout. Refused as [`Self::encode`] refuses it, and with `BufferOverflow`, nothing of
    /// it kept, where it does not fit.
    pub fn encode_tx<B: crate::tx_buf::TxBuf<Error = CodecError> + ?Sized>(
        &self,
        sink: &mut crate::tx_buf::TxSink<'_, B>,
    ) -> Result<(), CodecError> {
        let body = self.checked_body()?;
        let at = sink.position();
        if let Some(room) = sink.reserve_rest() {
            let total = room.len();
            let mut out = Layout::window(room);
            self.write_layout(&body, &mut out);
            let written = out.left().map(|left| total.wrapping_sub(left));
            sink.rewind_to(at.saturating_add(written.unwrap_or(0)));
            return match written {
                Some(_) => Ok(()),
                None => Err(CodecError::BufferOverflow),
            };
        }
        match sink.reserve(self.counted(&body))? {
            Some(window) => {
                let mut out = Layout::window(window);
                self.write_layout(&body, &mut out);
                if out.left() == Some(0) {
                    Ok(())
                } else {
                    Err(CodecError::BufferOverflow)
                }
            }
            None => {
                let mut out = Layout::in_turn(sink);
                self.write_layout(&body, &mut out);
                out.finish()
            }
        }
    }

    /// The bytes [`Self::encode`] writes for the get, laid out by its one layout with nothing
    /// written: the size a session asks its link to lend for it. Refused as [`Self::encode`]
    /// refuses it.
    pub fn encoded_len(&self) -> Result<usize, CodecError> {
        let body = self.checked_body()?;
        Ok(self.counted(&body))
    }

    /// The bytes [`Self::write_layout`] lays out for the get whose body is `body`.
    fn counted(&self, body: &Body<'a>) -> usize {
        let mut out = Layout::count();
        self.write_layout(body, &mut out);
        out.counted()
    }

    /// The get's bytes into `out`, its body's extensions `body` as [`Self::checked_body`] read
    /// them: the Request's header (the `N` bit when a suffix follows the key's id, the chain flag
    /// when an extension follows), the request id, the key's id and suffix, the envelope's
    /// extensions in the owned builder's order (the timestamp stack the last), then the Query's
    /// header, its consolidation, its parameters and its body's extensions, each entry with its
    /// length.
    ///
    /// The one body of the get's bytes, for its count, its window and its sink alike: out of line,
    /// so no caller holds a copy of it.
    #[inline(never)]
    fn write_layout(&self, body: &Body<'a>, out: &mut Layout<'_>) {
        let GetParts { rid, key, query } = self.parts;
        let suffix = key.suffix();
        let parameters = sent_parameters(&query);
        let envelope = envelope_extensions(&query);
        #[cfg(feature = "pubsub-ts-stack")]
        let stack = query.ts_stack;
        #[cfg(not(feature = "pubsub-ts-stack"))]
        let stack: Option<core::convert::Infallible> = None;

        let chained = envelope.iter().any(Option::is_some) || stack.is_some();
        out.byte(
            REQUEST_HEADER
                | if suffix.is_some() { NAMED_FLAG } else { 0 }
                | if chained { REQUEST_FLAG_Z } else { 0 },
        );
        out.vle(u64::from(rid));
        out.vle(u64::from(key.id()));
        if let Some(text) = suffix {
            out.vle(widen(text.len()));
            out.bytes(text.as_bytes());
        }
        let mut entries = envelope.iter().flatten().peekable();
        while let Some(&(header, value)) = entries.next() {
            out.byte(continued(
                header,
                entries.peek().is_some() || stack.is_some(),
            ));
            out.vle(value);
        }
        // The timestamp stack is the last envelope extension, as the owned builder places it, laid
        // out by its one writer.
        #[cfg(feature = "pubsub-ts-stack")]
        if let Some(stack) = stack {
            out.byte(crate::ts_stack::TS_STACK_EXT_HEADER);
            out.vle(widen(stack.encoded_len()));
            let Ok(()) = stack.write(out);
        }

        out.byte(
            QUERY_HEADER
                | if query.consolidation.is_some() {
                    QUERY_FLAG_C
                } else {
                    0
                }
                | if parameters.is_some() {
                    QUERY_FLAG_P
                } else {
                    0
                }
                | if body.iter().any(Option::is_some) {
                    QUERY_FLAG_Z
                } else {
                    0
                },
        );
        if let Some(mode) = query.consolidation {
            out.vle(u64::from(mode.wire_byte()));
        }
        if let Some((stated, suffix)) = parameters {
            out.vle(widen(stated.len().saturating_add(suffix.len())));
            out.bytes(stated);
            out.bytes(suffix);
        }
        let mut entries = body.iter().flatten().peekable();
        while let Some((extension, len)) = entries.next() {
            out.byte(continued(extension.header(), entries.peek().is_some()));
            out.vle(*len);
            extension.write_body(out);
        }
    }

    /// What [`Self::encode`] refuses before a byte is written, as the owned builder refuses it (a
    /// key suffix past the protocol's `u16` length, parameters, a value or an attachment past its
    /// `u32` length, a schema past `SCHEMA_MAX`, a source info whose id is not 1 to 16 bytes), and
    /// otherwise the body's extensions with the length of each: one reading for the writer and
    /// the count.
    fn checked_body(&self) -> Result<Body<'a>, CodecError> {
        let GetParts { key, query, .. } = self.parts;
        if key
            .suffix()
            .is_some_and(|text| u16::try_from(text.len()).is_err())
        {
            return Err(CodecError::LengthOutOfRange);
        }
        if sent_parameters(&query).is_some_and(|(stated, suffix)| {
            match stated.len().checked_add(suffix.len()) {
                Some(len) => u32::try_from(len).is_err(),
                None => true,
            }
        }) {
            return Err(CodecError::LengthOutOfRange);
        }
        let [value, source_info, attachment] = body_extensions(&query);
        Ok([
            measured(value)?,
            measured(source_info)?,
            measured(attachment)?,
        ])
    }
}

/// `header` with the chain-continuation bit set when another entry follows it, and clear on the
/// last.
const fn continued(header: u8, more: bool) -> u8 {
    if more {
        header | EXT_FLAG_Z
    } else {
        header & !EXT_FLAG_Z
    }
}

/// The parameters the Query carries, as the bytes stated and the flag written after them
/// (`QueryParts::anyke`): none when both are empty, and none in a build that does not compose
/// them, as the owned builder's metadata path reads them (`query-selector-parameters`).
fn sent_parameters<'a>(query: &QueryParts<'a>) -> Option<(&'a [u8], &'static [u8])> {
    let suffix = if query.anyke {
        crate::selector_params::anyke_suffix(query.parameters)
    } else {
        &[]
    };
    Some((query.parameters, suffix))
        .filter(|(stated, suffix)| PARAMETERS_RIDE && !(stated.is_empty() && suffix.is_empty()))
}

/// The envelope's extensions, in the owned builder's order: the QoS unless it is the default, the
/// target, the timeout unless it is zero. Each is a header and an integer.
fn envelope_extensions(query: &QueryParts<'_>) -> [Option<(u8, u64)>; 3] {
    [
        (query.qos != QosLevel::DEFAULT).then_some((QOS_EXT_HEADER, u64::from(query.qos.raw))),
        query
            .target
            .map(|target| (TARGET_HEADER, u64::from(target.wire_byte()))),
        (query.timeout_ms != 0).then_some((TIMEOUT_HEADER, u64::from(query.timeout_ms))),
    ]
}

/// An extension of the Query body: a header and a body of bytes, written in the owned builder's
/// order (the value, then the source info, then the attachment).
#[derive(Debug, Clone, Copy)]
enum BodyExtension<'a> {
    /// The value: its encoding, then its payload.
    Value {
        encoding: EncodingParts<'a>,
        payload: &'a [u8],
    },
    /// The source the query names.
    SourceInfo(&'a SourceInfo),
    /// The attachment.
    Attachment(&'a [u8]),
}

/// The body's extensions, each with the length of its body, as [`RequestWriter::checked_body`]
/// reads them: what the writer lays out after the Query's header.
type Body<'a> = [Option<(BodyExtension<'a>, u64)>; 3];

/// The body's extensions the build composes and the query states. A value of no payload under
/// the zero encoding is none, as zenoh-pico's `.body` predicate and the owned builder read it.
fn body_extensions<'a>(query: &QueryParts<'a>) -> [Option<BodyExtension<'a>>; 3] {
    let value = query
        .value
        .filter(|(encoding, payload)| {
            VALUE_RIDES
                && (!payload.is_empty() || encoding.packed_id > 1 || encoding.schema.is_some())
        })
        .map(|(encoding, payload)| BodyExtension::Value { encoding, payload });
    let source_info = query
        .source_info
        .filter(|_| SOURCE_INFO_RIDES)
        .map(BodyExtension::SourceInfo);
    let attachment = Some(query.attachment)
        .filter(|bytes| ATTACHMENT_RIDES && !bytes.is_empty())
        .map(BodyExtension::Attachment);
    [value, source_info, attachment]
}

/// `extension` with the length of its body, or the refusal of a body past its bound.
fn measured(
    extension: Option<BodyExtension<'_>>,
) -> Result<Option<(BodyExtension<'_>, u64)>, CodecError> {
    extension
        .map(|extension| Ok((extension, extension.body_len()?)))
        .transpose()
}

impl BodyExtension<'_> {
    /// The extension's header, without the chain-continuation bit.
    const fn header(&self) -> u8 {
        match self {
            Self::Value { .. } => body_eid::QUERY_VALUE,
            Self::SourceInfo(_) => body_eid::SOURCE_INFO,
            Self::Attachment(_) => body_eid::QUERY_ATTACHMENT,
        }
    }

    /// The length of the extension's body, which the wire writes before it.
    fn body_len(&self) -> Result<u64, CodecError> {
        let len = match self {
            Self::Value { encoding, payload } => {
                let schema = match encoding.schema {
                    Some(schema) if schema.len() > SCHEMA_MAX => {
                        return Err(CodecError::LengthOutOfRange)
                    }
                    Some(schema) => vle_len(widen(schema.len())).checked_add(schema.len()),
                    None => Some(0),
                };
                schema
                    .and_then(|schema| {
                        vle_len(u64::from(encoding_word(*encoding))).checked_add(schema)
                    })
                    .and_then(|head| head.checked_add(payload.len()))
            }
            Self::SourceInfo(info) => {
                let zid = source_zid(info)?;
                vle_len(u64::from(info.eid))
                    .checked_add(vle_len(u64::from(info.sn)))
                    .and_then(|ids| ids.checked_add(zid.len()))
                    .and_then(|body| body.checked_add(1))
            }
            Self::Attachment(bytes) => Some(bytes.len()),
        };
        len.and_then(|len| u32::try_from(len).ok())
            .map(u64::from)
            .ok_or(CodecError::LengthOutOfRange)
    }

    /// Lay out the extension's body, its bounds held by [`Self::body_len`] before it.
    fn write_body(&self, out: &mut Layout<'_>) {
        match self {
            Self::Value { encoding, payload } => {
                out.vle(u64::from(encoding_word(*encoding)));
                if let Some(schema) = encoding.schema {
                    out.vle(widen(schema.len()));
                    out.bytes(schema);
                }
                out.bytes(payload);
            }
            Self::SourceInfo(info) => {
                // An id of 1 to 16 bytes (`source_zid`, which `body_len` held): its length less
                // one, in the high nibble.
                let zid = info.zid_prefix();
                out.byte((zid.len() as u8).wrapping_sub(1).wrapping_shl(4));
                out.bytes(zid);
                out.vle(u64::from(info.eid));
                out.vle(u64::from(info.sn));
            }
            Self::Attachment(bytes) => out.bytes(bytes),
        }
    }
}

/// The id word an encoding is written as: its id, and in the low bit whether a schema follows.
const fn encoding_word(encoding: EncodingParts<'_>) -> u32 {
    (encoding.packed_id & !1) | if encoding.schema.is_some() { 1 } else { 0 }
}

/// The id a source info names, refused as `LengthOutOfRange` unless it is 1 to 16 bytes, which
/// the wire's nibble carries.
fn source_zid(info: &SourceInfo) -> Result<&[u8], CodecError> {
    let zid = info.zid_prefix();
    if zid.is_empty() || zid.len() > 16 {
        return Err(CodecError::LengthOutOfRange);
    }
    Ok(zid)
}

/// A length as the wire's integer.
fn widen(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::declare_ext_qos::QOS_DECLARE;
    use crate::query_mode::{ConsolidationMode, QueryTarget};
    use crate::wire_key::WireKey;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::SliceSink;

    /// The bytes the owned path writes for `parts`.
    fn owned_bytes(parts: &GetParts<'_>) -> Result<Vec<u8>, CodecError> {
        let request = parts.owned_request()?;
        let view = request.try_as_borrowed().expect("a view");
        Ok(view.encode_to_vec())
    }

    /// The bytes the writer writes for `parts`, which its count states, or the refusal both make.
    fn lent_bytes(parts: GetParts<'_>) -> Result<Vec<u8>, CodecError> {
        let writer = RequestWriter::new(parts);
        let mut buffer = alloc::vec![0u8; 4096];
        let mut sink = SliceSink::new(&mut buffer);
        let written = writer.encode(&mut sink);
        let len = sink.position();
        match written {
            Ok(()) => assert_eq!(
                writer.encoded_len(),
                Ok(len),
                "the count is the bytes written"
            ),
            Err(error) => {
                assert_eq!(
                    writer.encoded_len(),
                    Err(error),
                    "the count refuses it alike"
                );
                return Err(error);
            }
        }
        Ok(buffer.get(..len).expect("within the buffer").to_vec())
    }

    fn keys() -> [WireKey<'static>; 4] {
        [
            WireKey::literal("demo/**").expect("a literal"),
            WireKey::literal("demo/example/zenoh-rs-pub").expect("a literal"),
            WireKey::from_parts(5, None).expect("an id"),
            WireKey::from_parts(300, Some("/tail")).expect("an id and a suffix"),
        ]
    }

    /// The envelope and the key: every key form, request ids of every VLE width, every
    /// consolidation, target, timeout width and QoS, with and without parameters.
    #[test]
    fn a_get_is_written_as_the_owned_path_writes_it() {
        let consolidations = [
            None,
            Some(ConsolidationMode::None),
            Some(ConsolidationMode::Monotonic),
            Some(ConsolidationMode::Latest),
        ];
        let targets = [None, Some(QueryTarget::All), Some(QueryTarget::AllComplete)];
        let parameters: [&[u8]; 3] = [b"", b"_time=[..]", &[b'p'; 200]];
        let mut compared = 0usize;
        for key in keys() {
            for rid in [0u32, 1, 300, u32::MAX] {
                for consolidation in consolidations {
                    for target in targets {
                        for params in parameters {
                            for timeout_ms in [0u32, 1, 10_000, u32::MAX] {
                                for qos in [QosLevel::DEFAULT, QOS_DECLARE] {
                                    let parts = GetParts {
                                        rid,
                                        key,
                                        query: QueryParts {
                                            parameters: params,
                                            consolidation,
                                            target,
                                            timeout_ms,
                                            qos,
                                            ..QueryParts::PLAIN
                                        },
                                    };
                                    assert_eq!(lent_bytes(parts), owned_bytes(&parts), "{parts:?}");
                                    compared += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        // Every combination was compared; a loop that compared none would pass.
        assert_eq!(compared, 4 * 4 * 4 * 3 * 3 * 4 * 2);
    }

    /// The body's extensions: each alone and together, a value with and without a payload and a
    /// schema (the empty one under the zero encoding is none), source infos of the shortest and
    /// the longest id, and attachments of one and of many bytes.
    #[test]
    fn a_gets_body_extensions_are_written_as_the_owned_path_writes_them() {
        let schema = [b's'; 200];
        let values: [Option<(EncodingParts<'_>, &[u8])>; 6] = [
            None,
            Some((
                EncodingParts {
                    packed_id: 0,
                    schema: None,
                },
                b"",
            )),
            Some((
                EncodingParts {
                    packed_id: 0,
                    schema: None,
                },
                b"payload",
            )),
            Some((
                EncodingParts {
                    packed_id: 0x0A,
                    schema: None,
                },
                b"",
            )),
            Some((
                EncodingParts {
                    packed_id: 0x0B,
                    schema: Some(b"json"),
                },
                b"{}",
            )),
            Some((
                EncodingParts {
                    packed_id: 0x0B,
                    schema: Some(&schema),
                },
                &[9u8; 300],
            )),
        ];
        let short = SourceInfo::new(&[1], 0, 0);
        let long = SourceInfo::new(&[2; 16], u32::MAX, 300);
        let sources = [None, Some(&short), Some(&long)];
        let attachments: [&[u8]; 3] = [b"", b"a", &[3u8; 200]];
        let mut compared = 0usize;
        for key in keys() {
            for value in values {
                for source_info in sources {
                    for attachment in attachments {
                        let parts = GetParts {
                            rid: 7,
                            key,
                            query: QueryParts {
                                consolidation: Some(ConsolidationMode::Latest),
                                timeout_ms: 2_000,
                                value,
                                source_info,
                                attachment,
                                ..QueryParts::PLAIN
                            },
                        };
                        assert_eq!(lent_bytes(parts), owned_bytes(&parts), "{parts:?}");
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 4 * 6 * 3 * 3);
    }

    /// A get whose parameters are followed by the reply-keyexpr-any flag is written as the owned
    /// path writes it, and as a get whose parameters spell the flag themselves: the same bytes,
    /// the flag written after the stated ones with nothing copied. Turned red by a suffix written
    /// in another form, or a length that leaves it out.
    #[test]
    fn a_get_that_appends_anyke_is_written_as_one_that_spells_it() {
        let cases: [(&[u8], &[u8]); 2] = [(b"", b"_anyke"), (b"_sn=7..", b"_sn=7..;_anyke")];
        let mut compared = 0usize;
        for (stated, spelled) in cases {
            for key in keys() {
                let appended = GetParts {
                    rid: 7,
                    key,
                    query: QueryParts {
                        parameters: stated,
                        anyke: true,
                        ..QueryParts::PLAIN
                    },
                };
                let written = GetParts {
                    rid: 7,
                    key,
                    query: QueryParts {
                        parameters: spelled,
                        ..QueryParts::PLAIN
                    },
                };
                let lent = lent_bytes(appended).expect("written");
                assert_eq!(lent, lent_bytes(written).expect("written"), "{appended:?}");
                assert_eq!(lent, owned_bytes(&appended).expect("built"), "{appended:?}");
                compared += 1;
            }
        }
        assert_eq!(compared, 2 * keys().len());
    }

    /// A key past the protocol's `u16` length is refused before a byte is written.
    #[test]
    fn a_get_of_a_key_past_its_protocol_bound_is_refused_at_encode() {
        let past_bound = "k".repeat(usize::from(u16::MAX) + 1);
        let parts = GetParts {
            rid: 1,
            key: WireKey::literal(&past_bound).expect("a literal"),
            query: QueryParts::PLAIN,
        };
        let writer = RequestWriter::new(parts);
        let mut buffer = [0u8; 16];
        let mut sink = SliceSink::new(&mut buffer);
        assert_eq!(
            writer.encode(&mut sink).err(),
            Some(CodecError::LengthOutOfRange)
        );
        assert_eq!(sink.position(), 0, "nothing is written");
        assert_eq!(writer.encoded_len(), Err(CodecError::LengthOutOfRange));
    }

    /// What the owned builder refuses, the writer refuses, before a byte is written: a source
    /// info naming no id, and a schema past the codec's bound.
    #[test]
    fn what_the_owned_builder_refuses_the_writer_refuses() {
        let nobody = SourceInfo::default();
        let long_schema = [b's'; SCHEMA_MAX + 1];
        let refused = [
            QueryParts {
                source_info: Some(&nobody),
                ..QueryParts::PLAIN
            },
            QueryParts {
                value: Some((
                    EncodingParts {
                        packed_id: 1,
                        schema: Some(&long_schema),
                    },
                    b"",
                )),
                ..QueryParts::PLAIN
            },
        ];
        for query in refused {
            let parts = GetParts {
                rid: 1,
                key: WireKey::literal("demo/a").expect("a literal"),
                query,
            };
            let writer = RequestWriter::new(parts);
            let mut buffer = [0u8; 512];
            let mut sink = SliceSink::new(&mut buffer);
            let lent = writer.encode(&mut sink).err();
            assert_eq!(
                writer.encoded_len().err(),
                lent,
                "the count refuses it alike"
            );
            if SOURCE_INFO_RIDES && VALUE_RIDES {
                assert_eq!(lent, Some(CodecError::LengthOutOfRange), "{query:?}");
                assert!(
                    owned_bytes(&parts).is_err(),
                    "the owned builder refuses it too"
                );
                assert_eq!(sink.position(), 0, "nothing is written");
            } else {
                assert_eq!(lent, owned_bytes(&parts).err(), "{query:?}");
            }
        }
    }

    /// A query that starts a timestamp stack carries it as the last envelope extension, the owned
    /// path's bytes, alone and behind the QoS and the timeout. Turned red by a stack written in
    /// another place or form, or a chain whose continuation bits disagree with the owned one.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn a_get_that_starts_a_timestamp_stack_is_written_as_the_owned_path_writes_it() {
        let mut stack = crate::ts_stack::TsStack::new(crate::ts_stack::point::SEND);
        assert!(stack.record(crate::ts_stack::point::SEND, alloc::vec![9, 8, 7], false));
        let mut compared = 0usize;
        for (qos, timeout_ms) in [(QosLevel::DEFAULT, 0), (QOS_DECLARE, 2_500)] {
            for key in keys() {
                let parts = GetParts {
                    rid: 7,
                    key,
                    query: QueryParts {
                        qos,
                        timeout_ms,
                        ts_stack: Some(&stack),
                        ..QueryParts::PLAIN
                    },
                };
                assert_eq!(
                    lent_bytes(parts).expect("written"),
                    owned_bytes(&parts).expect("built"),
                    "{qos:?} {timeout_ms}"
                );
                compared += 1;
            }
        }
        assert_eq!(compared, 2 * keys().len());
    }

    /// A get stored by the transmit path is the bytes of the sink in turn, in each place a buffer
    /// gives: the whole room of a slice, a slice held to a budget, a vector's window of the count,
    /// and a buffer that hands out no window, written in turn. One that does not fit is refused
    /// whole, nothing of it kept. Turned red by a window path that lays out another get than
    /// `encode`, by a count (`counted`) that is not the bytes laid out, or by a window kept after a
    /// refusal.
    #[test]
    fn a_get_is_stored_by_the_transmit_path_as_it_is_written_in_turn() {
        /// A buffer that hands out no window.
        struct NoWindow(Vec<u8>);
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
                self.0.extend_from_slice(bytes);
                Ok(())
            }
        }
        use crate::tx_buf::TxBuf as _;
        let short = SourceInfo::new(&[1], 0, 0);
        let queries = [
            QueryParts::PLAIN,
            QueryParts {
                parameters: b"_time=[..]",
                consolidation: Some(ConsolidationMode::Latest),
                target: Some(QueryTarget::All),
                timeout_ms: 10_000,
                qos: QOS_DECLARE,
                source_info: Some(&short),
                attachment: b"att",
                value: Some((
                    EncodingParts {
                        packed_id: 0x0B,
                        schema: Some(b"json"),
                    },
                    b"{}",
                )),
                ..QueryParts::PLAIN
            },
        ];
        let mut compared = 0usize;
        for key in keys() {
            for query in queries {
                let parts = GetParts {
                    rid: 300,
                    key,
                    query,
                };
                let expected = lent_bytes(parts).expect("written");
                let writer = RequestWriter::new(parts);
                let mut storage = [0u8; 512];
                let mut slice = crate::tx_buf::SliceTxBuf::new(&mut storage);
                writer
                    .encode_tx(&mut crate::tx_buf::TxSink::over(&mut slice))
                    .expect("fits");
                assert_eq!(slice.as_slice(), expected.as_slice(), "{parts:?}: window");
                let mut storage = [0u8; 512];
                let mut slice = crate::tx_buf::SliceTxBuf::new(&mut storage);
                slice.hold_to(expected.len());
                writer
                    .encode_tx(&mut crate::tx_buf::TxSink::over(&mut slice))
                    .expect("exactly fits");
                assert_eq!(slice.as_slice(), expected.as_slice(), "{parts:?}: held");
                let mut vector: Vec<u8> = Vec::new();
                writer
                    .encode_tx(&mut crate::tx_buf::TxSink::over(&mut vector))
                    .expect("grows");
                assert_eq!(vector, expected, "{parts:?}: vector");
                let mut in_turn = NoWindow(Vec::new());
                writer
                    .encode_tx(&mut crate::tx_buf::TxSink::over(&mut in_turn))
                    .expect("written in turn");
                assert_eq!(in_turn.0, expected, "{parts:?}: in turn");
                let mut storage = [0u8; 512];
                let mut slice = crate::tx_buf::SliceTxBuf::new(&mut storage);
                slice.hold_to(expected.len() - 1);
                assert_eq!(
                    writer.encode_tx(&mut crate::tx_buf::TxSink::over(&mut slice)),
                    Err(CodecError::BufferOverflow)
                );
                assert_eq!(slice.len(), 0, "{parts:?}: nothing of it is kept");
                compared += 1;
            }
        }
        assert_eq!(compared, keys().len() * 2);
    }

    /// The length the writer states for a body is the number of bytes it writes, at every VLE
    /// width the length counter meets.
    #[test]
    fn the_vle_length_is_the_bytes_the_codec_writes() {
        for value in [
            0u64,
            0x7F,
            0x80,
            0x3FFF,
            0x4000,
            u64::from(u32::MAX),
            u64::MAX,
        ] {
            let mut buffer = [0u8; 16];
            let mut sink = SliceSink::new(&mut buffer);
            sink.write_vle_u64(value).expect("room");
            assert_eq!(vle_len(value), sink.position(), "{value:#x}");
        }
    }
}
