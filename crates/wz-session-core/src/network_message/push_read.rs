// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one reader of a Push: the record as the codec's view (`wz_codecs::push::PushView`), read
//! by the generated read with the crate's one chain hook (`ChainAdmission`), which judges each of
//! its chains as it reads it, the Push's own and then its body's. The view keeps the entries the
//! delivery reads from the one decode of each (its `qos` and `ts_stack`, its Put's or Del's
//! `attachment` and `source_info`). Every walk that reads a Push
//! reads it here: the walks that lend a record where its frame lies (the parent's `read_push`),
//! and the owned parse (`decode_one_record`), which a build with an allocator has and which
//! projects the view into its owned message.

#[cfg(any(test, feature = "alloc"))]
use sce_forge_runtime::codec::CodecError;
use sce_forge_runtime::codec::SceCursor;
#[cfg(test)]
use wz_codecs::ext_entry::ExtEntryView;
use wz_codecs::push::PushView;

use crate::ext_admit::ChainAdmission;
#[cfg(feature = "alloc")]
use crate::ext_admit::ExtAdmission;
use crate::ext_admit::{ExtCarrier, NetworkEnvelope};
#[cfg(any(
    test,
    all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
))]
use crate::parse_error::InboundParseError;
#[cfg(feature = "alloc")]
use wz_codecs::push::PushIn;

/// The Push at the cursor, read into `out`, or its refusal: the codec's, or an entry a chain of
/// it refuses, its own or its body's. The entries the delivery reads are the ones `out` keeps
/// from the read's one decode of each. The cursor is past the record on success; on an error
/// `out` is not to be read.
// Read by the record walk's Push (`super::read_push`, a receive that reads Pushes) and by the
// tests of every reader of a lent Push.
#[cfg(any(
    test,
    all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
))]
pub(crate) fn read_push<'f>(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'f>,
    out: &mut PushView<'f>,
) -> Result<(), InboundParseError> {
    let mut hook = ChainAdmission::new(rules, ExtCarrier::Network(NetworkEnvelope::Push));
    let read = hook.read(cursor, |reader, hook| {
        PushView::read_into_with(reader, out, hook)
    });
    hook.admitted(read)
}

/// The lent record at the heap's capacity, which the owned parse projects its owned message from.
#[cfg(feature = "alloc")]
type Kept<'f> = super::LentHeap<'f>;

/// The Push at the cursor, read into `out`, the record the owned parse projects its owned
/// message from, and the verdict on its chains, as `read_push` judges them: the view the one
/// read made, built into the record. A Push a participant refuses is read again for an observer,
/// since the owned message is what the peer sent whatever the verdict.
#[cfg(feature = "alloc")]
pub(super) fn read_push_owned<'f>(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'f>,
    out: &mut PushIn<Kept<'f>>,
) -> Result<ExtAdmission, CodecError> {
    let mut view = PushView::default();
    let mut hook = ChainAdmission::new(rules, ExtCarrier::Network(NetworkEnvelope::Push));
    let mut ahead = *cursor;
    let verdict = match (
        hook.read(&mut ahead, |reader, hook| {
            PushView::read_into_with(reader, &mut view, hook)
        }),
        hook.refusal(),
    ) {
        (Ok(()), _) => {
            *cursor = ahead;
            ExtAdmission::Admissible
        }
        (Err(_), Some(refusal)) => {
            wz_codecs::read_judged_by(cursor, None, |cursor| {
                PushView::decode_with(cursor, &mut view, &mut wz_codecs::Observer)
            })?;
            refusal
        }
        (Err(error), None) => return Err(error),
    };
    view.into_builder(out)?;
    Ok(verdict)
}

#[cfg(test)]
mod tests {
    use super::super::judge_put_view;
    use super::*;
    use crate::ext_admit::test_entries::assert_reads_as_ruled;
    use crate::ext_admit::{ExtAdmission, ExtCarrier, NetworkEnvelope, ZenohBody};
    use sce_forge_runtime::codec::{ListView, Without};
    use wz_codecs::ext_entry::ExtEntryWalk;
    use wz_codecs::msg_put::MsgPutExtensionsHas0x12;
    use wz_codecs::push::PushViewVariant;

