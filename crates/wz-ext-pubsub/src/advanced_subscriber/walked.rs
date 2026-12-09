// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A sample whose byte strings may each lie in several slices ([`WalkedSample`]): one a subscriber
//! held back in a chain of chunks, or a reply its answerer lent walked across its memory. It is
//! read where it lies; a reader that needs each part in one slice copies it whole once
//! ([`WalkedSample::copy_whole`]), into memory of its own choosing.

use wz_session_core::byte_run::RunRef;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{QosLevel, SampleKind, SourceInfo, TimestampHint};
use wz_session_core::sink::SampleRef;

/// A sample read where its parts lie, each in one slice or walked ([`RunRef`]), with its stamps.
#[derive(Clone)]
pub struct WalkedSample<'a> {
    /// The view the sample was lent as, when the session lent it whole: what [`Self::flat`] hands
    /// back, with every field the session lent it with (the storage its parts lie in, the peer of
    /// its link), which the runs do not carry.
    pub(crate) lent: Option<&'a SampleRef<'a>>,
    pub(crate) keyexpr: RunRef<'a>,
    pub(crate) payload: RunRef<'a>,
    pub(crate) kind: SampleKind,
    pub(crate) encoding: Option<(u32, Option<RunRef<'a>>)>,
    pub(crate) attachment: Option<RunRef<'a>>,
    pub(crate) source_info: Option<&'a SourceInfo>,
    pub(crate) timestamp: Option<TimestampHint>,
    pub(crate) qos: Option<QosLevel>,
    pub(crate) reliability: Reliability,
}

impl<'a> WalkedSample<'a> {
    /// The sample `view` reads, its attachment wherever the view held it.
    // Out of line: the machine's steps, its delivery and its hand-outs each read a lent sample
    // walked, and a copy in line at each is the same code again.
    #[inline(never)]
    pub(crate) fn of(view: &'a SampleRef<'a>) -> Self {
        let sample = *view;
        Self {
            lent: Some(view),
            keyexpr: RunRef::of(sample.keyexpr.as_bytes()),
            payload: RunRef::of(sample.payload),
            kind: sample.kind,
            encoding: sample
                .encoding
                .map(|(packed_id, schema)| (packed_id, schema.map(RunRef::of))),
            attachment: sample
                .attachment
                .or_else(|| sample.attachment_shared.map(|bytes| &**bytes))
                .map(RunRef::of),
            source_info: sample.source_info,
            timestamp: sample.timestamp_hint(),
            qos: sample.qos,
            reliability: sample.reliability,
        }
    }

    /// The sample a recovery or history reply recovers, read as
    /// [`super::plans::recovered_record`] reads it: a Del with no payload for a Del reply, no QoS
    /// and the default reliability; `None` for an error reply, which recovers nothing.
    // Out of line: a reply walked in its turn and one kept for it are read through this one body.
    #[cfg(feature = "engine-host")]
    #[inline(never)]
    pub(crate) fn of_reply(reply: &wz_session_core::reply_sink::ReplyRef<'a>) -> Option<Self> {
        use wz_session_core::reply_sink::ReplyKind;
        let (kind, payload) = match reply.kind {
            ReplyKind::Err => return None,
            ReplyKind::Del => (SampleKind::Del, RunRef::EMPTY),
            ReplyKind::Put => (SampleKind::Put, reply.payload),
        };
        Some(Self {
            lent: None,
            keyexpr: RunRef::of(reply.keyexpr.as_bytes()),
            payload,
            kind,
            encoding: reply.encoding,
            attachment: reply
                .attachment
                .or_else(|| reply.attachment_shared.map(|bytes| RunRef::of(bytes))),
            source_info: reply.source_info,
            timestamp: reply
                .timestamp
                .and_then(|stamp| TimestampHint::new(stamp.time, stamp.zid)),
            qos: None,
            reliability: Reliability::default(),
        })
    }

