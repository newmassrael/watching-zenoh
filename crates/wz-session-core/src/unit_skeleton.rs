// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A framing unit's bytes with the bodies of its messages let go.
//!
//! A holder bounded in bytes lets go of what a row CARRIED and keeps what the
//! row IS: its headers, its key, its lengths. Those are the unit's own bytes
//! around the bodies, so what is kept is the unit with holes where the bodies
//! stood. The unit then reads through the walk that read it first, each hole
//! filled with a stand-in of the same length, and every fact but the bodies'
//! content comes out as it did. A reader is told which rows have a hole
//! ([`crate::passive::Body`]), because the stand-in is not what was sent.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ops::Range;

/// The shortest body cut out. A hole is kept as eight bytes, so a body shorter
/// than twice that would cost about what it gives back.
pub(crate) const LEAST_BODY: usize = 16;

/// How much of an unread remainder is kept in front of its hole: the walk that
/// stopped there stops again on the same bytes.
const REMAINDER_HEAD: usize = 64;

/// Where a body stood: its first byte in the whole unit, and its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hole {
    at: u32,
    len: u32,
}

/// Bytes with their bodies cut out. With no hole it is the bytes as they were.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Skeleton {
    /// The bytes that stand outside every hole, in order.
    rest: Box<[u8]>,
    /// In order, and disjoint.
    holes: Box<[Hole]>,
    /// The unit's length on the wire, when these are the bytes of an lz4 batch
    /// opened: a hole cannot be cut in the compressed form.
    opened: Option<u32>,
}

impl Skeleton {
    /// `whole` without `bodies`. A body that is short, that overlaps one before
    /// it, or that does not lie in `whole` is left where it is.
    pub(crate) fn cut(whole: &[u8], mut bodies: Vec<Range<usize>>, opened: Option<usize>) -> Self {
        bodies.sort_unstable_by_key(|body| body.start);
        let mut rest = Vec::new();
        let mut holes = Vec::new();
        let mut read = 0usize;
        for body in bodies {
            if body.start < read || body.len() < LEAST_BODY || body.end > whole.len() {
                continue;
            }
            let (Ok(at), Ok(len)) = (u32::try_from(body.start), u32::try_from(body.len())) else {
                continue;
            };
            rest.extend_from_slice(whole.get(read..body.start).unwrap_or_default());
            holes.push(Hole { at, len });
            read = body.end;
        }
        rest.extend_from_slice(whole.get(read..).unwrap_or_default());
        Self {
            rest: rest.into_boxed_slice(),
            holes: holes.into_boxed_slice(),
            opened: opened.map(|len| u32::try_from(len).unwrap_or(u32::MAX)),
        }
    }

    /// Whether any body was cut out.
    pub(crate) fn has_holes(&self) -> bool {
        !self.holes.is_empty()
    }

    /// See the field.
    pub(crate) fn opened(&self) -> Option<usize> {
        self.opened.map(|len| len as usize)
    }

    /// The bytes cut out.
    pub(crate) fn let_go(&self) -> u64 {
        self.let_go_in(0..usize::MAX)
    }

    /// The bytes cut out of `range` of the whole.
    pub(crate) fn let_go_in(&self, range: Range<usize>) -> u64 {
        self.holes
            .iter()
            .filter(|hole| range.contains(&(hole.at as usize)))
            .fold(0, |sum, hole| sum.saturating_add(u64::from(hole.len)))
    }

    /// The length the bytes had before any was cut out.
    pub(crate) fn len(&self) -> usize {
        let holes = usize::try_from(self.let_go()).unwrap_or(usize::MAX);
        self.rest.len().saturating_add(holes)
    }

