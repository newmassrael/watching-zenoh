// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The crate's keys and its packet protection against the vectors of RFC 9001 and against two
//! other ends' protection, with the trait filled over ring.

mod other_ends;
mod refusals;
mod rfc9001;
mod ring_crypto;
mod table;

use std::vec;
use std::vec::Vec;

use crate::conformance::DESTINATION;
use crate::crypto::{Crypto, Secret, TAG_LEN};
use crate::keys::{header_key, packet_keys, PacketKeys};

/// The bytes a text of hexadecimal digits states, whatever blanks it holds.
fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .map(|byte| (byte as char).to_digit(16).expect("a hexadecimal digit") as u8)
        .collect();
    assert_eq!(digits.len() % 2, 0, "whole bytes");
    digits
        .chunks(2)
        .map(|pair| (pair[0] << 4) | pair[1])
        .collect()
}

/// One direction's keys at one level.
struct Direction<C: Crypto> {
    packet: PacketKeys<C>,
    header: C::HeaderKey,
}

fn direction<C: Crypto>(crypto: &C, secret: &Secret) -> Direction<C> {
    Direction {
        packet: packet_keys(crypto, secret).expect("the packet key"),
        header: header_key(crypto, secret).expect("the header key"),
    }
}

/// An Initial packet not yet protected, with the room of its tag, and where its packet number
/// begins. The number is written on four bytes, and nothing is the source connection id or the
/// token.
fn initial(packet_number: u32, payload: &[u8]) -> (Vec<u8>, usize) {
    let mut packet = vec![0xc3];
    packet.extend_from_slice(&1u32.to_be_bytes());
    packet.push(DESTINATION.len() as u8);
    packet.extend_from_slice(&DESTINATION);
    packet.extend_from_slice(&[0, 0]);
    let length = 4 + payload.len() + TAG_LEN;
    assert!(length < (1 << 14), "a length of two bytes");
    packet.extend_from_slice(&(0x4000 | length as u16).to_be_bytes());
    let number_at = packet.len();
    packet.extend_from_slice(&packet_number.to_be_bytes());
    packet.extend_from_slice(payload);
    packet.extend_from_slice(&[0; TAG_LEN]);
    (packet, number_at)
}

/// A packet with a short header not yet protected, its destination connection id the one above
/// and its number on one byte, with the room of its tag; and where its number begins.
fn one_rtt(key_phase: bool, packet_number: u64, payload: &[u8]) -> (Vec<u8>, usize) {
    let mut packet = vec![0x40 | if key_phase { 0x04 } else { 0 }];
    packet.extend_from_slice(&DESTINATION);
    let number_at = packet.len();
    packet.push(packet_number as u8);
    packet.extend_from_slice(payload);
    packet.extend_from_slice(&[0; TAG_LEN]);
    (packet, number_at)
}