    /// The encoding's schema, when the encoding names one.
    pub(crate) fn schema(&self) -> Option<RunRef<'a>> {
        self.encoding.and_then(|(_, schema)| schema)
    }

    /// Who published the sample, when it says.
    pub fn source_info(&self) -> Option<&SourceInfo> {
        self.source_info
    }

    /// The sample's timestamp, when it carries one.
    pub fn timestamp_hint(&self) -> Option<TimestampHint> {
        self.timestamp.clone()
    }

    /// Put or Del.
    pub fn kind(&self) -> SampleKind {
        self.kind
    }

    /// The parts a whole copy lays one after another, in its order: the key, the payload, the
    /// attachment and the encoding's schema, a part the sample lacks of no byte.
    pub fn parts(&self) -> [RunRef<'a>; 4] {
        [
            self.keyexpr,
            self.payload,
            self.attachment.unwrap_or(RunRef::EMPTY),
            self.schema().unwrap_or(RunRef::EMPTY),
        ]
    }

    /// The bytes [`Self::copy_whole`] lays the whole sample in: its parts' lengths summed, which
    /// the address space holds, as each part lies in it.
    pub fn whole_len(&self) -> usize {
        self.parts()
            .iter()
            .fold(0usize, |sum, part| sum.saturating_add(part.len()))
    }

    /// The sample, every part lent in one slice where it lies: the view it was lent as, when it was
    /// lent whole; `None` where a part is walked.
    pub fn flat(&self) -> Option<SampleRef<'_>> {
        if let Some(view) = self.lent {
            return Some(*view);
        }
        let [keyexpr, payload, attachment, schema] = self.parts().map(|part| part.flat());
        Some(self.view_over(keyexpr?, payload?, attachment?, schema?))
    }

    /// The sample read from a copy of each of its parts laid in `into`, one after another in
    /// [`Self::parts`]' order: whole when `into` holds [`Self::whole_len`] bytes, and cut where
    /// `into` ends otherwise, so a reader with a bound of its own checks the length first.
    // Out of line: every reader that needs a walked sample in one slice copies it through this one
    // body.
    #[inline(never)]
    pub fn copy_whole<'s>(&'s self, into: &'s mut [u8]) -> SampleRef<'s> {
        let mut at = 0usize;
        for part in self.parts() {
            at = at.saturating_add(part.copy_into(into.get_mut(at..).unwrap_or_default()));
        }
        self.laid(into)
    }

    /// The sample read from `whole`, its parts laid one after another in [`Self::parts`]' order,
    /// each as long as the sample's, as [`Self::copy_whole`] lays them: a part `whole` ends
    /// inside of is cut at its end.
    // Out of line: a whole copy and a host's copy into memory of its own both lay the parts here.
    #[inline(never)]
    pub fn laid<'s>(&'s self, whole: &'s [u8]) -> SampleRef<'s> {
        let mut at = 0usize;
        let [keyexpr, payload, attachment, schema] = self.parts().map(|part| {
            let start = at.min(whole.len());
            at = at.saturating_add(part.len());
            whole.get(start..at.min(whole.len())).unwrap_or_default()
        });
        self.view_over(keyexpr, payload, attachment, schema)
    }

    /// The key, in one slice: where it lies, or copied into `into`; `None` for a key longer than
    /// `into`, or one that is not text.
    // Out of line: a kept reply's, a kept token's and an asked key are each read through it.
    #[inline(never)]
    pub fn keyexpr_in<'s>(&'s self, into: &'s mut [u8]) -> Option<&'s str> {
        let key = match self.keyexpr.flat() {
            Some(key) => key,
            None => {
                let into = into.get_mut(..self.keyexpr.len())?;
                self.keyexpr.copy_into(into);
                into
            }
        };
        core::str::from_utf8(key).ok()
    }

    /// The sample over its parts, each in one slice: its key read as text, a part it lacks left
    /// out. Every key a walked sample holds was text where it was read from; one that is not, cut
    /// by a short copy ([`Self::copy_whole`]), reads as the text before its cut.
    // Out of line: a sample lent whole and one laid from a copy are both read over it.
    #[inline(never)]
    fn view_over<'s>(
        &'s self,
        keyexpr: &'s [u8],
        payload: &'s [u8],
        attachment: &'s [u8],
        schema: &'s [u8],
    ) -> SampleRef<'s> {
        let keyexpr = match core::str::from_utf8(keyexpr) {
            Ok(text) => text,
            Err(cut) => keyexpr
                .get(..cut.valid_up_to())
                .and_then(|text| core::str::from_utf8(text).ok())
                .unwrap_or_default(),
        };
        SampleRef {
            qos: self.qos,
            attachment: self.attachment.map(|_| attachment),
            timestamp: self
                .timestamp
                .as_ref()
                .map(|stamp| (stamp.time, stamp.zid_prefix())),
            source_info: self.source_info,
            encoding: self
                .encoding
                .map(|(packed_id, held)| (packed_id, held.map(|_| schema))),
            ..SampleRef::new(keyexpr, payload, self.kind, self.reliability)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::byte_run::{laid_in_chunks, ChainRun};

    /// A sample of `view` with its payload the run `payload` lends along its chain.
    fn walked_payload<'a>(view: &'a SampleRef<'a>, payload: &'a ChainRun<'a>) -> WalkedSample<'a> {
        WalkedSample {
            lent: None,
            payload: payload.run(),
            ..WalkedSample::of(view)
        }
    }

    /// A sample every part of which lies in one slice is lent flat as it came; one a part of which
    /// is walked is not. Turned red by a flat read that lends a walked part's first slice.
    #[test]
    fn a_sample_is_flat_only_where_every_part_lies_in_one_slice() {
        let view = SampleRef {
            attachment: Some(b"att"),
            ..SampleRef::new("k/a", b"pay", SampleKind::Put, Reliability::Reliable)
        };
        let flat = WalkedSample::of(&view);
        let read = flat.flat().expect("every part in one slice");
        assert_eq!((read.keyexpr, read.payload), ("k/a", &b"pay"[..]));
        assert_eq!(read.attachment, Some(&b"att"[..]));
        let mut span = [0u8; 16];
        let chain = laid_in_chunks(&mut span, 2, b"pay").expect("a chain");
        assert!(walked_payload(&view, &chain).flat().is_none());
    }

    /// A whole copy lays the key, payload, attachment and schema one after another and reads each
    /// back; a copy into a short buffer cuts the parts where it ends. Turned red by a part laid at
    /// another offset than read, or a short copy that writes past its buffer.
    #[test]
    fn a_whole_copy_lays_every_part_and_a_short_one_cuts_them() {
        let view = SampleRef {
            attachment: Some(b"att"),
            encoding: Some((7, Some(b"sch"))),
            ..SampleRef::new("k/a", b"", SampleKind::Put, Reliability::Reliable)
        };
        let mut span = [0u8; 32];
        let chain = laid_in_chunks(&mut span, 3, b"PAYLOAD").expect("a chain");
        let sample = walked_payload(&view, &chain);
        assert_eq!(sample.whole_len(), 3 + 7 + 3 + 3);
        let mut whole = [0u8; 16];
        let read = sample.copy_whole(&mut whole);
        assert_eq!((read.keyexpr, read.payload), ("k/a", &b"PAYLOAD"[..]));
        assert_eq!(read.attachment, Some(&b"att"[..]));
        assert_eq!(read.encoding, Some((7, Some(&b"sch"[..]))));
        let mut short = [0u8; 6];
        let cut = sample.copy_whole(&mut short);
        assert_eq!((cut.keyexpr, cut.payload), ("k/a", &b"PAY"[..]));
        assert_eq!(cut.attachment, Some(&b""[..]));
    }

    /// A key lent flat is read where it lies; a walked one is copied into the buffer when it fits
    /// and refused when it does not. Turned red by a key read past the buffer, or cut short.
    #[test]
    fn a_key_is_read_in_one_slice_or_refused_past_its_buffer() {
        let view = SampleRef::new("k/a", b"", SampleKind::Del, Reliability::Reliable);
        let mut into = [0u8; 3];
        assert_eq!(WalkedSample::of(&view).keyexpr_in(&mut []), Some("k/a"));
        let mut span = [0u8; 16];
        let chain = laid_in_chunks(&mut span, 2, b"k/a").expect("a chain");
        let sample = WalkedSample {
            lent: None,
            keyexpr: chain.run(),
            ..WalkedSample::of(&view)
        };
        assert_eq!(sample.keyexpr_in(&mut into), Some("k/a"));
        assert_eq!(
            sample.keyexpr_in(&mut into[..2]),
            None,
            "longer than the buffer"
        );
    }
}