    /// The first `first` of the bytes at their first length, every hole filled
    /// with `filler`; all of them when they are no more.
    pub(crate) fn filled(&self, filler: u8, first: usize) -> Vec<u8> {
        let first = first.min(self.len());
        let mut filled = Vec::with_capacity(first);
        let mut read = 0usize;
        for hole in &self.holes {
            let left = first.saturating_sub(filled.len());
            if left == 0 {
                break;
            }
            let gap = (hole.at as usize).saturating_sub(filled.len()).min(left);
            let end = read.saturating_add(gap);
            filled.extend_from_slice(self.rest.get(read..end).unwrap_or_default());
            let stand_in = (hole.len as usize).min(left.saturating_sub(gap));
            filled.resize(filled.len().saturating_add(stand_in), filler);
            read = end;
        }
        let left = first.saturating_sub(filled.len());
        filled.extend(self.rest.iter().skip(read).take(left));
        filled
    }

    /// Bytes held on the heap.
    pub(crate) fn allocated_bytes(&self) -> usize {
        self.rest
            .len()
            .saturating_add(core::mem::size_of_val::<[Hole]>(&self.holes))
    }
}

/// Where the bodies of one transport message stand: `unit` is the unit's plain
/// bytes and `at` the message's first in it. `network` says the message is a
/// network message with no transport header around it.
pub(crate) fn bodies_of_message(
    unit: &[u8],
    at: usize,
    network: bool,
    bodies: &mut Vec<Range<usize>>,
) {
    let Some(bytes) = unit.get(at..) else {
        return;
    };
    #[cfg(feature = "dissect")]
    {
        let tree = if network {
            crate::dissect::dissect_network_message(bytes, at)
                .ok()
                .flatten()
        } else {
            crate::dissect::dissect_transport_message(bytes, at).ok()
        };
        if let Some(tree) = tree {
            tree_bodies(&tree, bodies);
        }
    }
    #[cfg(not(feature = "dissect"))]
    {
        use crate::inbound::InboundFrame;
        if network {
            bodies_of_batch(bytes, at, bodies);
            return;
        }
        let Ok((frame, consumed)) = crate::inbound::parse_inbound_observed(bytes) else {
            return;
        };
        let end = at.saturating_add(consumed);
        match frame {
            InboundFrame::Frame { payload, .. } => {
                bodies_of_batch(&payload, end.saturating_sub(payload.len()), bodies);
            }
            #[cfg(feature = "reassembly")]
            InboundFrame::Fragment { payload, .. } => {
                bodies.push(end.saturating_sub(payload.len())..end);
            }
            _ => {}
        }
    }
}

/// Where the bodies of a run of network messages stand: `payload` is the run,
/// and `base` its first byte's place in what the ranges are counted in.
#[cfg(any(feature = "reassembly", not(feature = "dissect")))]
pub(crate) fn bodies_of_batch(payload: &[u8], base: usize, bodies: &mut Vec<Range<usize>>) {
    #[cfg(feature = "dissect")]
    {
        let batch = crate::dissect::dissect_batch(payload, base);
        for record in &batch.records {
            tree_bodies(record, bodies);
        }
        let end = base.saturating_add(payload.len());
        remainder(end.saturating_sub(batch.unparsed_bytes)..end, bodies);
    }
    #[cfg(not(feature = "dissect"))]
    {
        let batch = crate::network_message::parse_reassembled_payload_best_effort(payload);
        for (message, span) in batch.records() {
            let Some((offset, len)) = span else {
                continue;
            };
            let end = base.saturating_add(offset).saturating_add(len);
            bodies.push(end.saturating_sub(trailing_payload(message))..end);
        }
        let end = base.saturating_add(payload.len());
        remainder(end.saturating_sub(batch.unparsed_bytes)..end, bodies);
    }
}

/// What a walk left unread past `REMAINDER_HEAD` is a body like another: no
/// reader named anything in it.
pub(crate) fn remainder(unread: Range<usize>, bodies: &mut Vec<Range<usize>>) {
    let from = unread.start.saturating_add(REMAINDER_HEAD);
    if from < unread.end {
        bodies.push(from..unread.end);
    }
}

