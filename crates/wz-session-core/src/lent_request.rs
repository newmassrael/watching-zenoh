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
//! The bytes are the codec's, laid out by this module's one body until the codec writes a chain's
//! known extensions from typed fields (SCE request SR30): each extension is written from the
//! field of the description that states it, in the order the documents state them, its `Z` bit
//! set while another is left, as zenoh-pico's `_z_request_encode` and `_z_query_encode` write
//! them, with no list of entries made and taken apart again. The tests hold these bytes to the
//! owned builder's, which are the generated codec's. When the codec writes typed extensions, the
//! body goes and the codec's writer takes its place (size register row `codec-tx-S2`).
//!
//! [`GetParts`]: crate::query_parts::GetParts

use sce_forge_runtime::codec::{CodecError, SceSink};
use wz_codecs::vle::zint_len;

use crate::declare_ext_qos::QOS_EXT_HEADER;
use crate::ext_header::{body_eid, ext_identity, EXT_ENC_Z64};
use crate::lent_layout::Layout;
use crate::query_mode::TARGET_EXT_ID;
use crate::query_parts::{GetParts, QueryParts};
use crate::request_routing_context::TIMEOUT_EXT_ID;
use crate::sample::QosLevel;

/// `_Z_MID_N_REQUEST` with `M`: the key's id is in the sender's mapping, as the owned builder's
/// `Local` arm states it. The writer sets `N` from the key and `Z` from the chain.
const REQUEST_HEADER: u8 = wz_codecs::wire_const::N_MID_REQUEST | 0x40;

/// `_Z_MID_Z_QUERY`. The writer sets `C`, `P` and `Z` from what the Query carries.
const QUERY_HEADER: u8 = 0x03;

/// The envelope's target and timeout extensions, as the owned builder writes them: the target
/// mandatory, the timeout not.
const TARGET_HEADER: u8 = ext_identity(TARGET_EXT_ID, true, EXT_ENC_Z64);
const TIMEOUT_HEADER: u8 = ext_identity(TIMEOUT_EXT_ID, false, EXT_ENC_Z64);

/// The bit of a Request's header a key's suffix follows by.
const FLAG_N: u8 = 0x20;

/// The bit of a message's header, or of an extension's, that another extension follows by.
const FLAG_Z: u8 = 0x80;

/// The bits of a Query's header a consolidation and parameters follow by.
const QUERY_FLAG_C: u8 = 0x20;
const QUERY_FLAG_P: u8 = 0x40;

