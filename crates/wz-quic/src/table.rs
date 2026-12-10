// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of a connection's tables and the capacities that count them
//! (`docs/design/slot-quic.md`, section 4).
//!
//! A row holds a packet number or a stream offset by its low 32 bits, and is read back against a
//! base the connection keeps once for the whole table: the oldest packet number not yet
//! acknowledged, the stream offset not yet acknowledged or not yet received. A base only moves
//! forward and never past a row still held, so every row reads back whole however far the base
//! moved since the row was written, and moving the base rewrites no row. A row is refused where
//! it could not read back so: a value behind its base, or 2^32 or more ahead of it.

use crate::limits;

/// The packets a connection has in flight that its peer must acknowledge: the rows of its table of
/// what it sent (`QUIC_SENT_ROWS`).
pub const SENT_ROWS: usize = limits::QUIC_SENT_ROWS;
/// The gaps kept in what was received, for each of the packet numbers, the stream and a CRYPTO
/// stream: the rows of each table of received ranges (`QUIC_RANGE_ROWS`).
pub const RANGE_ROWS: usize = limits::QUIC_RANGE_ROWS;
/// The bytes of the stream held written and not yet acknowledged (`QUIC_SEND_RING_BYTES`).
pub const SEND_RING_BYTES: usize = limits::QUIC_SEND_RING_BYTES;
/// The bytes of the stream held received and not yet read: the window stated to the peer
/// (`QUIC_RECEIVE_RING_BYTES`).
pub const RECEIVE_RING_BYTES: usize = limits::QUIC_RECEIVE_RING_BYTES;

/// The longest datagram a connection sends, and the shortest every path must carry (RFC 9000,
/// 14).
pub const PACKET_BYTES: usize = 1200;

// What the declaration's ranges hold a Kconfig build to, held here for a build whose environment
// no Kconfig wrote.
const _: () = assert!(
    SENT_ROWS != 0 && SENT_ROWS <= 65_535,
    "QUIC_SENT_ROWS is outside 1..=65535"
);
const _: () = assert!(
    RANGE_ROWS != 0 && RANGE_ROWS <= 255,
    "QUIC_RANGE_ROWS is outside 1..=255"
);
const _: () = assert!(
    SEND_RING_BYTES >= PACKET_BYTES,
    "QUIC_SEND_RING_BYTES holds no packet"
);
const _: () = assert!(
    RECEIVE_RING_BYTES >= PACKET_BYTES,
    "QUIC_RECEIVE_RING_BYTES holds no packet"
);

/// Why a row was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotRowed {
    /// A value behind the table's base: already acknowledged or received, which no row holds.
    Behind,
    /// A value 2^32 or more ahead of the base, which the row's 32 bits could not read back.
    TooFar,
    /// A range that holds no byte or no number.
    Empty,
}

/// The low 32 bits of `value`, when they read back against `base`.
fn low(base: u64, value: u64) -> Result<u32, NotRowed> {
    let ahead = value.checked_sub(base).ok_or(NotRowed::Behind)?;
    if ahead > u64::from(u32::MAX) {
        return Err(NotRowed::TooFar);
    }
    Ok(value as u32)
}

/// The value whose low 32 bits are `low`, at or ahead of `base`.
fn read_back(base: u64, low: u32) -> u64 {
    base + u64::from(low.wrapping_sub(base as u32))
}

/// The frames a packet carried that are sent again when it is lost, apart from its stream bytes
/// (RFC 9000, 13.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Carried(u8);

impl Carried {
    /// Nothing but stream bytes, or nothing at all.
    pub const NOTHING: Self = Self(0);
    /// A MAX_DATA frame.
    pub const MAX_DATA: Self = Self(1 << 0);
    /// A MAX_STREAM_DATA frame of the stream.
    pub const MAX_STREAM_DATA: Self = Self(1 << 1);
    /// The listener's HANDSHAKE_DONE.
    pub const HANDSHAKE_DONE: Self = Self(1 << 2);
    /// A NEW_CONNECTION_ID frame.
    pub const NEW_CONNECTION_ID: Self = Self(1 << 3);
    /// A RETIRE_CONNECTION_ID frame.
    pub const RETIRE_CONNECTION_ID: Self = Self(1 << 4);
    /// A DATA_BLOCKED or STREAM_DATA_BLOCKED frame.
    pub const BLOCKED: Self = Self(1 << 5);

    /// These frames and `other`'s.
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every frame of `other` is among these.
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// What a sent packet was, as a row of the table of what was sent: the numbers it is read back by
/// are against the oldest packet number not yet acknowledged and the stream offset not yet
/// acknowledged. 18 bytes of fields, 20 in the table (`SENT_ROW_BYTES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SentRow {
    number: u32,
    sent_at: u32,
    stream_from: u32,
    stream_len: u16,
    size: u16,
    flags: u8,
    carried: Carried,
}

