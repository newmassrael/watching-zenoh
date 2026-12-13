// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The SENDING side of a segment profile: one message of the application's
//! own cut into pieces whose header the profile declares.
//!
//! [`crate::segment_profile`] reads a piece and the capture crate's
//! `segment_chain` joins the pieces of one transfer. A participant that speaks to a deployment which
//! splits its large messages that way must also WRITE them, and a writer kept
//! apart from the reader would be a second statement of the same header. This
//! module takes the profile the reader takes, as the same text, and writes
//! each piece with the reader's own field layout and CRC rule
//! ([`crate::segment_profile::Field::write`],
//! [`crate::segment_profile::crc_over`], the one CRC feeder): a piece this
//! module writes is one the reader joins, and the tests hold it to that.
//!
//! # Who writes which field
//!
//! * A field with `equals` holds that value. The profile writes it.
//! * The `transfer` field is the sender's: it numbers the messages of this
//!   sender's stream (below).
//! * The `total` field holds the message's length and the `offset` field
//!   where the piece's chunk starts in it. The mechanism writes them.
//! * The CRC field, when the profile has one, holds the CRC its `cover` list
//!   describes. The mechanism writes it.
//! * Every other field, the `stream` fields among them, holds the value the
//!   caller states once when the sender is made, in a JSON object keyed by
//!   field name (`{"origin": 4660}`, or `"0x1234"` as a string). A field the
//!   object leaves out is refused, and so is a field the profile or the
//!   mechanism writes: there is no rule for which of two values would win.
//!
//! A deployment that draws its stream value at random when it starts expects
//! the caller to draw it; this library does not put a value on the wire that
//! nobody stated.
//!
//! # The transfer number
//!
//! The rule is the end-to-end counter's (the capture crate's `e2e_sender`):
//!
//! * The first message carries the value the sender is made with, and each
//!   message after it the next value. [`SegmentSender::set`] changes it.
//! * A message that is REFUSED (the message, the chunk size, a value that does
//!   not fit its field) emits no piece and consumes no number.
//! * A message whose first piece was handed to the caller's emitter has
//!   consumed its number, whether or not every piece then went out: a reader
//!   that saw some pieces under that number has seen the number used.
//! * The number does not wrap by default ([`Rollover::Refuse`]): the message
//!   that carries the field's largest value is split, and the next one is
//!   refused. [`Rollover::Restart`] goes back to the value the sender was made
//!   with instead, which is how a deployment that never sends 0 and wraps to
//!   1 is stated (made with 1, restarting).
//!
//! # Pieces
//!
//! The message is cut into chunks of the caller's `chunk_bytes`, the last one
//! shorter when the length is not a multiple, and the pieces are handed out in
//! order, first chunk first. A message no longer than one chunk is one piece,
//! still with its header: a reader of a key bound to a segment profile reads
//! every payload on it as a piece.
//!
//! The chunk size is the sender's choice, not the profile's: a reader places a
//! piece by its `total` and `offset` alone. A profile whose offset counts
//! segments states their size, and a chunk size that is not it is refused: the
//! sender writes each piece's index, which a reader scales by that size. A
//! profile's `last` field holds 1 on the last piece and 0 on the others.
//!
//! [`SegmentSender::split_parts`] hands each piece out as its header and its
//! chunk and allocates nothing: the header is written in the sender's own
//! room, taken when it is made, and the chunk is the message's.
//! [`SegmentSender::split_into`] writes each whole piece into an area the
//! caller holds and allocates nothing either; [`SegmentSender::split`] makes
//! that area.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use wz_app_schema::refusal;
use wz_session_core::put_pieces;
use wz_session_core::text_out::{show, Hex, PieceOut, Pieces};

use crate::e2e_profile::{read_json, DocError, Pointer, Refused};
use crate::segment_profile::{crc_over, Field, OffsetUnit, SegmentProfile};

/// What a sender does after the message that carried the largest transfer
/// number its field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rollover {
    /// Refuse the next message. The default.
    #[default]
    Refuse,
    /// Go back to the number the sender was made with.
    Restart,
}