/// The longest key suffix the wire's `u16` length carries.
const SUFFIX_MAX: usize = 65535;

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

    /// The get's bytes into `out`, each extension written from the field that states it: the
    /// envelope (its key, then the QoS, the target, the timeout and the timestamp stack, in the
    /// owned builder's order) and the Query (its consolidation, its parameters, then the value,
    /// the source info and the attachment). `LengthOutOfRange`, with nothing laid out, for a
    /// field past its bound.
    ///
    /// The one body of the get's bytes, for its count, its window and its sink alike: out of line,
    /// so no caller holds a copy of it. Written by hand until the codec writes typed extensions
    /// (module doc); the codec's writer replaces it then.
    #[inline(never)]
    fn write_layout(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        let GetParts { rid, key, query } = self.parts;
        // Every refusal comes before the first byte, so a sink in turn holds nothing of a refused get.
        let suffix = key.suffix();
        if suffix.is_some_and(|suffix| suffix.len() > SUFFIX_MAX) {
            return Err(CodecError::LengthOutOfRange);
        }
        let carried = query.carried()?;
        let identity = carried
            .source_info
            .map(|info| {
                crate::lent_layout::IdentityBody::new(info.zid_prefix(), info.eid, Some(info.sn))
            })
            .transpose()?;
        #[cfg(feature = "pubsub-ts-stack")]
        let stack_bytes = query.ts_stack.map(crate::ts_stack::TsStack::encode);
        #[cfg(feature = "pubsub-ts-stack")]
        let stack = stack_bytes.as_deref();
        #[cfg(not(feature = "pubsub-ts-stack"))]
        let stack: Option<&[u8]> = None;
        if stack.is_some_and(|stack| u32::try_from(stack.len()).is_err()) {
            return Err(CodecError::LengthOutOfRange);
        }

        let zints = envelope_extensions(&query, self.form);
        let mut left = zints
            .iter()
            .flatten()
            .count()
            .saturating_add(usize::from(stack.is_some()));
        let header = if suffix.is_some() {
            REQUEST_HEADER | FLAG_N
        } else {
            REQUEST_HEADER
        };
        out.byte(chained(header, left));
        out.vle(u64::from(rid));
        out.vle(u64::from(key.id()));
        if let Some(suffix) = suffix {
            zbuf(out, suffix.as_bytes());
        }
        for (ext, value) in zints.into_iter().flatten() {
            left = left.saturating_sub(1);
            out.byte(chained(ext, left));
            out.vle(value);
        }
        // The timestamp stack is the last envelope extension, as the owned builder places it.
        #[cfg(feature = "pubsub-ts-stack")]
        if let Some(stack) = stack {
            out.byte(crate::ts_stack::TS_STACK_EXT_HEADER);
            zbuf(out, stack);
        }

        let mut left = usize::from(carried.value.is_some())
            .saturating_add(usize::from(identity.is_some()))
            .saturating_add(usize::from(carried.attachment.is_some()));
        let consolidation = query
            .consolidation
            .map(|mode| self.form.consolidation.byte(mode));
        let mut header = QUERY_HEADER;
        if consolidation.is_some() {
            header |= QUERY_FLAG_C;
        }
        if carried.parameters.is_some() {
            header |= QUERY_FLAG_P;
        }
        out.byte(chained(header, left));
        if let Some(consolidation) = consolidation {
            out.vle(u64::from(consolidation));
        }
        if let Some((stated, anyke)) = carried.parameters {
            out.vle(len_of(stated.len().saturating_add(anyke.len())));
            out.bytes(stated);
            out.bytes(anyke);
        }
        // The value's body is its encoding and its payload, its length the bytes they take.
        if let Some((encoding, payload)) = carried.value {
            left = left.saturating_sub(1);
            out.byte(chained(body_eid::QUERY_VALUE, left));
            let id = u64::from(encoding.packed_id);
            let schema = encoding.schema.map_or(0, |schema| {
                let len = len_of(schema.len());
                len_of(zint_len(len)).saturating_add(len)
            });
            out.vle(
                len_of(zint_len(id))
                    .saturating_add(schema)
                    .saturating_add(len_of(payload.len())),
            );
            out.vle(id);
            if let Some(schema) = encoding.schema {
                zbuf(out, schema);
            }
            out.bytes(payload);
        }
        if let Some(identity) = &identity {
            left = left.saturating_sub(1);
            out.byte(chained(body_eid::SOURCE_INFO, left));
            zbuf(out, identity.value());
        }
        if let Some(attachment) = carried.attachment {
            out.byte(body_eid::QUERY_ATTACHMENT);
            zbuf(out, attachment);
        }
        Ok(())
    }
}

/// `header`, marked as followed by another extension where `more` of them are left.
const fn chained(header: u8, more: usize) -> u8 {
    if more == 0 {
        header
    } else {
        header | FLAG_Z
    }
}

/// `bytes` as a length and the bytes, the form of a ZBuf body, a key suffix and a schema.
fn zbuf(out: &mut Layout<'_>, bytes: &[u8]) {
    out.vle(len_of(bytes.len()));
    out.bytes(bytes);
}

/// A length as the VLE that writes it.
fn len_of(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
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

/// The owned builder encodes through the generated codec, so these tests hold the hand-laid body to
/// the codec's bytes. They outlive the body: when the codec's writer replaces it they hold that.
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
