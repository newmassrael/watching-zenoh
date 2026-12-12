// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A message READ and WRITTEN by its layout: one table of places, taken one way for a payload that
//! arrived and the other way for one to send, with no allocation.
//!
//! The table is data ([`Layout`]), read once from a document or linked as a constant. Reading and
//! writing by the same table is what keeps a node that sends a message and a tool that reads it
//! from meaning different bytes by one name: what [`write`](fn@write) wrote, [`read`] reads back,
//! and a record's header read is written back as it was.

pub use wz_app_schema::layout_table::*;
#[cfg(feature = "alloc")]
pub use wz_app_schema::message_layout::MessageLayout;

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

    fn field(&self, index: usize) -> u64 {
        self.0.get(index).copied().unwrap_or(0)
    }

    fn put(&mut self, index: usize, value: u64) {
        if let Some(field) = self.0.get_mut(index) {
            *field = value;
        }
    }
}

/// Read `payload` by `layout`: its values, and the bytes after a record's header (none after a
/// protobuf message, whose fields are all of it).
pub fn read<'p>(layout: Layout<'_>, payload: &'p [u8]) -> Result<(Values, &'p [u8]), Unread> {
    let mut values = Values::default();
    let body = match layout {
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
                values.put(index, field.order.read(bytes));
            }
            body
        }
        Layout::Protobuf { fields } => {
            read_numbered(fields, payload, &mut values)?;
            &[]
        }
    };
    if fixed(layout).any(|(index, wanted)| values.field(index) != wanted) {
        return Err(Unread::Fixed);
    }
    Ok((values, body))
}

/// Write `values` into the start of `out` by `layout` and answer how many bytes that took, or
/// `None` when they do not fit. A field the layout fixes is written as it is fixed, and a protobuf
/// field that holds 0 is left out.
pub fn write(layout: Layout<'_>, values: &Values, out: &mut [u8]) -> Option<usize> {
    let mut values = *values;
    for (index, wanted) in fixed(layout) {
        values.put(index, wanted);
    }
    match layout {
        Layout::Record {
            header_bytes,
            fields,
        } => {
            let header = out.get_mut(..header_bytes)?;
            for (index, field) in fields.iter().enumerate() {
                let bytes = header.get_mut(field.offset..field.offset + field.bytes)?;
                field.order.write(bytes, values.field(index));
            }
            Some(header_bytes)
        }
        Layout::Protobuf { fields } => {
            let mut at = 0;
            for (index, field) in fields.iter().enumerate() {
                let value = values.field(index);
                if value == 0 {
                    continue;
                }
                put_varint(
                    out,
                    &mut at,
                    (u64::from(field.number) << 3) | field.wire.tag(),
                )?;
                match field.wire {
                    Wire::Varint => put_varint(out, &mut at, value)?,
                    Wire::Fixed32 => put_bytes(out, &mut at, &(value as u32).to_le_bytes())?,
                    Wire::Fixed64 => put_bytes(out, &mut at, &value.to_le_bytes())?,
                }
            }
            Some(at)
        }
    }
}

/// The most bytes [`write`](fn@write) writes by `layout`.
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

/// The fields `layout` holds to a value: the place of each, and the value.
fn fixed(layout: Layout<'_>) -> impl Iterator<Item = (usize, u64)> + '_ {
    let (records, numbered): (&[RecordField], &[NumberedField]) = match layout {
        Layout::Record { fields, .. } => (fields, &[]),
        Layout::Protobuf { fields } => (&[], fields),
    };
    let records = records.iter().map(|f| f.equals);
    let numbered = numbered.iter().map(|f| f.equals);
    records
        .chain(numbered)
        .enumerate()
        .filter_map(|(index, equals)| Some((index, equals?)))
}

/// The protobuf message `rest`, every field it has walked: the ones listed are kept (the last copy
/// of one stands) and the others are passed over.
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
            0 => take_varint(&mut rest)?,
            1 => Order::Little.read(take(&mut rest, 8)?),
            5 => Order::Little.read(take(&mut rest, 4)?),
            2 => {
                let len = take_varint(&mut rest)?;
                take(&mut rest, usize::try_from(len).map_err(|_| Unread::Short)?)?;
                continue;
            }
            _ => return Err(Unread::Malformed),
        };
        let listed = |f: &NumberedField| u64::from(f.number) == number && f.wire.tag() == wire;
        if let Some(index) = fields.iter().position(listed) {
            values.put(index, value);
        }
    }
    Ok(())
}

fn take<'p>(rest: &mut &'p [u8], len: usize) -> Result<&'p [u8], Unread> {
    let (taken, after) = rest.split_at_checked(len).ok_or(Unread::Short)?;
    *rest = after;
    Ok(taken)
}

fn take_varint(rest: &mut &[u8]) -> Result<u64, Unread> {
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

fn put_bytes(out: &mut [u8], at: &mut usize, bytes: &[u8]) -> Option<()> {
    let end = at.checked_add(bytes.len())?;
    out.get_mut(*at..end)?.copy_from_slice(bytes);
    *at = end;
    Some(())
}

fn put_varint(out: &mut [u8], at: &mut usize, mut value: u64) -> Option<()> {
    while value >= 0x80 {
        put_bytes(out, at, &[value as u8 | 0x80])?;
        value >>= 7;
    }
    put_bytes(out, at, &[value as u8])
}

/// How many bytes `value` takes as a varint.
fn varint_bytes(value: u64) -> usize {
    (64 - (value | 1).leading_zeros() as usize).div_ceil(7)
}
