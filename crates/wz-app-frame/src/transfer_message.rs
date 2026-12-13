// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One MESSAGE of a transfer protocol: a payload read as a message of one of the protocol's
//! channels, one written from its numbers, and where a piece stands in the message it is part of.
//!
//! A node that takes part in a transfer and a tool that reads a capture of one both read here, by
//! the same plain data ([`TransferPlan`]), so neither means other bytes than the other. Nothing
//! allocates.

pub use wz_app_schema::transfer_plan::*;

use crate::message_layout::{self, Cell, Layout, Unread, Values};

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
pub struct Message<'t, 'p> {
    /// What it is.
    pub class: Class,
    /// Where its numbers stand.
    pub roles: &'t Roles,
    /// Its numbers.
    pub values: Values,
    /// The chunk of a piece; empty for another class.
    pub chunk: &'p [u8],
}

impl Message<'_, '_> {
    /// The number that plays `role`, when the protocol gives its class one.
    // Out of line: an endpoint's handlers read a message's numbers at some fifty places, and each
    // inlined copy carried the cell's bounds check and mask.
    #[inline(never)]
    pub fn role(&self, role: Role) -> Option<u64> {
        Some(self.values.get(role_cell(self.roles, role)?))
    }
}

/// Read `payload` as a message of the channel at `channel` in `plan`'s protocol.
pub fn read<'t, 'p>(
    plan: &TransferPlan<'t>,
    channel: usize,
    payload: &'p [u8],
) -> Result<Message<'t, 'p>, NoMessage> {
    let rows = Class::ALL.into_iter().filter_map(|class| {
        let row = plan.class(class)?;
        (usize::from(row.channel) == channel).then_some((class, row))
    });
    let (_, first) = rows.clone().next().ok_or(NoMessage::NoClass)?;
    read_by(
        first.layout,
        rows.map(|(class, row)| (class, row.when, row.roles)),
        payload,
    )
}

/// Read `payload` by `layout` as a message of the first of `rows` whose values it holds: each a
/// class, the values that make a message one of it, and where its numbers stand.
pub(crate) fn read_by<'t, 'p>(
    layout: Layout<'_>,
    mut rows: impl Iterator<Item = (Class, &'t [(Cell, u64)], &'t Roles)>,
    payload: &'p [u8],
) -> Result<Message<'t, 'p>, NoMessage> {
    let (values, chunk) = message_layout::read(layout, payload).map_err(NoMessage::Unread)?;
    let (class, _, roles) = rows
        .find(|(_, when, _)| when.iter().all(|(cell, v)| values.get(*cell) == *v))
        .ok_or(NoMessage::NoClass)?;
    let message = Message {
        class,
        roles,
        values,
        chunk,
    };
    match message.role(Role::ChunkBytes) {
        Some(said) if said != chunk.len() as u64 => Err(NoMessage::LengthMismatch),
        _ => Ok(message),
    }
}

/// Write a message of `class` with the numbers `given` into the start of `out`, and answer how many
/// bytes that took; a piece's chunk follows them. `None` when the protocol has no such message, a
/// number does not fit its place or the message does not fit `out`. A role the class does not have
/// a place for is left out.
pub fn write(
    plan: &TransferPlan<'_>,
    class: Class,
    given: &[(Role, u64)],
    out: &mut [u8],
) -> Option<usize> {
    let values = values_of(plan, class, given)?;
    message_layout::write(plan.class(class)?.layout, &values, out)
}

/// Whether every number of `given` fits its place in a message of `class`, which the protocol has.
pub fn fits(plan: &TransferPlan<'_>, class: Class, given: &[(Role, u64)]) -> bool {
    values_of(plan, class, given).is_some()
}

/// The fields of a message of `class` with the numbers `given`.
fn values_of(plan: &TransferPlan<'_>, class: Class, given: &[(Role, u64)]) -> Option<Values> {
    let row = plan.class(class)?;
    let mut values = Values::default();
    let held = row.when.iter().copied();
    let roles = given
        .iter()
        .filter_map(|(role, value)| Some((role_cell(row.roles, *role)?, *value)));
    for (cell, value) in held.chain(roles) {
        if !values.set(cell, value) {
            return None;
        }
    }
    Some(values)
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
    pub fn place(&self, message: &Message<'_, '_>) -> Result<u64, NoPlace> {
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