/// Why a sender was not made, or a message was not split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The profile text is not a segment profile.
    Profile(DocError),
    /// The values text does not state the fields the caller owns, exactly.
    Values(DocError),
    /// The message is empty: no piece can place an empty whole.
    EmptyMessage,
    /// The message is longer than the profile's `total_max`.
    PastTotalMax {
        /// The message's length.
        len: usize,
        /// The profile's `total_max`.
        max: u64,
    },
    /// The chunk size is zero.
    ZeroChunk,
    /// The profile's offset counts segments of another size than the chunk.
    ChunkNotSegment {
        /// The chunk size asked for.
        chunk: usize,
        /// The segment size the profile states.
        segment: u64,
    },
    /// The area a piece is written into is shorter than the largest piece.
    AreaShort {
        /// The bytes the largest piece takes.
        need: usize,
        /// The bytes of the area.
        have: usize,
    },
    /// A value the mechanism or the sender writes does not fit its field.
    DoesNotFit {
        /// The field's name.
        field: String,
        /// The value.
        value: u64,
        /// The largest value the field holds.
        max: u64,
    },
    /// The transfer number sent its largest value and the sender does not
    /// restart.
    Spent {
        /// The transfer field's name.
        field: String,
        /// The largest value it holds.
        max: u64,
    },
}

wz_session_core::nested_pieces!(Refusal);

impl Pieces for Refusal {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Profile(e) => put_pieces!(out, "profile ", e),
            Self::Values(e) => put_pieces!(out, "values ", e),
            Self::EmptyMessage => out.put("the message is empty: no piece can carry it"),
            Self::PastTotalMax { len, max } => put_pieces!(
                out,
                "the message is ",
                len,
                " bytes, past the profile's total_max of ",
                max
            ),
            Self::ZeroChunk => out.put("the chunk size is zero"),
            Self::ChunkNotSegment { chunk, segment } => put_pieces!(
                out,
                "the chunk size is ",
                chunk,
                " bytes, and the profile's offsets count segments of ",
                segment
            ),
            Self::AreaShort { need, have } => put_pieces!(
                out,
                "the area is ",
                have,
                " bytes, short of the ",
                need,
                " the largest piece takes"
            ),
            Self::DoesNotFit { field, value, max } => put_pieces!(
                out,
                "the field `",
                field,
                "` would hold ",
                value,
                ", past the largest value it holds, ",
                max
            ),
            Self::Spent { field, max } => put_pieces!(
                out,
                "the transfer field `",
                field,
                "` has sent its largest value, ",
                max,
                ", and this sender does not restart: no piece is written"
            ),
        }
    }
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// What one split did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    /// The transfer number every piece carried.
    pub transfer: u64,
    /// How many pieces the message became.
    pub pieces: usize,
}

/// Why a split ended without emitting every piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitError<E> {
    /// The message was refused before any piece: nothing was consumed.
    Refused(Refusal),
    /// The caller's emitter failed. The transfer number is consumed.
    Emit {
        /// What the emitter returned.
        error: E,
        /// The number the pieces carried.
        transfer: u64,
        /// How many pieces the emitter accepted before it failed.
        sent: usize,
        /// How many pieces the message was cut into.
        pieces: usize,
    },
}

/// The piece writer of one stream of messages under one profile.
#[derive(Debug, Clone)]
pub struct SegmentSender {
    profile: SegmentProfile,
    /// A header with every field the profile and the caller fix written in,
    /// and zero in the transfer, total, offset and CRC fields.
    template: Vec<u8>,
    /// The header of the piece being handed out, the template's length.
    header: Vec<u8>,
    /// The number the sender was made with, which [`Rollover::Restart`] goes
    /// back to.
    first: u64,
    /// The number the next message carries; `None` after the largest was sent
    /// under [`Rollover::Refuse`].
    next: Option<u64>,
    rollover: Rollover,
}

impl SegmentSender {
    /// A sender for the profile `profile_text` describes, with the caller's
    /// fields stated in `values_text`, whose first message carries
    /// `first_transfer`.
    ///
    /// A first number that does not fit the transfer field is not judged here:
    /// the first split is refused like any value that does not fit, and
    /// consumes nothing.
    ///
    /// # Errors
    ///
    /// [`Refusal::Profile`] or [`Refusal::Values`], each with the place.
    pub fn new(
        profile_text: &str,
        values_text: &str,
        first_transfer: u64,
        rollover: Rollover,
    ) -> Result<Self, Refusal> {
        let profile = SegmentProfile::parse(profile_text).map_err(Refusal::Profile)?;
        let template = template(&profile, values_text)
            .map_err(|refused| Refusal::Values(DocError::from(refused)))?;
        let header = template.clone();
        Ok(Self {
            profile,
            template,
            header,
            first: first_transfer,
            next: Some(first_transfer),
            rollover,
        })
    }

