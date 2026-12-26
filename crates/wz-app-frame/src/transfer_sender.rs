// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The SENDING side of a protected transfer: one message larger than one frame
//! cut into segments by a segment profile ([`crate::segment_sender`]), each
//! segment protected on one stream of an end-to-end sender
//! ([`crate::e2e_stream_sender`]) and handed out as its own frame
//! (`docs/design/zext-transfer.md`).
//!
//! The two parts keep their own rules: the segment sender numbers the
//! messages and writes each header, the end-to-end sender counts each frame on
//! its stream. What this module adds is that the two move together:
//!
//! * a message either one of them would refuse is refused before any segment,
//!   and moves neither the transfer number nor the protection counter: the
//!   counter is asked whether it holds a frame for every segment
//!   ([`crate::e2e_stream_sender::StreamSender::frames_left`]);
//! * once the first frame is handed out the transfer number is used, as the
//!   segment sender's rule says, and a frame that fails part way stops the
//!   transfer there;
//! * every segment is written into an area the caller holds and protected
//!   from there into the frame area beside it: nothing is allocated per
//!   message.
//!
//! The protection's frame for a segment is checked once, when the sender is
//! made: the length field must hold the length of the largest segment's frame.

use core::ffi::CStr;

use wz_session_core::put_pieces;
use wz_session_core::text_out::{show, PieceOut, Pieces};

use crate::e2e_stream_sender::{SendError, StreamSender};
use crate::segment_sender::{join, Handed, Refusal, SegmentSender, Split};

/// Why a transfer sender was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MakeRefused {
    /// A segment of 0 bytes.
    NoSegment,
    /// The protection has no such stream.
    NoSuchStream {
        /// The stream asked for.
        stream: usize,
        /// How many the protection keeps.
        streams: usize,
    },
    /// The segment profile counts segments of another size.
    SegmentDisagrees {
        /// The size asked for.
        segment_bytes: usize,
        /// The size the segment profile states.
        profile: u64,
    },
    /// The protection's length field cannot hold the largest segment's frame.
    FrameTooLong {
        /// The length the largest frame's field would hold.
        length: u64,
        /// The largest value the field holds.
        max: u64,
    },
}

wz_session_core::nested_pieces!(MakeRefused);

impl Pieces for MakeRefused {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::NoSegment => out.put("a segment of 0 bytes carries nothing"),
            Self::NoSuchStream { stream, streams } => put_pieces!(
                out,
                "the protection keeps ",
                streams,
                " stream(s), and stream ",
                stream,
                " is not one"
            ),
            Self::SegmentDisagrees {
                segment_bytes,
                profile,
            } => put_pieces!(
                out,
                "segments of ",
                segment_bytes,
                " bytes, and the segment profile's offsets count segments of ",
                profile
            ),
            Self::FrameTooLong { length, max } => put_pieces!(
                out,
                "the largest segment's frame takes a length of ",
                length,
                ", past the ",
                max,
                " the protection's length field holds"
            ),
        }
    }
}

impl core::fmt::Display for MakeRefused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// Why a message was refused before any segment: nothing moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendRefused {
    /// The segment sender refuses it.
    Segment(Refusal),
    /// The protection's stream has fewer frames left than the message has
    /// segments.
    CountersShort {
        /// The segments the message takes.
        need: usize,
        /// The frames the stream may still protect.
        left: u64,
    },
    /// The caller's area is shorter than [`TransferSender::area_bytes`].
    AreaShort {
        /// The bytes the area takes.
        need: usize,
        /// The bytes given.
        have: usize,
    },
}

impl SendRefused {
    /// The rule that refuses, in words of the program's image: no value of the call is in it, so a
    /// door tells it and takes no memory for it.
    pub fn sentence(&self) -> &'static CStr {
        match self {
            Self::Segment(why) => why.sentence(),
            Self::CountersShort { .. } => {
                c"the message takes more frames than the protection's stream may still protect"
            }
            Self::AreaShort { .. } => c"the area is shorter than a segment and its frame",
        }
    }
}

wz_session_core::nested_pieces!(SendRefused);

impl Pieces for SendRefused {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Segment(why) => put_pieces!(out, "segment ", why),
            Self::CountersShort { need, left } => put_pieces!(
                out,
                "the message takes ",
                need,
                " segment(s), and the protection's stream may protect ",
                left,
                " more frame(s)"
            ),
            Self::AreaShort { need, have } => put_pieces!(
                out,
                "the area is ",
                have,
                " bytes, short of the ",
                need,
                " a segment and its frame take"
            ),
        }
    }
}

