// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reader of a Response read where its frame lies (the parent's `read_response`): the
//! record as the codec's view (`wz_codecs::response::ResponseView`), read by the generated read
//! with the crate's one chain hook (`ChainAdmission`), which judges each chain against its own
//! space as the read shows it: the Response's own, then a Reply's own before its Put's or Del's,
//! or an Err's. A Reply's own is refused whole where the rules say so, off the view
//! ([`reply_refusal`]).
//!
//! What it reads, and how it refuses what it does not, is the generated read's; its verdict is
//! the one the rule gives the view it reads. The tests hold it to both over every shape a Response
//! takes and over damaged and cut bytes.

use sce_forge_runtime::codec::SceCursor;
use wz_codecs::response::ResponseView;

use crate::ext_admit::ChainAdmission;
use crate::parse_error::InboundParseError;

use super::ResponseRead;

/// The Response at the cursor, read into `out`, or its refusal: the codec's, or an entry a
/// chain of it refuses, its own or its body's. The entries its delivery reads are the ones the
/// view in `out` keeps from the read's one decode of each. The cursor is past the record on success; on an error
/// `out` is not to be read.
pub(super) fn read_response_view<'f>(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'f>,
    out: &mut ResponseRead<'f>,
) -> Result<(), InboundParseError> {
    let mut hook = ChainAdmission::new(
        rules,
        crate::ext_admit::ExtCarrier::Network(crate::ext_admit::NetworkEnvelope::Response),
    );
    let read = hook.read(cursor, |reader, hook| {
        ResponseView::read_into_with(reader, &mut out.view, hook)
    });
    // Asked of a read that failed too: it leaves in the view the entries before the one it stopped
    // at, and the first of them is what the rule refuses.
    match reply_refusal(rules, &out.view) {
        Some(refusal) => Err(refusal),
        None => hook.admitted(read),
    }
}

