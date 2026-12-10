// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Packet protection (RFC 9001, 5.3 and 5.4) and the Retry tag (5.8).
//!
//! A packet is protected where it lies. This module reads no header: where the packet number
//! begins is the caller's to say, from the header it wrote or walked, and the number's length is
//! read from the first byte, where the header states it.

use crate::crypto::{Crypto, Refused, Tag, IV_LEN, KEY_LEN, MASK_LEN, SAMPLE_LEN, TAG_LEN};
use crate::keys::PacketKeys;

/// Where a header's sample begins, counted from the packet number's first byte: past the longest
/// number, whatever the number's length (RFC 9001, 5.4.2).
const SAMPLE_OFFSET: usize = 4;
/// The bit of the first byte that says the header is a long one. It is not masked.
const LONG_FORM: u8 = 0x80;
/// The bits of a long header's first byte the mask covers: the reserved bits and the number's
/// length.
const LONG_MASKED: u8 = 0x0f;
/// Those of a short header's: the key phase with them.
const SHORT_MASKED: u8 = 0x1f;
/// The bits of an unmasked first byte that hold the packet number's length, less one.
const NUMBER_LEN: u8 = 0x03;

/// The key and nonce every Retry tag of version 1 is made with (RFC 9001, 5.8).
const RETRY_KEY: [u8; KEY_LEN] = [
    0xbe, 0x0c, 0x69, 0x0b, 0x9f, 0x66, 0x57, 0x5a, 0x1d, 0x76, 0x6b, 0x54, 0xe3, 0x68, 0xc8, 0x4e,
];
const RETRY_NONCE: [u8; IV_LEN] = [
    0x46, 0x15, 0x99, 0xd3, 0x5d, 0x63, 0x2b, 0xf2, 0x23, 0x98, 0x25, 0xbb,
];

/// Why a packet was not sealed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotSealed {
    /// The bytes are not a packet that can be sealed: fewer bytes from the packet number's first
    /// than the longest number and a header's sample take, or a number said to begin in the
    /// first byte.
    Shape,
    /// The library refused a call.
    Refused,
}

/// Why a packet was not opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotOpened {
    /// Too short to be a protected packet: no whole sample behind the longest packet number, or
    /// no tag behind the payload.
    Short,
    /// The tag does not verify: the packet is not this key's, or not as it was sealed.
    Forged,
    /// The library refused a call.
    Refused,
}

/// A header with its mask taken off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unmasked {
    /// The first byte as it was written.
    pub first: u8,
    /// The packet number's bytes as they were written: the low bytes of the number.
    pub truncated: u32,
    /// Where the payload begins: past the packet number.
    pub payload_at: usize,
}

/// The nonce of the packet numbered `packet_number` under `iv` (RFC 9001, 5.3).
pub fn nonce(iv: &[u8; IV_LEN], packet_number: u64) -> [u8; IV_LEN] {
    let mut nonce = *iv;
    let number = packet_number.to_be_bytes();
    for (byte, number) in nonce[IV_LEN - number.len()..].iter_mut().zip(number) {
        *byte ^= number;
    }
    nonce
}

/// Seals one packet in place and masks its header.
///
/// `packet` is the whole packet: its header as it is written, the packet number's bytes at
/// `number_at`, the payload, and [`TAG_LEN`] bytes for the tag. `packet_number` is the whole
/// number the bytes in the header are the low bytes of.
pub fn seal<C: Crypto>(
    crypto: &C,
    keys: &PacketKeys<C>,
    header: &C::HeaderKey,
    packet: &mut [u8],
    number_at: usize,
    packet_number: u64,
) -> Result<(), NotSealed> {
    let sample = sample_at(packet, number_at).ok_or(NotSealed::Shape)?;
    let payload_at = number_at + number_len(packet[0]);
    let (head, payload) = packet.split_at_mut(payload_at);
    crypto
        .seal(&keys.key, &nonce(&keys.iv, packet_number), head, payload)
        .map_err(|Refused| NotSealed::Refused)?;
    let mask = mask_of(crypto, header, packet, sample).map_err(|Refused| NotSealed::Refused)?;
    packet[0] ^= mask[0] & masked_bits(packet[0]);
    lay(&mask, &mut packet[number_at..payload_at]);
    Ok(())
}

