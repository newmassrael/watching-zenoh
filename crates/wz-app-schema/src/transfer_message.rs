// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One MESSAGE of a transfer protocol: a payload read as a message of one of the protocol's
//! channels, one written from its numbers, and where a piece stands in the message it is part of.
//!
//! A node that takes part in a transfer and a tool that reads a capture of one both read here, by
//! the same plain data ([`TransferPlan`]), so neither means other bytes than the other. Nothing
//! allocates.

pub use crate::transfer_plan::*;

use crate::layout_table::{self, Cell, Layout, Unread, Values};

/// The numbers of one message, each by the role it plays: those a message read states, and those
/// one to be written is given. A protocol places each where its classes have a field for it, so the
/// rest of a node's work is the same whatever the fields are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Numbers {
    /// The roles there is a number for, a bit for each.
    stated: u32,
    /// The number of each role; 0 for one there is none for.
    held: [u64; Role::ALL.len()],
}

const _: () = assert!(Role::ALL.len() <= u32::BITS as usize);

impl Numbers {
    /// No number.
    pub const NONE: Self = Self {
        stated: 0,
        held: [0; Role::ALL.len()],
    };

    /// The numbers `given`.
    pub fn of(given: &[(Role, u64)]) -> Self {
        let mut numbers = Self::NONE;
        for (role, value) in given {
            numbers.set(*role, *value);
        }
        numbers
    }

    /// The number that plays `role`, when there is one.
    #[inline]
    pub const fn get(&self, role: Role) -> Option<u64> {
        match self.stated & (1 << role as u32) {
            0 => None,
            _ => Some(self.held[role as usize]),
        }
    }

    /// The number that plays `role`; 0 when there is none.
    #[inline]
    pub const fn or_zero(&self, role: Role) -> u64 {
        self.held[role as usize]
    }

    /// Let `value` play `role`.
    #[inline]
    pub const fn set(&mut self, role: Role, value: u64) {
        self.stated |= 1 << role as u32;
        self.held[role as usize] = value;
    }
}

/// Why a payload is no message of a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoMessage {
    /// The channel's layout does not read it.
    Unread(Unread),
    /// It is none of the channel's classes.
    NoClass,
    /// It says another length of chunk than follows its header.
    LengthMismatch,
}

impl NoMessage {
    /// The word a machine reads for this reason.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Unread(why) => why.word(),
            Self::NoClass => "no_class",
            Self::LengthMismatch => "length_mismatch",
        }
    }
}

/// One payload read as a message of a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message<'p> {
    /// What it is.
    pub class: Class,
    /// Its numbers.
    pub numbers: Numbers,
    /// The chunk of a piece; empty for another class.
    pub chunk: &'p [u8],
}

impl Message<'_> {
    /// A message that says nothing, to be read into.
    pub const NONE: Self = Self {
        class: Class::Offer,
        numbers: Numbers::NONE,
        chunk: &[],
    };

    /// The number that plays `role`, when the protocol gives its class one.
    #[inline]
    pub const fn role(&self, role: Role) -> Option<u64> {
        self.numbers.get(role)
    }
}

/// Read `payload` as a message of the channel at `channel` in `plan`'s protocol.
#[inline]
pub fn read<'p>(
    plan: &TransferPlan<'_>,
    channel: usize,
    payload: &'p [u8],
) -> Result<Message<'p>, NoMessage> {
    let mut message = Message::NONE;
    read_into(plan, channel, payload, &mut message)?;
    Ok(message)
}

/// [`read`] into `message`, one that says nothing: where it is refused, it is not to be read.
// The message is the caller's: handed back, every payload paid for moving all its numbers.
#[inline]
pub fn read_into<'p>(
    plan: &TransferPlan<'_>,
    channel: usize,
    payload: &'p [u8],
    message: &mut Message<'p>,
) -> Result<(), NoMessage> {
    let rows = plan.carried_by(channel);
    let (_, first) = rows.clone().next().ok_or(NoMessage::NoClass)?;
    read_by(
        first.layout,
        rows.map(|(class, row)| (class, row.when, row.roles)),
        payload,
        message,
    )
}

/// Read `payload` by `layout` into `message`, one that says nothing, as a message of the first of
/// `rows` whose values it holds: each a class, the values that make a message one of it, and where
/// its numbers stand.
#[inline]
pub fn read_by<'t, 'p>(
    layout: Layout<'_>,
    mut rows: impl Iterator<Item = (Class, &'t [(Cell, u64)], &'t Roles)>,
    payload: &'p [u8],
    message: &mut Message<'p>,
) -> Result<(), NoMessage> {
    let mut values = Values::default();
    message.chunk = layout_table::read(layout, payload, &mut values).map_err(NoMessage::Unread)?;
    let (class, _, roles) = rows
        .find(|(_, when, _)| when.iter().all(|(cell, v)| values.get(*cell) == *v))
        .ok_or(NoMessage::NoClass)?;
    message.class = class;
    for (role, cell) in roles.placed() {
        message.numbers.set(role, values.get(cell));
    }
    match message.role(Role::ChunkBytes) {
        Some(said) if said != message.chunk.len() as u64 => Err(NoMessage::LengthMismatch),
        _ => Ok(()),
    }
}