/// The refusal of the first entry of a Reply's own chain, where `rules` refuse every entry of one
/// ([`crate::ext_admit::ChainRules::refuses_every_entry`]). Read off the view: a Reply's document
/// names no identity, so the read passes over each entry of it without showing it to the hook, and
/// the set the read judges by is the whole record's, whose other chains read past such an entry.
#[inline(always)]
fn reply_refusal(
    rules: crate::ext_admit::ChainRules,
    view: &ResponseView<'_>,
) -> Option<InboundParseError> {
    use wz_codecs::response::ResponseViewVariant as B;
    if !rules.refuses_every_entry(crate::ext_admit::ExtCarrier::Zenoh(
        crate::ext_admit::ZenohBody::Reply,
    )) {
        return None;
    }
    let (B::CodecZenohReply(reply) | B::Default { body: reply, .. }) = &view.body else {
        return None;
    };
    let first = crate::ext_view::walked(Some(reply.extensions.as_option()?)).next()?;
    Some(InboundParseError::UnknownMandatoryExt {
        eid: crate::ext_header::ext_eid(first.header),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext_admit::test_entries::assert_reads_as_ruled;
    use crate::ext_admit::ChainRules;
    use crate::ext_admit::ExtAdmission;
    use sce_forge_runtime::codec::CodecError;

    /// What the reader reads from `bytes`: the view and how far it read, or its refusal.
    fn reading(bytes: &[u8]) -> Result<(ResponseView<'_>, usize), InboundParseError> {
        reading_by(ChainRules::BUILD, bytes)
    }

    /// [`reading`] by `rules`.
    fn reading_by(
        rules: ChainRules,
        bytes: &[u8],
    ) -> Result<(ResponseView<'_>, usize), InboundParseError> {
        let mut cursor = SceCursor::new(bytes);
        let mut read = ResponseRead::default();
        read_response_view(rules, &mut cursor, &mut read)?;
        Ok((read.view, bytes.len() - cursor.remaining()))
    }

    /// What the generated codec reads from `bytes` and the verdict the rule gives the view it
    /// reads, walking each chain where it lies: the reading the reader is held to.
    fn through_the_codec(
        bytes: &[u8],
    ) -> Result<(ResponseView<'_>, usize, ExtAdmission), CodecError> {
        let mut cursor = SceCursor::new(bytes).observing();
        let view = cursor
            .read_frame(|reader| ResponseView::read_with(reader, &mut wz_codecs::Observer))?;
        let admission =
            super::super::response_view_admission(crate::ext_admit::ChainRules::BUILD, &view);
        Ok((view, bytes.len() - cursor.remaining(), admission))
    }

    /// What the generated codec reads from `bytes` as the rule takes it: the reading
    /// [`through_the_codec`] gives, or the refusal of its verdict.
    fn ruled(bytes: &[u8]) -> Result<(ResponseView<'_>, usize), InboundParseError> {
        let (view, consumed, admission) =
            through_the_codec(bytes).map_err(InboundParseError::Codec)?;
        match admission.refusal() {
            Some(refusal) => Err(refusal),
            None => Ok((view, consumed)),
        }
    }

    /// `view` with the views its read kept of an entry's body left out of it: the responder, and
    /// the source info of a Reply's Put or Del.
    fn without_bodies(mut view: ResponseView<'_>) -> ResponseView<'_> {
        use wz_codecs::reply::ReplyViewVariant as R;
        use wz_codecs::response::ResponseViewVariant as B;
        view.responder = Default::default();
        if let B::CodecZenohReply(reply) | B::Default { body: reply, .. } = &mut view.body {
            match &mut reply.body {
                R::CodecZenohMsgPut(put) | R::Default { body: put, .. } => {
                    put.source_info = Default::default()
                }
                R::CodecZenohMsgDel(del) => del.source_info = Default::default(),
            }
        }
        view
    }

    /// The reader against the codec over `bytes`: the same view and the same end, or the same
    /// refusal. The codec's reading is an observer's, which reads no entry's body and so keeps
    /// none: what the reader keeps of one is held to a walk of its chain
    /// (`the_entries_kept_for_the_delivery_are_those_walks_of_the_chains_find`).
    fn agree(bytes: &[u8], case: &dyn core::fmt::Debug) {
        let read = reading(bytes).map(|(view, end)| (without_bodies(view), end));
        assert_reads_as_ruled(read, ruled(bytes), case);
    }

    /// A Response: the envelope `envelope` (its header, request id, key and chain), then `body`.
    fn response(envelope: &[u8], body: &[u8]) -> alloc::vec::Vec<u8> {
        [envelope, body].concat()
    }

    /// The envelopes a Response takes, written byte by byte: no flag; `M` and `N` with a request
    /// id of two bytes and a suffix; `Z` with the QoS; the QoS twice; a mandatory entry no
    /// Response declares.
    fn envelopes() -> [alloc::vec::Vec<u8>; 5] {
        [
            alloc::vec![0x1bu8, 1, 3],
            alloc::vec![0x7bu8, 0x81, 0x01, 5, 2, b'a', b'b'],
            alloc::vec![0x9bu8, 7, 0, 0x21, 0x1a],
            alloc::vec![0x9bu8, 2, 1, 0xa1, 0x05, 0x21, 0x1a],
            alloc::vec![0x9bu8, 1, 1, 0x1e],
        ]
    }

    /// The headers a Reply takes: bare; with a consolidation mode; with a chain of a unit entry no
    /// Reply declares, not mandatory; with both, the chain a mandatory entry no Reply
    /// declares.
    fn replies() -> [alloc::vec::Vec<u8>; 4] {
        [
            alloc::vec![0x04u8],
            alloc::vec![0x24u8, 2],
            alloc::vec![0x84u8, 0x05],
            alloc::vec![0xa4u8, 1, 0x1f],
        ]
    }

    /// The bodies a Reply carries, the ones a Push carries: a Put of three bytes, of 129, with a
    /// timestamp and an encoding with a schema, with a chain of its own, a shared-memory Put (the
    /// marker alone, and after another entry), a Del (bare, with a timestamp, with a chain), a body
    /// tag no arm names, a Put's chain that repeats its extensions, and a Put's and a Del's chain
    /// with a mandatory entry neither declares.
    fn bodies() -> alloc::vec::Vec<alloc::vec::Vec<u8>> {
        alloc::vec![
            alloc::vec![0x01u8, 3, b'a', b'b', b'c'],
            [&[0x01u8, 0x81, 0x01][..], &[7u8; 129][..]].concat(),
            alloc::vec![0x61u8, 0x85, 0x01, 2, 0xaa, 0xbb, 0x03, 3, b'a', b'b', b'c', 1, b'p'],
            alloc::vec![0x81u8, 0x85, 0x44, 2, 9, 9, 3, b'a', b'b', b'c'],
            alloc::vec![0x81u8, 0x12, 1, 0, 2, 1, 2],
            alloc::vec![0x81u8, 0x85, 0x12, 2, 0, 1, 7, 3, 0],
            alloc::vec![0x02u8],
            alloc::vec![0x22u8, 5, 1, 0xee],
            alloc::vec![0x82u8, 0x05],
            alloc::vec![0x05u8, 1, b'z'],
            alloc::vec![
                0x81u8, 0xc1, 5, 0x10, 0xa0, 1, 1, 1, 0xc3, 1, b'f', 0xc1, 5, 0x10, 0xa0, 2, 2, 2,
                0x43, 1, b'l', 2, b'x', b'y'
            ],
            alloc::vec![0x81u8, 0x1e, 0],
            alloc::vec![0x82u8, 0x1e],
        ]
    }

    /// The Err bodies a Response carries: a payload alone; an encoding and an empty payload; a
    /// chain of a source info; a chain of a mandatory entry no Err declares.
    fn errs() -> [alloc::vec::Vec<u8>; 4] {
        [
            alloc::vec![0x05u8, 2, b'e', b'r'],
            alloc::vec![0x45u8, 0x02, 0],
            alloc::vec![0x85u8, 0x41, 5, 0x10, 0xa0, 1, 1, 1, 1, b'e'],
            alloc::vec![0x85u8, 0x1f, 0],
        ]
    }

    /// Every shape a Response takes: each envelope with a bare Reply of a Put, the first envelope
    /// with each Reply header and with a bare Reply of each body, each Err, and a body tag no arm
    /// of a Response names, whose header is read as a Reply's (bare with a Put, and with a
    /// consolidation mode and a Del).
    fn shapes() -> alloc::vec::Vec<alloc::vec::Vec<u8>> {
        let envelopes = envelopes();
        let replies = replies();
        let bodies = bodies();
        let plain = &bodies[0];
        let mut out = alloc::vec::Vec::new();
        for envelope in &envelopes {
            out.push(response(envelope, &[&replies[0][..], &plain[..]].concat()));
        }
        for reply in &replies[1..] {
            out.push(response(&envelopes[0], &[&reply[..], &plain[..]].concat()));
        }
        for body in &bodies[1..] {
            out.push(response(
                &envelopes[0],
                &[&replies[0][..], &body[..]].concat(),
            ));
        }
        for err in &errs() {
            out.push(response(&envelopes[0], err));
            out.push(response(&envelopes[2], err));
        }
        out.push(response(&envelopes[0], &[0x06u8, 0x01, 1, b'd']));
        out.push(response(&envelopes[1], &[0x26u8, 2, 0x02]));
        out
    }

    /// Over every shape, the reader reads what the codec reads and judges it as the rule judges the
    /// codec's view: the same view, the same end, the same verdict; and with another record behind
    /// it, as a frame holds them, the same. Turned red by a reader that reads a field the codec
    /// does not, or by a document that states another message's admission.
    #[test]
    fn every_shape_reads_as_the_codec_reads_it() {
        let behind = [0x1bu8, 3, 1, 0x04, 0x01, 1, b'n'];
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
                None => assert!(
                    verdict == ExtAdmission::Unjudged || reading(&shape).is_ok(),
                    "{shape:02x?}"
                ),
            }
            let frame = [&shape[..], &behind[..]].concat();
            agree(&frame, &frame);
        }
        assert!(
            refused >= 4,
            "the corpus holds chains the rule refuses: {refused}"
        );
    }

    /// A Reply's own chain is refused for its first entry under `reply-ext-chain` = `refuse`,
    /// mandatory or not, whether a later entry ends the read or none does, and read past under
    /// `read-past` up to a mandatory one; a Reply with no chain, a Response's own chain, a Put's
    /// and an Err's are read under both. Turned red by a reader that leaves the chain to the hook,
    /// which is not shown an entry the document does not name, and by one that refuses another
    /// chain for it.
    #[test]
    fn a_replys_chain_is_refused_whole_or_read_past_as_its_rule_says() {
        use crate::policy::ReplyExtChain;
        use crate::policy_binding::PolicyValue;
        const PUT: [u8; 3] = [0x01, 1, b'p'];
        const ENVELOPE: [u8; 3] = [0x1b, 1, 3];
        let unknown = |eid| Some(InboundParseError::UnknownMandatoryExt { eid });
        let mut judged = 0;
        for rule in [ReplyExtChain::Refuse, ReplyExtChain::ReadPast] {
            if !ReplyExtChain::DOMAIN.contains(rule) {
                continue;
            }
            judged += 1;
            let refuses = rule == ReplyExtChain::Refuse;
            let rules = ChainRules::BUILD.reading_replies_by(rule);
            for (reply, refused, read_past) in [
                (&[0x04u8][..], None, None),
                (&[0x84, 0x05], unknown(0x05), None),
                (&[0x84, 0x26, 7], unknown(0x26), None),
                (&[0x84, 0x1f], unknown(0x1f), unknown(0x1f)),
                (&[0x84, 0x85, 0x1f], unknown(0x05), unknown(0x1f)),
                // A body tag no arm names is read as a Reply.
                (&[0x06], None, None),
                (&[0x86, 0x05], unknown(0x05), None),
            ] {
                let bytes = [&ENVELOPE[..], reply, &PUT].concat();
                let want = if refuses { refused } else { read_past };
                assert_eq!(reading_by(rules, &bytes).err(), want, "{bytes:02x?}");
            }
            for other in [
                &[0x9bu8, 1, 3, 0x05, 0x04, 0x01, 1, b'p'][..],
                &[0x1b, 1, 3, 0x04, 0x81, 0x05, 1, b'p'],
                &[0x1b, 1, 3, 0x85, 0x05, 1, b'e'],
            ] {
                assert_eq!(reading_by(rules, other).err(), None, "{other:02x?}");
            }
        }
        assert!(judged >= 1, "the build's domain holds a value");
    }

    /// A binding that held a Response read before is read into as it is, and reads each Response as
    /// a fresh binding does. Turned red by a reader that leaves a field of the envelope, the Reply
    /// or its body as the record read before left it.
    #[test]
    fn a_response_read_into_a_binding_that_held_one_reads_as_into_a_fresh_one() {
        let all = shapes();
        for first in &all {
            for second in &all {
                let mut read = ResponseRead::default();
                let _ = read_response_view(
                    crate::ext_admit::ChainRules::BUILD,
                    &mut SceCursor::new(first),
                    &mut read,
                );
                let again = read_response_view(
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

    /// Over every shape, the entries the view keeps for the delivery are those walks of the view's
    /// chains find after the reading, each the last of its identity, whichever order the chain
    /// holds them in; a binding that held another Response's entries keeps this one's alone.
    /// Turned red by a document that keeps an entry of another chain (the Reply's own, an Err's),
    /// or the first of an identity rather than the last, or a read that leaves an entry the
    /// binding kept before.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn the_entries_kept_for_the_delivery_are_those_walks_of_the_chains_find() {
        let all = shapes();
        let mut kept_any = 0usize;
        for shape in &all {
            let mut read = ResponseRead::default();
            if read_response_view(
                crate::ext_admit::ChainRules::BUILD,
                &mut SceCursor::new(shape),
                &mut read,
            )
            .is_err()
            {
                continue;
            }
            let kept = super::super::ResponseExts::kept(&read.view);
            assert_eq!(
                kept,
                super::super::ResponseExts::walked(&read.view),
                "{shape:02x?}"
            );
            if kept != super::super::ResponseExts::default() {
                kept_any += 1;
            }
            for first in &all {
                let mut held = ResponseRead::default();
                let _ = read_response_view(
                    crate::ext_admit::ChainRules::BUILD,
                    &mut SceCursor::new(first),
                    &mut held,
                );
                let again = read_response_view(
                    crate::ext_admit::ChainRules::BUILD,
                    &mut SceCursor::new(shape),
                    &mut held,
                );
                assert!(again.is_ok(), "{first:02x?} then {shape:02x?}");
                assert_eq!(
                    super::super::ResponseExts::kept(&held.view),
                    kept,
                    "{first:02x?} then {shape:02x?}"
                );
            }
        }
        assert!(
            kept_any >= 2,
            "the corpus carries entries the delivery reads: {kept_any}"
        );
    }

    /// Cut anywhere, a Response is refused with the codec's error, and with any one byte changed to
    /// any value, the reader answers what the codec and the rule answer: the same reading, or the
    /// same error.
    #[test]
    fn a_cut_or_damaged_response_reads_as_the_codec_reads_it() {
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

    /// A Reply's Put is read as a Push's: the Put a Reply carries and the Put a Push carries, of
    /// the same bytes, read to the same view, the body tag no arm names included.
    #[cfg(all(feature = "codec-push", any(feature = "alloc", feature = "rx-push")))]
    #[test]
    fn a_reply_s_put_reads_as_a_push_s_put_of_the_same_bytes() {
        use wz_codecs::reply::{ReplyView, ReplyViewVariant};
        use wz_codecs::response::ResponseViewVariant;
        // The body's tag of a Put or a Del, the low five bits of its header: a Del.
        const TAG_DEL: u8 = 0x02;
        for body in bodies() {
            if body[0] & 0x1f == TAG_DEL {
                continue;
            }
            let reply = response(&envelopes()[0], &[&[0x04u8][..], &body[..]].concat());
            let push = [&[0x1du8, 3][..], &body[..]].concat();
            let Ok((read, _)) = reading(&reply) else {
                continue;
            };
            let ResponseViewVariant::CodecZenohReply(ReplyView { body: replied, .. }) = &read.body
            else {
                panic!("a Reply: {reply:02x?}");
            };
            let mut view = wz_codecs::push::PushView::default();
            super::super::push_read::read_push(
                crate::ext_admit::ChainRules::BUILD,
                &mut SceCursor::new(&push),
                &mut view,
            )
            .expect("the Push reads");
            let (pushed, replied) = match (&view.body, replied) {
                (
                    wz_codecs::push::PushViewVariant::CodecZenohMsgPut(pushed),
                    ReplyViewVariant::CodecZenohMsgPut(replied),
                )
                | (
                    wz_codecs::push::PushViewVariant::Default { body: pushed, .. },
                    ReplyViewVariant::Default { body: replied, .. },
                ) => (pushed, replied),
                other => panic!("the same arm: {other:?}"),
            };
            assert_eq!(pushed, replied, "{body:02x?}");
        }
    }
}