    /// The profile the sender writes by.
    pub fn profile(&self) -> &SegmentProfile {
        &self.profile
    }

    /// The number the next message carries; `None` when the largest was sent
    /// and the sender does not restart.
    pub fn next(&self) -> Option<u64> {
        self.next
    }

    /// Make `value` the number the next message carries. A value past the
    /// field's width is accepted here and refused by the split, as a first
    /// number is.
    pub fn set(&mut self, value: u64) {
        self.next = Some(value);
    }

    /// The transfer field's name.
    pub fn transfer_field(&self) -> &str {
        self.transfer().map_or("", |field| &field.name)
    }

    /// The largest value the transfer field holds.
    pub fn transfer_max(&self) -> u64 {
        self.transfer().map_or(0, Field::max_value)
    }

    /// The transfer field, which the profile's reader made one of its fields.
    fn transfer(&self) -> Option<&Field> {
        self.profile.fields().get(self.profile.transfer())
    }

    /// Cut `message` into chunks of `chunk_bytes` and hand each piece, header
    /// and chunk, to `emit` in order.
    ///
    /// # Errors
    ///
    /// [`SplitError::Refused`] before any piece, consuming nothing;
    /// [`SplitError::Emit`] when `emit` failed, after the number was consumed.
    pub fn split<E>(
        &mut self,
        message: &[u8],
        chunk_bytes: usize,
        emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<Split, SplitError<E>> {
        let mut area = vec![0u8; self.piece_bytes(chunk_bytes.min(message.len()))];
        self.split_into(message, chunk_bytes, &mut area, emit)
    }

    /// The bytes of a piece that carries `chunk_bytes`: the header and the chunk.
    pub fn piece_bytes(&self, chunk_bytes: usize) -> usize {
        self.profile.header_bytes().saturating_add(chunk_bytes)
    }

    /// [`Self::split`], each piece written into `area` and handed to `emit`
    /// from there: nothing is allocated. An area shorter than the largest piece
    /// ([`Self::piece_bytes`] of the chunk, or of the message when it is
    /// shorter) is refused before any piece, consuming nothing.
    ///
    /// # Errors
    ///
    /// As [`Self::split`], and [`Refusal::AreaShort`].
    pub fn split_into<E>(
        &mut self,
        message: &[u8],
        chunk_bytes: usize,
        area: &mut [u8],
        mut emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<Split, SplitError<E>> {
        self.admit(message, chunk_bytes)
            .map_err(SplitError::Refused)?;
        let need = self.piece_bytes(chunk_bytes.min(message.len()));
        if area.len() < need {
            return Err(SplitError::Refused(Refusal::AreaShort {
                need,
                have: area.len(),
            }));
        }
        self.split_parts(message, chunk_bytes, |header, chunk| {
            let (head, rest) = area.split_at_mut(header.len());
            head.copy_from_slice(header);
            rest[..chunk.len()].copy_from_slice(chunk);
            emit(&area[..header.len() + chunk.len()])
        })
    }

    /// [`Self::split`], each piece handed to `emit` as its header and its
    /// chunk, the two parts a reader reads one after the other: nothing is
    /// allocated, the header being written in the sender's own room and the
    /// chunk lent from `message`. Both are valid only during the call.
    ///
    /// # Errors
    ///
    /// As [`Self::split`].
    pub fn split_parts<E>(
        &mut self,
        message: &[u8],
        chunk_bytes: usize,
        mut emit: impl FnMut(&[u8], &[u8]) -> Result<(), E>,
    ) -> Result<Split, SplitError<E>> {
        let transfer = self
            .admit(message, chunk_bytes)
            .map_err(SplitError::Refused)?;
        self.next = self.after(transfer);

        let pieces = message.len().div_ceil(chunk_bytes);
        let mut failed = None;
        let sent = self.write_pieces(
            message,
            chunk_bytes,
            transfer,
            &mut |header, chunk| match emit(header, chunk) {
                Ok(()) => true,
                Err(error) => {
                    failed = Some(error);
                    false
                }
            },
        );
        match failed {
            Some(error) => Err(SplitError::Emit {
                error,
                transfer,
                sent,
                pieces,
            }),
            None => Ok(Split { transfer, pieces }),
        }
    }

    /// Write the header of each piece of `message` and hand it and its chunk
    /// to `emit` in order, until `emit` answers `false`: how many it
    /// accepted. Not generic, so the emitters of every caller share one body;
    /// [`Self::split_parts`] is the shell that keeps the caller's error.
    fn write_pieces(
        &mut self,
        message: &[u8],
        chunk_bytes: usize,
        transfer: u64,
        emit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> usize {
        let Self {
            profile: p,
            template,
            header,
            ..
        } = self;
        let fields = p.fields();
        let pieces = message.len().div_ceil(chunk_bytes);
        for (sent, chunk) in message.chunks(chunk_bytes).enumerate() {
            // The buffer was cloned from the template, so it holds the template's length.
            if let Some(header) = header.get_mut(..template.len()) {
                header.copy_from_slice(template);
            }
            let mut put = |index: usize, value: u64| {
                if let Some(field) = fields.get(index) {
                    field.write(header, value);
                }
            };
            put(p.transfer(), transfer);
            put(p.total(), message.len() as u64);
            let offset = match p.offset_unit() {
                OffsetUnit::Bytes => sent * chunk_bytes,
                OffsetUnit::Segments => sent,
            };
            put(p.offset(), offset as u64);
            if let Some(last) = p.last() {
                put(last, u64::from(sent + 1 == pieces));
            }
            if let Some(spec) = p.crc() {
                let crc = crc_over(p, spec, header, chunk);
                if let Some(field) = fields.get(spec.field) {
                    field.write(header, crc);
                }
            }
            if !emit(header, chunk) {
                return sent;
            }
        }
        pieces
    }

    /// The number `message` would carry when cut into chunks of
    /// `chunk_bytes`, once every value it needs is known to fit; nothing is
    /// consumed. What [`Self::split`] refuses, asked ahead of it.
    ///
    /// # Errors
    ///
    /// The [`Refusal`] a split of the same message would answer, but for
    /// [`Refusal::AreaShort`].
    pub fn admit(&self, message: &[u8], chunk_bytes: usize) -> Result<u64, Refusal> {
        if chunk_bytes == 0 {
            return Err(Refusal::ZeroChunk);
        }
        if let Some(segment) = self.profile.segment_bytes() {
            if chunk_bytes as u64 != segment {
                return Err(Refusal::ChunkNotSegment {
                    chunk: chunk_bytes,
                    segment,
                });
            }
        }
        if message.is_empty() {
            return Err(Refusal::EmptyMessage);
        }
        let max = self.profile.total_max();
        if message.len() as u64 > max {
            return Err(Refusal::PastTotalMax {
                len: message.len(),
                max,
            });
        }
        let Some(transfer) = self.next else {
            return Err(Refusal::Spent {
                field: self.transfer_field().into(),
                max: self.transfer_max(),
            });
        };
        let last_index = (message.len() - 1) / chunk_bytes;
        let last_offset = match self.profile.offset_unit() {
            OffsetUnit::Bytes => last_index * chunk_bytes,
            OffsetUnit::Segments => last_index,
        };
        let p = &self.profile;
        self.fits(p.transfer(), transfer)?;
        self.fits(p.total(), message.len() as u64)?;
        self.fits(p.offset(), last_offset as u64)?;
        Ok(transfer)
    }

    fn fits(&self, index: usize, value: u64) -> Result<(), Refusal> {
        // Every role names a field of the profile's.
        let Some(field) = self.profile.fields().get(index) else {
            return Ok(());
        };
        let max = field.max_value();
        if value > max {
            return Err(Refusal::DoesNotFit {
                field: field.name.clone(),
                value,
                max,
            });
        }
        Ok(())
    }

    /// The number after `sent`, which a message has just carried: the next one below the
    /// field's largest, and past it the first number under [`Rollover::Restart`] or none under
    /// [`Rollover::Refuse`]. The rule is the generated `counter_after`, which the end-to-end
    /// stream sender shares; a reader tells a transfer from the one before by its number changing.
    fn after(&self, sent: u64) -> Option<u64> {
        crate::sending_counter::counter_after(
            sent,
            self.transfer_max(),
            self.rollover == Rollover::Restart,
            self.first,
        )
    }
}

/// The header template: the `equals` values and the caller's values written,
/// every other byte zero. Refuses a values text that states a field the
/// profile or the mechanism writes, names a field the profile does not have,
/// holds a value past its field, or leaves one of the caller's fields out.
fn template(profile: &SegmentProfile, values_text: &str) -> Result<Vec<u8>, Refused> {
    let root = read_json(values_text)?;
    let doc = Pointer::text("");
    let entries = doc.object(&root)?;
    doc.check_distinct(entries)?;

    let fields = profile.fields();
    let mut header = vec![0u8; profile.header_bytes()];
    for field in fields {
        if let Some(value) = field.equals {
            field.write(&mut header, value);
        }
    }

    let written_by = |index: usize| -> Option<&'static str> {
        if fields[index].equals.is_some() {
            Some("holds the profile's fixed value (`equals`)")
        } else if index == profile.transfer() {
            Some("is the transfer field, which the sender numbers")
        } else if index == profile.total() {
            Some("is the total field, which holds the message's length")
        } else if index == profile.offset() {
            Some("is the offset field, which holds where each chunk starts")
        } else if profile.last() == Some(index) {
            Some("is the last field, which flags the last piece")
        } else if profile.crc().is_some_and(|c| c.field == index) {
            Some("is the crc field, which holds the computed CRC")
        } else {
            None
        }
    };

    let mut stated = vec![false; fields.len()];
    for (key, value) in entries {
        let path = doc.key(key);
        let Some(index) = fields.iter().position(|f| &f.name == key) else {
            return Err(refusal![
                path,
                "the profile has no field called `",
                key,
                "`"
            ]);
        };
        if let Some(why) = written_by(index) {
            return Err(refusal![
                path,
                "the field `",
                key,
                "` ",
                why,
                ": it cannot be stated"
            ]);
        }
        let value = path.read_uint(value)?;
        let field = &fields[index];
        if value > field.max_value() {
            return Err(refusal![
                path,
                Hex(value),
                " does not fit the field's ",
                field.bytes,
                " bytes"
            ]);
        }
        field.write(&mut header, value);
        stated[index] = true;
    }
    if let Some(missing) = (0..fields.len()).find(|&i| !stated[i] && written_by(i).is_none()) {
        let name = &fields[missing].name;
        return Err(refusal![
            doc.key(name),
            "the field `",
            name,
            "` is not stated: every field the profile and the mechanism do not write needs a \
             value"
        ]);
    }
    Ok(header)
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec::Vec;

    use super::{Refusal, Rollover, SegmentSender, Split, SplitError};
    use crate::segment_profile::{place, recognise, roles, SegmentProfile};

    /// A mark, a one-byte number, two-byte size and offset and a one-byte last
    /// flag, no CRC, and `extra` after `total_max`.
    fn profile(extra: &str) -> String {
        alloc::format!(
            concat!(
                r#"{{"name":"t","segments":{{"fields":["#,
                r#"{{"name":"mark","bytes":1,"equals":"0x5A"}},"#,
                r#"{{"name":"number","bytes":1}},"#,
                r#"{{"name":"size","bytes":2}},"#,
                r#"{{"name":"at","bytes":2}},"#,
                r#"{{"name":"end","bytes":1}}],"#,
                r#""transfer":"number","total":"size","offset":"at","last":"end","#,
                r#""total_max":4096{}}}}}"#
            ),
            extra
        )
    }

    const INDEXED: &str = r#","offset_unit":"segments","segment_bytes":4"#;

    fn sender(extra: &str) -> SegmentSender {
        SegmentSender::new(&profile(extra), "{}", 7, Rollover::Refuse).expect("a sender")
    }

    fn pieces(sender: &mut SegmentSender, message: &[u8], chunk: usize) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        sender
            .split(message, chunk, |piece| {
                out.push(piece.to_vec());
                Ok::<(), ()>(())
            })
            .expect("split");
        out
    }

    /// Turned red by a byte offset written where the profile counts segments,
    /// a last flag on the wrong piece, or a chunk of another size admitted.
    #[test]
    fn an_offset_in_segments_carries_the_index_and_the_last_piece_is_flagged() {
        let mut tx = sender(INDEXED);
        let text = profile(INDEXED);
        let reader = SegmentProfile::parse(&text).expect("a profile");
        let message = *b"abcdefghij";
        let written = pieces(&mut tx, &message, 4);
        assert_eq!(written.len(), 3);
        for (index, piece) in written.iter().enumerate() {
            let r = roles(&reader, piece).expect("a piece");
            assert_eq!((r.transfer, r.total, r.offset), (7, 10, index as u64));
            assert_eq!(r.last, Some(index == 2));
            let read = recognise(&reader, piece).expect("a piece");
            assert_eq!(place(&reader, &read), Ok((10, 4 * index as u64)));
        }
        assert_eq!(
            tx.split(&message, 5, |_| Ok::<(), ()>(())),
            Err(SplitError::Refused(Refusal::ChunkNotSegment {
                chunk: 5,
                segment: 4
            }))
        );
        assert_eq!(tx.next(), Some(8));

        let mut plain = sender("");
        let reader = SegmentProfile::parse(&profile("")).expect("a profile");
        let written = pieces(&mut plain, &message, 4);
        let offsets: Vec<u64> = written
            .iter()
            .map(|p| roles(&reader, p).expect("a piece").offset)
            .collect();
        assert_eq!(offsets, [0, 4, 8]);
        let ends: Vec<Option<bool>> = written
            .iter()
            .map(|p| roles(&reader, p).expect("a piece").last)
            .collect();
        assert_eq!(ends, [Some(false), Some(false), Some(true)]);
        assert_eq!(
            place(&reader, &recognise(&reader, &written[2]).expect("a piece")),
            Ok((10, 8))
        );
    }

    /// Turned red by a split that writes past the area, admits an area short
    /// of the largest piece, or writes other pieces than `split` does.
    #[test]
    fn split_into_writes_the_pieces_split_writes_and_refuses_a_short_area_first() {
        let message = *b"abcdefghij";
        let mut tx = sender("");
        let expected = pieces(&mut tx, &message, 4);
        tx.set(7);
        let mut area = [0xEEu8; 12];
        let mut seen = Vec::new();
        let split = tx
            .split_into(&message, 4, &mut area[..11], |piece| {
                seen.push(piece.to_vec());
                Ok::<(), ()>(())
            })
            .expect("split");
        assert_eq!(
            split,
            Split {
                transfer: 7,
                pieces: 3
            }
        );
        assert_eq!(seen, expected);
        assert_eq!(area[11], 0xEE);
        assert_eq!(tx.piece_bytes(4), 11);

        let mut short = [0u8; 10];
        assert_eq!(
            tx.split_into(&message, 4, &mut short, |_| Ok::<(), ()>(())),
            Err(SplitError::Refused(Refusal::AreaShort {
                need: 11,
                have: 10
            }))
        );
        assert_eq!(tx.next(), Some(8));
        let mut exact = [0u8; 9];
        assert!(tx
            .split_into(b"ab", 4, &mut exact, |_| Ok::<(), ()>(()))
            .is_ok());
        assert_eq!(tx.admit(b"ab", 0), Err(Refusal::ZeroChunk));
        assert_eq!(tx.admit(b"ab", 4), Ok(9));
    }

    /// Turned red by parts that join to other pieces than `split` writes, a
    /// chunk copied rather than lent from the message, or an emitter's refusal
    /// that does not stop the split with the number consumed.
    #[test]
    fn split_parts_hands_out_each_piece_as_its_header_and_a_lent_chunk() {
        let message = *b"abcdefghij";
        let mut tx = sender("");
        let expected = pieces(&mut tx, &message, 4);
        tx.set(7);
        let mut seen = Vec::new();
        let split = tx
            .split_parts(&message, 4, |header, chunk| {
                assert_eq!(header.len(), tx_header_bytes());
                assert!(
                    message.as_ptr_range().contains(&chunk.as_ptr()),
                    "the chunk is the message's own bytes"
                );
                let mut piece = header.to_vec();
                piece.extend_from_slice(chunk);
                seen.push(piece);
                Ok::<(), ()>(())
            })
            .expect("split");
        assert_eq!(
            split,
            Split {
                transfer: 7,
                pieces: 3
            }
        );
        assert_eq!(seen, expected);

        let mut calls = 0;
        assert_eq!(
            tx.split_parts(&message, 4, |_, _| {
                calls += 1;
                if calls == 2 {
                    Err(9)
                } else {
                    Ok(())
                }
            }),
            Err(SplitError::Emit {
                error: 9,
                transfer: 8,
                sent: 1,
                pieces: 3
            })
        );
        assert_eq!(
            tx.next(),
            Some(9),
            "a message that began went out under its number"
        );
    }

    /// The header bytes of the senders of `profile`: a mark, a number, a size,
    /// an offset and a last flag.
    fn tx_header_bytes() -> usize {
        1 + 1 + 2 + 2 + 1
    }

    /// Turned red by a values text allowed to state the last field.
    #[test]
    fn the_last_field_is_the_mechanisms_and_a_values_text_may_not_state_it() {
        let refused = SegmentSender::new(&profile(""), r#"{"end":1}"#, 0, Rollover::Refuse);
        match refused {
            Err(Refusal::Values(e)) => {
                let text = alloc::format!("{e}");
                assert!(text.contains("the last field"), "{text}");
            }
            other => panic!("expected the values refused, got {other:?}"),
        }
    }

    /// What a refusal says, in its words and numbers, and the values texts refused at their
    /// place. Turned red by a word or a number of one changed.
    #[test]
    fn a_refusal_is_said_in_these_words() {
        use crate::e2e_profile::DocError;

        let cases: [(Refusal, &str); 9] = [
            (
                Refusal::Profile(DocError::Invalid {
                    path: String::from("/segments"),
                    reason: String::from("why"),
                }),
                "profile /segments: why",
            ),
            (
                Refusal::Values(DocError::Syntax {
                    offset: 1,
                    expected: "a value",
                }),
                "values not JSON at byte 1: expected a value",
            ),
            (
                Refusal::EmptyMessage,
                "the message is empty: no piece can carry it",
            ),
            (
                Refusal::PastTotalMax {
                    len: 5000,
                    max: 4096,
                },
                "the message is 5000 bytes, past the profile's total_max of 4096",
            ),
            (Refusal::ZeroChunk, "the chunk size is zero"),
            (
                Refusal::ChunkNotSegment {
                    chunk: 5,
                    segment: 4,
                },
                "the chunk size is 5 bytes, and the profile's offsets count segments of 4",
            ),
            (
                Refusal::AreaShort { need: 9, have: 3 },
                "the area is 3 bytes, short of the 9 the largest piece takes",
            ),
            (
                Refusal::DoesNotFit {
                    field: String::from("n"),
                    value: 300,
                    max: 255,
                },
                "the field `n` would hold 300, past the largest value it holds, 255",
            ),
            (
                Refusal::Spent {
                    field: String::from("n"),
                    max: 255,
                },
                "the transfer field `n` has sent its largest value, 255, and this sender does not \
                 restart: no piece is written",
            ),
        ];
        for (refusal, words) in cases {
            assert_eq!(alloc::format!("{refusal}"), words);
        }

        const FREE: &str = concat!(
            r#"{"name":"t","segments":{"fields":["#,
            r#"{"name":"mark","bytes":1,"equals":"0x5A"},"#,
            r#"{"name":"tag","bytes":1},"#,
            r#"{"name":"number","bytes":1},"#,
            r#"{"name":"size","bytes":2},"#,
            r#"{"name":"at","bytes":2}],"#,
            r#""transfer":"number","total":"size","offset":"at","total_max":4096}}"#
        );
        let values: [(&str, &str); 4] = [
            (
                "{}",
                "values /tag: the field `tag` is not stated: every field the profile and the \
                 mechanism do not write needs a value",
            ),
            (
                r#"{"tag":256}"#,
                "values /tag: 0x100 does not fit the field's 1 bytes",
            ),
            (
                r#"{"tag":1,"nope":2}"#,
                "values /nope: the profile has no field called `nope`",
            ),
            (
                r#"{"tag":1,"number":2}"#,
                "values /number: the field `number` is the transfer field, which the sender \
                 numbers: it cannot be stated",
            ),
        ];
        for (text, words) in values {
            match SegmentSender::new(FREE, text, 0, Rollover::Refuse) {
                Err(refusal) => assert_eq!(alloc::format!("{refusal}"), words, "{text}"),
                Ok(_) => panic!("expected {text} refused"),
            }
        }
    }
}
