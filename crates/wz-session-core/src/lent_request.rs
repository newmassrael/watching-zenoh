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
//! module's own, which presents the parameters and the `_anyke` flag after them as one run of
//! slices (SCE ADR 0171, decision 7). The Query's chain is the codec's parts: the value as its
//! encoding and its payload (`query_value`, the entry chosen by its identity), the source info
//! and the attachment as plain ZBuf bodies. Nothing is copied together and no byte of a value is
//! laid out here. The timestamp stack a query starts is the last envelope extension.
//!
//! [`GetParts`]: crate::query_parts::GetParts

use sce_forge_runtime::codec::{
    Bounded, Bytes, CodecError, FrameBytes, FrameRun, FrameSlice, Lawful, SceSink,
};
use wz_codecs::encoding::EncodingParts as CodecEncodingParts;
use wz_codecs::ext_entry::{ExtEntryParts, ExtEntryPartsBody};
use wz_codecs::ext_unit::ExtUnitParts;
use wz_codecs::ext_zbuf::ExtZbufParts;
use wz_codecs::ext_zint::ExtZintParts;
use wz_codecs::query::QueryParts as CodecQueryParts;
use wz_codecs::query_ext_body::{QueryExtBodyParts, QueryExtBodyPartsBody};
use wz_codecs::query_ext_entry::{
    QueryExtEntryDefaultArm, QueryExtEntryParts, QueryExtEntryPartsBody, QueryExtEntryUnknownTag,
};
use wz_codecs::query_value::QueryValueParts;
use wz_codecs::query_value_zbuf::{QueryValueZbufAfterShm, QueryValueZbufParts};
use wz_codecs::request::{RequestEnvelopeParts, RequestWire};
use wz_codecs::wireexpr::{WireexprParts, WireexprPartsBody};
use wz_codecs::wireexpr_local::WireexprLocalParts;

use crate::declare_ext_qos::QOS_EXT_HEADER;
use crate::ext_header::{body_eid, ext_identity, EXT_ENC_Z64};
use crate::lent_layout::{EntrySlots, Layout, UNUSED_ENTRY};
use crate::query_mode::TARGET_EXT_ID;
use crate::query_parts::{GetParts, QueryParts};
use crate::request_routing_context::TIMEOUT_EXT_ID;
use crate::sample::QosLevel;

/// `_Z_MID_N_REQUEST` with `M`: the key's id is in the sender's mapping, as the owned builder's
/// `Local` arm states it. The codec sets `N` from the key and `Z` from the chain.
const REQUEST_HEADER: u8 = wz_codecs::wire_const::N_MID_REQUEST | 0x40;

/// `_Z_MID_Z_QUERY`. The codec sets `C`, `P` and `Z` from what the Query presents.
const QUERY_HEADER: u8 = 0x03;

/// The envelope's target and timeout extensions, as the owned builder writes them: the target
/// mandatory, the timeout not.
const TARGET_HEADER: u8 = ext_identity(TARGET_EXT_ID, true, EXT_ENC_Z64);
const TIMEOUT_HEADER: u8 = ext_identity(TIMEOUT_EXT_ID, false, EXT_ENC_Z64);

/// The entries the envelope's chain holds at most: the QoS, the target, the timeout, the stack.
const ENVELOPE_ENTRIES: usize = 4;

/// A `get`, ready to encode in the form of the session that writes it.
#[derive(Debug, Clone, Copy)]
pub struct RequestWriter<'a> {
    parts: GetParts<'a>,
    form: crate::policy::QueryForm,
}

impl<'a> RequestWriter<'a> {
    /// The writer for `parts` in `form`, the writing session's: every query a description states,
    /// its timestamp stack included.
    pub const fn new(parts: GetParts<'a>, form: crate::policy::QueryForm) -> Self {
        Self { parts, form }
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
        let carried = self.parts.query.slots();
        let value = carried.value.map_or(0, |(_, payload)| payload.len());
        let attachment = carried.attachment.map_or(0, <[u8]>::len);
        value.saturating_add(attachment)
    }

    /// Encode the `Request` into `sink` in turn, by the one layout of a get (a transmit sink is
    /// written through [`Self::encode_tx`], which stores a get in the window its buffer lends).
    /// `LengthOutOfRange`, before a byte is written, for what the owned builder refuses: a key
    /// suffix past the protocol's `u16` length, parameters, a value or an attachment past its
    /// `u32` length, a schema past the codec's 255 bytes, and a source info whose id is not 1 to 16 bytes.
    pub fn encode<K: SceSink<Error = CodecError>>(&self, sink: &mut K) -> Result<(), CodecError> {
        let mut out = Layout::in_turn(sink);
        self.write_layout(&mut out)?;
        out.finish()
    }

