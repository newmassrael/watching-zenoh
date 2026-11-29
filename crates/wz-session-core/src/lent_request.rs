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
//! The bytes are the codec's: the description is presented to the entry of `RequestWire` for a
//! Query (`encode_codec_zenoh_query`) as the envelope's parts and a source of the Query of this
//! module's own, which presents what lies in several places as a run of slices (SCE ADR 0171,
//! decision 7): the parameters and the `_anyke` flag after them, and a value's encoding head, its
//! schema and its payload. Nothing is copied together. A value's encoding head is laid out here:
//! every ZBuf entry of a Query, the attachment and the source info as well as the value, is read
//! as one codec (`query_value_zbuf`), so the value's body cannot be described as an encoding and
//! a payload without describing the other entries so too. The timestamp stack a query starts is
//! the last envelope extension.
//!
//! [`GetParts`]: crate::query_parts::GetParts

use sce_forge_runtime::codec::{
    Bounded, BoundedIter, ByteRun, CodecError, Gathered, Lawful, SceSink,
};
use wz_codecs::encoding::{EncodingParts as CodecEncodingParts, EncodingSource};
use wz_codecs::ext_entry::{ExtEntryParts, ExtEntryPartsBody};
use wz_codecs::ext_unit::{ExtUnitParts, ExtUnitSource};
use wz_codecs::ext_zint::{ExtZintParts, ExtZintSource};
use wz_codecs::query::{QueryExtensionsLaw, QuerySource};
use wz_codecs::query_ext_entry::{
    QueryExtEntryEnvelopeSource, QueryExtEntrySource, QueryExtEntryVariantSource,
};
use wz_codecs::query_value_zbuf::{QueryValueZbufAfterShm, QueryValueZbufSource};
use wz_codecs::request::{RequestEnvelopeParts, RequestWire};
use wz_codecs::wireexpr::{WireexprParts, WireexprPartsBody};
use wz_codecs::wireexpr_local::WireexprLocalParts;
use wz_codecs::zbuf_slice::{ZbufSliceParts, ZbufSliceSource};

use crate::declare_ext_qos::QOS_EXT_HEADER;
use crate::ext_header::{body_eid, ext_identity, EXT_ENC_Z64};
use crate::lent_layout::{filled, Layout, UNUSED_ENTRY};
use crate::query_mode::TARGET_EXT_ID;
use crate::query_parts::{GetParts, QueryParts};
use crate::reply_stage::EncodingParts;
use crate::request_routing_context::TIMEOUT_EXT_ID;
use crate::sample::{QosLevel, SourceInfo};

/// `_Z_MID_N_REQUEST` with `M`: the key's id is in the sender's mapping, as the owned builder's
/// `Local` arm states it. The codec sets `N` from the key and `Z` from the chain.
const REQUEST_HEADER: u8 = wz_codecs::wire_const::N_MID_REQUEST | 0x40;

/// `_Z_MID_Z_QUERY`. The codec sets `C`, `P` and `Z` from what the Query presents.
const QUERY_HEADER: u8 = 0x03;

/// The envelope's target and timeout extensions, as the owned builder writes them: the target
/// mandatory, the timeout not.
const TARGET_HEADER: u8 = ext_identity(TARGET_EXT_ID, true, EXT_ENC_Z64);
const TIMEOUT_HEADER: u8 = ext_identity(TIMEOUT_EXT_ID, false, EXT_ENC_Z64);

/// The longest schema an encoding carries (the codec's bound on `Encoding::schema`).
const SCHEMA_MAX: usize = 255;

/// The longest body a ZBuf extension carries: upstream reads its length as a `u32`.
const ZBUF_MAX: usize = 4_294_967_295;

/// The longest encoding head a value's body starts with: the id word's five VLE bytes and the
/// schema length's two.
const ENCODING_HEAD_MAX: usize = 5 + 2;