/// The byte runs of a message's tree that are content: what the message carries
/// for the application, or that no reader of this build names further. A
/// schema, a parameter list and a cookie are read as facts of the message and
/// stay.
#[cfg(feature = "dissect")]
fn tree_bodies(field: &crate::dissect::Field, bodies: &mut Vec<Range<usize>>) {
    if let crate::dissect::FieldValue::Nested(children) = &field.value {
        for child in children {
            tree_bodies(child, bodies);
        }
    } else if let Some(body) = content_of(field) {
        bodies.push(body);
    }
}

/// The part of a leaf that is content, and so cut out when the row's bodies are
/// let go; `None` for a field that is a fact of the message.
#[cfg(feature = "dissect")]
fn content_of(field: &crate::dissect::Field) -> Option<Range<usize>> {
    let crate::dissect::FieldValue::Bytes(_) = &field.value else {
        return None;
    };
    let whole = field.span.start..field.span.end;
    match &*field.name {
        "payload" | "bytes" | "body" => Some(whole),
        // An extension's value: a short one is a fact of the message (who sent
        // it, its instant), which readers of rows read.
        "value" if whole.len() > REMAINDER_HEAD => Some(whole),
        crate::dissect_schema::BATCH_REMAINDER => {
            let from = whole.start.saturating_add(REMAINDER_HEAD);
            (from < whole.end).then_some(from..whole.end)
        }
        _ => None,
    }
}

#[cfg(feature = "dissect")]
impl crate::dissect::Field {
    /// Whether this leaf is one of the bodies let go with a row's content: in
    /// the tree of a message whose [`Body`](crate::passive::Body) is
    /// `LetGo`, its bytes are a stand-in and not what was sent.
    pub fn goes_with_the_body(&self) -> bool {
        content_of(self).is_some_and(|body| body.len() >= LEAST_BODY)
    }
}

/// The length of the payload `message` ends in: a `Put`'s and an `Err`'s
/// payload is the last field of the message that carries it. `0` for a message
/// that ends in none.
#[cfg(not(feature = "dissect"))]
fn trailing_payload(message: &crate::network_message::NetworkMessage) -> usize {
    match message {
        #[cfg(feature = "codec-push")]
        crate::network_message::NetworkMessage::Push(push) => {
            use wz_codecs::push::PushOwnedVariant;
            match &push.body {
                PushOwnedVariant::CodecZenohMsgPut(put)
                | PushOwnedVariant::Default { body: put, .. } => put_len(put),
                PushOwnedVariant::CodecZenohMsgDel(_) => 0,
            }
        }
        #[cfg(feature = "codec-response")]
        crate::network_message::NetworkMessage::Response(response) => {
            use wz_codecs::reply::ReplyOwnedVariant;
            use wz_codecs::response::ResponseOwnedVariant;
            match &response.body {
                ResponseOwnedVariant::CodecZenohReply(reply)
                | ResponseOwnedVariant::Default { body: reply, .. } => match &reply.body {
                    ReplyOwnedVariant::CodecZenohMsgPut(put)
                    | ReplyOwnedVariant::Default { body: put, .. } => put_len(put),
                    ReplyOwnedVariant::CodecZenohMsgDel(_) => 0,
                },
                ResponseOwnedVariant::CodecZenohErr(err) => err.payload.as_slice().len(),
            }
        }
        _ => 0,
    }
}

