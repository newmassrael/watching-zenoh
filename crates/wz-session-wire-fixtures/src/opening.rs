// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The replies of a far end that accepts a dial, which open a session before the bytes a harness
//! feeds it.

use alloc::vec::Vec;

use crate::{craft_initack_wire_with_caps, craft_openack_wire_with_lease};

/// The sequence-number and request-id resolutions (2 and 2, packed as the InitAck carries them)
/// and the batch size a session asks for that [`handshake_replies`] open: the InitAck answers them
/// unchanged, so nothing but the bytes fed after the handshake can refuse the session.
pub const SN_RES_BYTE: u8 = 2 | (2 << 2);
/// See [`SN_RES_BYTE`].
pub const BATCH: u16 = 1024;

/// What the far end answers, in order: the InitAck to the session's InitSyn and the OpenAck to its
/// OpenSyn. It names itself [`crate::FIXTURE_LISTENER_ZID`], which is the node an opened session
/// reports at the far end of its link.
///
/// The OpenAck states a lease of `lease_ms` milliseconds, which the session holds the far end to: one
/// that ends before the session has read what a harness feeds it ends the link there, and a lease of 0
/// ends it at the first instant a clock moves by.
pub fn handshake_replies(lease_ms: u32) -> [Vec<u8>; 2] {
    [
        craft_initack_wire_with_caps(&[0xC0, 0x01], SN_RES_BYTE, BATCH),
        craft_openack_wire_with_lease(0, lease_ms),
    ]
}