    /// What the reader reads from `bytes`: the view and how far it read, or its refusal.
    fn reading(bytes: &[u8]) -> Result<(PushView<'_>, usize), InboundParseError> {
        let mut cursor = SceCursor::new(bytes);
        let mut view = PushView::default();
        read_push(crate::ext_admit::ChainRules::BUILD, &mut cursor, &mut view)?;
        Ok((view, bytes.len() - cursor.remaining()))
    }

    /// What the generated codec reads from `bytes` as the rule takes it: the reading
    /// [`through_the_codec`] gives, or the refusal of its verdict.
    fn ruled(bytes: &[u8]) -> Result<(PushView<'_>, usize), InboundParseError> {
        let (view, consumed, admission) =
            through_the_codec(bytes).map_err(InboundParseError::Codec)?;
        match admission.refusal() {
            Some(refusal) => Err(refusal),
            None => Ok((view, consumed)),
        }
    }

    /// What the owned read makes of `bytes`: the record at the heap's capacity the one read's view
    /// is built into, how far it read and the verdict.
    #[cfg(feature = "alloc")]
    fn kept(bytes: &[u8]) -> Result<(PushIn<Kept<'_>>, usize, ExtAdmission), CodecError> {
        let mut cursor = SceCursor::new(bytes);
        let mut record = PushIn::default();
        let admission = read_push_owned(
            crate::ext_admit::ChainRules::BUILD,
            &mut cursor,
            &mut record,
        )?;
        Ok((record, bytes.len() - cursor.remaining(), admission))
    }

    /// What the generated codec decodes `bytes` to at the heap's capacity, with how far the
    /// codec's view reads and the verdict the rule gives it: the reading the owned read is held to.
    #[cfg(feature = "alloc")]
    fn kept_through_the_codec(
        bytes: &[u8],
    ) -> Result<(PushIn<Kept<'_>>, usize, ExtAdmission), CodecError> {
        let (_, consumed, admission) = through_the_codec(bytes)?;
        let record = PushIn::<Kept<'_>>::decode(&mut SceCursor::new(bytes))?;
        Ok((record, consumed, admission))
    }

    /// What the generated codec reads from `bytes` and the verdict the rule gives the view it
    /// reads, walking each chain where it lies: the reading the reader is held to.
    fn through_the_codec(bytes: &[u8]) -> Result<(PushView<'_>, usize, ExtAdmission), CodecError> {
        let mut cursor = SceCursor::new(bytes).observing();
        let view =
            cursor.read_frame(|reader| PushView::read_with(reader, &mut wz_codecs::Observer))?;
        let consumed = bytes.len() - cursor.remaining();
        let admission = crate::ext_admit::then_judge(
            crate::ext_admit::judge_entries(
                crate::ext_admit::ChainRules::BUILD,
                ExtCarrier::Network(NetworkEnvelope::Push),
                view.extensions
                    .as_option()
                    .map(|chain| crate::ext_view::walked(Some(chain))),
            ),
            || match &view.body {
                PushViewVariant::CodecZenohMsgPut(put)
                | PushViewVariant::Default { body: put, .. } => {
                    judge_put_view(crate::ext_admit::ChainRules::BUILD, put)
                }
                PushViewVariant::CodecZenohMsgDel(del) => crate::ext_admit::judge_entries(
                    crate::ext_admit::ChainRules::BUILD,
                    ExtCarrier::Zenoh(ZenohBody::Del),
                    del.extensions
                        .as_option()
                        .map(|chain| crate::ext_view::walked(Some(chain))),
                ),
            },
        );
        Ok((view, consumed, admission))
    }

    /// What the owned parse makes of `bytes`, whose first record is a Push: the owned Push its one
    /// record dispatch (`decode_one_record`) builds, how far it read, and the verdict it judged as
    /// it read the chains.
    #[cfg(feature = "alloc")]
    fn owned(
        bytes: &[u8],
    ) -> Result<
        (
            wz_codecs::push::PushOwned<super::super::WireStorage>,
            usize,
            ExtAdmission,
        ),
        CodecError,
    > {
        let mut cursor = SceCursor::new(bytes);
        let mut out = alloc::vec::Vec::new();
        let decoded = super::super::decode_one_record(
            crate::ext_admit::ChainRules::BUILD,
            &mut cursor,
            &mut out,
            super::super::NO_ORIGIN,
        )?;
        let consumed = bytes.len() - cursor.remaining();
        let super::super::Decoded::Judged(verdict) = decoded else {
            panic!("a Push is judged as it is read: {decoded:?}");
        };
        match out.pop() {
            Some(super::super::NetworkMessage::Push(push)) if out.is_empty() => {
                Ok((*push, consumed, verdict))
            }
            other => panic!("one Push is decoded: {other:?}"),
        }
    }