/// The length of a `Put`'s payload, `0` for one laid out in slices.
#[cfg(all(
    not(feature = "dissect"),
    any(feature = "codec-push", feature = "codec-response")
))]
fn put_len(put: &crate::wire::parts::MsgPutOwned) -> usize {
    crate::put_payload::inline_bytes(put).map_or(0, <[u8]>::len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skeleton_reads_back_at_its_first_length_with_only_its_bodies_changed() {
        let whole: Vec<u8> = (0..200u8).collect();
        let skeleton = Skeleton::cut(&whole, alloc::vec![100..150, 10..40], None);
        assert_eq!(skeleton.let_go(), 80);
        assert_eq!(
            skeleton.let_go_in(0..100),
            30,
            "a body counts where it began"
        );
        assert_eq!(skeleton.allocated_bytes(), 120 + 2 * 8);
        for filler in [0u8, 0xFF] {
            let filled = skeleton.filled(filler, usize::MAX);
            assert_eq!(filled.len(), whole.len());
            assert_eq!(skeleton.len(), whole.len());
            for first in 0..=whole.len() {
                assert_eq!(skeleton.filled(filler, first), filled[..first]);
            }
            for (at, (read, sent)) in filled.iter().zip(&whole).enumerate() {
                let body = (10..40).contains(&at) || (100..150).contains(&at);
                assert_eq!(*read, if body { filler } else { *sent }, "byte {at}");
            }
        }
    }

    /// The one rule says which leaves are cut and which leaves a reader is told
    /// were: the bytes of a leaf it does not name are the wire's.
    #[cfg(all(feature = "dissect", feature = "codec-push"))]
    #[test]
    fn the_leaves_said_to_be_let_go_are_the_ones_the_stand_in_reaches() {
        use crate::dissect::{Field, FieldValue, Span};
        fn leaves<'f>(field: &'f Field, out: &mut Vec<&'f Field>) {
            match &field.value {
                FieldValue::Nested(children) => {
                    for child in children {
                        leaves(child, out);
                    }
                }
                _ => out.push(field),
            }
        }
        let leaf = |name: &'static str, start: usize, len: usize| Field {
            name: name.into(),
            span: Span {
                start,
                end: start + len,
            },
            value: FieldValue::Bytes(alloc::vec![7u8; len]),
        };
        let mut at = 0usize;
        let mut children = Vec::new();
        for (name, len) in [
            ("payload", LEAST_BODY),
            ("payload", LEAST_BODY - 1),
            ("value", REMAINDER_HEAD),
            ("value", REMAINDER_HEAD + 1),
            ("schema", 200),
            (crate::dissect_schema::BATCH_REMAINDER, REMAINDER_HEAD + 1),
            (
                crate::dissect_schema::BATCH_REMAINDER,
                REMAINDER_HEAD + LEAST_BODY,
            ),
        ] {
            children.push(leaf(name, at, len));
            at += len;
        }
        let tree = Field {
            name: "Push".into(),
            span: Span { start: 0, end: at },
            value: FieldValue::Nested(children),
        };
        let whole = alloc::vec![7u8; at];
        let mut bodies = Vec::new();
        tree_bodies(&tree, &mut bodies);
        let filled = Skeleton::cut(&whole, bodies, None).filled(0, usize::MAX);
        let mut found = Vec::new();
        leaves(&tree, &mut found);
        let told: Vec<bool> = found.iter().map(|leaf| leaf.goes_with_the_body()).collect();
        let reached: Vec<bool> = found
            .iter()
            .map(|leaf| filled[leaf.span.start..leaf.span.end].contains(&0))
            .collect();
        assert_eq!(told, reached);
        assert_eq!(told, [true, false, false, true, false, false, true]);
    }

    #[test]
    fn a_body_too_short_overlapping_or_past_the_end_is_left_in_place() {
        let whole: Vec<u8> = (0..100u8).collect();
        let bodies = alloc::vec![0..LEAST_BODY - 1, 20..60, 40..80, 90..120];
        let skeleton = Skeleton::cut(&whole, bodies, Some(7));
        assert_eq!(skeleton.let_go(), 40, "only 20..60 was cut");
        assert_eq!(skeleton.opened(), Some(7));
        let none = Skeleton::cut(&whole, Vec::new(), None);
        assert!(!none.has_holes());
        assert_eq!(
            none.filled(0xFF, usize::MAX),
            whole,
            "with no hole it is the bytes"
        );
    }
}
