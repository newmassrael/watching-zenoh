// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A run of messages read from its first bytes.
//!
//! A reader that shows the start of a large value has no use for its end, and
//! what it asks for must not cost what the value costs. A payload is the last
//! field of the message that carries it, and a large message is the last of its
//! framing unit, so everything a reader is told beside the payload's bytes
//! stands in front of them: the headers, the key, the extensions and the
//! payload's own length. The first bytes of the run are therefore read as the
//! run is, and the bytes past them are stepped over by that length.
//!
//! What runs past the front and is not such a payload (an extension longer
//! than the front, a payload laid out in slices, a value in front of other
//! records) cannot be stepped over, and the reader takes the whole run.

use alloc::borrow::Cow;
use alloc::vec::Vec;
use core::ops::Range;

#[cfg(feature = "reassembly")]
use crate::dissect::dissect_batch_front;
use crate::dissect::{dissect_network_front, dissect_transport_front, Field, FieldValue};

/// How far into a run a reader reads. A run no longer than the two together is
/// read whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    /// The most bytes kept of the payload the run ends in.
    pub keep: usize,
    /// How much is read for what stands in front of that payload. A run with
    /// more in front of it is read whole.
    pub head: usize,
}

impl Reach {
    /// `keep` bytes of the payload, and room for what a sample has in front of
    /// one: headers, a key and extensions are a few hundred bytes.
    pub const fn keeping(keep: usize) -> Self {
        Self { keep, head: 4096 }
    }

    /// How many first bytes of a run are read.
    pub const fn first(self) -> usize {
        self.keep.saturating_add(self.head)
    }
}

/// The first bytes of a run, and how the run goes on.
#[derive(Debug, Clone, Copy)]
pub struct Front<'a> {
    /// The bytes at hand.
    pub(crate) bytes: &'a [u8],
    /// How many bytes of the run follow them.
    pub(crate) absent: usize,
    /// The most bytes kept of the payload that runs past them.
    pub(crate) keep: usize,
}

impl<'a> Front<'a> {
    /// The first `bytes` of a run of `whole`, of whose last payload at most
    /// `keep` bytes are kept.
    pub fn new(bytes: &'a [u8], whole: usize, keep: usize) -> Self {
        Self {
            bytes,
            absent: whole.saturating_sub(bytes.len()),
            keep,
        }
    }
}

/// What the last message of a run is read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stands {
    /// A transport message.
    Transport,
    /// A network message with no transport header around it.
    Network,
    /// The records of a message joined out of fragments, from the first on.
    #[cfg(feature = "reassembly")]
    Records,
}

/// A run cut short inside its last payload.
#[derive(Debug)]
pub(crate) struct Short<'a> {
    /// The run up to where its payload was cut, as it was sent.
    pub(crate) sent: Cow<'a, [u8]>,
    /// How many bytes of the payload follow.
    pub(crate) unread: usize,
    /// Where the payload's length stands, and how many bytes of it are in
    /// [`Self::sent`]; `None` for a payload that is what is left of its unit.
    length: Option<(Range<usize>, usize)>,
}

impl<'a> Short<'a> {
    /// Cut the run that begins with `front` and is `whole` long inside the
    /// payload its last message ends in, which begins at `at` and is read as
    /// `stands` says, keeping `keep` bytes of it. `None` where the front does
    /// not say all that stands before that payload.
    pub(crate) fn of(
        front: Cow<'a, [u8]>,
        at: usize,
        whole: usize,
        keep: usize,
        stands: Stands,
    ) -> Option<Self> {
        let message = Front::new(front.get(at..)?, whole.checked_sub(at)?, keep);
        let payload = match stands {
            Stands::Transport => last_payload(&dissect_transport_front(message, at).ok()?, whole)?,
            Stands::Network => {
                last_payload(&dissect_network_front(message, at).ok().flatten()?, whole)?
            }
            #[cfg(feature = "reassembly")]
            Stands::Records => {
                let batch = dissect_batch_front(message, at);
                if batch.halt.is_some() {
                    return None;
                }
                last_payload(batch.records.last()?, whole)?
            }
        };
        let end = payload.at.start.saturating_add(payload.kept);
        let sent = match front {
            Cow::Borrowed(front) => Cow::Borrowed(front.get(..end)?),
            Cow::Owned(mut front) => {
                front.truncate(end);
                Cow::Owned(front)
            }
        };
        Some(Self {
            sent,
            unread: payload.at.len().saturating_sub(payload.kept),
            length: payload.length.map(|at| (at, payload.kept)),
        })
    }

    /// The run as a message of its own: the bytes sent, with the payload's
    /// length saying how many of them are its. The length keeps its width (a
    /// `z64` is read with the padding a sender may write), so every byte stands
    /// where it stood.
    pub(crate) fn as_a_whole(&self) -> Cow<'_, [u8]> {
        let Some((at, kept)) = &self.length else {
            return Cow::Borrowed(&self.sent);
        };
        let mut bytes: Vec<u8> = self.sent.to_vec();
        if let Some(length) = bytes.get_mut(at.clone()) {
            let last = length.len().saturating_sub(1);
            let mut left = *kept;
            for (place, byte) in length.iter_mut().enumerate() {
                let more = if place < last { 0x80 } else { 0 };
                *byte = (left & 0x7F) as u8 | more;
                left >>= 7;
            }
        }
        Cow::Owned(bytes)
    }
}