    /// [`Self::encode`] into a transmit sink: the get's bytes stored where they go, into the whole
    /// room of a buffer with an end (a slot) with no count of them first, or into a window of the
    /// counted length of one without; a buffer that hands out no window is written in turn by the
    /// same layout. Refused as [`Self::encode`] refuses it, and with `BufferOverflow`, nothing of
    /// it kept, where it does not fit.
    pub fn encode_tx<B: crate::tx_buf::TxBuf<Error = CodecError>>(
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
    /// timeout and the timestamp stack, in the owned builder's order) and the Query's parts
    /// handed to the entry of `RequestWire` for a Query. `LengthOutOfRange`, with
    /// nothing laid out, for a field past its bound.
    ///
    /// The one body of the get's bytes, for its count, its window and its sink alike: out of line,
    /// so no caller holds a copy of it.
    #[inline(never)]
    fn write_layout(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        let GetParts { rid, key, query } = self.parts;
        let suffix = key
            .suffix()
            .map(crate::codec_owned::sent_suffix)
            .transpose()?;
        let local = WireexprLocalParts {
            id: key.id(),
            suffix: suffix.as_ref().map(Bounded::lent).into(),
        };
        let keyexpr = WireexprParts {
            body: WireexprPartsBody::WireexprLocal(local),
        };
        let mut chain = EntrySlots::new([UNUSED_ENTRY; ENVELOPE_ENTRIES]);
        for zint in envelope_extensions(&query, self.form) {
            chain.push(zint.map(|(header, value)| ExtEntryParts {
                header,
                body: ExtEntryPartsBody::CodecZenohExtZint(ExtZintParts { value }),
            }));
        }
        // The timestamp stack is the last envelope extension, as the owned builder places it.
        #[cfg(feature = "pubsub-ts-stack")]
        let stack_bytes = query.ts_stack.map(crate::ts_stack::TsStack::encode);
        #[cfg(feature = "pubsub-ts-stack")]
        let stack_value = stack_bytes.as_deref().map(zbuf_value).transpose()?;
        #[cfg(feature = "pubsub-ts-stack")]
        chain.push(stack_value.as_ref().map(|value| ExtEntryParts {
            header: crate::ts_stack::TS_STACK_EXT_HEADER,
            body: ExtEntryPartsBody::CodecZenohExtZbuf(ExtZbufParts {
                value: Bounded::lent(value),
            }),
        }));
        let envelope = RequestEnvelopeParts {
            header: REQUEST_HEADER,
            rid,
            keyexpr,
            // A chain of no entry is none: the bounds of a chain hold one entry or more.
            extensions: Bounded::new(FrameSlice::new(chain.as_slice())).into(),
        };

        // What the Query carries, refused where the wire cannot carry it, by the one reading the
        // session's own queryables are shown its own get by.
        let carried = query.carried()?;
        let parameter_pieces = carried
            .parameters
            .map(|(stated, anyke)| [FrameBytes::new(stated), FrameBytes::new(anyke)]);
        let parameters = parameter_pieces
            .as_ref()
            .and_then(|pieces| Bounded::new(FrameRun::new(pieces)));
        // The Query's chain as the codec's parts: the value by its own arm (an encoding and a
        // payload), every other entry a plain ZBuf body under the arm for an identity no arm names.
        let value = carried.value;
        let schema: Option<Bytes<'_, 255>> = value
            .and_then(|(encoding, _)| encoding.schema)
            .map(crate::codec_owned::sent)
            .transpose()?;
        let payload = value.map(|(_, payload)| zbuf_value(payload)).transpose()?;
        let value_zbuf =
            value
                .zip(payload.as_ref())
                .map(|((encoding, _), payload)| QueryValueZbufParts {
                    after_shm: QueryValueZbufAfterShm::NotAfterShm {
                        value: QueryValueParts {
                            encoding: CodecEncodingParts {
                                packed_id: encoding.packed_id,
                                schema: schema.as_ref().map(Bounded::lent).into(),
                            },
                            payload: Bounded::lent(payload),
                        },
                    },
                });
        let identity = carried
            .source_info
            .map(|info| {
                crate::lent_layout::IdentityBody::new(info.zid_prefix(), info.eid, Some(info.sn))
            })
            .transpose()?;
        let identity_value = identity
            .as_ref()
            .map(|identity| zbuf_value(identity.value()))
            .transpose()?;
        let attachment_value = carried.attachment.map(zbuf_value).transpose()?;
        let unused = unused_entry()?;
        let mut entries = EntrySlots::new([unused.clone(), unused.clone(), unused]);
        entries.push(value_zbuf.map(|body| QueryExtEntryParts {
            header: body_eid::QUERY_VALUE,
            body: QueryExtEntryPartsBody::CodecZenohQueryValueZbuf(body),
        }));
        entries.push(
            identity_value
                .as_ref()
                .map(|value| plain_entry(body_eid::SOURCE_INFO, value))
                .transpose()?,
        );
        entries.push(
            attachment_value
                .as_ref()
                .map(|value| plain_entry(body_eid::QUERY_ATTACHMENT, value))
                .transpose()?,
        );
        // A chain of no entry is none: the bounds of a chain hold one entry or more.
        let extensions = match Bounded::new(FrameSlice::new(entries.as_slice())) {
            // No entry here follows a marker, so each says the input clear, as the law asks.
            Some(list) => Some(Lawful::new((), list).ok_or(CodecError::InconsistentSource)?),
            None => None,
        };
        let query = CodecQueryParts {
            header: QUERY_HEADER,
            consolidation: query
                .consolidation
                .map(|mode| u64::from(self.form.consolidation.byte(mode)))
                .into(),
            parameters: parameters.into(),
            extensions: extensions.into(),
        };
        let Ok(()) = RequestWire::encode_codec_zenoh_query(&envelope, &query, out);
        Ok(())
    }
}

/// The value of a plain ZBuf body of `bytes`, refused as `LengthOutOfRange` past the `u32`
/// length upstream reads a ZBuf body with.
fn zbuf_value(bytes: &[u8]) -> Result<Bytes<'_, 4294967295>, CodecError> {
    crate::codec_owned::sent(bytes)
}

