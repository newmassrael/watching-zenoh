// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Packets crossing between this crate and two other implementations of the same protection:
//! rustls's QUIC keys, which a stock peer protects its packets with, and the capture reader's
//! opener.

use rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256;
use rustls::quic::{Keys, Version};
use rustls::Side;
use wz_tls_record::quic::{LongHeader, QuicKeys, QuicVersion};
use wz_tls_record::Suite;

use super::ring_crypto::RingCrypto;
use super::{direction, initial, one_rtt, DESTINATION};
use crate::crypto::{Secret, SAMPLE_LEN, TAG_LEN};
use crate::keys::{initial_secrets, next_secret};
use crate::protect::{open, seal, unmask};

const PAYLOAD: &[u8] = b"the frames of a packet, as far as its protection knows";

/// rustls's Initial keys of the appendix's connection, as `side` holds them.
fn rustls_initial(side: Side) -> Keys {
    // By the accessor: the suite's enum has one variant or two by what else the build turned on
    // in rustls.
    let suite = TLS13_AES_128_GCM_SHA256
        .tls13()
        .expect("a suite of TLS 1.3");
    let quic = suite.quic.expect("the ring provider's QUIC keys");
    Keys::initial(Version::V1, suite, quic, &DESTINATION, side)
}

/// The secret one end's Initial packets are under.
fn initial_secret(of: Side) -> Secret {
    let secrets = initial_secrets(&RingCrypto, &DESTINATION).expect("the secrets");
    match of {
        Side::Client => secrets.dialer,
        Side::Server => secrets.listener,
    }
}

fn other(side: Side) -> Side {
    match side {
        Side::Client => Side::Server,
        Side::Server => Side::Client,
    }
}

/// What each end seals here, rustls opens as the other end.
#[test]
fn rustls_opens_what_is_sealed_here() {
    for sender in [Side::Client, Side::Server] {
        let keys = direction(&RingCrypto, &initial_secret(sender));
        let (mut packet, number_at) = initial(7, PAYLOAD);
        seal(
            &RingCrypto,
            &keys.packet,
            &keys.header,
            &mut packet,
            number_at,
            7,
        )
        .expect("sealed");
        // Protected at all: the first byte is masked and the payload is not in the packet.
        assert_ne!(packet[0], 0xc3);
        assert!(!packet.windows(PAYLOAD.len()).any(|bytes| bytes == PAYLOAD));

        let theirs = rustls_initial(other(sender)).remote;
        let sample = packet[number_at + 4..number_at + 4 + SAMPLE_LEN].to_vec();
        let (first, rest) = packet.split_at_mut(1);
        theirs
            .header
            .decrypt_in_place(
                &sample,
                &mut first[0],
                &mut rest[number_at - 1..number_at + 3],
            )
            .expect("rustls unmasks");
        assert_eq!(packet[0], 0xc3);
        assert_eq!(packet[number_at..number_at + 4], 7u32.to_be_bytes());
        let (header, payload) = packet.split_at_mut(number_at + 4);
        let opened = theirs
            .packet
            .decrypt_in_place(7, header, payload)
            .expect("rustls opens");
        assert_eq!(opened, PAYLOAD);
    }
}

/// What rustls seals as each end opens here.
#[test]
fn what_rustls_seals_opens_here() {
    for sender in [Side::Client, Side::Server] {
        let theirs = rustls_initial(sender).local;
        let (mut packet, number_at) = initial(7, PAYLOAD);
        let payload_at = number_at + 4;
        let (header, payload) = packet.split_at_mut(payload_at);
        let tag = theirs
            .packet
            .encrypt_in_place(7, header, &mut payload[..PAYLOAD.len()])
            .expect("rustls seals");
        payload[PAYLOAD.len()..].copy_from_slice(tag.as_ref());
        let sample = packet[number_at + 4..number_at + 4 + SAMPLE_LEN].to_vec();
        let (first, rest) = packet.split_at_mut(1);
        theirs
            .header
            .encrypt_in_place(
                &sample,
                &mut first[0],
                &mut rest[number_at - 1..number_at + 3],
            )
            .expect("rustls masks");

        let keys = direction(&RingCrypto, &initial_secret(sender));
        let header = unmask(&RingCrypto, &keys.header, &mut packet, number_at).expect("unmasked");
        assert_eq!(
            (header.first, header.truncated, header.payload_at),
            (0xc3, 7, payload_at)
        );
        let len = open(&RingCrypto, &keys.packet, &mut packet, payload_at, 7).expect("opened");
        assert_eq!(packet[payload_at..payload_at + len], *PAYLOAD);
    }
}

