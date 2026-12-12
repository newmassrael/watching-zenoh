// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The REASSEMBLY of one stream's transfers: the segments of a message larger
//! than one frame, each already judged intact by its own protection, joined
//! into storage the caller lends, with no allocation.
//!
//! `segment_chain` joins the pieces a capture reads, on the heap,
//! for every stream at once. A node that receives a transfer joins one stream
//! per [`Reassembler`], in a fixed area it was given when it was made: what
//! it may hold is decided before the first segment, and no segment can make
//! it hold more (`docs/design/zext-transfer.md`).
//!
//! # A segment
//!
//! A segment states its transfer's number, the message's total length, where
//! its chunk starts in the message, and, when the header has one, whether it
//! is the last ([`Segment`]). Every segment but a transfer's last carries
//! exactly [`TransferShape::segment_bytes`]; the last carries the rest. The
//! offset is in bytes or counts segments, as the shape's [`OffsetUnit`] says;
//! either way it names the segment's index, the index names one bit of the received
//! map, and a duplicate, a gap and the completion are each read from that map
//! in constant time. A segment cut otherwise is refused ([`Refusal`]): the
//! cut is the sender's and the receiver's shared contract, not a guess.
//!
//! # What a segment does
//!
//! A refused segment moves nothing. Otherwise, by the stream's state:
//!
//! * a segment of the transfer being joined is stored ([`Outcome::First`],
//!   [`Outcome::Continuing`], or [`Outcome::Closing`] when it completes the
//!   message), or is a [`Outcome::Duplicate`] of one held, whose bytes are kept
//!   as they first arrived;
//! * a segment of the transfer that completed last, while its message is still
//!   held, is a duplicate too;
//! * a segment of the stream's previous transfer, while another is being joined
//!   or none is, is [`Outcome::Late`]: a straggler that must not end the
//!   transfer after it;
//! * any other number begins a new transfer, ending an open one unjoined
//!   ([`Ending::Superseded`]). A one-segment message is [`Outcome::Whole`].
//!
//! A number may therefore come back only after a transfer in between has
//! completed: in a sequence that counts up, always; with a transfer field of
//! one bit, only when a timeout lets a lost transfer go.
//!
//! # Time
//!
//! The caller passes the instant of every call, in milliseconds on a clock of
//! its own. A transfer is let go unjoined when no segment has been stored for
//! longer than [`TransferTimeouts::silence_ms`] ([`Ending::Silence`]), or when
//! more than [`TransferTimeouts::whole_ms`] has passed since its first segment
//! ([`Ending::Deadline`]); 0 states no limit, as the end-to-end judge's
//! timeout does. A duplicate does not count as progress. A clock that reads
//! earlier than an instant already seen counts as no time passed, as the
//! judge's does.
//!
//! # The joined message
//!
//! The message lies in the lent storage from the segment that completed it
//! until the next transfer begins or the stream is reset: [`Reassembler::message`].

use core::num::NonZeroUsize;

/// What a segment's offset counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OffsetUnit {
    /// Bytes: the offset is where the chunk starts. The default.
    #[default]
    Bytes,
    /// Segments: the offset is the chunk's index, which starts at the index
    /// times [`TransferShape::segment_bytes`].
    Segments,
}

#[cfg(feature = "alloc")]
impl From<crate::segment_profile::OffsetUnit> for OffsetUnit {
    fn from(unit: crate::segment_profile::OffsetUnit) -> Self {
        match unit {
            crate::segment_profile::OffsetUnit::Bytes => Self::Bytes,
            crate::segment_profile::OffsetUnit::Segments => Self::Segments,
        }
    }
}

/// How large a transfer may be and how it is cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferShape {
    /// The longest message, in bytes: the room the joined message takes.
    pub total_max: usize,
    /// The bytes every segment but a transfer's last carries.
    pub segment_bytes: usize,
    /// What a segment's offset counts.
    pub unit: OffsetUnit,
}

/// Why a shape, or the storage lent for it, is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeRefused {
    /// A longest message of 0 bytes.
    NoMessage,
    /// A segment of 0 bytes.
    NoSegment,
    /// The storage the shape takes is more than one object may span.
    TooLarge,
    /// The storage lent is shorter than the shape takes.
    StorageShort {
        /// The bytes the shape takes.
        need: usize,
        /// The bytes lent.
        have: usize,
    },
}

impl TransferShape {
    /// How many segments the longest message is cut into.
    fn segments_max(&self) -> usize {
        self.total_max.div_ceil(self.segment_bytes)
    }

    /// The bytes of the received map: one bit per segment of the longest
    /// message.
    fn marks_bytes(&self) -> usize {
        self.segments_max().div_ceil(8)
    }

    /// The bytes a [`Reassembler`] of this shape is lent: the longest message,
    /// then the received map.
    pub fn storage_size(&self) -> Result<usize, ShapeRefused> {
        if self.total_max == 0 {
            return Err(ShapeRefused::NoMessage);
        }
        if self.segment_bytes == 0 {
            return Err(ShapeRefused::NoSegment);
        }
        self.total_max
            .checked_add(self.marks_bytes())
            .filter(|&bytes| bytes <= isize::MAX as usize)
            .ok_or(ShapeRefused::TooLarge)
    }
}

/// When an open transfer is let go unjoined; 0 states no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TransferTimeouts {
    /// The longest silence after the last segment stored.
    pub silence_ms: u64,
    /// The longest time after the transfer's first segment.
    pub whole_ms: u64,
}

/// One segment, as its header states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment<'a> {
    /// The transfer's number.
    pub transfer: u64,
    /// The message's whole length.
    pub total: u64,
    /// Where the chunk starts in the message, in the shape's [`OffsetUnit`].
    pub offset: u64,
    /// Whether the header says this is the transfer's last segment; `None`
    /// when the header has no such field.
    pub last: Option<bool>,
    /// The bytes the segment carries.
    pub chunk: &'a [u8],
}