/// Write a message of `class` with the numbers `given` into the start of `out`, and answer how many
/// bytes that took; a piece's chunk follows them. `None` when the protocol has no such message, a
/// number does not fit its place or the message does not fit `out`. A role the class does not have
/// a place for is left out.
#[inline]
pub fn write(
    plan: &TransferPlan<'_>,
    class: Class,
    given: &Numbers,
    out: &mut [u8],
) -> Option<usize> {
    let mut values = Values::default();
    say(plan, class, given, &mut values)?;
    layout_table::write(plan.class(class)?.layout, &values, out)
}

/// Whether every number of `given` fits its place in a message of `class`, which the protocol has.
pub fn fits(plan: &TransferPlan<'_>, class: Class, given: &Numbers) -> bool {
    say(plan, class, given, &mut Values::default()).is_some()
}

/// Let `values`, all of them 0 before, be the fields of a message of `class` with the numbers
/// `given`; `None` when the protocol has no such message or a number does not fit its place.
#[inline]
fn say(plan: &TransferPlan<'_>, class: Class, given: &Numbers, values: &mut Values) -> Option<()> {
    let row = plan.class(class)?;
    for (cell, value) in row.when {
        if !values.set(*cell, *value) {
            return None;
        }
    }
    for (role, cell) in row.roles.placed() {
        // A place no number is given for holds 0.
        if !values.set(cell, given.or_zero(role)) {
            return None;
        }
    }
    Some(())
}

/// Why a piece stands nowhere in its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoPlace {
    /// The message is said to have no bytes.
    EmptyTotal,
    /// The message has, or would have, more bytes than its protocol moves.
    TotalPastMax,
    /// The piece has no bytes.
    EmptyChunk,
    /// The piece ends past the message.
    PastTotal,
    /// Every piece is as long as the first, which has not been seen.
    FirstPieceMissing,
    /// It is not as long as a piece of its message is.
    PieceLength,
}

/// Where a piece of one message may stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    /// How many bytes every piece but the last has, when a piece says its index.
    pub piece_size: Option<PieceSize>,
    /// The largest message the protocol moves.
    pub total_max: u64,
    /// How many bytes the message has, where that is known.
    pub total: Option<u64>,
    /// How many bytes its first piece has, where that one was seen.
    pub first: Option<u64>,
    /// Where a piece that says no place of its own starts, for a protocol whose pieces stand in
    /// the order they arrive: the bytes of the message that arrived before it.
    pub next: Option<u64>,
}

impl Cut {
    /// Why a message of `total` bytes is not one the protocol moves.
    #[inline]
    pub const fn bad_total(&self, total: u64) -> Option<NoPlace> {
        if total == 0 {
            Some(NoPlace::EmptyTotal)
        } else if total > self.total_max {
            Some(NoPlace::TotalPastMax)
        } else {
            None
        }
    }

    /// Where the piece `message` starts in its message, in bytes.
    #[inline]
    pub fn place(&self, message: &Message<'_>) -> Result<u64, NoPlace> {
        let length = message.chunk.len() as u64;
        if let Some(why) = self.total.and_then(|total| self.bad_total(total)) {
            return Err(why);
        }
        if length == 0 {
            return Err(NoPlace::EmptyChunk);
        }
        let index = message.role(Role::Index);
        let size = match (self.piece_size, index) {
            (Some(PieceSize::Bytes(size)), _) => Some(size.get()),
            (Some(PieceSize::First), Some(0)) => Some(self.first.unwrap_or(length)),
            (Some(PieceSize::First), _) => self.first,
            (None, _) => None,
        };
        let offset = match (message.role(Role::Offset), index, size, self.next) {
            (Some(offset), _, _, _) => Some(offset),
            (None, Some(index), Some(size), _) => index.checked_mul(size),
            (None, None, _, Some(next)) => Some(next),
            (None, _, _, _) => return Err(NoPlace::FirstPieceMissing),
        };
        let (Some(offset), Some(end)) = (offset, offset.and_then(|at| at.checked_add(length)))
        else {
            return Err(NoPlace::TotalPastMax);
        };
        if let Some(size) = size {
            let last = message.role(Role::Last).is_some_and(|last| last != 0);
            if length > size || (length < size && !last && Some(end) != self.total) {
                return Err(NoPlace::PieceLength);
            }
        }
        if end > self.total_max {
            return Err(NoPlace::TotalPastMax);
        }
        if self.total.is_some_and(|total| end > total) {
            return Err(NoPlace::PastTotal);
        }
        Ok(offset)
    }
}
