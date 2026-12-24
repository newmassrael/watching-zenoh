// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The payload a row ends in, read where its bytes stand.
//!
//! A row read by its front ([`Messages::by_front`]) holds the first bytes of the
//! payload it ends in and says how many more there are. A reader that turns out
//! to need more (a decoder that finds a field behind a large one) reads them
//! here, a piece of the message at a time, and pays for the pieces it goes to:
//! the message is joined for a reader that asks for all of it and for no other.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use super::{Entry, Index, Messages, Store, UnitBytes, UnitRow, DECOMPRESSED};
use crate::inbound::InboundFrame;
use crate::passive::{open_unit, Carried, PassiveFrame};

/// The payload a row ends in ([`Messages::last_payload`]).
#[derive(Clone)]
pub struct LastPayload<'a> {
    len: usize,
    held: Held<'a>,
}

/// Where the bytes of a [`LastPayload`] stand.
#[derive(Clone)]
enum Held<'a> {
    /// Together in the list.
    Together(&'a [u8]),
    /// In the framing units the message came in.
    InUnits {
        index: &'a Index,
        source: &'a dyn UnitBytes,
        pieces: Vec<Piece>,
    },
}

/// A stretch of a payload that stands in one framing unit, to the unit's end.
#[derive(Clone, Copy)]
struct Piece {
    /// Where in the payload it begins.
    at: usize,
    unit: UnitRow,
    /// The produced-index of the row `unit` is.
    produced: u64,
    /// Where in the unit's plain bytes it begins.
    from: usize,
}

impl core::fmt::Debug for LastPayload<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LastPayload")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl<'a> Messages<'a> {
    /// The payload of `len` bytes the row at `index` ends in, to be read from
    /// where it stands. `None` when it is not there to read: past the end, when
    /// its bytes were let go or their source no longer holds them, and when what
    /// the row ends in is shorter.
    ///
    /// The length is what the row said of its last record's payload, what it held
    /// and [`PassiveFrame::payload_unread`] together.
    pub fn last_payload(&self, index: usize, len: usize) -> Option<LastPayload<'a>> {
        let list = self.list;
        let produced = self.first_produced().saturating_add(index as u64);
        let held = match &list.rows {
            Store::Held(log) => Held::Together(end_of(log.get(index)?, len)?),
            Store::Indexed(entries) => match entries.entry(index)? {
                Entry::Held => {
                    Held::Together(end_of(entries.held(index, self.first_produced())?, len)?)
                }
                Entry::Unit(unit) => {
                    entries.end_of(unit, produced, self.first_produced(), self.source, len)?
                }
            },
        };
        Some(LastPayload { len, held })
    }
}

/// The last `len` bytes of what the records of `frame`, a row the list keeps
/// decoded, were read from.
fn end_of(frame: &PassiveFrame, len: usize) -> Option<&[u8]> {
    if frame.payload_let_go(len) {
        return None;
    }
    let run: &[u8] = match (&frame.carried, &frame.frame) {
        #[cfg(feature = "reassembly")]
        (Carried::Reassembled { joined, .. }, _) => joined,
        (Carried::Batch(_), Ok(InboundFrame::Frame { payload, .. })) => payload,
        (Carried::Batch(_), Ok(InboundFrame::Network { payload })) => payload,
        _ => return None,
    };
    run.get(run.len().checked_sub(len)?..)
}