/// Why a segment is refused. A refused segment moves nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A total of 0.
    EmptyTotal,
    /// A total longer than the shape's longest message.
    TotalPastMax,
    /// No bytes.
    EmptyChunk,
    /// The chunk ends past the total.
    PastTotal,
    /// The offset is not a whole number of segments.
    Misaligned,
    /// The chunk is not a segment's length: the shape's, or the rest of the
    /// message for the last.
    WrongLength,
    /// The header's last-segment flag disagrees with where the chunk ends.
    EndMarkerDisagrees,
    /// It names a transfer held with another total.
    TotalDisagrees,
}

impl Refusal {
    /// Every refusal, so a document's vocabulary and a test's walk are one
    /// list.
    pub const ALL: [Self; 8] = [
        Self::EmptyTotal,
        Self::TotalPastMax,
        Self::EmptyChunk,
        Self::PastTotal,
        Self::Misaligned,
        Self::WrongLength,
        Self::EndMarkerDisagrees,
        Self::TotalDisagrees,
    ];

    /// The word a machine reads for this refusal.
    pub const fn word(self) -> &'static str {
        match self {
            Self::EmptyTotal => "empty_total",
            Self::TotalPastMax => "total_past_max",
            Self::EmptyChunk => "empty_chunk",
            Self::PastTotal => "past_total",
            Self::Misaligned => "misaligned",
            Self::WrongLength => "wrong_length",
            Self::EndMarkerDisagrees => "end_marker_disagrees",
            Self::TotalDisagrees => "total_disagrees",
        }
    }
}

/// What one segment did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Stored, the first of a transfer, which it did not complete.
    First,
    /// Stored, neither the first nor the one that completed the transfer.
    Continuing,
    /// Stored, and it completed the transfer.
    Closing,
    /// Stored, the first, and the whole message by itself.
    Whole,
    /// A segment already held; `identical`: its bytes are the ones held.
    Duplicate {
        /// Whether its bytes equal those kept.
        identical: bool,
    },
    /// A segment of the stream's previous transfer, no longer held.
    Late,
    /// Refused; nothing moved.
    Refused(Refusal),
}

impl Outcome {
    /// Whether this segment completed a message, which
    /// [`Reassembler::message`] now holds.
    pub const fn completed(self) -> bool {
        matches!(self, Self::Closing | Self::Whole)
    }
}

/// What ended a transfer before it completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// A segment of another transfer began the next one.
    Superseded,
    /// No segment was stored for longer than the silence limit.
    Silence,
    /// The transfer outlived its limit from the first segment.
    Deadline,
    /// The caller reset the stream.
    Reset,
}

impl Ending {
    /// Every ending, so a document's vocabulary and a test's walk are one list.
    pub const ALL: [Self; 4] = [Self::Superseded, Self::Silence, Self::Deadline, Self::Reset];

    /// The word a machine reads for this ending.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Superseded => "superseded",
            Self::Silence => "silence",
            Self::Deadline => "deadline",
            Self::Reset => "reset",
        }
    }
}

/// A transfer let go before it completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    /// Its number.
    pub transfer: u64,
    /// The whole it was joining.
    pub total: usize,
    /// How many of those bytes had arrived.
    pub received: usize,
    /// What ended it.
    pub ending: Ending,
}

/// The answer to one segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receipt {
    /// What the segment did.
    pub outcome: Outcome,
    /// The transfer this call let go: the open one a new transfer superseded,
    /// or one whose time ran out before the segment was looked at.
    pub ended: Option<Ended>,
    /// The segment was stored behind one that lies after it.
    pub out_of_order: bool,
    /// The segments of the open transfer still missing below the furthest one
    /// stored, after this segment; 0 when no transfer is open.
    pub missing: usize,
}

/// Where a stream stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// No transfer open and no message held.
    Idle,
    /// A transfer is being joined.
    Receiving,
    /// The last transfer completed; its message is held.
    Complete,
}

/// What a stream has done since it was made, each count saturating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    /// Transfers completed.
    pub completed: u64,
    /// Open transfers a new one ended.
    pub superseded: u64,
    /// Open transfers a timeout ended.
    pub timed_out: u64,
    /// Open transfers a reset ended.
    pub reset: u64,
    /// Segments already held.
    pub duplicates: u64,
    /// Segments of a previous transfer.
    pub late: u64,
    /// Segments refused.
    pub refused: u64,
}

fn bump(count: &mut u64) {
    *count = count.saturating_add(1);
}

/// A segment placed in its transfer.
#[derive(Debug, Clone, Copy)]
struct Placed {
    total: usize,
    offset: usize,
    index: usize,
    segments: usize,
}

/// The transfer being joined.
#[derive(Debug, Clone, Copy)]
struct Open {
    transfer: u64,
    total: usize,
    segments: usize,
    received: usize,
    bytes: usize,
    /// One past the furthest index stored.
    high: usize,
    first_ms: u64,
    last_ms: u64,
}