impl core::fmt::Display for SendRefused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// Why a frame was not handed out once the transfer started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handout<E> {
    /// The protection refused the segment.
    Protect(SendError),
    /// The caller's emitter failed.
    Emit(E),
}

/// Why a send ended without handing out every frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferError<E> {
    /// Refused before any segment: nothing was consumed.
    Refused(SendRefused),
    /// A frame failed after the transfer started. The transfer number is used.
    Stopped {
        /// What failed.
        error: Handout<E>,
        /// The number the segments carried.
        transfer: u64,
        /// How many frames went out before it.
        sent: usize,
        /// How many segments the message was cut into.
        pieces: usize,
    },
}

/// The sender of one stream of transfers: a segment sender and the
/// protection's stream its frames count on.
#[derive(Debug, Clone)]
pub struct TransferSender {
    segments: SegmentSender,
    protection: StreamSender,
    stream: usize,
    segment_bytes: usize,
}

impl TransferSender {
    /// A sender that cuts each message into segments of `segment_bytes` with
    /// `segments` and protects each on `stream` of `protection`.
    ///
    /// # Errors
    ///
    /// [`MakeRefused`], with the numbers.
    pub fn new(
        segments: SegmentSender,
        protection: StreamSender,
        stream: usize,
        segment_bytes: usize,
    ) -> Result<Self, MakeRefused> {
        if segment_bytes == 0 {
            return Err(MakeRefused::NoSegment);
        }
        if let Some(profile) = segments.profile().segment_bytes() {
            if profile != segment_bytes as u64 {
                return Err(MakeRefused::SegmentDisagrees {
                    segment_bytes,
                    profile,
                });
            }
        }
        let streams = protection.streams();
        if stream >= streams {
            return Err(MakeRefused::NoSuchStream { stream, streams });
        }
        let profile = protection.profile();
        let length = profile.length_for(segments.piece_bytes(segment_bytes));
        // The length field is one of the profile's; were it not, no frame would fit.
        let length_field = profile.fields().get(profile.length().field);
        let max = length_field.map_or(0, |field| field.max_value());
        if length > max {
            return Err(MakeRefused::FrameTooLong { length, max });
        }
        Ok(Self {
            segments,
            protection,
            stream,
            segment_bytes,
        })
    }

    /// The segment sender, which numbers the messages.
    pub fn segments(&self) -> &SegmentSender {
        &self.segments
    }

    /// The protection, which counts the frames.
    pub fn protection(&self) -> &StreamSender {
        &self.protection
    }

    /// The protection's stream the frames count on.
    pub fn stream(&self) -> usize {
        self.stream
    }

    /// The bytes every segment but a message's last carries.
    pub fn segment_bytes(&self) -> usize {
        self.segment_bytes
    }

    /// The number the next message carries; `None` when it is spent.
    pub fn next(&self) -> Option<u64> {
        self.segments.next()
    }

    /// Make `value` the number the next message carries; a value past the
    /// transfer field is refused by the next send.
    pub fn set_next(&mut self, value: u64) {
        self.segments.set(value);
    }

    /// The bytes of the largest frame: the protection's header, the segment
    /// header and a whole segment.
    pub fn frame_bytes(&self) -> usize {
        self.protection
            .frame_bytes(self.segments.piece_bytes(self.segment_bytes))
    }

    /// The bytes of the area a send writes into: a segment, then its frame.
    pub fn area_bytes(&self) -> usize {
        self.segments
            .piece_bytes(self.segment_bytes)
            .saturating_add(self.frame_bytes())
    }