/// The payload a tree ends in.
struct LastPayload {
    /// The bytes it stands in.
    at: Range<usize>,
    /// How many of them were read.
    kept: usize,
    /// The field that says its length.
    length: Option<Range<usize>>,
}

/// The payload `field` ends in at `end`, when it was not read whole.
fn last_payload(field: &Field, end: usize) -> Option<LastPayload> {
    let FieldValue::Nested(children) = &field.value else {
        return None;
    };
    let (last, before) = children.split_last()?;
    let kept = match &last.value {
        FieldValue::Nested(_) => return last_payload(last, end),
        FieldValue::Bytes(kept) => kept.len(),
        _ => return None,
    };
    let at = last.span.start..last.span.end;
    if at.end != end || kept >= at.len() {
        return None;
    }
    let length = before
        .last()
        .filter(|before| before.name == "payload_len" && before.span.end == at.start)
        .map(|before| before.span.start..before.span.end);
    Some(LastPayload { at, kept, length })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dissect::{dissect_batch, dissect_network_message, dissect_transport_message};

    fn number(n: usize) -> Vec<u8> {
        let mut out = Vec::new();
        crate::vle::encode_vle_u64_into(&mut out, n as u64);
        out
    }

    fn body(len: usize) -> Vec<u8> {
        (0..len).map(|k| (k * 31 % 251) as u8).collect()
    }

    /// `parts` and then `payload`, its length in front of it.
    fn ending_in(parts: &[&[u8]], payload: &[u8]) -> Vec<u8> {
        let mut out = parts.concat();
        out.extend(number(payload.len()));
        out.extend_from_slice(payload);
        out
    }

    fn push(len: usize) -> Vec<u8> {
        ending_in(&[&[0x3D, 0, 1, b'k', 0x01]], &body(len))
    }

    /// Every network message that ends in a payload of `len` bytes.
    fn ending_in_a_payload(len: usize) -> Vec<(&'static str, Vec<u8>)> {
        let payload = body(len);
        // A `QoS` extension on the `Push`; a timestamp, an encoding with a schema
        // and an attachment on the `Put`.
        let dressed = ending_in(
            &[
                &[0xBD, 0, 1, b'k', 0x21, 5, 0xE1],
                &number(1_700_000_000_000),
                &[2, 0xAA, 0xBB, 3, 3, b'a', b'b', b'c'],
                &[0x43, 4, 9, 8, 7, 6],
            ],
            &payload,
        );
        let request = ending_in(&[&[0x3C, 7, 0, 1, b'k', 0x01]], &payload);
        let reply = ending_in(&[&[0x3B, 7, 0, 1, b'k', 0x04, 0x01]], &payload);
        let error = ending_in(&[&[0x3B, 7, 0, 1, b'k', 0x05]], &payload);
        alloc::vec![
            ("push", push(len)),
            ("dressed push", dressed),
            ("request", request),
            ("reply", reply),
            ("error", error),
        ]
    }

    /// Network messages whose size is in something else than the payload they end
    /// in.
    fn ending_in_something_else(len: usize) -> Vec<(&'static str, Vec<u8>)> {
        let long = body(len);
        let mut value = alloc::vec![0];
        value.extend_from_slice(&long);
        let query = ending_in(&[&[0x3C, 7, 0, 1, b'k', 0x83, 0x43]], &value);
        let sliced = ending_in(&[&[0x3D, 0, 1, b'k', 0x81, 0x12, 1, 0]], &long);
        let mut attached = ending_in(&[&[0x3D, 0, 1, b'k', 0x81, 0x43]], &long);
        attached.extend([2, 1, 2]);
        let mut followed = push(len);
        followed.extend(push(3));
        alloc::vec![
            ("query with a value", query),
            ("sliced put", sliced),
            ("long attachment", attached),
            ("large record in front", followed),
        ]
    }

    /// `tree` with the payload it ends in cut to `keep` bytes.
    fn cut(tree: &mut Field, keep: usize) {
        if let FieldValue::Nested(children) = &mut tree.value {
            cut(children.last_mut().expect("a last field"), keep);
        } else if let FieldValue::Bytes(bytes) = &mut tree.value {
            assert_eq!(tree.name, "payload");
            bytes.truncate(keep);
        }
    }

    /// The tree of the last message of `run`, which begins at `at`.
    fn tree_of(run: &[u8], at: usize, stands: Stands) -> Field {
        let message = &run[at..];
        match stands {
            Stands::Transport => dissect_transport_message(message, at).expect("reads"),
            Stands::Network => dissect_network_message(message, at)
                .expect("reads")
                .expect("a network message"),
            #[cfg(feature = "reassembly")]
            Stands::Records => {
                let mut batch = dissect_batch(message, at);
                assert_eq!(batch.halt, None);
                batch.records.pop().expect("a record")
            }
        }
    }

    /// Read `run` by every front shorter than it. Each either refuses or cuts the
    /// payload and nothing else, and one that holds what stands in front of the
    /// payload does not refuse. Says how many did not.
    fn read_by_every_front(
        what: &str,
        run: &[u8],
        at: usize,
        stands: Stands,
        keep: usize,
        payload: usize,
    ) -> usize {
        let mut whole = tree_of(run, at, stands);
        cut(&mut whole, keep);
        let mut read = 0;
        for first in 0..run.len() {
            let front = Cow::Borrowed(&run[..first]);
            let Some(short) = Short::of(front, at, run.len(), keep, stands) else {
                assert!(
                    first < run.len() - payload + keep,
                    "{what}: refused a front of {first} of {}",
                    run.len()
                );
                continue;
            };
            read += 1;
            assert_eq!(*short.sent, run[..run.len() - payload + keep], "{what}");
            assert_eq!(short.unread, payload - keep, "{what}");
            let alone = short.as_a_whole();
            assert_eq!(alone.len(), short.sent.len(), "{what}: nothing moved");
            let mut again = tree_of(&alone, at, stands);
            assert_eq!(again.span.end, alone.len(), "{what}");
            // The length says what is there, and the payload ends there.
            let mut shortened = whole.clone();
            end_at(&mut shortened, alone.len(), keep);
            cut(&mut again, keep);
            assert_eq!(again, shortened, "{what}: by a front of {first}");
        }
        read
    }

    /// `tree` as the tree of a message that ends at `end` in a payload of `keep`
    /// bytes.
    fn end_at(tree: &mut Field, end: usize, keep: usize) {
        tree.span.end = end;
        if let FieldValue::Nested(children) = &mut tree.value {
            let at = children.len() - 1;
            if let Some(length) = at.checked_sub(1).and_then(|at| children.get_mut(at)) {
                if length.name == "payload_len" {
                    length.value = FieldValue::Uint(keep as u64);
                }
            }
            end_at(&mut children[at], end, keep);
        }
    }

    #[test]
    fn a_payload_is_cut_out_of_every_message_that_ends_in_one() {
        const LEN: usize = 300;
        for keep in [0, 1, 20] {
            for (what, message) in ending_in_a_payload(LEN) {
                let whole = message.len() - LEN + keep..message.len();
                let read = read_by_every_front(what, &message, 0, Stands::Network, keep, LEN);
                assert_eq!(read, whole.len(), "{what}, keeping {keep}");
                // As the last of a frame's records, behind a keep-alive of its unit.
                let mut unit = alloc::vec![0x04, 0xA5, 9, 0x31, 5];
                unit.extend(push(3));
                unit.extend_from_slice(&message);
                let read = read_by_every_front(what, &unit, 1, Stands::Transport, keep, LEN);
                assert_eq!(read, whole.len(), "{what} in a frame, keeping {keep}");
                #[cfg(feature = "reassembly")]
                {
                    let read = read_by_every_front(what, &message, 0, Stands::Records, keep, LEN);
                    assert_eq!(read, whole.len(), "{what} joined, keeping {keep}");
                }
            }
            let mut fragment = alloc::vec![0x66, 0x85, 0x01];
            fragment.extend(body(LEN));
            let read = read_by_every_front("fragment", &fragment, 0, Stands::Transport, keep, LEN);
            assert_eq!(read, LEN - keep, "a fragment, keeping {keep}");
        }
    }

    #[test]
    fn a_run_whose_size_is_elsewhere_is_refused_by_every_front() {
        const LEN: usize = 200;
        let refuses = |what: &str, run: &[u8], stands: Stands| {
            for first in 0..run.len() {
                let front = Cow::Borrowed(&run[..first]);
                // What the last of them, a small put, has in the front is not cut.
                assert!(
                    Short::of(front, 0, run.len(), 0, stands).is_none() || first >= run.len() - 3,
                    "{what}: read by a front of {first} of {}",
                    run.len()
                );
            }
        };
        for (what, message) in ending_in_something_else(LEN) {
            assert_eq!(dissect_batch(&message, 0).halt, None, "{what}: reads whole");
            let mut unit = alloc::vec![0x25, 9];
            unit.extend_from_slice(&message);
            refuses(what, &unit, Stands::Transport);
            #[cfg(feature = "reassembly")]
            refuses(what, &message, Stands::Records);
        }
        // A frame another transport message follows in its unit: the message to
        // cut is the last one, and here the caller named the first.
        let mut unit = alloc::vec![0x25, 9];
        unit.extend(push(LEN));
        unit.extend([0x25, 10]);
        unit.extend(push(3));
        refuses("frame in front of another", &unit, Stands::Transport);
    }

    #[test]
    fn a_reach_reads_the_head_and_what_is_kept() {
        assert_eq!(Reach::keeping(64).first(), 64 + 4096);
        assert_eq!(Reach::keeping(usize::MAX).first(), usize::MAX);
    }
}
