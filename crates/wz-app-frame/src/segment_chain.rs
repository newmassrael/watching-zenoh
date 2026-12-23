// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The JOINING STATE of application-level pieces: one transfer per stream, a
//! verdict per piece.
//!
//! [`crate::segment_profile`] reads one payload as a piece and
//! [`crate::segment_sender`] writes them. Which pieces make one message is
//! decided here, for a reader that tells every piece apart: a capture's. A
//! subscriber, which needs only the messages, joins them in
//! `replay_pieces`:
//!
//! * a STREAM is the sender (the list the sample travelled and its direction
//!   there), the key it was published on (the resolved key expression, or the
//!   id and suffix of a reference a reader cannot resolve), what carried it
//!   ([`Carrier`]: a published sample, or the replies to one query) and the
//!   values of the profile's `stream` fields;
//! * a TRANSFER is one message of a stream, numbered by the profile's
//!   `transfer` field. A piece with a new number ends the stream's previous
//!   transfer, whether or not it was joined, and starts the next.
//!
//! # A verdict per piece
//!
//! Every piece is answered, whether or not it joins anything ([`Verdict`]): its
//! CRC, why it cannot be placed (when it cannot), its place in its transfer
//! (the first seen, one in between, the one that completed it, one that alone
//! was the whole, or one that came after the transfer completed), the byte
//! ranges of the whole still missing below the furthest byte received, whether
//! it arrived behind a piece that lies after it, whether it overlaps bytes
//! already received, and the transfers it ended unjoined. A piece whose CRC is
//! wrong or that cannot be placed joins nothing and moves no state: what it
//! claims cannot be trusted.
//!
//! # The joined message
//!
//! The piece that completes a transfer carries the whole message, joined in
//! the order of the offsets the pieces state; where two pieces overlap, the
//! first to arrive wins, because a later copy of bytes already held proves
//! nothing a reader can check. A transfer that never completes yields no
//! message: a partial whole is not a message, and a reader that wants its
//! pieces has them, each with its own verdict.
//!
//! # One joining, whatever placed the piece
//!
//! [`SegmentLedger::receive`] places a piece by a segment profile and
//! [`SegmentLedger::join`] joins a [`Part`] already placed, by whatever told
//! where it stands. A part need not say how long its whole is: a transfer whose
//! length nobody has told yet grows with what arrives, and the part that is its
//! last says where it ends.
//!
//! # What is held, and the bound on it
//!
//! A transfer being joined holds its whole message (at most the profile's
//! `total_max`). The bytes every open transfer holds together are bounded by
//! [`MAX_OPEN_BYTES`], or by the bound a ledger is made with: a transfer that
//! would cross it first ends the least recently fed open transfers, each
//! counted in [`SegmentLedger::evicted`] and named on the piece that caused it,
//! so a stream of abandoned transfers cannot make the reader hold them all.
//!
//! # A query's replies end with its final
//!
//! The replies to one query are a stream that its final closes for good:
//! nothing after it answers that query. [`SegmentLedger::close`] lets go of the
//! query's streams there. A completed transfer leaves without a word; one still
//! open can no longer complete, so it is ended and named ([`Ending::Closed`]),
//! as a transfer the bound ends is. Without this a reader of many queries would
//! keep one stream per query for good, and the bound, which counts held bytes,
//! never reclaims a completed one.
//!
//! # Order
//!
//! Pieces are joined in the order they are handed in. A reader that walks its
//! input more than once keeps the verdicts by where each piece came from
//! itself (the capture crate's field walker does), so a piece read again joins
//! nothing a second time.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_session_core::sorted_vec::SortedVecMap;

use crate::segment_profile::{self, CrcReading, Misplaced, Piece, SegmentProfile};

/// The most bytes every open transfer together may hold.
pub const MAX_OPEN_BYTES: usize = 256 * 1024 * 1024;

/// The key a stream was published on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyRef {
    /// The key expression, resolved.
    Resolved(String),
    /// A reference a reader cannot resolve: the id, and the suffix the
    /// reference wrote after it.
    Unresolved {
        /// The numeric id.
        id: u64,
        /// The suffix, verbatim.
        suffix: Option<Box<str>>,
    },
}

