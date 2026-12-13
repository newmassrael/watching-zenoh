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
    /// The value `bytes`, 1 to 8 of them, make in this order; of more, the 8 nearest the
    /// least significant end.
    ///
    /// A field is at most 8 bytes wide, so its bytes are a run of the value's own bytes in the
    /// field's order: a copy of at most 8, not a per-byte shift loop, which the compiler
    /// vectorises for a length it cannot bound.
    #[inline]
    pub fn read(self, bytes: &[u8]) -> u64 {
        let mut value = [0u8; 8];
        match self {
            Self::Big => {
                copy_tail(&mut value, bytes);
                u64::from_be_bytes(value)
            }
            Self::Little => {
                copy_head(&mut value, bytes);
                u64::from_le_bytes(value)
            }
        }
    }

    /// Write `value` into `bytes`, 1 to 8 of them: the inverse of [`Self::read`]. Bits past
    /// their width are not written, and of more than 8 bytes the ones past the value's are left.
    #[inline]
    pub fn write(self, bytes: &mut [u8], value: u64) {
        match self {
            Self::Big => copy_tail(bytes, &value.to_be_bytes()),
            Self::Little => copy_head(bytes, &value.to_le_bytes()),
        }
    }
}

/// The last bytes of `from` over the last bytes of `into`, as many as the shorter holds: one
/// copy whose two lengths are the same count, so it holds no panic of a mismatch. Out of line, so
/// each read and write of a field is a call of it.
#[inline(never)]
fn copy_tail(into: &mut [u8], from: &[u8]) {
    let n = into.len().min(from.len());
    let (at, from_at) = (into.len() - n, from.len() - n);
    if let (Some(into), Some(from)) = (into.get_mut(at..), from.get(from_at..)) {
        into.copy_from_slice(from);
    }
}

/// The first bytes of `from` over the first bytes of `into`, as many as the shorter holds, as
/// [`copy_tail`] copies the last.
#[inline(never)]
fn copy_head(into: &mut [u8], from: &[u8]) {
    let n = into.len().min(from.len());
    if let (Some(into), Some(from)) = (into.get_mut(..n), from.get(..n)) {
        into.copy_from_slice(from);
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

/// The most bytes a message written by `layout` takes.
pub fn written_max(layout: Layout<'_>) -> usize {
    match layout {
        Layout::Record { header_bytes, .. } => header_bytes,
        Layout::Protobuf { fields } => fields
            .iter()
            .map(|field| {
                varint_bytes(u64::from(field.number) << 3)
                    + match field.wire {
                        Wire::Varint => varint_bytes(u64::MAX),
                        Wire::Fixed32 => 4,
                        Wire::Fixed64 => 8,
                    }
            })
            .sum(),
    }
}

/// How many bytes `value` takes as a varint.
fn varint_bytes(value: u64) -> usize {
    (64 - (value | 1).leading_zeros() as usize).div_ceil(7)
}

#[cfg(test)]
mod tests {
    use super::Order;

    /// Every byte distinct, so a byte out of place shows.
    const VALUE: u64 = 0x8877_6655_4433_2211;

    /// Each width from 1 to 8 reads back what was written, in either order, and the bytes beside
    /// the field are not touched; past 8 bytes only the 8 at the value's end are. Turned red by
    /// `Order::read` or `write` laying the bytes from the wrong end.
    #[test]
    fn each_order_writes_and_reads_every_width_from_its_own_end() {
        for width in 1..=8usize {
            let low = VALUE & (u64::MAX >> (64 - 8 * width));
            for order in [Order::Big, Order::Little] {
                let mut out = [0xEEu8; 10];
                let field = &mut out[1..1 + width];
                order.write(field, VALUE);
                assert_eq!(order.read(field), low, "{order:?} width {width}");
                assert_eq!(
                    (out[0], out[1 + width]),
                    (0xEE, 0xEE),
                    "{order:?} width {width}"
                );
            }
        }
        assert_eq!(Order::Big.read(&[1, 2, 3]), 0x01_0203);
        assert_eq!(Order::Little.read(&[1, 2, 3]), 0x03_0201);

        let mut wide = [0u8; 10];
        Order::Big.write(&mut wide, VALUE);
        assert_eq!(wide[..2], [0, 0]);
        assert_eq!(Order::Big.read(&wide), VALUE);
        let mut wide = [0u8; 10];
        Order::Little.write(&mut wide, VALUE);
        assert_eq!(wide[8..], [0, 0]);
        assert_eq!(Order::Little.read(&wide), VALUE);
    }
}
