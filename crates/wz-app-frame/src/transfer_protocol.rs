// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A TRANSFER PROTOCOL, and what a node and a tool do with it per sample: read a payload as a
//! message of one of its channels, and write one.
//!
//! The protocol itself (its data model, the description it is read from and every refusal of that
//! description) is read once and is `wz-app-schema`'s (`transfer_protocol`), built for size;
//! it is re-exported here.

pub use wz_app_schema::transfer_protocol::*;

use crate::message_layout::{self, Unread, Values};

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
    /// What it is, and where its numbers stand.
    pub row: &'t ClassRow,
    /// Its numbers.
    pub values: Values,
    /// The chunk of a piece; empty for another class.
    pub chunk: &'p [u8],
}

impl Message<'_, '_> {
    /// The number that plays `role`, when the protocol gives its class one.
    #[inline]
    pub fn role(&self, role: Role) -> Option<u64> {
        Some(self.values.get(self.row.cell(role)?))
    }
}

/// Read `payload` as a message of `channel`, one of `protocol`'s.
pub fn read<'t, 'p>(
    protocol: &'t TransferProtocol,
    channel: &'t Channel,
    payload: &'p [u8],
) -> Result<Message<'t, 'p>, NoMessage> {
    let (values, chunk) = message_layout::read(protocol.layout(channel).table(), payload)
        .map_err(NoMessage::Unread)?;
    let is = |row: &&ClassRow| row.when().iter().all(|(cell, v)| values.get(*cell) == *v);
    let row = channel
        .classes()
        .iter()
        .find(is)
        .ok_or(NoMessage::NoClass)?;
    let message = Message { row, values, chunk };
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
    protocol: &TransferProtocol,
    class: Class,
    given: &[(Role, u64)],
    out: &mut [u8],
) -> Option<usize> {
    let (channel, row) = protocol.class(class)?;
    let mut values = Values::default();
    let held = row.when().iter().copied();
    let roles = given
        .iter()
        .filter_map(|(role, value)| Some((row.cell(*role)?, *value)));
    for (cell, value) in held.chain(roles) {
        if !values.set(cell, value) {
            return None;
        }
    }
    message_layout::write(protocol.layout(channel).table(), &values, out)
}