impl Index {
    /// Where the last `len` bytes stand of what the last record of `unit`, the
    /// row at `produced`, was read from: the message it completed, when it did.
    fn end_of<'a>(
        &'a self,
        unit: UnitRow,
        produced: u64,
        first_produced: u64,
        source: &'a dyn UnitBytes,
        len: usize,
    ) -> Option<Held<'a>> {
        #[cfg(feature = "reassembly")]
        if let Some(whole) = self.joins.len_of(produced) {
            let from = whole.checked_sub(len)?;
            if let Some(own) = self.joins.own.get(&produced) {
                return own.bytes.get(from..).map(Held::Together);
            }
            let pieces = self.pieces_from(produced, first_produced, source, from)?;
            return Some(Held::InUnits {
                index: self,
                source,
                pieces,
            });
        }
        #[cfg(not(feature = "reassembly"))]
        let _ = first_produced;
        // The rows of an lz4 batch are read whole, and end where the batch does and
        // not where the unit does.
        if unit.flags & DECOMPRESSED != 0 {
            return None;
        }
        Some(Held::InUnits {
            index: self,
            source,
            pieces: alloc::vec![Piece {
                at: 0,
                unit,
                produced,
                from: (unit.wire_len as usize).checked_sub(len)?,
            }],
        })
    }

    /// The pieces that hold the message the row at `completing` completed from its
    /// byte `from` on; `None` when one of them is not there to read, or its
    /// bodies were let go.
    #[cfg(feature = "reassembly")]
    fn pieces_from(
        &self,
        completing: u64,
        first_produced: u64,
        source: &dyn UnitBytes,
        from: usize,
    ) -> Option<Vec<Piece>> {
        let completed = self.joins.pieces.get(&completing)?;
        let mut pieces = Vec::new();
        let mut begins = 0usize;
        for &produced in &completed.pieces {
            let Some(Entry::Unit(unit)) = self.entry_at(produced, first_produced) else {
                return None;
            };
            let (at, len) = self.piece_in(&unit, produced, source)?;
            let ends = begins.checked_add(len)?;
            if ends > from {
                pieces.push(Piece {
                    at: begins.saturating_sub(from),
                    unit,
                    produced,
                    from: at.checked_add(from.saturating_sub(begins))?,
                });
            }
            begins = ends;
        }
        (begins == completed.whole).then_some(pieces)
    }

    /// Where in the plain bytes of its unit the piece `unit`, the row at
    /// `produced`, carries begins, and how long it is.
    #[cfg(feature = "reassembly")]
    fn piece_in(
        &self,
        unit: &UnitRow,
        produced: u64,
        source: &dyn UnitBytes,
    ) -> Option<(usize, usize)> {
        /// Room for the header and extensions of all but an outsize `Fragment`.
        const HEAD: usize = 256;
        let at = unit.unit_offset as usize;
        for first in [at.saturating_add(HEAD), usize::MAX] {
            let (bytes, whole) = self.plain_unit(unit, produced, source, first)?;
            if let Some(piece) = crate::passive::piece_at(&bytes, at) {
                let from = bytes.len().checked_sub(piece.len())?;
                return Some((from, whole.checked_sub(from)?));
            }
        }
        None
    }

    /// The first `first` of the plain bytes the unit of `row`, the row at
    /// `produced`, holds, and how many they are in all. An lz4 batch opens whole.
    fn plain_unit<'a>(
        &'a self,
        row: &UnitRow,
        produced: u64,
        source: &'a dyn UnitBytes,
        first: usize,
    ) -> Option<(Cow<'a, [u8]>, usize)> {
        if row.flags & DECOMPRESSED == 0 {
            let bytes = self.held_unit_bytes(row, produced, source, first)?;
            return Some((bytes, row.wire_len as usize));
        }
        let wire = self.held_unit_bytes(row, produced, source, usize::MAX)?;
        let plain = open_unit(&wire)?;
        let whole = plain.len();
        Some((Cow::Owned(plain), whole))
    }
}

impl<'a> LastPayload<'a> {
    /// How long the payload is.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.len
    }

    /// The payload from its byte `at` on, as far as it stands together: to the end
    /// of the piece that holds `at`. Empty at the end; `None` past it, and when
    /// the bytes are no longer there.
    pub fn from(&self, at: usize) -> Option<Cow<'a, [u8]>> {
        if at >= self.len {
            return (at == self.len).then_some(Cow::Borrowed(&[]));
        }
        let (index, source, pieces) = match &self.held {
            Held::Together(bytes) => return bytes.get(at..).map(Cow::Borrowed),
            Held::InUnits {
                index,
                source,
                pieces,
            } => (*index, *source, pieces),
        };
        let piece = pieces.get(pieces.partition_point(|p| p.at <= at).checked_sub(1)?)?;
        let (bytes, _) = index.plain_unit(&piece.unit, piece.produced, source, usize::MAX)?;
        let from = piece.from.checked_add(at.checked_sub(piece.at)?)?;
        match bytes {
            Cow::Borrowed(bytes) => bytes.get(from..).map(Cow::Borrowed),
            Cow::Owned(mut bytes) => {
                if from > bytes.len() {
                    return None;
                }
                bytes.drain(..from);
                Some(Cow::Owned(bytes))
            }
        }
    }

    /// All of the payload together, which copies one that came in pieces.
    pub fn whole(&self) -> Option<Cow<'a, [u8]>> {
        let first = self.from(0)?;
        if first.len() == self.len {
            return Some(first);
        }
        let mut whole = Vec::with_capacity(self.len);
        whole.extend_from_slice(&first);
        while whole.len() < self.len {
            let piece = self.from(whole.len())?;
            whole.extend_from_slice(&piece);
        }
        (whole.len() == self.len).then_some(Cow::Owned(whole))
    }
}
