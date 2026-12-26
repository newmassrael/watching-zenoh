// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reader of a Request read where its frame lies (the parent's `read_request`): the record
//! as the codec's view (`wz_codecs::request::RequestView`), read by the generated read with the
//! crate's one chain hook (`ChainAdmission`), which judges each chain against its own space as the
//! read shows it: the Request's own, then its Query's, Put's or Del's.
//!
//! What it reads, and how it refuses what it does not, is the generated read's; its verdict is
//! the one the rule gives the view it reads (`request_view_admission`). The tests hold it to both
//! over every shape a Request takes and over damaged and cut bytes.

use sce_forge_runtime::codec::SceCursor;
use wz_codecs::request::RequestView;

use crate::ext_admit::{ChainAdmission, ExtCarrier, NetworkEnvelope};
use crate::parse_error::InboundParseError;

use super::RequestRead;

/// The Request at the cursor, read into `out`, or its refusal: the codec's, or an entry a
/// chain of it refuses, its own or its body's. The entries its dispatch reads, of its own chain and
/// of its Query's, the view in `out` keeps from the read's one decode. The cursor is past the
/// record on success; on an error `out` is not to be read.
pub(super) fn read_request_view<'f>(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'f>,
    out: &mut RequestRead<'f>,
) -> Result<(), InboundParseError> {
    let mut hook = ChainAdmission::new(rules, ExtCarrier::Network(NetworkEnvelope::Request));
    let read = hook.read(cursor, |reader, hook| {
        RequestView::read_into_with(reader, &mut out.view, hook)
    });
    hook.admitted(read)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext_admit::test_entries::assert_reads_as_ruled;
    use crate::ext_admit::ExtAdmission;
    use sce_forge_runtime::codec::CodecError;

    /// A build that reads no Query (`request-query` off) reads a Request whose body is a Query
    /// past by its framing: the reader stops at the record's end, the body is held as its bytes,
    /// and no chain of it is judged, so the read is not refused. Turned red by a crossed body
    /// refused, or a reader that stops short of the body.
    #[cfg(not(feature = "request-query"))]
    #[test]
    fn a_crossed_query_is_read_past_and_left_unjudged() {
        // Header (mid 0x1C, M set), id 7, key id 5; then a Query with parameters and two entries.
        let bytes = [
            0x5C, 0x07, 0x05, 0xC3, 0x02, 0x61, 0x62, 0xB1, 0x2A, 0x52, 0x02, 0xAB, 0xCD,
        ];
        let (view, read) = reading(&bytes).expect("the Request reads");
        assert_eq!(read, bytes.len());
        match &view.body {
            wz_codecs::request::RequestViewVariant::Crossed(crossed) => {
                assert_eq!(crossed.tag(), 0x03);
                assert_eq!(crossed.body().as_slice(), &bytes[3..]);
            }
            // A build that reads neither a Query nor a publication has no other arm.
            #[allow(unreachable_patterns)]
            other => panic!("the Query is crossed; got {other:?}"),
        }
    }

    /// What the reader reads from `bytes`: the view and how far it read, or its refusal.
    fn reading(bytes: &[u8]) -> Result<(RequestView<'_>, usize), InboundParseError> {
        let mut cursor = SceCursor::new(bytes);
        let mut read = RequestRead::default();
        read_request_view(crate::ext_admit::ChainRules::BUILD, &mut cursor, &mut read)?;
        Ok((read.view, bytes.len() - cursor.remaining()))
    }

    /// What the generated codec reads from `bytes` and the verdict the rule gives the view it
    /// reads, walking each chain where it lies: the reading the reader is held to.
    fn through_the_codec(
        bytes: &[u8],
    ) -> Result<(RequestView<'_>, usize, ExtAdmission), CodecError> {
        let mut cursor = SceCursor::new(bytes).observing();
        let view =
            cursor.read_frame(|reader| RequestView::read_with(reader, &mut wz_codecs::Observer))?;
        let admission =
            super::super::request_view_admission(crate::ext_admit::ChainRules::BUILD, &view);
        Ok((view, bytes.len() - cursor.remaining(), admission))
    }

    /// What the generated codec reads from `bytes` as the rule takes it: the reading
    /// [`through_the_codec`] gives, or the refusal of its verdict.
    fn ruled(bytes: &[u8]) -> Result<(RequestView<'_>, usize), InboundParseError> {
        let (view, consumed, admission) =
            through_the_codec(bytes).map_err(InboundParseError::Codec)?;
        match admission.refusal() {
            Some(refusal) => Err(refusal),
            None => Ok((view, consumed)),
        }
    }

    /// The reader against the codec over `bytes`: the same view and the same end, or the same
    /// refusal.
    fn agree(bytes: &[u8], case: &dyn core::fmt::Debug) {
        assert_reads_as_ruled(reading(bytes), ruled(bytes), case);
    }

    /// The envelopes a Request takes, written byte by byte: no flag; `M` and `N` with a request
    /// id of two bytes and a suffix; `Z` with the QoS; a mandatory entry no Request declares.
    fn envelopes() -> [alloc::vec::Vec<u8>; 4] {
        [
            alloc::vec![0x1cu8, 1, 3],
            alloc::vec![0x7cu8, 0x81, 0x01, 5, 2, b'a', b'b'],
            alloc::vec![0x9cu8, 7, 0, 0x21, 0x1a],
            alloc::vec![0x9cu8, 1, 1, 0x1e],
        ]
    }

    /// The bodies a Request carries: a Query bare, with a consolidation mode, with parameters, with
    /// both; a body tag no arm names, read as a Query, bare and with a consolidation mode; and the
    /// Put and Del bodies a Push carries: a Put of three bytes, of 129, with a timestamp and an
    /// encoding with a schema, with a chain of its own, a shared-memory Put, a Del (bare, with a
    /// timestamp, with a chain), and a Put's and a Del's chain with a mandatory entry neither
    /// declares.
    fn bodies() -> alloc::vec::Vec<alloc::vec::Vec<u8>> {
        alloc::vec![
            alloc::vec![0x03u8],
            alloc::vec![0x23u8, 1],
            alloc::vec![0x43u8, 3, b'a', b'=', b'1'],
            alloc::vec![0x63u8, 2, 0],
            alloc::vec![0x04u8],
            alloc::vec![0x24u8, 1],
            alloc::vec![0x01u8, 3, b'a', b'b', b'c'],
            [&[0x01u8, 0x81, 0x01][..], &[7u8; 129][..]].concat(),
            alloc::vec![0x61u8, 0x85, 0x01, 2, 0xaa, 0xbb, 0x03, 3, b'a', b'b', b'c', 1, b'p'],
            alloc::vec![0x81u8, 0x85, 0x44, 2, 9, 9, 3, b'a', b'b', b'c'],
            alloc::vec![0x81u8, 0x12, 1, 0, 2, 1, 2],
            alloc::vec![0x02u8],
            alloc::vec![0x22u8, 5, 1, 0xee],
            alloc::vec![0x82u8, 0x05],
            alloc::vec![0x81u8, 0x1e, 0],
            alloc::vec![0x82u8, 0x1e],
        ]
    }

    /// Every shape a Request takes: each envelope with a bare Query, and the first envelope with
    /// each body.
    fn shapes() -> alloc::vec::Vec<alloc::vec::Vec<u8>> {
        let envelopes = envelopes();
        let bodies = bodies();
        let mut out = alloc::vec::Vec::new();
        for envelope in &envelopes {
            out.push([&envelope[..], &bodies[0][..]].concat());
        }
        for body in &bodies[1..] {
            out.push([&envelopes[0][..], &body[..]].concat());
        }
        out
    }

    /// Over every shape, the reader reads what the codec reads and judges it as the rule judges the
    /// codec's view: the same view, the same end, the same verdict; and with another record behind
    /// it, as a frame holds them, the same. A Put and a Del are refused by both, as an arm not
    /// built, in a build without `request-put-del`, and read in one with it. Turned red by a reader
    /// that reads a field the codec does not, by a document that states another message's
    /// admission, or by an arm refused where it is built.
    #[test]
    fn every_shape_reads_as_the_codec_reads_it() {
        let behind = [0x1cu8, 3, 1, 0x01, 1, b'n'];
        let mut refused = 0usize;
        let mut unbuilt = 0usize;
        for shape in shapes() {
            let (_, length, verdict) = match through_the_codec(&shape) {
                Ok(read) => read,
                Err(error) => {
                    assert_eq!(error, CodecError::VariantArmNotBuilt, "{shape:02x?}");
                    agree(&shape, &shape);
                    unbuilt += 1;
                    continue;
                }
            };
            assert_eq!(length, shape.len(), "{shape:02x?}");
            agree(&shape, &shape);
            match verdict.refusal() {
                Some(refusal) => {
                    assert_eq!(reading(&shape).err(), Some(refusal), "{shape:02x?}");
                    refused += 1;
                }
                None => assert!(reading(&shape).is_ok(), "{shape:02x?}"),
            }
            let frame = [&shape[..], &behind[..]].concat();
            agree(&frame, &frame);
        }
        // The envelope's mandatory entry, and with `request-put-del` the Put's and the Del's.
        let least = if cfg!(feature = "request-put-del") {
            3
        } else {
            1
        };
        assert!(
            refused >= least,
            "the corpus holds chains the rule refuses: {refused}"
        );
        let publications = bodies()
            .iter()
            .filter(|body| matches!(body[0] & 0x1f, 0x01 | 0x02))
            .count();
        let left_out = if cfg!(feature = "request-put-del") {
            0
        } else {
            publications
        };
        assert_eq!(unbuilt, left_out, "the publications of the corpus alone");
    }

    /// A binding that held a Request read before is read into as it is, and reads each Request as
    /// a fresh binding does. Turned red by a reader that leaves a field of the envelope or of its
    /// body as the record read before left it.
    #[test]
    fn a_request_read_into_a_binding_that_held_one_reads_as_into_a_fresh_one() {
        let all = shapes();
        for first in &all {
            for second in &all {
                let mut read = RequestRead::default();
                let _ = read_request_view(
                    crate::ext_admit::ChainRules::BUILD,
                    &mut SceCursor::new(first),
                    &mut read,
                );
                let again = read_request_view(
                    crate::ext_admit::ChainRules::BUILD,
                    &mut SceCursor::new(second),
                    &mut read,
                )
                .map(|()| read.view.clone());
                let fresh = reading(second).map(|(view, _)| view);
                assert_eq!(again, fresh, "{first:02x?} then {second:02x?}");
            }
        }
    }

    /// Over every shape, the entries kept for the dispatch are those walks of the view's chains find
    /// after the reading, each the last of its identity, whichever order the chain holds them in:
    /// the Request's own and its Query's, each by its view; a binding that held another Request's
    /// entries keeps this one's alone. Turned red by an entry kept from another chain (a Put's or a
    /// Del's), kept first rather than last (a document's keep), or kept into a view not read anew.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn the_entries_kept_for_the_dispatch_are_those_walks_of_the_chains_find() {
        let all = shapes();
        for shape in &all {
            let mut read = RequestRead::default();
            if read_request_view(
                crate::ext_admit::ChainRules::BUILD,
                &mut SceCursor::new(shape),
                &mut read,
            )
            .is_err()
            {
                continue;
            }
            #[cfg(feature = "request-query")]
            assert_eq!(
                query_kept(&read.view),
                query_walked(&read.view),
                "{shape:02x?}"
            );
            assert_eq!(own_kept(&read.view), own_walked(&read.view), "{shape:02x?}");
            for first in &all {
                let mut held = RequestRead::default();
                let _ = read_request_view(
                    crate::ext_admit::ChainRules::BUILD,
                    &mut SceCursor::new(first),
                    &mut held,
                );
                let again = read_request_view(
                    crate::ext_admit::ChainRules::BUILD,
                    &mut SceCursor::new(shape),
                    &mut held,
                );
                assert!(again.is_ok(), "{first:02x?} then {shape:02x?}");
                #[cfg(feature = "request-query")]
                assert_eq!(
                    query_kept(&held.view),
                    query_kept(&read.view),
                    "{first:02x?} then {shape:02x?}"
                );
                assert_eq!(
                    own_kept(&held.view),
                    own_kept(&read.view),
                    "{first:02x?} then {shape:02x?}"
                );
            }
        }
    }

    /// The source its source info says, and the value and the attachment entries of a Query's
    /// chain.
    #[cfg(all(feature = "storage-profile", feature = "request-query"))]
    type QueryExts<'f> = (
        Option<crate::sample::SourceRef<'f>>,
        Option<wz_codecs::query_ext_entry::QueryExtEntryView<'f>>,
        Option<wz_codecs::query_ext_entry::QueryExtEntryView<'f>>,
    );

    /// The source, the value and the attachment of the Request's Query's chain, as the Query's
    /// view kept them; none for any other body.
    #[cfg(all(feature = "storage-profile", feature = "request-query"))]
    fn query_kept<'f>(view: &RequestView<'f>) -> QueryExts<'f> {
        match &view.body {
            wz_codecs::request::RequestViewVariant::CodecZenohQuery(query) => (
                crate::sample::kept_source_info(query.source_info.as_option()),
                query.value.as_option().cloned(),
                query.attachment.as_option().cloned(),
            ),
            _ => (None, None, None),
        }
    }

    /// The same entries as walks of the Query's chain find them, each the last of its identity.
    #[cfg(all(feature = "storage-profile", feature = "request-query"))]
    fn query_walked<'f>(view: &RequestView<'f>) -> QueryExts<'f> {
        use crate::ext_header::body_eid::{QUERY_ATTACHMENT, QUERY_VALUE};
        use crate::ext_view::{last_by_eid_in, walked};
        let wz_codecs::request::RequestViewVariant::CodecZenohQuery(query) = &view.body else {
            return (None, None, None);
        };
        let chain = || walked(query.extensions.as_option().map(core::ops::Deref::deref));
        (
            crate::sample::extract_source_info_in(chain()),
            last_by_eid_in(chain(), QUERY_VALUE),
            last_by_eid_in(chain(), QUERY_ATTACHMENT),
        )
    }

    /// The target, the QoS and the timestamp stack's entries of the Request's own chain, as its
    /// view kept them.
    #[cfg(feature = "storage-profile")]
    fn own_kept<'f>(view: &RequestView<'f>) -> [Option<wz_codecs::ext_entry::ExtEntryView<'f>>; 3] {
        [
            view.target.as_option().cloned(),
            view.qos.as_option().cloned(),
            view.ts_stack.as_option().cloned(),
        ]
    }

    /// The same entries as walks of the Request's own chain find them, each the last of its
    /// identity.
    #[cfg(feature = "storage-profile")]
    fn own_walked<'f>(
        view: &RequestView<'f>,
    ) -> [Option<wz_codecs::ext_entry::ExtEntryView<'f>>; 3] {
        use crate::ext_header::ext_eid;
        use crate::ext_view::{last_by_eid_in, walked};
        let own = || walked(view.extensions.as_option());
        [
            last_by_eid_in(own(), ext_eid(crate::query_mode::TARGET_EXT_HEADER)),
            last_by_eid_in(own(), ext_eid(crate::declare_ext_qos::QOS_EXT_HEADER)),
            last_by_eid_in(own(), crate::ext_header::network_eid::TS_STACK),
        ]
    }

    /// Cut anywhere, a Request is refused with the codec's error, and with any one byte changed to
    /// any value, the reader answers what the codec and the rule answer: the same reading, or the
    /// same error.
    #[test]
    fn a_cut_or_damaged_request_reads_as_the_codec_reads_it() {
        let mut compared = 0usize;
        for shape in shapes() {
            for length in 0..shape.len() {
                agree(&shape[..length], &(&shape, "cut at", length));
            }
            for position in 0..shape.len() {
                for value in 0..=255u8 {
                    let mut bytes = shape.clone();
                    bytes[position] = value;
                    agree(&bytes, &(&shape, "byte", position, value));
                    compared += 1;
                }
            }
        }
        assert!(compared > 10_000, "{compared}");
    }
}
