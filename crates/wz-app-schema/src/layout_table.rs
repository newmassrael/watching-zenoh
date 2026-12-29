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
    /// How many bits, 1 to 64, the last of them one of the field's.
    pub width: u8,
}

impl Cell {
    /// The bits of the field's value the cell owns.
    #[inline]
    pub const fn mask(self) -> u64 {
        self.max_value() << self.lsb
    }

    /// Whether two cells own a bit in common.
    pub const fn overlaps(self, other: Self) -> bool {
        self.field == other.field && self.mask() & other.mask() != 0
    }

    /// The largest value the cell holds.
    #[inline]
    pub const fn max_value(self) -> u64 {
        if self.width >= 64 {
            u64::MAX
        } else {
            (1u64 << self.width) - 1
        }
    }

    /// Whether it is a cell of a layout's field and holds `value`.
    #[inline]
    pub const fn holds(self, value: u64) -> bool {
        value <= self.max_value() && (self.field as usize) < MAX_FIELDS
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

/// Why bytes are not a message of a layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    /// They are fewer than the header, or end inside a field.
    Short,
    /// They are not protobuf.
    Malformed,
    /// A field holds another value than the one the layout fixes.
    Fixed,
}

impl Unread {
    /// The word a machine reads for this reason.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Short => "short",
            Self::Malformed => "malformed",
            Self::Fixed => "fixed_value",
        }
    }
}

/// The value of every field of one message, by the field's place in its layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Values([u64; MAX_FIELDS]);

impl Values {
    /// What `cell` holds; 0 for a field no layout has.
    #[inline]
    pub fn get(&self, cell: Cell) -> u64 {
        (self.field(usize::from(cell.field)) >> cell.lsb) & cell.max_value()
    }

    /// Put `value` in `cell`, leaving the rest of its field as it is. `false`, with nothing
    /// changed, when the cell does not hold a value that large.
    #[must_use]
    #[inline]
    pub fn set(&mut self, cell: Cell, value: u64) -> bool {
        if value > cell.max_value() {
            return false;
        }
        match self.0.get_mut(usize::from(cell.field)) {
            Some(field) => {
                *field = (*field & !cell.mask()) | (value << cell.lsb);
                true
            }
            None => false,
        }
    }

    #[inline]
    fn field(&self, index: usize) -> u64 {
        self.0.get(index).copied().unwrap_or(0)
    }

    #[inline]
    fn put(&mut self, index: usize, value: u64) {
        if let Some(field) = self.0.get_mut(index) {
            *field = value;
        }
    }
}

/// Read `payload` by `layout` into `values`, all of them 0 before, and answer the bytes after a
/// record's header (none after a protobuf message, whose fields are all of it). Refused, `values`
/// hold what was read until then.
// The values are the caller's: handed back, every message paid for moving all of them.
#[inline]
pub fn read<'p>(
    layout: Layout<'_>,
    payload: &'p [u8],
    values: &mut Values,
) -> Result<&'p [u8], Unread> {
    match layout {
        Layout::Record {
            header_bytes,
            fields,
        } => {
            let (header, body) = payload
                .split_at_checked(header_bytes)
                .ok_or(Unread::Short)?;
            for (index, field) in fields.iter().enumerate() {
                let bytes = header
                    .get(field.offset..field.offset + field.bytes)
                    .ok_or(Unread::Short)?;
                let value = field.order.read(bytes);
                if field.equals.is_some_and(|wanted| wanted != value) {
                    return Err(Unread::Fixed);
                }
                values.put(index, value);
            }
            Ok(body)
        }
        Layout::Protobuf { fields } => read_numbered(fields, payload, values).map(|()| &[][..]),
    }
}