impl Open {
    fn ended(&self, ending: Ending) -> Ended {
        Ended {
            transfer: self.transfer,
            total: self.total,
            received: self.bytes,
            ending,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Current {
    Idle,
    Open(Open),
    Complete { transfer: u64, len: usize },
}

/// What storing one segment in the open transfer did.
enum Joined {
    /// Its place lies outside the storage, which `Reassembler::place` admits none of: past the
    /// total the storage was sized for.
    Outside,
    Duplicate {
        identical: bool,
    },
    Stored {
        first: bool,
        out_of_order: bool,
        completed: bool,
    },
}

/// Store `chunk` at its place in `open`. `Reassembler::place` held the
/// offset and length inside the total and the index under the transfer's
/// segment count, which the storage was sized for, so the place is always
/// found.
fn join(
    open: &mut Open,
    buffer: &mut [u8],
    marks: &mut [u8],
    placed: &Placed,
    chunk: &[u8],
    now_ms: u64,
) -> Joined {
    let (byte, bit) = (placed.index / 8, 1u8 << (placed.index % 8));
    let held = buffer
        .get_mut(placed.offset..)
        .and_then(|rest| rest.get_mut(..chunk.len()));
    let (Some(mark), Some(held)) = (marks.get_mut(byte), held) else {
        return Joined::Outside;
    };
    if *mark & bit != 0 {
        return Joined::Duplicate {
            identical: *held == *chunk,
        };
    }
    held.copy_from_slice(chunk);
    *mark |= bit;
    let first = open.received == 0;
    let out_of_order = placed.index < open.high;
    open.high = open.high.max(placed.index + 1);
    open.received += 1;
    open.bytes += chunk.len();
    open.last_ms = open.last_ms.max(now_ms);
    Joined::Stored {
        first,
        out_of_order,
        completed: open.received == open.segments,
    }
}

/// The joining state of one stream, over storage the caller lends.
#[derive(Debug)]
pub struct Reassembler<'s> {
    buffer: &'s mut [u8],
    marks: &'s mut [u8],
    /// The shape's segment size, which `new` refuses as 0.
    segment: NonZeroUsize,
    shape: TransferShape,
    timeouts: TransferTimeouts,
    current: Current,
    /// The number of the transfer before the current one, whose segments are
    /// late while no other transfer has completed since.
    previous: Option<u64>,
    counts: Counts,
}

impl<'s> Reassembler<'s> {
    /// A stream that has seen nothing, over `storage`, which must hold at least
    /// [`TransferShape::storage_size`] bytes; bytes past that are not touched.
    pub fn new(
        storage: &'s mut [u8],
        shape: TransferShape,
        timeouts: TransferTimeouts,
    ) -> Result<Self, ShapeRefused> {
        let need = shape.storage_size()?;
        let have = storage.len();
        let segment = NonZeroUsize::new(shape.segment_bytes).ok_or(ShapeRefused::NoSegment)?;
        let short = ShapeRefused::StorageShort { need, have };
        let (buffer, rest) = storage.split_at_mut_checked(shape.total_max).ok_or(short)?;
        let marks = rest
            .get_mut(..need.saturating_sub(shape.total_max))
            .ok_or(short)?;
        Ok(Self {
            buffer,
            marks,
            segment,
            shape,
            timeouts,
            current: Current::Idle,
            previous: None,
            counts: Counts::default(),
        })
    }

    /// The shape the stream was made with.
    pub fn shape(&self) -> TransferShape {
        self.shape
    }

    /// What the stream has done.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Where the stream stands.
    pub fn phase(&self) -> Phase {
        match self.current {
            Current::Idle => Phase::Idle,
            Current::Open(_) => Phase::Receiving,
            Current::Complete { .. } => Phase::Complete,
        }
    }

    /// The message the last transfer joined and its number, while it is held.
    pub fn message(&self) -> Option<(u64, &[u8])> {
        match self.current {
            Current::Complete { transfer, len } => Some((transfer, self.buffer.get(..len)?)),
            _ => None,
        }
    }

    /// Where `segment` sits in its transfer, or why it sits nowhere.
    fn place(&self, segment: &Segment<'_>) -> Result<Placed, Refusal> {
        if segment.total == 0 {
            return Err(Refusal::EmptyTotal);
        }
        if segment.total > self.shape.total_max as u64 {
            return Err(Refusal::TotalPastMax);
        }
        if segment.chunk.is_empty() {
            return Err(Refusal::EmptyChunk);
        }
        let offset = match self.shape.unit {
            OffsetUnit::Bytes => Some(segment.offset),
            OffsetUnit::Segments => segment.offset.checked_mul(self.shape.segment_bytes as u64),
        };
        let end = offset.and_then(|offset| offset.checked_add(segment.chunk.len() as u64));
        let (Some(offset), Some(end)) = (offset, end) else {
            return Err(Refusal::PastTotal);
        };
        if end > segment.total {
            return Err(Refusal::PastTotal);
        }
        // Both fit a usize now: the total is at most total_max, the offset below it.
        let total = segment.total as usize;
        let offset = offset as usize;
        let size = self.segment;
        if offset % size != 0 {
            return Err(Refusal::Misaligned);
        }
        let index = offset / size;
        // The total is not 0, refused above.
        let segments = total.saturating_sub(1) / size + 1;
        let last = index + 1 == segments;
        let expected = if last { total - offset } else { size.get() };
        if segment.chunk.len() != expected {
            return Err(Refusal::WrongLength);
        }
        if segment.last.is_some_and(|stated| stated != last) {
            return Err(Refusal::EndMarkerDisagrees);
        }
        Ok(Placed {
            total,
            offset,
            index,
            segments,
        })
    }

    /// Let the open transfer go when its time ran out at `now_ms`. The silence
    /// is judged first, so a transfer past both limits ends by silence.
    fn expire(&mut self, now_ms: u64) -> Option<Ended> {
        let Current::Open(open) = self.current else {
            return None;
        };
        let TransferTimeouts {
            silence_ms,
            whole_ms,
        } = self.timeouts;
        let ending = if silence_ms != 0 && now_ms.saturating_sub(open.last_ms) > silence_ms {
            Ending::Silence
        } else if whole_ms != 0 && now_ms.saturating_sub(open.first_ms) > whole_ms {
            Ending::Deadline
        } else {
            return None;
        };
        self.current = Current::Idle;
        self.previous = Some(open.transfer);
        bump(&mut self.counts.timed_out);
        Some(open.ended(ending))
    }

    /// Judge the open transfer's time alone, at `now_ms`, and let it go when it
    /// ran out.
    pub fn poll(&mut self, now_ms: u64) -> Option<Ended> {
        self.expire(now_ms)
    }

    /// Forget every transfer, the held message and the previous number: the
    /// stream is as made, its counts kept. Answers the open transfer, ended.
    pub fn reset(&mut self) -> Option<Ended> {
        let ended = match self.current {
            Current::Open(open) => {
                bump(&mut self.counts.reset);
                Some(open.ended(Ending::Reset))
            }
            _ => None,
        };
        self.current = Current::Idle;
        self.previous = None;
        ended
    }

    /// Take one segment, received at `now_ms`.
    pub fn receive(&mut self, segment: &Segment<'_>, now_ms: u64) -> Receipt {
        let mut receipt = Receipt {
            outcome: Outcome::Late,
            ended: self.expire(now_ms),
            out_of_order: false,
            missing: 0,
        };
        let placed = match self.place(segment) {
            Ok(placed) => placed,
            Err(why) => {
                bump(&mut self.counts.refused);
                receipt.outcome = Outcome::Refused(why);
                return self.with_missing(receipt);
            }
        };
        match self.current {
            Current::Open(open) if open.transfer == segment.transfer => {
                if open.total != placed.total {
                    bump(&mut self.counts.refused);
                    receipt.outcome = Outcome::Refused(Refusal::TotalDisagrees);
                    return self.with_missing(receipt);
                }
            }
            Current::Complete { transfer, len } if transfer == segment.transfer => {
                receipt.outcome = if len != placed.total {
                    bump(&mut self.counts.refused);
                    Outcome::Refused(Refusal::TotalDisagrees)
                } else {
                    bump(&mut self.counts.duplicates);
                    let held = self.buffer.get(placed.offset..).unwrap_or_default();
                    Outcome::Duplicate {
                        identical: held.get(..segment.chunk.len()) == Some(segment.chunk),
                    }
                };
                return receipt;
            }
            Current::Open(_) | Current::Idle if self.previous == Some(segment.transfer) => {
                bump(&mut self.counts.late);
                return self.with_missing(receipt);
            }
            current => {
                match current {
                    Current::Open(open) => {
                        bump(&mut self.counts.superseded);
                        receipt.ended = Some(open.ended(Ending::Superseded));
                        self.previous = Some(open.transfer);
                    }
                    Current::Complete { transfer, .. } => self.previous = Some(transfer),
                    Current::Idle => {}
                }
                let marks = placed.segments.div_ceil(8).min(self.marks.len());
                if let Some(marks) = self.marks.get_mut(..marks) {
                    marks.fill(0);
                }
                self.current = Current::Open(Open {
                    transfer: segment.transfer,
                    total: placed.total,
                    segments: placed.segments,
                    received: 0,
                    bytes: 0,
                    high: 0,
                    first_ms: now_ms,
                    last_ms: now_ms,
                });
            }
        }
        let Current::Open(ref mut open) = self.current else {
            return receipt;
        };
        let joined = join(
            open,
            self.buffer,
            self.marks,
            &placed,
            segment.chunk,
            now_ms,
        );
        let (transfer, total, missing) = (open.transfer, open.total, open.high - open.received);
        match joined {
            Joined::Outside => {
                bump(&mut self.counts.refused);
                receipt.outcome = Outcome::Refused(Refusal::PastTotal);
                receipt.missing = missing;
            }
            Joined::Duplicate { identical } => {
                bump(&mut self.counts.duplicates);
                receipt.outcome = Outcome::Duplicate { identical };
                receipt.missing = missing;
            }
            Joined::Stored {
                first,
                out_of_order,
                completed: true,
            } => {
                receipt.out_of_order = out_of_order;
                receipt.outcome = if first {
                    Outcome::Whole
                } else {
                    Outcome::Closing
                };
                self.current = Current::Complete {
                    transfer,
                    len: total,
                };
                bump(&mut self.counts.completed);
            }
            Joined::Stored {
                first,
                out_of_order,
                completed: false,
            } => {
                receipt.out_of_order = out_of_order;
                receipt.outcome = if first {
                    Outcome::First
                } else {
                    Outcome::Continuing
                };
                receipt.missing = missing;
            }
        }
        receipt
    }

    /// `receipt` with the open transfer's missing count, for an answer that
    /// stored nothing.
    fn with_missing(&self, mut receipt: Receipt) -> Receipt {
        if let Current::Open(open) = self.current {
            receipt.missing = open.high - open.received;
        }
        receipt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Five segments of 8 bytes at most; the received map is one byte.
    const SHAPE: TransferShape = TransferShape {
        total_max: 40,
        segment_bytes: 8,
        unit: OffsetUnit::Bytes,
    };
    const STORAGE: usize = 41;
    const NO_LIMIT: TransferTimeouts = TransferTimeouts {
        silence_ms: 0,
        whole_ms: 0,
    };

    /// A message of 40 bytes that differs from one seed to the next; a test
    /// takes the first `len` of them.
    fn message(seed: u8) -> [u8; 40] {
        let mut bytes = [0u8; 40];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = seed.wrapping_add(i as u8).wrapping_mul(7);
        }
        bytes
    }

    /// Segment `index` of transfer `transfer`, cut from `msg` as a sender cuts it.
    fn seg(transfer: u64, msg: &[u8], index: usize) -> Segment<'_> {
        let offset = index * SHAPE.segment_bytes;
        let end = (offset + SHAPE.segment_bytes).min(msg.len());
        Segment {
            transfer,
            total: msg.len() as u64,
            offset: offset as u64,
            last: None,
            chunk: &msg[offset..end],
        }
    }

    fn outcome(r: &mut Reassembler<'_>, s: &Segment<'_>, now_ms: u64) -> Outcome {
        r.receive(s, now_ms).outcome
    }

    /// Turned red by a received map sized by bytes instead of segments, a
    /// shape of 0 admitted, or a size past an object's span admitted.
    #[test]
    fn the_storage_is_the_message_then_one_bit_per_segment() {
        assert_eq!(SHAPE.storage_size(), Ok(STORAGE));
        let sized = |total_max, segment_bytes| {
            TransferShape {
                total_max,
                segment_bytes,
                unit: OffsetUnit::Bytes,
            }
            .storage_size()
        };
        assert_eq!(sized(64, 8), Ok(65));
        assert_eq!(sized(65, 8), Ok(67));
        assert_eq!(sized(1, 1), Ok(2));
        assert_eq!(sized(4, 100), Ok(5));
        assert_eq!(sized(0, 8), Err(ShapeRefused::NoMessage));
        assert_eq!(sized(8, 0), Err(ShapeRefused::NoSegment));
        assert_eq!(sized(usize::MAX, 1), Err(ShapeRefused::TooLarge));
        let span = isize::MAX as usize;
        assert_eq!(sized(span, span), Err(ShapeRefused::TooLarge));
    }

    /// Turned red by a stream made over less storage than its shape takes, or
    /// by a write past the bytes the shape takes.
    #[test]
    fn short_storage_is_refused_and_bytes_past_the_shape_are_never_written() {
        let mut short = [0u8; STORAGE - 1];
        assert_eq!(
            Reassembler::new(&mut short, SHAPE, NO_LIMIT).err(),
            Some(ShapeRefused::StorageShort {
                need: STORAGE,
                have: STORAGE - 1
            })
        );
        let mut storage = [0xEEu8; STORAGE + 9];
        let msg = message(3);
        {
            let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
            for index in (0..5).rev() {
                r.receive(&seg(1, &msg, index), 0);
            }
            assert_eq!(r.message(), Some((1, &msg[..])));
        }
        assert!(storage[STORAGE..].iter().all(|&b| b == 0xEE));
    }

    /// Turned red by a place word swapped, a completion missed, or a message
    /// handed back at the wrong length.
    #[test]
    fn segments_in_order_join_the_message() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let msg = message(1);
        let msg = &msg[..20];
        assert_eq!(r.phase(), Phase::Idle);
        let first = r.receive(&seg(7, msg, 0), 0);
        assert_eq!(first.outcome, Outcome::First);
        assert_eq!(
            (first.missing, first.out_of_order, first.ended),
            (0, false, None)
        );
        assert_eq!(r.phase(), Phase::Receiving);
        assert_eq!(r.message(), None);
        assert_eq!(outcome(&mut r, &seg(7, msg, 1), 1), Outcome::Continuing);
        let closing = r.receive(&seg(7, msg, 2), 2);
        assert_eq!(closing.outcome, Outcome::Closing);
        assert!(closing.outcome.completed());
        assert_eq!(r.phase(), Phase::Complete);
        assert_eq!(r.message(), Some((7, msg)));
        assert_eq!(r.counts().completed, 1);
    }