/// The entries the envelope's chain holds at most: the QoS, the target, the timeout, the stack.
const ENVELOPE_ENTRIES: usize = 4;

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
        let value = sent_value(&self.parts.query).map_or(0, |(_, payload)| payload.len());
        let attachment = sent_attachment(&self.parts.query).map_or(0, <[u8]>::len);
        value.saturating_add(attachment)
    }

    /// Encode the `Request` into `sink` in turn, by the one layout of a get (a transmit sink is
    /// written through [`Self::encode_tx`], which stores a get in the window its buffer lends).
    /// `LengthOutOfRange`, before a byte is written, for what the owned builder refuses: a key
    /// suffix past the protocol's `u16` length, parameters, a value or an attachment past its
    /// `u32` length, a schema past `SCHEMA_MAX`, and a source info whose id is not 1 to 16 bytes.
    pub fn encode(&self, sink: &mut dyn SceSink<Error = CodecError>) -> Result<(), CodecError> {
        let mut out = Layout::in_turn(sink);
        self.write_layout(&mut out)?;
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
        crate::lent_layout::store_tx(
            sink,
            true,
            &|out: &mut Layout<'_>| -> Result<(), CodecError> { self.write_layout(out) },
        )
    }

    /// The bytes [`Self::encode`] writes for the get, laid out by its one layout with nothing
    /// written: the size a session asks its link to lend for it. Refused as [`Self::encode`]
    /// refuses it.
    pub fn encoded_len(&self) -> Result<usize, CodecError> {
        let mut out = Layout::count();
        self.write_layout(&mut out)?;
        Ok(out.counted())
    }

    /// The get's bytes into `out`: the envelope's parts (the key, the QoS, the target, the
    /// timeout and the timestamp stack, in the owned builder's order) and the Query's source
    /// ([`GetQuery`]) handed to the entry of `RequestWire` for a Query. `LengthOutOfRange`, with
    /// nothing laid out, for a field past its bound.
    ///
    /// The one body of the get's bytes, for its count, its window and its sink alike: out of line,
    /// so no caller holds a copy of it.
    #[inline(never)]
    fn write_layout(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        let GetParts { rid, key, query } = self.parts;
        let local = WireexprLocalParts {
            id: key.id(),
            suffix: key
                .suffix()
                .map(crate::codec_owned::sent_suffix)
                .transpose()?,
        };
        let keyexpr = WireexprParts {
            body: WireexprPartsBody::WireexprLocal(&local),
        };
        let zints = envelope_extensions(&query);
        let bodies = zints.map(|entry| ExtZintParts {
            value: entry.map_or(0, |(_, value)| value),
        });
        let [qos, target, timeout] = core::array::from_fn(|at| {
            zints
                .get(at)
                .copied()
                .flatten()
                .zip(bodies.get(at))
                .map(|((header, _), body)| ExtEntryParts {
                    header,
                    body: ExtEntryPartsBody::CodecZenohExtZint(body),
                })
        });
        // The timestamp stack is the last envelope extension, as the owned builder places it.
        #[cfg(feature = "pubsub-ts-stack")]
        let stack_bytes = query.ts_stack.map(crate::ts_stack::TsStack::encode);
        #[cfg(feature = "pubsub-ts-stack")]
        let stack_body = stack_bytes
            .as_deref()
            .map(|bytes| {
                Ok::<_, CodecError>(wz_codecs::ext_zbuf::ExtZbufParts {
                    value: crate::codec_owned::sent(bytes)?,
                })
            })
            .transpose()?;
        #[cfg(feature = "pubsub-ts-stack")]
        let stack = stack_body.as_ref().map(|stack| ExtEntryParts {
            header: crate::ts_stack::TS_STACK_EXT_HEADER,
            body: ExtEntryPartsBody::CodecZenohExtZbuf(stack),
        });
        #[cfg(not(feature = "pubsub-ts-stack"))]
        let stack = None;
        let mut chain = [UNUSED_ENTRY; ENVELOPE_ENTRIES];
        let chain = filled(&mut chain, [qos, target, timeout, stack]);
        let envelope = RequestEnvelopeParts {
            header: REQUEST_HEADER,
            rid,
            keyexpr: &keyexpr,
            // A chain of no entry is none: the bounds of a chain hold one entry or more.
            extensions: Bounded::new(&*chain),
        };

        let parameter_pieces = sent_parameters(&query).map(|(stated, anyke)| [stated, anyke]);
        if parameter_pieces.is_some_and(|[stated, anyke]| {
            stated
                .len()
                .checked_add(anyke.len())
                .is_none_or(|len| u32::try_from(len).is_err())
        }) {
            // The protocol's length of the parameters is a `u32`, which the owned builder holds
            // them to.
            return Err(CodecError::LengthOutOfRange);
        }
        let parameters = parameter_pieces
            .as_ref()
            .and_then(|pieces| Bounded::new(Gathered::new(pieces)));
        let mut head = [0u8; ENCODING_HEAD_MAX];
        let value_run = sent_value(&query)
            .map(|(encoding, payload)| value_pieces(&mut head, encoding, payload))
            .transpose()?;
        let identity = sent_source_info(&query)
            .map(|info| {
                crate::lent_layout::IdentityBody::new(source_zid(info)?, info.eid, Some(info.sn))
            })
            .transpose()?;
        let identity_pieces = identity.as_ref().map(|identity| [identity.value()]);
        let attachment_pieces = sent_attachment(&query).map(|bytes| [bytes]);
        let present = [
            value_run
                .as_ref()
                .map(|pieces| GetEntry::new(body_eid::QUERY_VALUE, pieces))
                .transpose()?,
            identity_pieces
                .as_ref()
                .map(|pieces| GetEntry::new(body_eid::SOURCE_INFO, pieces))
                .transpose()?,
            attachment_pieces
                .as_ref()
                .map(|pieces| GetEntry::new(body_eid::QUERY_ATTACHMENT, pieces))
                .transpose()?,
        ];
        // The slots past the entries there are copies of the first, which the list leaves out.
        let mut slots = present
            .iter()
            .flatten()
            .next()
            .copied()
            .map(|first| [first; 3]);
        let extensions = match slots.as_mut() {
            Some(slots) => {
                let list =
                    Bounded::new(&*filled(slots, present)).ok_or(CodecError::InconsistentSource)?;
                // Every entry here is the plain form, which says the input clear, as the law asks
                // of an entry that follows no marker.
                Some(Lawful::new((), list).ok_or(CodecError::InconsistentSource)?)
            }
            None => None,
        };
        let query = GetQuery {
            consolidation: query.consolidation.map(|mode| u64::from(mode.wire_byte())),
            parameters,
            extensions,
        };
        let Ok(()) = RequestWire::encode_codec_zenoh_query(&envelope, &query, out);
        Ok(())
    }
}