/// What carried a piece: a sample published on its key, or a reply to one
/// query.
///
/// Part of the stream and not a detail of it, because the two are not one
/// sequence. A responder that answers a query with pieces numbers those
/// transfers apart from the ones it publishes live, so a reply's transfer can
/// carry the number of a live one on the same key without being the same
/// message, and the replies to two queries are two streams for the same
/// reason. Joined into one, a reply piece would end the live transfer it
/// interleaves with, or be joined into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Carrier {
    /// A `Push` carrying a `put`: a sample published on its key.
    Push,
    /// A `Reply` carrying a `put`, inside a `Response`.
    Reply {
        /// The request id the `Response` echoes, which names the query it
        /// answers on the direction it travelled.
        request: u64,
    },
}

/// Which stream of transfers a piece belongs to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct StreamKey {
    /// The list the piece travelled.
    pub list: usize,
    /// Its direction on that list (`true` from the low end), when known.
    pub from_low: Option<bool>,
    /// The key it was published on.
    pub key: KeyRef,
    /// What carried it: the live stream of the key, or the replies to one
    /// query.
    pub carrier: Carrier,
    /// The values of the profile's `stream` fields, in the profile's order.
    pub stream: Vec<u64>,
}

/// Where a piece sits in its transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The first piece of the transfer seen, and not the last.
    First,
    /// Neither the first seen nor the one that completed the transfer.
    Continuing,
    /// The piece that completed the transfer.
    Closing,
    /// The first piece seen, and it completed the transfer by itself.
    Whole,
    /// A piece of a transfer that had already completed.
    AfterClosing,
}

impl Place {
    /// Every place, so a document's vocabulary and a test's walk are one list.
    pub const ALL: [Self; 5] = [
        Self::First,
        Self::Continuing,
        Self::Closing,
        Self::Whole,
        Self::AfterClosing,
    ];

    /// The word a machine reads for this place.
    pub const fn word(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Continuing => "continuing",
            Self::Closing => "closing",
            Self::Whole => "whole",
            Self::AfterClosing => "after_closing",
        }
    }
}

/// Why a piece is not part of any transfer, though it is a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unjoined {
    /// Its CRC does not match.
    CrcMismatch,
    /// It cannot be placed in the whole it claims.
    Misplaced(Misplaced),
    /// It names the transfer being joined and a different total from the one
    /// that transfer began with.
    TotalDisagrees,
}

impl Unjoined {
    /// Every reason, so a document's vocabulary and a test's walk are one list.
    pub const ALL: [Self; 6] = [
        Self::CrcMismatch,
        Self::Misplaced(Misplaced::EmptyTotal),
        Self::Misplaced(Misplaced::TotalPastMax),
        Self::Misplaced(Misplaced::EmptyChunk),
        Self::Misplaced(Misplaced::PastTotal),
        Self::TotalDisagrees,
    ];

    /// The word a machine reads for this reason.
    pub const fn word(self) -> &'static str {
        match self {
            Self::CrcMismatch => "crc_mismatch",
            Self::Misplaced(m) => m.word(),
            Self::TotalDisagrees => "total_disagrees",
        }
    }
}

/// What ended a transfer before it completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// Its stream began another transfer: the word a fragment chain that a
    /// new chain on its key ended is told by.
    Superseded,
    /// The bound on held bytes ended it to make room.
    Evicted,
    /// The final of the query it answered: the responder is done with that
    /// query, so no piece will complete it.
    Closed,
}

impl Ending {
    /// Every ending, so a document's vocabulary and a test's walk are one list.
    pub const ALL: [Self; 3] = [Self::Superseded, Self::Evicted, Self::Closed];

    /// The word a machine reads for this ending.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Superseded => "superseded",
            Self::Evicted => "evicted",
            Self::Closed => "closed",
        }
    }
}

/// A transfer ended before it completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    /// Its number.
    pub transfer: u64,
    /// The whole it was joining; `None` where nothing had told its length.
    pub total: Option<u64>,
    /// How many of those bytes had arrived.
    pub received: u64,
    /// What ended it.
    pub ending: Ending,
}