    /// Cut `message` into segments, protect each and hand its frame to `emit`,
    /// in order, writing every segment and frame into `area`
    /// ([`Self::area_bytes`]).
    ///
    /// # Errors
    ///
    /// [`TransferError::Refused`] before any segment, moving neither the
    /// transfer number nor the protection's counter;
    /// [`TransferError::Stopped`] once a frame failed, after the number was
    /// used and with the counter moved once for every frame protected, the
    /// failed one among them when `emit` failed it.
    pub fn send<E>(
        &mut self,
        message: &[u8],
        area: &mut [u8],
        mut emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<Split, TransferError<E>> {
        let mut failed = None;
        let (handed, unprotected) = self
            .frames(message, area, &mut |frame| {
                failed = emit(frame).err();
                failed.is_none()
            })
            .map_err(TransferError::Refused)?;
        let Handed {
            transfer,
            sent,
            pieces,
        } = handed;
        let failed = failed.map(Handout::Emit);
        match failed.or(unprotected.map(Handout::Protect)) {
            None => Ok(Split { transfer, pieces }),
            Some(error) => Err(TransferError::Stopped {
                error,
                transfer,
                sent,
                pieces,
            }),
        }
    }

    /// [`Self::send`], until `emit` answers `false`: how far the frames went, and why the
    /// protection refused the one they stopped at, where it did.
    // Not generic and out of line, so every caller's emitter shares one body.
    #[inline(never)]
    fn frames(
        &mut self,
        message: &[u8],
        area: &mut [u8],
        emit: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(Handed, Option<SendError>), SendRefused> {
        let transfer = self
            .segments
            .admit(message, self.segment_bytes)
            .map_err(SendRefused::Segment)?;
        let need = message.len().div_ceil(self.segment_bytes);
        // The stream was held to the protection's when the sender was made.
        if let Ok(Some(left)) = self.protection.frames_left(self.stream) {
            if need as u64 > left {
                return Err(SendRefused::CountersShort { need, left });
            }
        }
        let area_bytes = self.area_bytes();
        if area.len() < area_bytes {
            return Err(SendRefused::AreaShort {
                need: area_bytes,
                have: area.len(),
            });
        }
        let (piece_area, frame_area) =
            area.split_at_mut(self.segments.piece_bytes(self.segment_bytes));
        let Self {
            segments,
            protection,
            stream,
            segment_bytes,
        } = self;
        let mut unprotected = None;
        let handed = segments.hand_out(transfer, message, *segment_bytes, &mut |header, chunk| {
            let piece = join(piece_area, header, chunk);
            match protection.protect_into(*stream, piece, frame_area) {
                Ok(written) => emit(&frame_area[..written.len]),
                Err(why) => {
                    unprotected = Some(why);
                    false
                }
            }
        });
        Ok((handed, unprotected))
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec::Vec;

    use super::*;
    use crate::e2e_frame::Values;
    use crate::e2e_profile::Profile;
    use crate::e2e_receiver::{Keying, Receiver};
    use crate::e2e_stream_sender::{Rollover as CounterRollover, SenderOptions};
    use crate::segment_profile::{roles, SegmentProfile};
    use crate::segment_sender::Rollover;
    use crate::transfer_reassembly::{
        OffsetUnit, Outcome, Reassembler, Segment, TransferShape, TransferTimeouts,
    };

    /// A CRC-16 over a one-byte counter, a two-byte length and the payload.
    const PROTECTION: &str = r#"{
      "name": "syn-transfer",
      "fields": [
        {"name": "crc", "bytes": 2},
        {"name": "counter", "bytes": 1},
        {"name": "length", "bytes": 2}
      ],
      "crc": {"field": "crc", "width": 16, "poly": "0x8005", "init": "0x0000",
              "refin": true, "refout": true, "xorout": "0x0000",
              "cover": ["counter", "length", "@payload"]},
      "length": {"field": "length", "counts": "frame"},
      "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 0}
    }"#;

    /// A mark, a one-byte number, two-byte size and offset in segments of 4
    /// bytes, and a last flag.
    fn segment_profile(segment: u64) -> String {
        alloc::format!(
            concat!(
                r#"{{"name":"t","segments":{{"fields":["#,
                r#"{{"name":"mark","bytes":1,"equals":"0x5A"}},"#,
                r#"{{"name":"number","bytes":1}},"#,
                r#"{{"name":"size","bytes":2}},"#,
                r#"{{"name":"at","bytes":2}},"#,
                r#"{{"name":"end","bytes":1}}],"#,
                r#""transfer":"number","total":"size","offset":"at","last":"end","#,
                r#""offset_unit":"segments","segment_bytes":{},"total_max":64}}}}"#
            ),
            segment
        )
    }

    fn protection(first_counter: u64, rollover: CounterRollover) -> StreamSender {
        let profile = Profile::parse(PROTECTION).expect("a protection profile");
        let options = SenderOptions {
            first_counter,
            rollover,
            ..SenderOptions::default()
        };
        StreamSender::new(profile, Values::new(), options).expect("a protection")
    }

    fn sender(first_counter: u64) -> TransferSender {
        let segments = SegmentSender::new(&segment_profile(4), "{}", 3, Rollover::Refuse)
            .expect("a segment sender");
        TransferSender::new(
            segments,
            protection(first_counter, CounterRollover::Refuse),
            0,
            4,
        )
        .expect("a transfer sender")
    }

    fn frames(tx: &mut TransferSender, message: &[u8]) -> Vec<Vec<u8>> {
        let mut area = alloc::vec![0u8; tx.area_bytes()];
        let mut out = Vec::new();
        tx.send(message, &mut area, |frame| {
            out.push(frame.to_vec());
            Ok::<(), ()>(())
        })
        .expect("sent");
        out
    }

    /// Turned red by a sender made over a segment size the profile does not
    /// count, a stream the protection lacks, or a frame its length field
    /// cannot state.
    #[test]
    fn a_sender_is_refused_what_its_parts_cannot_carry() {
        let segments =
            || SegmentSender::new(&segment_profile(4), "{}", 0, Rollover::Refuse).expect("made");
        let made = |segment_bytes, stream| {
            TransferSender::new(
                segments(),
                protection(0, CounterRollover::Refuse),
                stream,
                segment_bytes,
            )
            .err()
        };
        assert_eq!(made(0, 0), Some(MakeRefused::NoSegment));
        assert_eq!(
            made(5, 0),
            Some(MakeRefused::SegmentDisagrees {
                segment_bytes: 5,
                profile: 4
            })
        );
        assert_eq!(
            made(4, 1),
            Some(MakeRefused::NoSuchStream {
                stream: 1,
                streams: 1
            })
        );
        assert_eq!(made(4, 0), None);
        let wide =
            SegmentSender::new(&segment_profile(70_000), "{}", 0, Rollover::Refuse).expect("made");
        assert_eq!(
            TransferSender::new(wide, protection(0, CounterRollover::Refuse), 0, 70_000).err(),
            Some(MakeRefused::FrameTooLong {
                length: 5 + 7 + 70_000,
                max: 0xFFFF
            })
        );
    }

    /// Every frame is judged intact by a receiver of the same protection, its
    /// payload is a segment, and the segments join into the message. Turned
    /// red by a frame protected from the wrong bytes, a counter that does not
    /// step once per segment, or a segment cut otherwise than the profile says.
    #[test]
    fn the_frames_are_intact_segments_that_join_into_the_message() {
        let mut tx = sender(10);
        assert_eq!((tx.frame_bytes(), tx.area_bytes()), (16, 27));
        let message = *b"0123456789";
        let sent = frames(&mut tx, &message);
        assert_eq!(sent.len(), 3);
        assert_eq!(tx.next(), Some(4));
        assert_eq!(tx.protection().next(0), Ok(Some(13)));

        let profile = Profile::parse(PROTECTION).expect("a protection profile");
        let mut rx = Receiver::new(
            profile,
            &Values::new(),
            Keying::Indexed { streams: 1 },
            None,
            8,
        )
        .expect("a receiver");
        let segments = SegmentProfile::parse(&segment_profile(4)).expect("a segment profile");
        let shape = TransferShape {
            total_max: 64,
            segment_bytes: 4,
            unit: OffsetUnit::Segments,
        };
        let mut storage = [0u8; 66];
        let mut join =
            Reassembler::new(&mut storage, shape, TransferTimeouts::default()).expect("made");
        // Reversed, so the join reads the order from the offsets.
        for (n, frame) in sent.iter().enumerate().rev() {
            let verdict = rx.receive(0, frame, 0).expect("judged");
            assert_eq!(verdict.failed, 0, "frame {n}");
            assert_eq!(verdict.counter, Some(10 + n as u64));
            let payload =
                &frame[verdict.payload_offset..verdict.payload_offset + verdict.payload_bytes];
            let r = roles(&segments, payload).expect("a segment");
            let receipt = join.receive(
                &Segment {
                    transfer: r.transfer,
                    total: r.total,
                    offset: r.offset,
                    last: r.last,
                    chunk: r.chunk,
                },
                0,
            );
            let expected = if n == 0 {
                Outcome::Closing
            } else if n == 2 {
                Outcome::First
            } else {
                Outcome::Continuing
            };
            assert_eq!(receipt.outcome, expected, "frame {n}");
        }
        assert_eq!(join.message(), Some((3, &message[..])));
    }

    /// Turned red by a refused message that moves the number or the counter,
    /// or a counter that runs out part way through a transfer.
    #[test]
    fn a_refused_message_moves_neither_the_number_nor_the_counter() {
        let mut tx = sender(253);
        let mut area = alloc::vec![0u8; tx.area_bytes()];
        let mut sent = 0usize;
        let mut count = |_: &[u8]| {
            sent += 1;
            Ok::<(), ()>(())
        };
        assert_eq!(
            tx.send(&[0u8; 13], &mut area, &mut count),
            Err(TransferError::Refused(SendRefused::CountersShort {
                need: 4,
                left: 3
            }))
        );
        assert_eq!(
            tx.send(&[], &mut area, &mut count),
            Err(TransferError::Refused(SendRefused::Segment(
                Refusal::EmptyMessage
            )))
        );
        let mut short = alloc::vec![0u8; tx.area_bytes() - 1];
        assert_eq!(
            tx.send(b"ab", &mut short, &mut count),
            Err(TransferError::Refused(SendRefused::AreaShort {
                need: 27,
                have: 26
            }))
        );
        assert_eq!(tx.next(), Some(3));
        assert_eq!(tx.protection().next(0), Ok(Some(253)));
        assert_eq!(
            tx.send(&[0u8; 12], &mut area, &mut count),
            Ok(Split {
                transfer: 3,
                pieces: 3
            })
        );
        assert_eq!(sent, 3);
        assert_eq!(tx.protection().frames_left(0), Ok(Some(0)));

        let segments =
            SegmentSender::new(&segment_profile(4), "{}", 0, Rollover::Refuse).expect("made");
        let mut wraps = TransferSender::new(segments, protection(254, CounterRollover::Wrap), 0, 4)
            .expect("made");
        assert!(wraps
            .send(&[0u8; 16], &mut area, |_| Ok::<(), ()>(()))
            .is_ok());
        assert_eq!(wraps.protection().next(0), Ok(Some(2)));
    }

    /// Turned red by a transfer that goes on after a frame failed, or that
    /// gives the number back.
    #[test]
    fn a_frame_that_fails_stops_the_transfer_and_uses_the_number() {
        let mut tx = sender(0);
        let mut area = alloc::vec![0u8; tx.area_bytes()];
        let mut seen = 0usize;
        let stopped = tx.send(&[1u8; 10], &mut area, |_| {
            seen += 1;
            if seen == 2 {
                Err("link down")
            } else {
                Ok(())
            }
        });
        assert_eq!(
            stopped,
            Err(TransferError::Stopped {
                error: Handout::Emit("link down"),
                transfer: 3,
                sent: 1,
                pieces: 3
            })
        );
        assert_eq!(tx.next(), Some(4));
        assert_eq!(tx.protection().next(0), Ok(Some(2)));
        tx.set_next(9);
        assert_eq!(tx.next(), Some(9));
        assert_eq!((tx.stream(), tx.segment_bytes()), (0, 4));
        assert_eq!(tx.segments().next(), Some(9));
    }

    /// The words a door hands on name the numbers. Turned red by a refusal
    /// that loses them.
    #[test]
    fn the_refusals_say_their_numbers() {
        let text = alloc::format!("{}", SendRefused::CountersShort { need: 4, left: 3 });
        assert!(
            text.contains("4 segment(s)") && text.contains("3 more"),
            "{text}"
        );
        let text = alloc::format!("{}", MakeRefused::FrameTooLong { length: 9, max: 8 });
        assert!(text.contains("of 9") && text.contains("the 8"), "{text}");
    }

    /// What a refusal says, in its words and numbers. Turned red by a word or a number of one
    /// changed.
    #[test]
    fn a_refusal_is_said_in_these_words() {
        let made: [(MakeRefused, &str); 4] = [
            (
                MakeRefused::NoSegment,
                "a segment of 0 bytes carries nothing",
            ),
            (
                MakeRefused::NoSuchStream {
                    stream: 1,
                    streams: 1,
                },
                "the protection keeps 1 stream(s), and stream 1 is not one",
            ),
            (
                MakeRefused::SegmentDisagrees {
                    segment_bytes: 8,
                    profile: 4,
                },
                "segments of 8 bytes, and the segment profile's offsets count segments of 4",
            ),
            (
                MakeRefused::FrameTooLong { length: 9, max: 8 },
                "the largest segment's frame takes a length of 9, past the 8 the protection's \
                 length field holds",
            ),
        ];
        for (refusal, words) in made {
            assert_eq!(alloc::format!("{refusal}"), words);
        }
        let sent: [(SendRefused, &str); 3] = [
            (
                SendRefused::Segment(Refusal::ZeroChunk),
                "segment the chunk size is zero",
            ),
            (
                SendRefused::CountersShort { need: 4, left: 3 },
                "the message takes 4 segment(s), and the protection's stream may protect 3 more \
                 frame(s)",
            ),
            (
                SendRefused::AreaShort { need: 9, have: 3 },
                "the area is 3 bytes, short of the 9 a segment and its frame take",
            ),
        ];
        for (refusal, words) in sent {
            assert_eq!(alloc::format!("{refusal}"), words);
        }
    }
}