/// The bytes a row of the table of what was sent takes.
pub const SENT_ROW_BYTES: usize = 20;
const _: () = assert!(core::mem::size_of::<SentRow>() == SENT_ROW_BYTES);

/// The packet must be acknowledged by the peer.
const ACK_ELICITING: u8 = 1 << 0;
/// The packet counts against the congestion window (RFC 9002, 2).
const IN_FLIGHT: u8 = 1 << 1;

/// A packet as it was sent, to be made a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    /// Its packet number.
    pub number: u64,
    /// When it was sent, in microseconds of the connection's clock, which wraps.
    pub sent_at: u32,
    /// The offset of the first stream byte it carried.
    pub stream_from: u64,
    /// How many stream bytes it carried.
    pub stream_len: u16,
    /// The bytes of the datagram, as the congestion window counts them.
    pub size: u16,
    /// Whether the peer must acknowledge it.
    pub ack_eliciting: bool,
    /// Whether it counts against the congestion window.
    pub in_flight: bool,
    /// The frames it carried that are sent again when it is lost.
    pub carried: Carried,
}

impl SentRow {
    /// The row of `sent`, read back against `number_base` and `stream_base`. A packet that
    /// carried no stream byte holds no stream offset, and is refused for none.
    pub fn new(number_base: u64, stream_base: u64, sent: &Sent) -> Result<Self, NotRowed> {
        let number = low(number_base, sent.number)?;
        let stream_from = if sent.stream_len == 0 {
            0
        } else {
            let from = low(stream_base, sent.stream_from)?;
            let last = sent
                .stream_from
                .checked_add(u64::from(sent.stream_len) - 1)
                .ok_or(NotRowed::TooFar)?;
            low(stream_base, last)?;
            from
        };
        let mut flags = 0;
        if sent.ack_eliciting {
            flags |= ACK_ELICITING;
        }
        if sent.in_flight {
            flags |= IN_FLIGHT;
        }
        Ok(Self {
            number,
            sent_at: sent.sent_at,
            stream_from,
            stream_len: sent.stream_len,
            size: sent.size,
            flags,
            carried: sent.carried,
        })
    }

    /// The packet's number, against the oldest number not yet acknowledged.
    pub fn number(&self, number_base: u64) -> u64 {
        read_back(number_base, self.number)
    }

    /// The offset of the first stream byte it carried, against the offset not yet acknowledged;
    /// `None` for a packet that carried no stream byte.
    pub fn stream_from(&self, stream_base: u64) -> Option<u64> {
        (self.stream_len != 0).then(|| read_back(stream_base, self.stream_from))
    }

    /// How many stream bytes it carried.
    pub fn stream_len(&self) -> u16 {
        self.stream_len
    }

    /// The bytes of its datagram.
    pub fn size(&self) -> u16 {
        self.size
    }

    /// How long ago it was sent, at `now` on the same clock. Read whole while the age is under
    /// 2^32 microseconds, past which the idle timeout has closed the connection.
    pub fn age(&self, now: u32) -> u32 {
        now.wrapping_sub(self.sent_at)
    }

    /// Whether the peer must acknowledge it.
    pub fn ack_eliciting(&self) -> bool {
        self.flags & ACK_ELICITING != 0
    }

    /// Whether it counts against the congestion window.
    pub fn in_flight(&self) -> bool {
        self.flags & IN_FLIGHT != 0
    }

    /// The frames it carried that are sent again when it is lost.
    pub fn carried(&self) -> Carried {
        self.carried
    }
}

/// A range of packet numbers or stream offsets received, as a row of a table of received ranges,
/// read back against the table's base. The end is the first value past the range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeRow {
    start: u32,
    end: u32,
}

/// The bytes a row of a table of received ranges takes.
pub const RANGE_ROW_BYTES: usize = 8;
const _: () = assert!(core::mem::size_of::<RangeRow>() == RANGE_ROW_BYTES);

impl RangeRow {
    /// The row of `start..end`, read back against `base`.
    pub fn new(base: u64, start: u64, end: u64) -> Result<Self, NotRowed> {
        if end <= start {
            return Err(NotRowed::Empty);
        }
        let start = low(base, start)?;
        // The end is held to the same bound as the last value, so that an end of exactly 2^32
        // ahead does not read back as the base itself.
        low(base, end)?;
        Ok(Self {
            start,
            end: end as u32,
        })
    }

    /// The range's first value and the first past it, against `base`.
    pub fn bounds(&self, base: u64) -> (u64, u64) {
        let start = read_back(base, self.start);
        (start, start + u64::from(self.end.wrapping_sub(self.start)))
    }
}
