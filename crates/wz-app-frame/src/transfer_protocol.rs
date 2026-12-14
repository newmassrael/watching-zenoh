// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A TRANSFER PROTOCOL, and what a node and a tool do with it per sample: read a payload as a
//! message of one of its channels, and write one.
//!
//! The protocol itself (its data model, the description it is read from and every refusal of that
//! description) is read once and is `wz-app-schema`'s (`transfer_protocol`), built for size;
//! it is re-exported here.

pub use wz_app_schema::transfer_protocol::*;

pub use crate::transfer_message::{Message, NoMessage, Numbers};

use crate::transfer_message::{self, read_by};

/// Read `payload` as a message of the channel at `channel` of `protocol`'s.
pub fn read<'p>(
    protocol: &TransferProtocol,
    channel: usize,
    payload: &'p [u8],
) -> Result<Message<'p>, NoMessage> {
    let carried = protocol.channels().get(channel);
    let rows = protocol.classes(channel);
    let mut message = Message::NONE;
    read_by(
        protocol.layout(carried.ok_or(NoMessage::NoClass)?).table(),
        rows.map(|row| (row.class(), protocol.when(row), row.roles())),
        payload,
        &mut message,
    )?;
    Ok(message)
}

/// Write a message of `class` with the numbers `given` into the start of `out`
/// ([`transfer_message::write`]).
pub fn write(
    protocol: &TransferProtocol,
    class: Class,
    given: &[(Role, u64)],
    out: &mut [u8],
) -> Option<usize> {
    transfer_message::write(&protocol.plan(), class, &Numbers::of(given), out)
}