    /// What the generated codec decodes `bytes` to at the heap's capacity and projects into the
    /// owned Push, how far it read, and the verdict the owned message's own judge gives it: the
    /// reading the owned parse is held to.
    #[cfg(feature = "alloc")]
    fn owned_through_the_codec(
        bytes: &[u8],
    ) -> Result<
        (
            wz_codecs::push::PushOwned<super::super::WireStorage>,
            usize,
            ExtAdmission,
        ),
        CodecError,
    > {
        let mut cursor = SceCursor::new(bytes);
        let push = wz_codecs::push::PushIn::<super::super::LentHeap<'_>>::decode(&mut cursor)?;
        let consumed = bytes.len() - cursor.remaining();
        let owned = push.try_into_owned_in::<super::super::WireStorage>()?;
        let verdict = super::super::NetworkMessage::Push(alloc::boxed::Box::new(owned.clone()))
            .ext_admission(crate::ext_admit::ChainRules::BUILD);
        Ok((owned, consumed, verdict))
    }

    /// What a test compares of the extensions a delivery reads: the QoS entry and whether a
    /// timestamp stack is carried, of the Push's own chain; the attachment and the source-info
    /// entries of its body's. The view keeps each whatever the build delivers of it.
    #[derive(Debug, PartialEq)]
    struct DeliveryExts<'f> {
        qos: Option<ExtEntryView<'f>>,
        ts_stack: bool,
        attachment: Option<ExtEntryView<'f>>,
        source_info: Option<crate::sample::SourceRef<'f>>,
    }

    /// The entries of a body's chain other than the shared-memory marker, walked from the frame
    /// they lie in, for as long as the frame. A function of its own because the trait's method,
    /// handed to `Option::map` by path, is asked for every borrow of the list at once, which holds
    /// the list to outlive all of them and the frame with it.
    fn entries_of<'f>(
        rest: &Without<ListView<'f, ExtEntryWalk, 0>>,
    ) -> impl Iterator<Item = ExtEntryView<'f>> {
        sce_forge_runtime::codec::Entries::entries(rest)
    }

    impl<'f> DeliveryExts<'f> {
        /// What the view kept of its chains as its read decoded each entry.
        fn kept(view: &PushView<'f>) -> Self {
            let (attachment, source_info) = match &view.body {
                PushViewVariant::CodecZenohMsgPut(put)
                | PushViewVariant::Default { body: put, .. } => (&put.attachment, &put.source_info),
                PushViewVariant::CodecZenohMsgDel(del) => (&del.attachment, &del.source_info),
            };
            Self {
                qos: view.qos.as_option().cloned(),
                ts_stack: view.ts_stack.is_some(),
                attachment: attachment.as_option().cloned(),
                source_info: crate::sample::kept_source_info(source_info.as_option()),
            }
        }

        /// What walks of `view`'s chains after the reading find: the last entry of each identity.
        fn walked(view: &PushView<'f>) -> Self {
            use crate::ext_header::{body_eid, network_eid};
            use crate::ext_view::{last_by_eid_in, walked};
            let own = || walked(view.extensions.as_option());
            let ts_stack = last_by_eid_in(own(), network_eid::TS_STACK).is_some();
            let (attachment, source_info) = match &view.body {
                PushViewVariant::CodecZenohMsgPut(put)
                | PushViewVariant::Default { body: put, .. } => {
                    // The entries other than the shared-memory marker, which the reader hands
                    // over as a place and not as an entry.
                    let chain = match &put.extensions_has_0x12 {
                        MsgPutExtensionsHas0x12::Has0x12 { extensions, .. } => {
                            Some(extensions.rest())
                        }
                        MsgPutExtensionsHas0x12::NotHas0x12 { extensions, .. } => {
                            extensions.as_ref().map(|chain| chain.inner())
                        }
                    };
                    let body = || crate::ext_view::walked_from(chain.map(entries_of));
                    (
                        last_by_eid_in(body(), body_eid::PUT_ATTACHMENT),
                        last_by_eid_in(body(), body_eid::SOURCE_INFO),
                    )
                }
                PushViewVariant::CodecZenohMsgDel(del) => {
                    let body = || walked(del.extensions.as_option());
                    (
                        last_by_eid_in(body(), body_eid::DEL_ATTACHMENT),
                        last_by_eid_in(body(), body_eid::SOURCE_INFO),
                    )
                }
            };
            Self {
                qos: last_by_eid_in(own(), network_eid::QOS),
                ts_stack,
                attachment,
                source_info: crate::sample::extract_source_info_in(source_info),
            }
        }
    }

    /// `view` with the source info its body kept left out of it.
    fn without_source_info(mut view: PushView<'_>) -> PushView<'_> {
        match &mut view.body {
            PushViewVariant::CodecZenohMsgPut(put) | PushViewVariant::Default { body: put, .. } => {
                put.source_info = Default::default()
            }
            PushViewVariant::CodecZenohMsgDel(del) => del.source_info = Default::default(),
        }
        view
    }

    /// The extensions a delivery reads of the Push `bytes` begin with, as the reader's view kept
    /// them and as walks of its chains find them; `None` for bytes the reader refuses.
    fn delivery_exts(bytes: &[u8]) -> Option<(DeliveryExts<'_>, DeliveryExts<'_>)> {
        let (view, _) = reading(bytes).ok()?;
        Some((DeliveryExts::kept(&view), DeliveryExts::walked(&view)))
    }

    /// The reader with each sink against the codec over `bytes`: the lending reading against the
    /// codec's view, and with an allocator the owned read's record against the codec's decode at
    /// the heap's capacity; with an allocator also the owned parse against the codec's owned
    /// decode where the first record is a Push (the verdict it judged as it read against the owned
    /// message's own): what each case below is held to.
    fn agree(bytes: &[u8], case: &dyn core::fmt::Debug) {
        // The codec's reading is an observer's, which reads no entry's body and so keeps no source
        // info: what the reader keeps of it is held to the walk of its chain below.
        let read = reading(bytes).map(|(view, end)| (without_source_info(view), end));
        assert_reads_as_ruled(read, ruled(bytes), case);
        if let Some((kept, walked)) = delivery_exts(bytes) {
            assert_eq!(kept, walked, "{case:?}");
        }
        #[cfg(feature = "alloc")]
        {
            assert_eq!(kept(bytes), kept_through_the_codec(bytes), "{case:?}");
            if bytes
                .first()
                .is_some_and(|header| header & 0x1f == wz_codecs::wire_const::N_MID_PUSH)
            {
                assert_eq!(owned(bytes), owned_through_the_codec(bytes), "{case:?}");
            }
        }
    }

    /// Every shape a Push takes, written byte by byte: a plain Put with and without the QoS
    /// extension, a key in either mapping with and without a suffix, a chain of several entries,
    /// a Put with a timestamp and an encoding, a Put's own chain, a shared-memory Put (the marker
    /// first and after another entry), a Del (bare, with a timestamp, with a chain), a body tag
    /// no arm names, and chains the rule refuses on the Push and on the Put.
    fn shapes() -> alloc::vec::Vec<alloc::vec::Vec<u8>> {
        let mut literal = alloc::vec![0xbdu8, 0, 8];
        literal.extend_from_slice(b"test/thr");
        literal.extend_from_slice(&[0xa1, 0x1a, 0x03, 0x01, 2, b'x', b'y']);
        alloc::vec![
            // `Z`, id 3 in our mapping, the QoS extension, a Put of three bytes.
            alloc::vec![0x9du8, 3, 0x21, 0x1a, 0x01, 3, b'a', b'b', b'c'],
            // No extension, a two-byte id, a payload whose length is two bytes.
            [&[0x1du8, 0xac, 0x02, 0x01, 0x81, 0x01][..], &[7u8; 129][..]].concat(),
            // `M` and `N`: the sender's id 5 and a suffix, an empty payload.
            alloc::vec![0x7du8, 5, 2, b'a', b'b', 0x01, 0],
            // The literal key in the suffix, a chain of the QoS and a unit entry.
            literal,
            // A Put with a timestamp (a two-byte time, a zid of two) and an encoding with a schema.
            alloc::vec![
                0x1du8, 7, 0x61, 0x85, 0x01, 2, 0xaa, 0xbb, 0x03, 3, b'a', b'b', b'c', 1, b'p'
            ],
            // A Put's own chain: a unit entry and a ZBuf entry of two bytes.
            alloc::vec![0x1du8, 1, 0x81, 0x85, 0x44, 2, 9, 9, 3, b'a', b'b', b'c'],
            // A shared-memory Put: the marker alone, one slice of two bytes.
            alloc::vec![0x1du8, 1, 0x81, 0x12, 1, 0, 2, 1, 2],
            // The marker after a unit entry, two slices.
            alloc::vec![0x1du8, 1, 0x81, 0x85, 0x12, 2, 0, 1, 7, 3, 0],
            // A Del, bare, with a timestamp, and with a chain.
            alloc::vec![0x1du8, 2, 0x02],
            alloc::vec![0x1du8, 2, 0x22, 5, 1, 0xee],
            alloc::vec![0x1du8, 2, 0x82, 0x05],
            // A body tag no arm names, read as a Put's body.
            alloc::vec![0x1du8, 4, 0x05, 1, b'z'],
            // The QoS twice on the Push's chain; a Put's and a Del's chains that repeat their
            // extensions.
            repeated_qos(),
            repeated_put_exts(),
            repeated_del_exts(),
            // A mandatory entry no Push declares, and the reserved encoding, on the Push's chain.
            alloc::vec![0x9du8, 1, 0x1f, 0x01, 0],
            alloc::vec![0x9du8, 1, 0x61, 0x01, 0],
            // A mandatory entry no Put declares, on the Put's chain; and one on each chain.
            alloc::vec![0x1du8, 1, 0x81, 0x1e, 0],
            alloc::vec![0x9du8, 1, 0x1f, 0x81, 0x1e, 0],
        ]
    }

    /// A Push whose own chain carries the QoS twice, `0x05` then `0x1a`, and a Put of one byte.
    fn repeated_qos() -> alloc::vec::Vec<u8> {
        alloc::vec![0x9du8, 1, 0xa1, 0x05, 0x21, 0x1a, 0x01, 1, b'q']
    }

    /// A Put whose chain carries the source info of the zid `[0xA0, 1]`, the attachment `f`, the
    /// source info of the zid `[0xA0, 2]` and the attachment `l`, in that order.
    fn repeated_put_exts() -> alloc::vec::Vec<u8> {
        alloc::vec![
            0x1du8, 1, 0x81, 0xc1, 5, 0x10, 0xa0, 1, 1, 1, 0xc3, 1, b'f', 0xc1, 5, 0x10, 0xa0, 2,
            2, 2, 0x43, 1, b'l', 2, b'x', b'y'
        ]
    }

    /// A Del whose chain carries its attachment `a`, the source info of the zid `[0xA0, 1]`, a
    /// Put's attachment `p` and its own attachment `b`, in that order.
    fn repeated_del_exts() -> alloc::vec::Vec<u8> {
        alloc::vec![
            0x1du8, 1, 0x82, 0xc2, 1, b'a', 0xc1, 5, 0x10, 0xa0, 1, 1, 1, 0xc3, 1, b'p', 0x42, 1,
            b'b'
        ]
    }

    /// The extensions a delivery reads are kept by the view as the reader decodes each entry, each
    /// the last of its identity: of two QoS entries the second, of a Put's repeated attachment and
    /// source info the last, and of a Del's attachments its own last one and not a Put's. Turned
    /// red by a document that keeps the first entry of an identity, or keeps a Del's attachment by
    /// the Put's identity.
    #[test]
    fn the_extensions_a_delivery_reads_are_the_last_of_their_identity() {
        use crate::ext_view::ExtEntryView as _;
        /// What the reader kept of `bytes`, which the walks of its chains find too.
        fn read(bytes: &[u8]) -> DeliveryExts<'_> {
            let (kept, walked) = delivery_exts(bytes).expect("the reader reads it and admits it");
            assert_eq!(kept, walked, "{bytes:02x?}");
            kept
        }
        let qos = repeated_qos();
        let kept = read(&qos);
        assert_eq!(
            kept.qos.as_ref().and_then(|e| e.zint()),
            Some(0x1a),
            "the second QoS entry"
        );
        let put = repeated_put_exts();
        let kept = read(&put);
        assert_eq!(
            kept.attachment.as_ref().and_then(|e| e.plain_zbuf()),
            Some(&b"l"[..]),
            "the Put's last attachment"
        );
        assert_eq!(
            kept.source_info,
            Some(crate::sample::SourceRef {
                zid: &[0xa0, 2],
                eid: 2,
                sn: 2
            }),
            "the Put's last source info"
        );
        let del = repeated_del_exts();
        let kept = read(&del);
        assert_eq!(
            kept.attachment.as_ref().and_then(|e| e.plain_zbuf()),
            Some(&b"b"[..]),
            "the Del's own last attachment, not the Put's"
        );
        assert_eq!(
            kept.source_info,
            Some(crate::sample::SourceRef {
                zid: &[0xa0, 1],
                eid: 1,
                sn: 1
            }),
            "the Del's source info"
        );
        assert!(!kept.ts_stack, "no record here carries a timestamp stack");
    }

    /// Over every shape, the reader reads what the codec reads and judges it as the rule judges
    /// the codec's view: the same view, the same end, the same verdict; the owned parse decodes it
    /// as the codec's owned decode does; and with other records around it, as a frame holds them,
    /// the same.
    #[test]
    fn every_shape_reads_as_the_codec_reads_it() {
        let behind = [0x9du8, 3, 0x21, 0x1a, 0x01, 1, b'n'];
        let mut refused = 0usize;
        for shape in shapes() {
            let (_, length, verdict) = through_the_codec(&shape).expect("the codec reads it");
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
            // A run of the same record around another, as a stream's frame holds them.
            let run = [&shape[..], &shape[..], &behind[..], &behind[..], &shape[..]].concat();
            agree(&run, &run);
        }
        assert!(
            refused >= 3,
            "the corpus holds chains the rule refuses: {refused}"
        );
    }

    /// A binding that held a Push read before is read into as it is, and reads each Push as a
    /// fresh binding does: every field of a Put's body is written, so the arm it holds already is
    /// not filled from a default first, and the entries the view keeps for the delivery are this
    /// Push's alone. Turned red by a Put reader that leaves a field of the body read before, or an
    /// entry kept of the Push read before.
    #[test]
    fn a_push_read_into_a_binding_that_held_one_reads_as_into_a_fresh_one() {
        let all = shapes();
        for first in &all {
            for second in &all {
                let mut view = PushView::default();
                let _ = read_push(
                    crate::ext_admit::ChainRules::BUILD,
                    &mut SceCursor::new(first),
                    &mut view,
                );
                let again = read_push(
                    crate::ext_admit::ChainRules::BUILD,
                    &mut SceCursor::new(second),
                    &mut view,
                )
                .map(|()| view.clone());
                let fresh = reading(second).map(|(view, _)| view);
                assert_eq!(again, fresh, "{first:02x?} then {second:02x?}");
            }
        }
    }

    /// An observer's read of a Push keeps the entries a delivery reads as a participant's does:
    /// the last of each identity the walks of its chains find, its refusals left to the
    /// participant. The source info alone is not among them: a view keeps it as its body's
    /// reading, and an observer reads no body. Turned red by a document whose read keeps an entry
    /// under the participant's hook alone, or by a reader that keeps them into a record of its own.
    #[test]
    fn an_observers_read_keeps_what_a_delivery_reads() {
        let mut kept_any = 0usize;
        for shape in shapes() {
            let mut cursor = SceCursor::new(&shape).observing();
            let view = cursor
                .read_frame(|reader| PushView::read_with(reader, &mut wz_codecs::Observer))
                .expect("an observer reads every shape");
            let kept = DeliveryExts::kept(&view);
            let without_info = |exts| DeliveryExts {
                source_info: None,
                ..exts
            };
            let walked = without_info(DeliveryExts::walked(&view));
            assert_eq!(kept, walked, "{shape:02x?}");
            if let Ok((participant, _)) = reading(&shape) {
                let participant = without_info(DeliveryExts::kept(&participant));
                assert_eq!(kept, participant, "{shape:02x?}");
            }
            let none = DeliveryExts {
                qos: None,
                ts_stack: false,
                attachment: None,
                source_info: None,
            };
            kept_any += usize::from(kept != none);
        }
        assert!(kept_any >= 4, "the corpus keeps entries: {kept_any}");
    }

    /// Cut anywhere, a record is refused with the codec's error, and with any one byte changed to
    /// any value, the reader answers what the codec and the rule answer, and the owned parse what
    /// the codec's owned decode answers: the same reading, or the same error.
    #[test]
    fn a_cut_or_damaged_record_reads_as_the_codec_reads_it() {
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

    /// The edges of what the key holds, each read as the codec reads it, by the reader and by the
    /// owned parse: an id of the widest value and one past it, an id padded to nine bytes, a suffix
    /// of the longest length and one past it, and a suffix that is not UTF-8.
    #[test]
    fn the_key_s_edges_read_as_the_codec_reads_them() {
        let id = |vle: &[u8]| [&[0x1du8][..], vle, &[0x01, 0][..]].concat();
        let suffix = |length: usize, vle: &[u8], fill: u8| {
            let mut out = alloc::vec![0x3du8, 0];
            out.extend_from_slice(vle);
            out.resize(out.len() + length, fill);
            out.extend_from_slice(&[0x01, 0]);
            out
        };
        let cases = [
            id(&[0xff, 0xff, 0x03]),
            id(&[0x80, 0x80, 0x04]),
            id(&[0x85, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00]),
            suffix(65_535, &[0xff, 0xff, 0x03], b'a'),
            suffix(65_536, &[0x80, 0x80, 0x04], b'a'),
            suffix(2, &[2], 0xff),
        ];
        let answers: alloc::vec::Vec<_> =
            cases.iter().map(|case| reading(case.as_slice())).collect();
        for (case, answer) in cases.iter().zip(&answers) {
            assert_eq!(*answer, ruled(case));
            agree(case, &case.len());
        }
        assert!(answers[0].is_ok() && answers[2].is_ok() && answers[3].is_ok());
        assert_eq!(
            answers[1].as_ref().err(),
            Some(&InboundParseError::Codec(CodecError::VleWidthOverflow))
        );
        assert_eq!(
            answers[4].as_ref().err(),
            Some(&InboundParseError::Codec(CodecError::LengthOutOfRange))
        );
        assert_eq!(
            answers[5].as_ref().err(),
            Some(&InboundParseError::Codec(CodecError::InvalidUtf8))
        );
    }

    /// Each chain of a Push is judged against its own space: every identity, in each encoding and
    /// with and without the mandatory bit, on the Push's own chain, on a Put's and on a Del's, read
    /// as the rule judges that chain over the codec's view. Turned red by a document whose
    /// chain knows an identity its message does not declare, or the other mark of one it does.
    #[test]
    fn every_identity_on_each_chain_is_judged_against_that_chains_space() {
        let mut compared = 0usize;
        for eid in 0..0x10u8 {
            for mandatory in [0u8, 0x10] {
                for (encoding, body) in [
                    (0x00u8, &[][..]),
                    (0x20, &[0x05][..]),
                    (0x40, &[1, 0xaa][..]),
                ] {
                    let entry = [&[eid | mandatory | encoding][..], body].concat();
                    let own = [&[0x9du8, 1][..], &entry[..], &[0x01, 0][..]].concat();
                    let put = [&[0x1du8, 1, 0x81][..], &entry[..], &[0][..]].concat();
                    let del = [&[0x1du8, 1, 0x82][..], &entry[..]].concat();
                    for bytes in [own, put, del] {
                        agree(&bytes, &bytes);
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 16 * 2 * 3 * 3);
    }

    /// The reader reports the first offence of a chain, as the rule over the codec's view does, a
    /// body its reader refuses included. Turned red by a hook that lets a later entry's refusal
    /// replace an earlier one, or a document that reads a timestamp by no codec of its own.
    #[test]
    fn the_first_offence_of_a_chain_and_a_refused_body_are_reported() {
        let refusal = |bytes: &[u8]| reading(bytes).err();
        // A mandatory unit no Push declares, then the reserved encoding, on the Push's own chain.
        let first = [0x9du8, 1, 0x9f, 0x61, 0x01, 0];
        assert_eq!(
            refusal(&first),
            Some(InboundParseError::UnknownMandatoryExt { eid: 0x1f })
        );
        // A timestamp whose id is cut short, which its reader refuses, and one whose id is whole.
        let cut = [0x9du8, 1, 0x42, 3, 0x05, 0x02, 0x01, 0x01, 0];
        assert_eq!(
            refusal(&cut),
            Some(InboundParseError::MalformedExt { eid: 0x42 })
        );
        let good = [0x9du8, 1, 0x42, 3, 0x05, 0x01, 0x01, 0x01, 0];
        assert_eq!(refusal(&good), None);
        for case in [&first[..], &cut[..], &good[..]] {
            assert_eq!(reading(case), ruled(case), "{case:?}");
        }
    }
}