impl Ended {
    /// Whether the bound on held bytes ended it: the boolean the documents
    /// wrote before they named the ending.
    pub fn evicted(&self) -> bool {
        self.ending == Ending::Evicted
    }
}

/// What the ledger made of one piece. It reads as what joining the piece did
/// (`Deref` to [`Taken`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// The value of every header field, in the profile's order.
    pub values: Vec<u64>,
    /// How many bytes the chunk has.
    pub chunk_bytes: usize,
    /// What the CRC said, when the profile has one.
    pub crc: Option<CrcReading>,
    /// What joining it did.
    pub taken: Taken,
}

impl core::ops::Deref for Verdict {
    type Target = Taken;

    fn deref(&self) -> &Taken {
        &self.taken
    }
}

/// One chunk placed in the whole it is a part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part<'p> {
    /// The number of the transfer it is of: another number than the one its
    /// stream is joining begins the next.
    pub transfer: u64,
    /// The whole's length, where it is told.
    pub total: Option<u64>,
    /// Where the chunk starts in the whole, in bytes.
    pub offset: u64,
    /// Whether the whole ends where the chunk does.
    pub last: bool,
    /// The bytes it carries.
    pub chunk: &'p [u8],
}

/// What joining one part did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Taken {
    /// Why the piece joins no transfer, or `None` when it joins one.
    pub unjoined: Option<Unjoined>,
    /// Its place in its transfer, when it joins one.
    pub place: Option<Place>,
    /// Which part began the transfer it joins, this one or an earlier: its
    /// place, from 1, among the parts handed to [`SegmentLedger::join`]. No other transfer
    /// of the ledger has the same, whatever number it has, so it names the
    /// transfer where a number used again does not.
    pub begun: Option<u64>,
    /// The ranges `[from, to)` of the whole still missing below the furthest
    /// byte the transfer has received, after this piece; empty when it joins
    /// none.
    pub missing: Vec<(u64, u64)>,
    /// Whether it starts before the furthest byte already received, without
    /// overlapping what was received.
    pub out_of_order: bool,
    /// Whether it overlaps bytes the transfer had already received.
    pub overlap: bool,
    /// The transfers this piece ended before they completed: its stream's
    /// previous one, and any the bound on held bytes ended to make room.
    pub ended: Vec<Ended>,
    /// The whole message, on the piece that completed its transfer. Shared,
    /// not copied, between the verdict a reader hands on and one it keeps,
    /// and `Arc` because a live handle that holds the ledger is sent between
    /// threads.
    pub joined: Option<Arc<[u8]>>,
}

/// One transfer of a stream.
#[derive(Debug, Clone)]
struct Transfer {
    number: u64,
    /// The whole's length, once told.
    total: Option<u64>,
    /// The whole being joined, as far as its length is known; empty once
    /// completed (the message went out on the completing piece).
    buffer: Vec<u8>,
    /// The ranges received, sorted and disjoint.
    have: Vec<(u64, u64)>,
    /// The furthest byte received.
    high: u64,
    completed: bool,
    /// The part that began it, by the ledger's own count.
    begun: u64,
    /// When it was last fed, by the ledger's own count, for eviction.
    touched: u64,
}

impl Transfer {
    fn received(&self) -> u64 {
        self.have.iter().map(|(a, b)| b - a).sum()
    }

    /// The gaps of `[0, high)` not yet received.
    fn missing(&self) -> Vec<(u64, u64)> {
        let mut out = Vec::new();
        let mut at = 0u64;
        for &(a, b) in &self.have {
            if a > at {
                out.push((at, a));
            }
            at = at.max(b);
        }
        if at < self.high {
            out.push((at, self.high));
        }
        out
    }