/// `value` as the ZBuf body of an entry whose identity no arm of the Query's entry names: read
/// by its encoding, a ZBuf.
fn plain_body<'p>(value: &'p Bytes<'p, 4294967295>) -> QueryExtBodyParts<'p> {
    QueryExtBodyParts {
        body: QueryExtBodyPartsBody::CodecZenohExtZbuf(ExtZbufParts {
            value: Bounded::lent(value),
        }),
    }
}

/// The entry `header` whose ZBuf body `value` is read under the arm for an identity no arm names (the
/// source info, the attachment). `InconsistentSource` for a header that is the value's identity or
/// whose encoding is not the body's, which no caller here writes.
fn plain_entry<'p>(
    header: u8,
    value: &'p Bytes<'p, 4294967295>,
) -> Result<QueryExtEntryParts<'p>, CodecError> {
    let arm = QueryExtEntryUnknownTag::new(header)
        .and_then(|tag| QueryExtEntryDefaultArm::new(tag, plain_body(value)))
        .ok_or(CodecError::InconsistentSource)?;
    Ok(QueryExtEntryParts {
        header,
        body: QueryExtEntryPartsBody::Default(arm),
    })
}

/// A unit entry under an identity no arm names: what a slot of the Query's chain holds before an
/// entry is stored in it, which no list reads. `InconsistentSource` is not reached: the identity
/// 0 is no arm's and names a unit body.
fn unused_entry() -> Result<QueryExtEntryParts<'static>, CodecError> {
    let arm = QueryExtEntryUnknownTag::new(0)
        .and_then(|tag| {
            QueryExtEntryDefaultArm::new(
                tag,
                QueryExtBodyParts {
                    body: QueryExtBodyPartsBody::CodecZenohExtUnit(ExtUnitParts {}),
                },
            )
        })
        .ok_or(CodecError::InconsistentSource)?;
    Ok(QueryExtEntryParts {
        header: 0,
        body: QueryExtEntryPartsBody::Default(arm),
    })
}