/// The Query of a get as the codec's Query reads it: its consolidation, its parameters as the
/// stated bytes and the `_anyke` flag after them, and its chain, each entry a ZBuf body presented
/// as the run of slices it lies in.
struct GetQuery<'q> {
    consolidation: Option<u64>,
    parameters: Option<Bounded<Gathered<'q>, { usize::MAX }>>,
    extensions: Option<Lawful<Bounded<&'q [GetEntry<'q>], { usize::MAX }, 1>, QueryExtensionsLaw>>,
}

impl QuerySource for GetQuery<'_> {
    fn header(&self) -> u8 {
        QUERY_HEADER
    }

    fn consolidation(&self) -> Option<u64> {
        self.consolidation
    }

    fn parameters(&self) -> Option<Bounded<impl ByteRun, { usize::MAX }>> {
        self.parameters
    }

    fn extensions(
        &self,
    ) -> Option<
        Lawful<
            BoundedIter<impl Iterator<Item = impl QueryExtEntrySource> + Clone, { usize::MAX }, 1>,
            QueryExtensionsLaw,
        >,
    > {
        self.extensions.as_ref().map(|list| list.walk())
    }
}

/// An entry of a get's Query chain: its header, without the chain bit the codec sets, and its ZBuf
/// body.
#[derive(Clone, Copy)]
struct GetEntry<'p> {
    header: u8,
    body: GetBody<'p>,
}

impl<'p> GetEntry<'p> {
    /// The entry `header` whose body is `pieces` in order, refused as `LengthOutOfRange` past
    /// the `u32` length upstream reads a ZBuf body with.
    fn new(header: u8, pieces: &'p [&'p [u8]]) -> Result<Self, CodecError> {
        Ok(Self {
            header,
            body: GetBody {
                value: crate::codec_owned::sent(Gathered::new(pieces))?,
            },
        })
    }
}