    /// Take `chunk` at `from`, copying only into bytes not yet received, and
    /// answer whether any of it had been.
    fn take(&mut self, from: u64, chunk: &[u8]) -> bool {
        let to = from + chunk.len() as u64;
        let mut overlap = false;
        let mut at = from;
        let mut fresh: Vec<(u64, u64)> = Vec::new();
        for &(a, b) in &self.have {
            if b <= at || a >= to {
                continue;
            }
            overlap = true;
            if a > at {
                fresh.push((at, a));
            }
            at = at.max(b);
        }
        if at < to {
            fresh.push((at, to));
        }
        // The buffer was grown to hold the chunk's end before it is taken.
        for &(a, b) in &fresh {
            let (sa, sb) = ((a - from) as usize, (b - from) as usize);
            let source = chunk.get(sa..sb).unwrap_or_default();
            let held = self.buffer.get_mut(a as usize..);
            if let Some(held) = held.and_then(|rest| rest.get_mut(..source.len())) {
                held.copy_from_slice(source);
            }
        }
        self.have = merge_ranges(&self.have, &fresh);
        self.high = self.high.max(to);
        overlap
    }

    fn complete(&self) -> bool {
        self.total
            .is_some_and(|total| self.have.as_slice() == [(0, total)])
    }

    /// Whether a part that ends at `end` and tells `total` can be of this
    /// transfer, `last` being whether the whole ends there too.
    fn agrees(&self, total: Option<u64>, end: u64, last: bool) -> bool {
        match (self.total, total) {
            (Some(known), Some(told)) if known != told => false,
            (None, None) => true,
            (known, told) => known
                .or(told)
                .is_none_or(|total| self.high <= total && end <= total && (!last || end == total)),
        }
    }

    /// Out of line: a transfer superseded, evicted and closed is each told by
    /// it, and each inlined copy carried the sum of the received ranges.
    #[inline(never)]
    fn ended(&self, ending: Ending) -> Ended {
        Ended {
            transfer: self.number,
            total: self.total,
            received: self.received(),
            ending,
        }
    }
}