    /// Turned red by a one-segment message not completing at once, or a
    /// message of a whole number of segments, or of the longest length, not
    /// completing.
    #[test]
    fn a_whole_an_exact_multiple_and_the_longest_message_complete() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let msg = message(2);
        assert_eq!(outcome(&mut r, &seg(1, &msg[..5], 0), 0), Outcome::Whole);
        assert_eq!(r.message(), Some((1, &msg[..5])));
        assert_eq!(outcome(&mut r, &seg(2, &msg[..16], 0), 0), Outcome::First);
        assert_eq!(outcome(&mut r, &seg(2, &msg[..16], 1), 0), Outcome::Closing);
        assert_eq!(r.message(), Some((2, &msg[..16])));
        for index in 0..4 {
            assert!(!outcome(&mut r, &seg(3, &msg, index), 0).completed());
        }
        assert_eq!(outcome(&mut r, &seg(3, &msg, 4), 0), Outcome::Closing);
        assert_eq!(r.message(), Some((3, &msg[..])));
    }

    /// Turned red by an out-of-order flag measured after the furthest index
    /// moved, or a missing count that counts past the furthest segment.
    #[test]
    fn segments_out_of_order_are_flagged_and_the_gap_is_counted() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let msg = message(4);
        let msg = &msg[..20];
        let a = r.receive(&seg(1, msg, 2), 0);
        assert_eq!(
            (a.outcome, a.out_of_order, a.missing),
            (Outcome::First, false, 2)
        );
        let b = r.receive(&seg(1, msg, 0), 0);
        assert_eq!(
            (b.outcome, b.out_of_order, b.missing),
            (Outcome::Continuing, true, 1)
        );
        let c = r.receive(&seg(1, msg, 1), 0);
        assert_eq!(
            (c.outcome, c.out_of_order, c.missing),
            (Outcome::Closing, true, 0)
        );
        assert_eq!(r.message(), Some((1, msg)));
    }

    /// Every order of four segments, with the first one sent again after the
    /// second, joins the one message. Turned red by any order the map or the
    /// copy gets wrong.
    #[test]
    fn every_order_with_a_duplicate_joins_the_same_message() {
        let msg = message(9);
        let msg = &msg[..30];
        let mut orders = 0;
        for code in 0..256usize {
            let order = [code & 3, (code >> 2) & 3, (code >> 4) & 3, (code >> 6) & 3];
            let distinct = (0..4).all(|i| (0..i).all(|j| order[i] != order[j]));
            if !distinct {
                continue;
            }
            orders += 1;
            let mut storage = [0u8; STORAGE];
            let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
            for (step, &index) in order.iter().enumerate() {
                let got = outcome(&mut r, &seg(5, msg, index), 0);
                assert_eq!(got.completed(), step == 3, "{order:?} step {step}");
                if step == 1 {
                    let again = outcome(&mut r, &seg(5, msg, order[0]), 0);
                    assert_eq!(again, Outcome::Duplicate { identical: true }, "{order:?}");
                }
            }
            assert_eq!(r.message(), Some((5, msg)), "{order:?}");
            assert_eq!(r.counts().duplicates, 1, "{order:?}");
            assert_eq!(r.counts().completed, 1, "{order:?}");
        }
        assert_eq!(orders, 24);
    }

    /// Turned red by a duplicate overwriting the bytes first held, its
    /// bytes not compared, or a duplicate of a completed transfer reopening it.
    #[test]
    fn a_duplicate_keeps_the_first_bytes_and_says_whether_it_differs() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let msg = message(5);
        let msg = &msg[..12];
        assert_eq!(outcome(&mut r, &seg(1, msg, 0), 0), Outcome::First);
        assert_eq!(
            outcome(&mut r, &seg(1, msg, 0), 0),
            Outcome::Duplicate { identical: true }
        );
        let other = [0xA5u8; 8];
        let forged = Segment {
            chunk: &other,
            ..seg(1, msg, 0)
        };
        let receipt = r.receive(&forged, 0);
        assert_eq!(receipt.outcome, Outcome::Duplicate { identical: false });
        assert_eq!(receipt.missing, 0);
        assert_eq!(outcome(&mut r, &seg(1, msg, 1), 0), Outcome::Closing);
        assert_eq!(r.message(), Some((1, msg)));
        assert_eq!(
            outcome(&mut r, &seg(1, msg, 1), 0),
            Outcome::Duplicate { identical: true }
        );
        assert_eq!(
            r.receive(&forged, 0).outcome,
            Outcome::Duplicate { identical: false }
        );
        assert_eq!(r.phase(), Phase::Complete);
        assert_eq!(r.message(), Some((1, msg)));
        let counts = r.counts();
        assert_eq!((counts.duplicates, counts.completed), (4, 1));
    }

    /// A gap that never fills ends by silence, and the segment that would
    /// have filled it is late. Turned red by a limit judged with `>=`, the
    /// received bytes miscounted, or a late segment reopening the transfer.
    #[test]
    fn a_gap_ends_by_silence_and_its_late_segment_moves_nothing() {
        let mut storage = [0u8; STORAGE];
        let limits = TransferTimeouts {
            silence_ms: 100,
            whole_ms: 0,
        };
        let mut r = Reassembler::new(&mut storage, SHAPE, limits).unwrap();
        let msg = message(6);
        let msg = &msg[..20];
        assert_eq!(outcome(&mut r, &seg(4, msg, 0), 0), Outcome::First);
        let gap = r.receive(&seg(4, msg, 2), 10);
        assert_eq!((gap.outcome, gap.missing), (Outcome::Continuing, 1));
        assert_eq!(r.poll(110), None);
        assert_eq!(
            r.poll(111),
            Some(Ended {
                transfer: 4,
                total: 20,
                received: 12,
                ending: Ending::Silence
            })
        );
        assert_eq!(r.phase(), Phase::Idle);
        assert_eq!(r.poll(1_000), None);
        let late = r.receive(&seg(4, msg, 1), 120);
        assert_eq!(
            (late.outcome, late.ended, late.missing),
            (Outcome::Late, None, 0)
        );
        assert_eq!(r.phase(), Phase::Idle);
        let counts = r.counts();
        assert_eq!((counts.timed_out, counts.late, counts.completed), (1, 1, 0));
    }

    /// Turned red by the whole-transfer limit measured from the last segment,
    /// or a limit of 0 read as an immediate timeout.
    #[test]
    fn a_transfer_ends_at_its_deadline_and_zero_states_no_limit() {
        let mut storage = [0u8; STORAGE];
        let limits = TransferTimeouts {
            silence_ms: 0,
            whole_ms: 50,
        };
        let mut r = Reassembler::new(&mut storage, SHAPE, limits).unwrap();
        let msg = message(7);
        let msg = &msg[..20];
        assert_eq!(outcome(&mut r, &seg(2, msg, 0), 0), Outcome::First);
        assert_eq!(outcome(&mut r, &seg(2, msg, 1), 30), Outcome::Continuing);
        assert_eq!(r.poll(50), None);
        let ended = r.poll(51).unwrap();
        assert_eq!((ended.ending, ended.received), (Ending::Deadline, 16));

        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        assert_eq!(outcome(&mut r, &seg(2, msg, 0), 0), Outcome::First);
        assert_eq!(r.poll(u64::MAX), None);
        assert_eq!(r.phase(), Phase::Receiving);
    }

    /// Turned red by the silence judged before the deadline being reversed.
    #[test]
    fn past_both_limits_the_silence_is_named() {
        let mut storage = [0u8; STORAGE];
        let limits = TransferTimeouts {
            silence_ms: 10,
            whole_ms: 10,
        };
        let mut r = Reassembler::new(&mut storage, SHAPE, limits).unwrap();
        let msg = message(8);
        r.receive(&seg(1, &msg[..20], 0), 0);
        assert_eq!(r.poll(11).map(|e| e.ending), Some(Ending::Silence));
    }

    /// A segment that arrives after its transfer's time ran out sees the
    /// transfer ended first. Turned red by the timeout not judged on a
    /// reception, or judged after the segment.
    #[test]
    fn a_reception_after_the_limit_ends_the_transfer_before_it_is_judged() {
        let mut storage = [0u8; STORAGE];
        let limits = TransferTimeouts {
            silence_ms: 100,
            whole_ms: 0,
        };
        let mut r = Reassembler::new(&mut storage, SHAPE, limits).unwrap();
        let msg = message(10);
        let msg = &msg[..20];
        r.receive(&seg(1, msg, 0), 0);
        let next = r.receive(&seg(2, msg, 0), 500);
        assert_eq!(next.outcome, Outcome::First);
        assert_eq!(
            next.ended.map(|e| (e.transfer, e.ending)),
            Some((1, Ending::Silence))
        );
        let counts = r.counts();
        assert_eq!((counts.timed_out, counts.superseded), (1, 0));
        let same = r.receive(&seg(2, msg, 1), 700);
        assert_eq!(same.outcome, Outcome::Late);
        assert_eq!(
            same.ended.map(|e| (e.transfer, e.ending)),
            Some((2, Ending::Silence))
        );
    }

    /// Turned red by a clock that steps back moving the silence's start back,
    /// or a duplicate counted as progress.
    #[test]
    fn a_clock_stepping_back_and_a_duplicate_move_no_deadline() {
        let mut storage = [0u8; STORAGE];
        let limits = TransferTimeouts {
            silence_ms: 100,
            whole_ms: 0,
        };
        let mut r = Reassembler::new(&mut storage, SHAPE, limits).unwrap();
        let msg = message(11);
        let msg = &msg[..30];
        r.receive(&seg(1, msg, 0), 1_000);
        assert_eq!(r.poll(10), None);
        assert_eq!(outcome(&mut r, &seg(1, msg, 1), 500), Outcome::Continuing);
        assert_eq!(r.poll(1_100), None);
        assert_eq!(r.poll(1_101).map(|e| e.ending), Some(Ending::Silence));

        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, limits).unwrap();
        r.receive(&seg(1, msg, 0), 0);
        assert_eq!(
            outcome(&mut r, &seg(1, msg, 0), 90),
            Outcome::Duplicate { identical: true }
        );
        assert_eq!(r.poll(101).map(|e| e.ending), Some(Ending::Silence));
    }

    /// A new number ends the open transfer, and a straggler of the ended one
    /// does not end the new one. Turned red by a late segment superseding, or
    /// the superseded transfer not named.
    #[test]
    fn a_new_transfer_supersedes_and_a_straggler_is_late() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let old = message(12);
        let old = &old[..20];
        let new = message(13);
        let new = &new[..20];
        r.receive(&seg(1, old, 0), 0);
        let next = r.receive(&seg(2, new, 0), 0);
        assert_eq!(next.outcome, Outcome::First);
        assert_eq!(
            next.ended,
            Some(Ended {
                transfer: 1,
                total: 20,
                received: 8,
                ending: Ending::Superseded
            })
        );
        assert_eq!(outcome(&mut r, &seg(1, old, 1), 0), Outcome::Late);
        assert_eq!(outcome(&mut r, &seg(2, new, 1), 0), Outcome::Continuing);
        assert_eq!(outcome(&mut r, &seg(2, new, 2), 0), Outcome::Closing);
        assert_eq!(r.message(), Some((2, new)));
        let counts = r.counts();
        assert_eq!(
            (counts.superseded, counts.late, counts.completed),
            (1, 1, 1)
        );
    }

    /// A straggler of a completed transfer is late while the next one is
    /// open, and the map of the completed one does not leak into the next.
    /// Turned red by the map not cleared when a transfer begins.
    #[test]
    fn the_next_transfer_starts_from_an_empty_map() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let a = message(14);
        let a = &a[..20];
        let b = message(15);
        let b = &b[..20];
        for index in 0..3 {
            r.receive(&seg(1, a, index), 0);
        }
        assert_eq!(r.message(), Some((1, a)));
        assert_eq!(outcome(&mut r, &seg(2, b, 0), 0), Outcome::First);
        assert_eq!(r.message(), None);
        assert_eq!(outcome(&mut r, &seg(1, a, 2), 0), Outcome::Late);
        assert_eq!(outcome(&mut r, &seg(2, b, 1), 0), Outcome::Continuing);
        assert_eq!(outcome(&mut r, &seg(2, b, 2), 0), Outcome::Closing);
        assert_eq!(r.message(), Some((2, b)));
    }

    /// With a transfer field of one bit the numbers alternate: a number
    /// comes back once the transfer after it completed. Turned red by the
    /// previous number refused after a completion.
    #[test]
    fn a_number_comes_back_after_a_transfer_in_between_completed() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let msg = message(16);
        for (n, transfer) in [0u64, 1, 0, 1].into_iter().enumerate() {
            let one = &msg[n..n + 4];
            assert_eq!(outcome(&mut r, &seg(transfer, one, 0), 0), Outcome::Whole);
            assert_eq!(r.message(), Some((transfer, one)));
        }
        assert_eq!(r.counts().completed, 4);
    }

    /// Each malformed segment is refused by its own word and moves nothing:
    /// the open transfer still completes with the bytes it held. Turned red
    /// by any check removed or reordered so that another word answers.
    #[test]
    fn each_refusal_is_named_and_moves_nothing() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let msg = message(17);
        let msg = &msg[..20];
        assert_eq!(outcome(&mut r, &seg(1, msg, 0), 0), Outcome::First);
        let eight = [0x5Au8; 8];
        let cases: [(Segment<'_>, Refusal); 11] = [
            (
                Segment {
                    total: 0,
                    ..seg(1, msg, 1)
                },
                Refusal::EmptyTotal,
            ),
            (
                Segment {
                    total: 41,
                    ..seg(1, msg, 1)
                },
                Refusal::TotalPastMax,
            ),
            (
                Segment {
                    chunk: &[],
                    ..seg(1, msg, 1)
                },
                Refusal::EmptyChunk,
            ),
            (
                Segment {
                    offset: 16,
                    chunk: &eight,
                    ..seg(1, msg, 1)
                },
                Refusal::PastTotal,
            ),
            (
                Segment {
                    offset: u64::MAX,
                    ..seg(1, msg, 1)
                },
                Refusal::PastTotal,
            ),
            (
                Segment {
                    offset: 4,
                    ..seg(1, msg, 1)
                },
                Refusal::Misaligned,
            ),
            (
                Segment {
                    chunk: &eight[..4],
                    ..seg(1, msg, 1)
                },
                Refusal::WrongLength,
            ),
            (
                Segment {
                    chunk: &eight[..3],
                    ..seg(1, msg, 2)
                },
                Refusal::WrongLength,
            ),
            (
                Segment {
                    last: Some(true),
                    ..seg(1, msg, 1)
                },
                Refusal::EndMarkerDisagrees,
            ),
            (
                Segment {
                    last: Some(false),
                    ..seg(1, msg, 2)
                },
                Refusal::EndMarkerDisagrees,
            ),
            (
                Segment {
                    total: 24,
                    ..seg(1, msg, 1)
                },
                Refusal::TotalDisagrees,
            ),
        ];
        for (n, (segment, why)) in cases.iter().enumerate() {
            let receipt = r.receive(segment, 0);
            assert_eq!(receipt.outcome, Outcome::Refused(*why), "case {n}");
            assert_eq!((receipt.missing, receipt.ended), (0, None), "case {n}");
            assert_eq!(r.phase(), Phase::Receiving, "case {n}");
        }
        assert_eq!(r.counts().refused, cases.len() as u64);
        assert_eq!(outcome(&mut r, &seg(1, msg, 1), 0), Outcome::Continuing);
        let last = Segment {
            last: Some(true),
            ..seg(1, msg, 2)
        };
        assert_eq!(outcome(&mut r, &last, 0), Outcome::Closing);
        assert_eq!(r.message(), Some((1, msg)));
        let disagreeing = Segment {
            total: 24,
            ..seg(1, msg, 1)
        };
        assert_eq!(
            outcome(&mut r, &disagreeing, 0),
            Outcome::Refused(Refusal::TotalDisagrees)
        );
        assert_eq!(r.message(), Some((1, msg)));
        let counts = r.counts();
        assert_eq!((counts.duplicates, counts.completed), (0, 1));
    }

    /// A message longer than the storage was lent for is refused before a
    /// byte is written, however the segment is cut. Turned red by a total
    /// compared after it is narrowed to the storage.
    #[test]
    fn a_message_longer_than_the_storage_is_refused() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let msg = message(18);
        for total in [41u64, 48, u64::MAX] {
            let segment = Segment {
                transfer: 1,
                total,
                offset: 0,
                last: None,
                chunk: &msg[..8],
            };
            assert_eq!(
                outcome(&mut r, &segment, 0),
                Outcome::Refused(Refusal::TotalPastMax)
            );
        }
        assert_eq!(r.phase(), Phase::Idle);
        assert_eq!(r.counts().refused, 3);
    }

    /// Turned red by a reset that keeps the previous number, so the same
    /// transfer sent again would be late, or that leaves a message held.
    #[test]
    fn a_reset_ends_the_open_transfer_and_forgets_the_previous_number() {
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, SHAPE, NO_LIMIT).unwrap();
        let msg = message(19);
        let msg = &msg[..20];
        r.receive(&seg(3, msg, 0), 0);
        let ended = r.reset().unwrap();
        assert_eq!(
            (ended.transfer, ended.ending, ended.received),
            (3, Ending::Reset, 8)
        );
        assert_eq!(r.phase(), Phase::Idle);
        assert_eq!(outcome(&mut r, &seg(3, msg, 1), 0), Outcome::First);
        assert_eq!(outcome(&mut r, &seg(3, msg, 0), 0), Outcome::Continuing);
        assert_eq!(outcome(&mut r, &seg(3, msg, 2), 0), Outcome::Closing);
        assert_eq!(r.reset(), None);
        assert_eq!(r.message(), None);
        assert_eq!(r.counts().reset, 1);
    }

    /// Every word is its own. Turned red by two variants given one word.
    #[test]
    fn the_words_are_distinct() {
        for (i, a) in Refusal::ALL.iter().enumerate() {
            for b in &Refusal::ALL[..i] {
                assert_ne!(a.word(), b.word());
            }
        }
        for (i, a) in Ending::ALL.iter().enumerate() {
            for b in &Ending::ALL[..i] {
                assert_ne!(a.word(), b.word());
            }
        }
    }
    /// Under a shape whose offsets count segments, a segment's offset is its
    /// index. Turned red by an index read as a byte offset, or an index whose
    /// scaling overflows wrapping onto a place in the message.
    #[test]
    fn an_offset_that_counts_segments_is_scaled_by_the_segment_size() {
        let shape = TransferShape {
            unit: OffsetUnit::Segments,
            ..SHAPE
        };
        let mut storage = [0u8; STORAGE];
        let mut r = Reassembler::new(&mut storage, shape, NO_LIMIT).unwrap();
        let msg = message(20);
        let msg = &msg[..20];
        let indexed = |index: usize| Segment {
            offset: index as u64,
            ..seg(4, msg, index)
        };
        for index in [3u64, u64::MAX, u64::MAX / 8 + 1] {
            let segment = Segment {
                offset: index,
                ..seg(4, msg, 0)
            };
            assert_eq!(
                outcome(&mut r, &segment, 0),
                Outcome::Refused(Refusal::PastTotal),
                "index {index}"
            );
        }
        assert_eq!(outcome(&mut r, &indexed(2), 0), Outcome::First);
        assert_eq!(outcome(&mut r, &indexed(0), 0), Outcome::Continuing);
        assert_eq!(outcome(&mut r, &indexed(1), 0), Outcome::Closing);
        assert_eq!(r.message(), Some((4, msg)));
        assert_eq!(OffsetUnit::default(), OffsetUnit::Bytes);
    }

    /// A place past the storage or a mark past the map is not joined and moves nothing, though
    /// `Reassembler::place` admits neither. Turned red by `join` storing or marking outside
    /// what it was lent.
    #[test]
    fn a_place_outside_the_storage_is_not_joined() {
        let mut open = Open {
            transfer: 1,
            total: 8,
            segments: 1,
            received: 0,
            bytes: 0,
            high: 0,
            first_ms: 0,
            last_ms: 0,
        };
        let (mut buffer, mut marks) = ([0u8; 8], [0u8; 1]);
        let placed = |offset, index| Placed {
            total: 8,
            offset,
            index,
            segments: 1,
        };
        let joined = join(
            &mut open,
            &mut buffer,
            &mut marks,
            &placed(4, 0),
            b"abcdefgh",
            0,
        );
        assert!(matches!(joined, Joined::Outside));
        let joined = join(&mut open, &mut buffer, &mut marks, &placed(0, 8), b"ab", 0);
        assert!(matches!(joined, Joined::Outside));
        assert_eq!((buffer, marks, open.received), ([0; 8], [0], 0));
        let joined = join(
            &mut open,
            &mut buffer,
            &mut marks,
            &placed(0, 0),
            b"abcdefgh",
            5,
        );
        assert!(matches!(
            joined,
            Joined::Stored {
                completed: true,
                ..
            }
        ));
        assert_eq!((&buffer, marks, open.received), (b"abcdefgh", [1], 1));
    }
}