/// An Initial packet sealed here is one the capture reader walks and opens, from the connection
/// id alone.
#[test]
fn the_capture_reader_opens_an_initial_sealed_here() {
    let keys = direction(&RingCrypto, &initial_secret(Side::Client));
    let (mut packet, number_at) = initial(7, PAYLOAD);
    seal(
        &RingCrypto,
        &keys.packet,
        &keys.header,
        &mut packet,
        number_at,
        7,
    )
    .expect("sealed");

    let walked = LongHeader::parse(&packet).expect("a long header");
    assert_eq!(walked.packet_number_offset, number_at);
    assert_eq!(walked.remainder_len, packet.len() - number_at);
    let (theirs, _) = QuicKeys::initial(QuicVersion::V1, &DESTINATION);
    let header = theirs
        .unprotect_header(&mut packet, number_at)
        .expect("the reader unmasks");
    assert_eq!((header.first, header.truncated_packet_number), (0xc3, 7));
    let (header, payload) = packet.split_at_mut(header.payload_offset);
    assert_eq!(
        theirs.open(7, header, payload).expect("the reader opens"),
        PAYLOAD
    );
}

/// A packet with a short header, under keys of a traffic secret: the mask covers the key phase,
/// and the number's low byte is all the header holds of it.
#[test]
fn the_capture_reader_opens_a_short_header_sealed_here() {
    let secret: Secret = core::array::from_fn(|at| at as u8 ^ 0x5a);
    let packet_number = 0x0012_342a;
    let keys = direction(&RingCrypto, &secret);
    let (mut packet, number_at) = one_rtt(true, packet_number, PAYLOAD);
    seal(
        &RingCrypto,
        &keys.packet,
        &keys.header,
        &mut packet,
        number_at,
        packet_number,
    )
    .expect("sealed");

    let theirs = QuicKeys::derive(Suite::Aes128GcmSha256, &secret);
    let header = theirs
        .unprotect_header(&mut packet, number_at)
        .expect("the reader unmasks");
    assert_eq!((header.first, header.truncated_packet_number), (0x44, 0x2a));
    let (header, payload) = packet.split_at_mut(header.payload_offset);
    let opened = theirs
        .open(packet_number, header, payload)
        .expect("the reader opens");
    assert_eq!(opened, PAYLOAD);
}

/// A key update: the next phase's packets are under the next secret's key and IV and the first
/// phase's header key, and the reader, which derives the next secret itself, opens them so.
#[test]
fn the_capture_reader_opens_the_next_key_phase_sealed_here() {
    let secret: Secret = core::array::from_fn(|at| at as u8 ^ 0x5a);
    let first = direction(&RingCrypto, &secret);
    let next = next_secret(&RingCrypto, &secret).expect("the next secret");
    let keys = direction(&RingCrypto, &next);
    let (mut packet, number_at) = one_rtt(true, 9, PAYLOAD);
    seal(
        &RingCrypto,
        &keys.packet,
        &first.header,
        &mut packet,
        number_at,
        9,
    )
    .expect("sealed");

    let mut their_next = [0u8; 32];
    wz_tls_record::expand_label(
        Suite::Aes128GcmSha256,
        &secret,
        b"quic ku",
        &[],
        &mut their_next,
    );
    assert_eq!(next, their_next);
    let theirs = QuicKeys::derive(Suite::Aes128GcmSha256, &their_next)
        .with_header_protection_of(&QuicKeys::derive(Suite::Aes128GcmSha256, &secret));
    let header = theirs
        .unprotect_header(&mut packet, number_at)
        .expect("the reader unmasks");
    assert_eq!((header.first, header.truncated_packet_number), (0x44, 9));
    let (header, payload) = packet.split_at_mut(header.payload_offset);
    assert_eq!(
        theirs.open(9, header, payload).expect("the reader opens"),
        PAYLOAD
    );
}

/// A short header sealed here opens here, its number on one byte, so that the payload begins
/// before the sample does. The reader opens the same seal above, so the two halves agree with
/// more than each other.
#[test]
fn a_short_header_opens_here() {
    let secret: Secret = core::array::from_fn(|at| at as u8 ^ 0x5a);
    let keys = direction(&RingCrypto, &secret);
    let (mut packet, number_at) = one_rtt(false, 0x0100, PAYLOAD);
    seal(
        &RingCrypto,
        &keys.packet,
        &keys.header,
        &mut packet,
        number_at,
        0x0100,
    )
    .expect("sealed");
    assert_eq!(packet.len(), number_at + 1 + PAYLOAD.len() + TAG_LEN);

    let header = unmask(&RingCrypto, &keys.header, &mut packet, number_at).expect("unmasked");
    assert_eq!(
        (header.first, header.truncated, header.payload_at),
        (0x40, 0, number_at + 1)
    );
    let len = open(
        &RingCrypto,
        &keys.packet,
        &mut packet,
        header.payload_at,
        0x0100,
    )
    .expect("opened");
    assert_eq!(packet[header.payload_at..header.payload_at + len], *PAYLOAD);
}