/// `have` and `fresh`, each sorted and disjoint, as one sorted list with the
/// ranges that touch joined. Both are already in order, so one ordered merge
/// does what a general sort of their union would, without carrying a sort.
fn merge_ranges(have: &[(u64, u64)], fresh: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(have.len() + fresh.len());
    let mut have = have.iter().copied().peekable();
    let mut fresh = fresh.iter().copied().peekable();
    loop {
        let next = match (have.peek(), fresh.peek()) {
            (Some(held), Some(new)) if held <= new => have.next(),
            (_, Some(_)) => fresh.next(),
            (Some(_), None) => have.next(),
            (None, None) => None,
        };
        let Some((a, b)) = next else {
            break;
        };
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

/// The joining state: a transfer per stream seen.
///
/// `Clone` because a fold kept between calls is (the capture crate's values
/// door keeps one in its fold, beside the payloads that fold already holds by
/// value).
#[derive(Debug, Clone)]
pub struct SegmentLedger {
    streams: SortedVecMap<StreamKey, Transfer>,
    /// The most bytes the open transfers may hold together.
    bound: usize,
    /// The bytes every open transfer holds together.
    held: usize,
    /// How many open transfers the bound on held bytes ended.
    evicted: usize,
    /// The ledger's own clock, one tick per piece.
    clock: u64,
}

impl Default for SegmentLedger {
    fn default() -> Self {
        Self::with_bound(MAX_OPEN_BYTES)
    }
}

impl SegmentLedger {
    /// A ledger that has seen nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// A ledger whose open transfers may hold at most `bound` bytes together,
    /// instead of [`MAX_OPEN_BYTES`].
    pub fn with_bound(bound: usize) -> Self {
        Self {
            streams: SortedVecMap::new(),
            bound,
            held: 0,
            evicted: 0,
            clock: 0,
        }
    }

    /// How many open transfers the bound on held bytes ended.
    pub fn evicted(&self) -> usize {
        self.evicted
    }

    /// The bytes the open transfers hold.
    pub fn held(&self) -> usize {
        self.held
    }

    /// Join one payload `profile` recognised as a piece, published on `key`,
    /// carried by `carrier` and travelling `list` in the direction `from_low`
    /// says.
    pub fn receive(
        &mut self,
        profile: &SegmentProfile,
        piece: &Piece<'_>,
        list: usize,
        from_low: Option<bool>,
        key: KeyRef,
        carrier: Carrier,
    ) -> Verdict {
        let unjoined = |why| Taken {
            unjoined: Some(why),
            ..Taken::default()
        };
        let taken = if piece.crc.is_some_and(|c| !c.matches()) {
            unjoined(Unjoined::CrcMismatch)
        } else {
            match segment_profile::place(profile, piece) {
                Err(why) => unjoined(Unjoined::Misplaced(why)),
                Ok((total, offset)) => {
                    // A piece of the profile has a value for each of its fields.
                    let value = |i: usize| piece.values.get(i).copied().unwrap_or_default();
                    let stream = profile.stream().iter().map(|&i| value(i)).collect();
                    self.join(
                        StreamKey {
                            list,
                            from_low,
                            key,
                            carrier,
                            stream,
                        },
                        &Part {
                            transfer: value(profile.transfer()),
                            total: Some(total),
                            offset,
                            last: false,
                            chunk: piece.chunk,
                        },
                    )
                }
            }
        };
        Verdict {
            values: piece.values.clone(),
            chunk_bytes: piece.chunk.len(),
            crc: piece.crc,
            taken,
        }
    }

    /// Join one part, placed, of a transfer of `stream`.
    ///
    /// What places a part holds where it ends to the largest whole its
    /// description admits: the bytes a transfer holds follow from that.
    pub fn join(&mut self, stream: StreamKey, part: &Part<'_>) -> Taken {
        self.clock += 1;
        let mut taken = Taken::default();
        let end = part.offset + part.chunk.len() as u64;
        let total = part.total.or(part.last.then_some(end));
        // The bytes the transfer is to hold after this part.
        let need = total.unwrap_or(end) as usize;
        let grows = match self.streams.get_mut(&stream) {
            Some(current) if current.number == part.transfer => {
                if !current.agrees(total, end, part.last) {
                    taken.unjoined = Some(Unjoined::TotalDisagrees);
                    return taken;
                }
                current.total = current.total.or(total);
                current.touched = self.clock;
                taken.begun = Some(current.begun);
                if current.completed {
                    taken.place = Some(Place::AfterClosing);
                    taken.overlap = true;
                    return taken;
                }
                need.saturating_sub(current.buffer.len())
            }
            current => {
                if total.is_some_and(|total| end > total || (part.last && end != total)) {
                    taken.unjoined = Some(Unjoined::TotalDisagrees);
                    return taken;
                }
                // A new transfer: the stream's previous one ends here.
                if current.is_some() {
                    taken.ended.extend(self.let_go(&stream, Ending::Superseded));
                }
                need
            }
        };
        if grows > 0 {
            self.make_room(grows, &mut taken.ended);
            self.held += grows;
        }
        let touched = self.clock;
        let made = self.streams.get_or_insert_with(stream, || Transfer {
            number: part.transfer,
            total,
            buffer: Vec::new(),
            have: Vec::new(),
            high: 0,
            completed: false,
            begun: touched,
            touched,
        });
        // Always there: the entry was found or has just been made.
        let Some(transfer) = made else {
            return taken;
        };
        taken.begun = Some(transfer.begun);
        let holds = transfer.buffer.len() + grows;
        transfer.buffer.resize(holds, 0);
        let first = transfer.have.is_empty();
        // Behind the furthest byte already received: a piece a later one
        // overtook. Measured before this piece moves it.
        let behind = part.offset < transfer.high;
        taken.overlap = transfer.take(part.offset, part.chunk);
        taken.out_of_order = behind && !taken.overlap;
        taken.missing = transfer.missing();
        if transfer.complete() {
            let joined: Arc<[u8]> = Arc::from(core::mem::take(&mut transfer.buffer));
            transfer.completed = true;
            self.held -= joined.len();
            taken.joined = Some(joined);
            taken.place = Some(if first { Place::Whole } else { Place::Closing });
        } else {
            taken.place = Some(if first {
                Place::First
            } else {
                Place::Continuing
            });
        }
        taken
    }

    /// Let go of every stream of the replies to the query `request` that
    /// travelled `list` in the direction `from_low` says: the query's final
    /// came that way, and nothing after it answers the query. Answers the
    /// transfers that were still open, ended ([`Ending::Closed`]); a completed
    /// one leaves without a word, its message already given.
    pub fn close(&mut self, list: usize, from_low: Option<bool>, request: u64) -> Vec<Ended> {
        let carrier = Carrier::Reply { request };
        let gone: Vec<StreamKey> = self
            .streams
            .keys()
            .filter(|k| k.list == list && k.from_low == from_low && k.carrier == carrier)
            .cloned()
            .collect();
        let mut ended = Vec::new();
        for key in gone {
            ended.extend(self.let_go(&key, Ending::Closed));
        }
        ended
    }

    /// Let go of `stream`, and answer the transfer it was joining, ended by
    /// `ending`; a completed one leaves without a word.
    pub fn let_go(&mut self, stream: &StreamKey, ending: Ending) -> Option<Ended> {
        let gone = self.streams.remove(stream)?;
        self.held -= gone.buffer.len();
        (!gone.completed).then(|| gone.ended(ending))
    }

    /// Read every stream under the number its list has now, `now` of the one it
    /// had: for a reader whose lists were numbered again, in the order they had.
    pub fn renumber_lists(&mut self, now: impl Fn(usize) -> usize) {
        self.streams
            .rename_in_order(|stream| stream.list = now(stream.list));
    }

    /// How many streams the ledger keeps, open or completed.
    pub fn streams(&self) -> usize {
        self.streams.len()
    }

    /// The part that began each transfer the ledger keeps, as
    /// [`Taken::begun`] names it, in no order: what a caller that keeps
    /// something beside each transfer lets the rest go by.
    pub fn begun(&self) -> impl Iterator<Item = u64> + '_ {
        self.streams.iter().map(|(_, transfer)| transfer.begun)
    }

    /// End the least recently fed open transfers, and never the one being fed
    /// now, until `need` more bytes fit under the bound. A transfer larger than
    /// the bound by itself is still joined once every other has been ended: the profile's `total_max`
    /// admitted it, and refusing it would make a large message unjoinable on a
    /// reader with a small bound rather than merely alone.
    fn make_room(&mut self, need: usize, ended: &mut Vec<Ended>) {
        while self.held + need > self.bound {
            let oldest = self
                .streams
                .iter()
                .filter(|(_, t)| !t.completed && t.touched != self.clock)
                .min_by_key(|(_, t)| t.touched)
                .map(|(k, _)| k.clone());
            let Some(oldest) = oldest else {
                return;
            };
            self.evicted += 1;
            ended.extend(self.let_go(&oldest, Ending::Evicted));
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::merge_ranges;

    /// What the merge replaces: the union sorted, then the touching ranges
    /// joined.
    fn by_sort(have: &[(u64, u64)], fresh: &[(u64, u64)]) -> Vec<(u64, u64)> {
        let mut all: Vec<(u64, u64)> = have.iter().chain(fresh).copied().collect();
        all.sort_unstable();
        let mut out: Vec<(u64, u64)> = Vec::new();
        for (a, b) in all {
            match out.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }

    #[test]
    fn the_received_ranges_merge_as_a_sorted_union_would() {
        // The ranges held, the ranges taken, and the union the merge must give.
        type Case<'a> = (&'a [(u64, u64)], &'a [(u64, u64)], &'a [(u64, u64)]);
        let cases: [Case<'_>; 7] = [
            (&[], &[(0, 8)], &[(0, 8)]),
            (&[(0, 8)], &[], &[(0, 8)]),
            (&[(0, 8)], &[(8, 16)], &[(0, 16)]),
            (&[(8, 16)], &[(0, 8)], &[(0, 16)]),
            (&[(0, 4), (12, 16)], &[(6, 8)], &[(0, 4), (6, 8), (12, 16)]),
            (&[(0, 4), (8, 12)], &[(4, 8), (12, 20)], &[(0, 20)]),
            (
                &[(4, 6), (10, 12)],
                &[(0, 2), (7, 9), (14, 16)],
                &[(0, 2), (4, 6), (7, 9), (10, 12), (14, 16)],
            ),
        ];
        for (have, fresh, joined) in cases {
            assert_eq!(merge_ranges(have, fresh), joined, "{have:?} + {fresh:?}");
            assert_eq!(
                merge_ranges(have, fresh),
                by_sort(have, fresh),
                "{have:?} + {fresh:?}"
            );
        }
    }
}
