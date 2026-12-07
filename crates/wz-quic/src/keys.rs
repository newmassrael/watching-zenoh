// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The secrets and keys of packet protection (RFC 9001, 5.1, 5.2 and 6).
//!
//! A level's secret gives each direction three things: a packet key with its IV, and a header
//! key. A key update replaces the first two from the next secret and keeps the header key
//! (RFC 9001, 6), which is why they are derived apart here.

use crate::crypto::{Crypto, Refused, Secret, IV_LEN, KEY_LEN};
use crate::tls13::{expand_label, Label};

/// The salt version 1 extracts its Initial secret with (RFC 9001, 5.2).
const INITIAL_SALT: [u8; 20] = [
    0x38, 0x76, 0x2c, 0xf7, 0xf5, 0x59, 0x34, 0xb3, 0x4d, 0x17, 0x9a, 0xe6, 0xa4, 0xc8, 0x0c, 0xad,
    0xcc, 0xbb, 0x7f, 0x0a,
];

const DIALER_INITIAL: Label = Label::new(b"client in");
const LISTENER_INITIAL: Label = Label::new(b"server in");
const PACKET_KEY: Label = Label::new(b"quic key");
const PACKET_IV: Label = Label::new(b"quic iv");
const HEADER_KEY: Label = Label::new(b"quic hp");
const KEY_UPDATE: Label = Label::new(b"quic ku");

/// The secrets Initial packets are protected under, one for what each end sends.
pub struct InitialSecrets {
    /// What the dialer's Initial packets are protected under.
    pub dialer: Secret,
    /// What the listener's are.
    pub listener: Secret,
}

/// The key one direction's payloads are sealed with at one level and in one key phase, and its
/// IV.
pub struct PacketKeys<C: Crypto> {
    /// The key, held by the library.
    pub key: C::PacketKey,
    /// What a packet's number is laid over to make its nonce.
    pub iv: [u8; IV_LEN],
}

/// The Initial secrets of a connection, from the destination connection id of the dialer's first
/// Initial packet (RFC 9001, 5.2).
pub fn initial_secrets<C: Crypto>(
    crypto: &C,
    destination: &[u8],
) -> Result<InitialSecrets, Refused> {
    let initial = crypto.extract(&INITIAL_SALT, destination)?;
    Ok(InitialSecrets {
        dialer: expand_label(crypto, &initial, &DIALER_INITIAL)?,
        listener: expand_label(crypto, &initial, &LISTENER_INITIAL)?,
    })
}

/// The packet key and IV of `secret` (RFC 9001, 5.1).
pub fn packet_keys<C: Crypto>(crypto: &C, secret: &Secret) -> Result<PacketKeys<C>, Refused> {
    let iv = expand_label(crypto, secret, &PACKET_IV)?;
    let key: [u8; KEY_LEN] = expand_label(crypto, secret, &PACKET_KEY)?;
    Ok(PacketKeys {
        key: crypto.packet_key(&key)?,
        iv,
    })
}

/// The header key of `secret` (RFC 9001, 5.1).
pub fn header_key<C: Crypto>(crypto: &C, secret: &Secret) -> Result<C::HeaderKey, Refused> {
    let key: [u8; KEY_LEN] = expand_label(crypto, secret, &HEADER_KEY)?;
    crypto.header_key(&key)
}

/// The secret of the key phase after `secret`'s (RFC 9001, 6.1).
pub fn next_secret<C: Crypto>(crypto: &C, secret: &Secret) -> Result<Secret, Refused> {
    expand_label(crypto, secret, &KEY_UPDATE)
}
