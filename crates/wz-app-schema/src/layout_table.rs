// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A MESSAGE LAYOUT as plain data: where the numbers of one kind of application message stand in
//! its bytes, for a reader and a writer that run per sample with no allocator.
//!
//! A layout says places and nothing else: no condition, no repetition, no length read out of the
//! message. So reading one is a walk of at most [`MAX_FIELDS`] fields, and the same table read the
//! other way round writes the message (`wz_app_frame::message_layout`). It comes from a document
//! (`crate::message_layout`) or is linked as a constant.

/// The most fields one layout has.
pub const MAX_FIELDS: usize = 32;

/// How a field's bytes make its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// The first byte is the most significant.
    Big,
    /// The first byte is the least significant.
    Little,
}

impl Order {
    /// The value `bytes`, 1 to 8 of them, make in this order.
    ///
    /// A field is at most 8 bytes wide, so its bytes are a run of the value's own bytes in the
    /// field's order: a copy, not a per-byte shift loop, which the compiler vectorises for a
    /// length it cannot bound.
    #[inline]
    pub fn read(self, bytes: &[u8]) -> u64 {
        let width = bytes.len();
        let mut value = [0u8; 8];
        match self {
            Self::Big => {
                value[8 - width..].copy_from_slice(bytes);
                u64::from_be_bytes(value)
            }
            Self::Little => {
                value[..width].copy_from_slice(bytes);
                u64::from_le_bytes(value)
            }
        }
    }

    /// Write `value` into `bytes`, 1 to 8 of them: the inverse of [`Self::read`]. Bits past
    /// their width are not written.
    #[inline]
    pub fn write(self, bytes: &mut [u8], value: u64) {
        let width = bytes.len();
        match self {
            Self::Big => bytes.copy_from_slice(&value.to_be_bytes()[8 - width..]),
            Self::Little => bytes.copy_from_slice(&value.to_le_bytes()[..width]),
        }
    }
}

/// One field of a fixed header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordField {
    /// Offset from the start of the message.
    pub offset: usize,
    /// Width on the wire, 1 to 8 bytes.
    pub bytes: usize,
    /// How the bytes make the value.
    pub order: Order,
    /// The value the field must hold for the bytes to be a message of the layout.
    pub equals: Option<u64>,
}

/// How a protobuf message writes a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wire {
    /// A base-128 varint.
    Varint,
    /// Four little-endian bytes.
    Fixed32,
    /// Eight little-endian bytes.
    Fixed64,
}

impl Wire {
    /// The wire type a tag states it by.
    #[inline]
    pub const fn tag(self) -> u64 {
        match self {
            Self::Varint => 0,
            Self::Fixed64 => 1,
            Self::Fixed32 => 5,
        }
    }

    /// How many bits of value it holds.
    pub const fn bits(self) -> u8 {
        match self {
            Self::Varint | Self::Fixed64 => 64,
            Self::Fixed32 => 32,
        }
    }
}

/// One numbered field of a protobuf message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumberedField {
    /// Its field number.
    pub number: u32,
    /// How its value is written.
    pub wire: Wire,
    /// The value the field must hold for the bytes to be a message of the layout; a field the
    /// message leaves out holds 0.
    pub equals: Option<u64>,
}

/// Where one number stands: a run of bits of one field's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    /// The field, by its place in the layout.
    pub field: u8,
    /// The lowest bit.
    pub lsb: u8,
    /// How many bits, 1 to 64.
    pub width: u8,
}

impl Cell {
    /// The bits of the field's value the cell owns.
    #[inline]
    pub const fn mask(self) -> u64 {
        let ones = if self.width >= 64 {
            u64::MAX
        } else {
            (1u64 << self.width) - 1
        };
        ones << self.lsb
    }

    /// Whether two cells own a bit in common.
    pub const fn overlaps(self, other: Self) -> bool {
        self.field == other.field && self.mask() & other.mask() != 0
    }

    /// The largest value the cell holds.
    #[inline]
    pub const fn max_value(self) -> u64 {
        self.mask() >> self.lsb
    }
}

/// The places of one kind of message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout<'t> {
    /// A fixed header, and whatever follows it.
    Record {
        /// How many bytes the header spans.
        header_bytes: usize,
        /// Its fields.
        fields: &'t [RecordField],
    },
    /// A protobuf message's numbered fields. One the message leaves out holds 0, and one the
    /// layout does not list is passed over.
    Protobuf {
        /// The fields, in the order they are written.
        fields: &'t [NumberedField],
    },
}