/// The envelope's extensions, in the owned builder's order: the QoS unless it is the default, the
/// target where `form` carries one, the timeout unless it is zero. Each is a header and an integer.
fn envelope_extensions(
    query: &QueryParts<'_>,
    form: crate::policy::QueryForm,
) -> [Option<(u8, u64)>; 3] {
    [
        (query.qos != QosLevel::DEFAULT).then_some((QOS_EXT_HEADER, u64::from(query.qos.raw))),
        query
            .target
            .filter(|_| form.carries_target())
            .map(|target| (TARGET_HEADER, u64::from(target.wire_byte()))),
        (query.timeout_ms != 0).then_some((TIMEOUT_HEADER, u64::from(query.timeout_ms))),
    ]
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::declare_ext_qos::QOS_DECLARE;
    use crate::policy::{QueryForm, RequestTarget};
    use crate::query_mode::{ConsolidationMode, QueryTarget};
    use crate::query_parts::{SOURCE_INFO_RIDES, VALUE_RIDES};
    use crate::reply_stage::EncodingParts;
    use crate::sample::SourceInfo;
    use crate::wire_key::WireKey;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::SliceSink;
    use wz_codecs::vle::zint_len as vle_len;

    /// The form the tests below write in unless they name one: the one that writes every slot a
    /// query states, the target among them.
    const FORM: QueryForm = QueryForm {
        target: RequestTarget::Carry,
        consolidation: crate::policy::ConsolidationNumbering::AutoAtZero,
    };

    /// The bytes the owned path writes for `parts`.
    fn owned_bytes(parts: &GetParts<'_>) -> Result<Vec<u8>, CodecError> {
        owned_bytes_in(parts, FORM)
    }

    /// The bytes the owned path writes for `parts` in `form`.
    fn owned_bytes_in(parts: &GetParts<'_>, form: QueryForm) -> Result<Vec<u8>, CodecError> {
        let request = parts.owned_request(form)?;
        let view = request.try_as_borrowed().expect("a view");
        Ok(view.encode_to_vec())
    }

    /// The bytes the writer writes for `parts`, which its count states, or the refusal both make.
    fn lent_bytes(parts: GetParts<'_>) -> Result<Vec<u8>, CodecError> {
        lent_bytes_in(parts, FORM)
    }

    /// [`lent_bytes`] in `form`.
    fn lent_bytes_in(parts: GetParts<'_>, form: QueryForm) -> Result<Vec<u8>, CodecError> {
        let writer = RequestWriter::new(parts, form);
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
    /// consolidation, target, timeout width and QoS, with and without parameters. Under Miri the
    /// axes are one value of each VLE width (`crate::test_axes`): the agreement on every
    /// combination is the native run's proof.
    #[test]
    fn a_get_is_written_as_the_owned_path_writes_it() {
        use crate::test_axes::{across_widths, first_of};
        let forms = first_of(&keys());
        let rids = across_widths(&[0u32, 1, 300, u32::MAX], u64::from);
        let consolidations = first_of(&[
            None,
            Some(ConsolidationMode::None),
            Some(ConsolidationMode::Monotonic),
            Some(ConsolidationMode::Latest),
        ]);
        let targets = first_of(&[None, Some(QueryTarget::All), Some(QueryTarget::AllComplete)]);
        let parameters = across_widths::<&[u8]>(&[b"", b"_time=[..]", &[b'p'; 200]], |params| {
            params.len() as u64
        });
        let timeouts = across_widths(&[0u32, 1, 10_000, u32::MAX], u64::from);
        let qoses = first_of(&[QosLevel::DEFAULT, QOS_DECLARE]);
        let mut compared = 0usize;
        for &key in &forms {
            for &rid in &rids {
                for &consolidation in &consolidations {
                    for &target in &targets {
                        for &params in &parameters {
                            for &timeout_ms in &timeouts {
                                for &qos in &qoses {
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
        assert_eq!(
            compared,
            forms.len()
                * rids.len()
                * consolidations.len()
                * targets.len()
                * parameters.len()
                * timeouts.len()
                * qoses.len()
        );
        assert!(compared > 0);
    }

    /// A get numbers its consolidation as the writing session's form states
    /// (`consolidation-numbering`): `auto-at-zero` one higher than `none-at-zero`, which has no
    /// AUTO on the wire. The query body is last, so its header (consolidation alone) and the mode's
    /// byte end the message on both paths. Turned red by a writer that numbers in another column
    /// than its form's, or by the two paths numbering apart.
    #[test]
    fn a_gets_consolidation_is_written_in_its_forms_numbering() {
        use crate::policy::ConsolidationNumbering::{AutoAtZero, NoneAtZero};
        let cases = [
            (AutoAtZero, ConsolidationMode::None, 1u8),
            (AutoAtZero, ConsolidationMode::Monotonic, 2),
            (AutoAtZero, ConsolidationMode::Latest, 3),
            (NoneAtZero, ConsolidationMode::None, 0),
            (NoneAtZero, ConsolidationMode::Monotonic, 1),
            (NoneAtZero, ConsolidationMode::Latest, 2),
        ];
        for (consolidation, mode, byte) in cases {
            let parts = GetParts {
                rid: 7,
                key: WireKey::literal("demo/**").expect("a literal"),
                query: QueryParts {
                    consolidation: Some(mode),
                    ..QueryParts::PLAIN
                },
            };
            let form = QueryForm {
                consolidation,
                ..FORM
            };
            let lent = lent_bytes_in(parts, form).expect("written");
            assert_eq!(
                lent,
                owned_bytes_in(&parts, form).expect("built"),
                "{parts:?}"
            );
            assert_eq!(
                lent.get(lent.len() - 2..),
                Some(&[0x23, byte][..]),
                "{parts:?}"
            );
        }
    }

    /// A get's target is written where the session's form carries it (`request-target` =
    /// `carry`) and left out where it omits it, zenoh-pico's, whose Request carries none. The
    /// CONTROL is a get of no target, written alike in both. Each Request is the header, the
    /// request id, the key and its chain: with a target, `0x34` and the target's byte follow the
    /// key. Turned red by an omitting form that writes its target, or a carrying one that drops it.
    #[test]
    fn a_gets_target_is_written_where_the_form_carries_it_alone() {
        let get = |target| GetParts {
            rid: 7,
            key: WireKey::literal("demo/**").expect("a literal"),
            query: QueryParts {
                target,
                ..QueryParts::PLAIN
            },
        };
        let omits = QueryForm {
            target: RequestTarget::Omit,
            ..FORM
        };
        assert_eq!(
            omits.target,
            QueryForm::DEFAULT.target,
            "zenoh-pico's target is the default"
        );
        let plain = lent_bytes_in(get(None), FORM).expect("written");
        assert_eq!(
            lent_bytes_in(get(None), omits).expect("written"),
            plain,
            "CONTROL: no target is written alike"
        );
        for (target, byte) in [(QueryTarget::All, 1u8), (QueryTarget::AllComplete, 2)] {
            for form in [FORM, omits] {
                let parts = get(Some(target));
                let lent = lent_bytes_in(parts, form).expect("written");
                assert_eq!(
                    lent,
                    owned_bytes_in(&parts, form).expect("built"),
                    "{parts:?}"
                );
                let carried = lent.windows(2).any(|pair| pair == [TARGET_HEADER, byte]);
                assert_eq!(carried, form.carries_target(), "{parts:?} {form:?}");
                if !form.carries_target() {
                    assert_eq!(lent, plain, "{parts:?}");
                }
            }
        }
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
        let writer = RequestWriter::new(parts, FORM);
        let mut buffer = [0u8; 16];
        let mut sink = SliceSink::new(&mut buffer);
        assert_eq!(
            writer.encode(&mut sink).err(),
            Some(CodecError::LengthOutOfRange)
        );
        assert_eq!(sink.position(), 0, "nothing is written");
        assert_eq!(writer.encoded_len(), Err(CodecError::LengthOutOfRange));
    }

    /// An entry of the Query's chain other than its value is the arm no identity names, and the
    /// value's identity is not one of those. Turned red by `plain_entry` building its arm without
    /// `QueryExtEntryUnknownTag::new`'s refusal of the value's identity.
    #[test]
    fn a_plain_entry_is_the_arm_no_identity_names_and_never_the_value() {
        let value = zbuf_value(b"att").expect("three bytes are a ZBuf body");
        let entry = plain_entry(body_eid::QUERY_ATTACHMENT, &value).expect("an attachment");
        assert!(matches!(entry.body, QueryExtEntryPartsBody::Default(_)));
        assert_eq!(
            plain_entry(body_eid::QUERY_VALUE, &value).err(),
            Some(CodecError::InconsistentSource)
        );
    }

    /// A slot of the Query's chain holds, before an entry is stored in it, a unit body under an
    /// identity no arm names, which is made with no refusal. Turned red by `unused_entry` naming the
    /// value's identity, or a body other than the one its identity's encoding names, both of which
    /// `QueryExtEntryDefaultArm::new` refuses.
    #[test]
    fn an_unused_slot_of_the_query_chain_is_a_unit_under_no_arms_identity() {
        let unused = unused_entry().expect("the identity 0 names a unit body");
        assert_eq!(unused.header, 0);
        assert!(matches!(
            &unused.body,
            QueryExtEntryPartsBody::Default(arm)
                if matches!(arm.body().body, QueryExtBodyPartsBody::CodecZenohExtUnit(_))
        ));
    }

    /// What the owned builder refuses, the writer refuses, before a byte is written: a source
    /// info naming no id, and a schema past the codec's bound.
    #[test]
    fn what_the_owned_builder_refuses_the_writer_refuses() {
        let nobody = SourceInfo::default();
        let long_schema = [b's'; 256];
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
            let writer = RequestWriter::new(parts, FORM);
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
                let writer = RequestWriter::new(parts, FORM);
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