/// Takes the mask off one packet's header, in place.
///
/// `packet` is the whole packet, and `number_at` where its packet number begins. The number's
/// length is known only once the first byte is unmasked, which is why this is a step of its own:
/// the caller reads the number and, in a short header, the key phase from what is returned, and
/// then knows the whole number and the key to [`open`] with.
pub fn unmask<C: Crypto>(
    crypto: &C,
    header: &C::HeaderKey,
    packet: &mut [u8],
    number_at: usize,
) -> Result<Unmasked, NotOpened> {
    let sample = sample_at(packet, number_at).ok_or(NotOpened::Short)?;
    let mask = mask_of(crypto, header, packet, sample).map_err(|Refused| NotOpened::Refused)?;
    packet[0] ^= mask[0] & masked_bits(packet[0]);
    let first = packet[0];
    let payload_at = number_at + number_len(first);
    let number = &mut packet[number_at..payload_at];
    lay(&mask, number);
    let truncated = number
        .iter()
        .fold(0u32, |low, byte| (low << 8) | u32::from(*byte));
    Ok(Unmasked {
        first,
        truncated,
        payload_at,
    })
}

/// Opens one packet's payload in place, and returns the plaintext's length: it lies at
/// `payload_at`.
///
/// `packet` is the whole packet with its header unmasked, and `packet_number` its whole number.
pub fn open<C: Crypto>(
    crypto: &C,
    keys: &PacketKeys<C>,
    packet: &mut [u8],
    payload_at: usize,
    packet_number: u64,
) -> Result<usize, NotOpened> {
    if payload_at > packet.len() || packet.len() - payload_at < TAG_LEN {
        return Err(NotOpened::Short);
    }
    let (head, payload) = packet.split_at_mut(payload_at);
    match crypto.open(&keys.key, &nonce(&keys.iv, packet_number), head, payload) {
        Ok(Tag::Verified) => Ok(payload.len() - TAG_LEN),
        Ok(Tag::Forged) => Err(NotOpened::Forged),
        Err(Refused) => Err(NotOpened::Refused),
    }
}

/// The tag of a Retry packet (RFC 9001, 5.8).
///
/// `pseudo_packet` is what the tag covers: the length of the destination connection id of the
/// Initial packet the Retry answers, that id, and the Retry packet without its tag.
pub fn retry_tag<C: Crypto>(crypto: &C, pseudo_packet: &[u8]) -> Result<[u8; TAG_LEN], Refused> {
    let key = crypto.packet_key(&RETRY_KEY)?;
    // Nothing is sealed but the tag: the plaintext is empty.
    let mut tag = [0u8; TAG_LEN];
    crypto.seal(&key, &RETRY_NONCE, pseudo_packet, &mut tag)?;
    Ok(tag)
}

/// The bytes of the packet number an unmasked first byte states.
fn number_len(first: u8) -> usize {
    usize::from(first & NUMBER_LEN) + 1
}

/// The bits of a first byte the mask covers. The form bit is outside them in either form, so the
/// answer is the same before the mask and after it.
fn masked_bits(first: u8) -> u8 {
    if first & LONG_FORM != 0 {
        LONG_MASKED
    } else {
        SHORT_MASKED
    }
}

/// Where the sample of a packet whose number begins at `number_at` lies. `None` when the packet
/// ends before the sample does, or when the number is said to begin in the first byte, which is
/// the header's.
///
/// A packet with a whole sample has its tag too: the tag is as long as the sample, and the
/// payload begins no later than the sample does.
fn sample_at(packet: &[u8], number_at: usize) -> Option<usize> {
    let end = number_at.checked_add(SAMPLE_OFFSET + SAMPLE_LEN)?;
    (number_at != 0 && packet.len() >= end).then_some(number_at + SAMPLE_OFFSET)
}

fn mask_of<C: Crypto>(
    crypto: &C,
    header: &C::HeaderKey,
    packet: &[u8],
    sample: usize,
) -> Result<[u8; MASK_LEN], Refused> {
    let mut bytes = [0u8; SAMPLE_LEN];
    bytes.copy_from_slice(&packet[sample..sample + SAMPLE_LEN]);
    crypto.header_mask(header, &bytes)
}

/// Lays the mask's bytes behind its first over a packet number's.
fn lay(mask: &[u8; MASK_LEN], number: &mut [u8]) {
    for (byte, mask) in number.iter_mut().zip(&mask[1..]) {
        *byte ^= mask;
    }
}