/// Write `values` into the start of `out` by `layout` and answer how many bytes that took, or
/// `None` when they do not fit. A field the layout fixes is written as it is fixed, and a protobuf
/// field that holds 0 is left out.
#[inline]
pub fn write(layout: Layout<'_>, values: &Values, out: &mut [u8]) -> Option<usize> {
    match layout {
        Layout::Record {
            header_bytes,
            fields,
        } => {
            let header = out.get_mut(..header_bytes)?;
            for (index, field) in fields.iter().enumerate() {
                let bytes = header.get_mut(field.offset..field.offset + field.bytes)?;
                let value = field.equals.unwrap_or_else(|| values.field(index));
                field.order.write(bytes, value);
            }
            Some(header_bytes)
        }
        Layout::Protobuf { fields } => write_numbered(fields, values, out),
    }
}

// The walks of a protobuf message are out of line: a piece is a record, so none is met on the way
// of one, and each owner of an endpoint inlined every varint of them.

/// The protobuf message whose `fields` hold `values`, into the start of `out`: how many bytes.
#[inline(never)]
fn write_numbered(fields: &[NumberedField], values: &Values, out: &mut [u8]) -> Option<usize> {
    let mut at = 0;
    for (index, field) in fields.iter().enumerate() {
        let value = field.equals.unwrap_or_else(|| values.field(index));
        if value == 0 {
            continue;
        }
        let tag = (u64::from(field.number) << 3) | field.wire.tag();
        put_varint(out, &mut at, tag)?;
        match field.wire {
            Wire::Varint => put_varint(out, &mut at, value)?,
            Wire::Fixed32 => put_bytes(out, &mut at, &(value as u32).to_le_bytes())?,
            Wire::Fixed64 => put_bytes(out, &mut at, &value.to_le_bytes())?,
        }
    }
    Some(at)
}

/// The protobuf message `rest`, every field it has walked: the ones listed are kept (the last copy
/// of one stands) and the others are passed over. Refused when one listed does not hold the value
/// it is fixed to.
#[inline(never)]
fn read_numbered(
    fields: &[NumberedField],
    mut rest: &[u8],
    values: &mut Values,
) -> Result<(), Unread> {
    while !rest.is_empty() {
        let tag = take_varint(&mut rest)?;
        let (number, wire) = (tag >> 3, tag & 7);
        if number == 0 {
            return Err(Unread::Malformed);
        }
        let value = match wire {
            // A run of bytes is passed over by its length.
            0 | 2 => take_varint(&mut rest)?,
            1 => Order::Little.read(take(&mut rest, 8)?),
            5 => Order::Little.read(take(&mut rest, 4)?),
            _ => return Err(Unread::Malformed),
        };
        if wire == 2 {
            take(
                &mut rest,
                usize::try_from(value).map_err(|_| Unread::Short)?,
            )?;
            continue;
        }
        let listed = |f: &NumberedField| u64::from(f.number) == number && f.wire.tag() == wire;
        if let Some(index) = fields.iter().position(listed) {
            values.put(index, value);
        }
    }
    let holds = |(index, f): (usize, &NumberedField)| {
        f.equals.is_none_or(|wanted| values.field(index) == wanted)
    };
    match fields.iter().enumerate().all(holds) {
        true => Ok(()),
        false => Err(Unread::Fixed),
    }
}

#[inline]
fn take<'p>(rest: &mut &'p [u8], len: usize) -> Result<&'p [u8], Unread> {
    let (taken, after) = rest.split_at_checked(len).ok_or(Unread::Short)?;
    *rest = after;
    Ok(taken)
}

pub(crate) fn take_varint(rest: &mut &[u8]) -> Result<u64, Unread> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = take(rest, 1)?.first().copied().unwrap_or(0);
        // The tenth byte holds the one bit left of 64.
        if shift == 63 && byte > 1 {
            return Err(Unread::Malformed);
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(Unread::Malformed)
}

pub(crate) fn put_bytes(out: &mut [u8], at: &mut usize, bytes: &[u8]) -> Option<()> {
    let end = at.checked_add(bytes.len())?;
    out.get_mut(*at..end)?.copy_from_slice(bytes);
    *at = end;
    Some(())
}

pub(crate) fn put_varint(out: &mut [u8], at: &mut usize, mut value: u64) -> Option<()> {
    while value >= 0x80 {
        put_bytes(out, at, &[value as u8 | 0x80])?;
        value >>= 7;
    }
    put_bytes(out, at, &[value as u8])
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