impl QueryExtEntryEnvelopeSource for GetEntry<'_> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl QueryExtEntrySource for GetEntry<'_> {
    fn body(
        &self,
    ) -> QueryExtEntryVariantSource<
        '_,
        impl ExtUnitSource,
        impl ExtZintSource,
        impl QueryValueZbufSource,
        impl ExtUnitSource,
    > {
        let body: QueryExtEntryVariantSource<
            '_,
            ExtUnitParts,
            ExtZintParts,
            GetBody<'_>,
            ExtUnitParts,
        > = QueryExtEntryVariantSource::CodecZenohQueryValueZbuf(&self.body);
        body
    }
}

/// A ZBuf body of a get's Query chain in its plain form, the one an entry that follows no marker
/// has: its bytes, as the run of slices they lie in.
#[derive(Clone, Copy)]
struct GetBody<'p> {
    value: Bounded<Gathered<'p>, ZBUF_MAX>,
}

impl QueryValueZbufSource for GetBody<'_> {
    fn after_shm(
        &self,
    ) -> QueryValueZbufAfterShm<
        &impl EncodingSource,
        BoundedIter<impl Iterator<Item = impl ZbufSliceSource> + Clone, ZBUF_MAX>,
        Bounded<impl ByteRun, ZBUF_MAX>,
    > {
        let plain: QueryValueZbufAfterShm<
            &CodecEncodingParts<'_>,
            BoundedIter<core::slice::Iter<'_, ZbufSliceParts<'_>>, ZBUF_MAX>,
            Bounded<Gathered<'_>, ZBUF_MAX>,
        > = QueryValueZbufAfterShm::NotAfterShm { value: self.value };
        plain
    }
}

/// A value's body as the slices it lies in: the encoding's head laid out in `head` (the id word,
/// and the schema's length when there is one), the schema, the payload. `LengthOutOfRange` for a
/// schema past `SCHEMA_MAX`.
fn value_pieces<'p>(
    head: &'p mut [u8; ENCODING_HEAD_MAX],
    encoding: EncodingParts<'p>,
    payload: &'p [u8],
) -> Result<[&'p [u8]; 3], CodecError> {
    let schema = encoding.schema.unwrap_or_default();
    if schema.len() > SCHEMA_MAX {
        return Err(CodecError::LengthOutOfRange);
    }
    let laid = {
        let mut out = Layout::window(&mut head[..]);
        out.vle(u64::from(encoding_word(encoding)));
        if encoding.schema.is_some() {
            out.vle(schema.len() as u64);
        }
        // Five bytes of the word and two of a length of at most 255 always fit the head.
        let left = out.left().ok_or(CodecError::BufferOverflow)?;
        ENCODING_HEAD_MAX.saturating_sub(left)
    };
    let head: &'p [u8] = head;
    let head = head.get(..laid).ok_or(CodecError::BufferOverflow)?;
    Ok([head, schema, payload])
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

/// The value the build composes and the query states. A value of no payload under the zero
/// encoding is none, as zenoh-pico's `.body` predicate and the owned builder read it.
fn sent_value<'a>(query: &QueryParts<'a>) -> Option<(EncodingParts<'a>, &'a [u8])> {
    query.value.filter(|(encoding, payload)| {
        VALUE_RIDES && (!payload.is_empty() || encoding.packed_id > 1 || encoding.schema.is_some())
    })
}

/// The source info the build composes and the query names.
fn sent_source_info<'a>(query: &QueryParts<'a>) -> Option<&'a SourceInfo> {
    query.source_info.filter(|_| SOURCE_INFO_RIDES)
}

/// The attachment the build composes and the query carries.
fn sent_attachment<'a>(query: &QueryParts<'a>) -> Option<&'a [u8]> {
    Some(query.attachment).filter(|bytes| ATTACHMENT_RIDES && !bytes.is_empty())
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

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::declare_ext_qos::QOS_DECLARE;
    use crate::query_mode::{ConsolidationMode, QueryTarget};
    use crate::wire_key::WireKey;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::SliceSink;
    use wz_codecs::vle::zint_len as vle_len;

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
    /// `encode`, by a count (`encoded_len`) that is not the bytes laid out, or by a window kept after a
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
