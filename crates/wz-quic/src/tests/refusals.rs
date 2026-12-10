// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What is refused: a packet that is not as it was sealed, bytes of no packet's shape, and a
//! library that refuses a call. Each test runs its control first, the same steps on what must
//! pass.

use core::fmt::Debug;
use std::vec::Vec;

use super::ring_crypto::{RingCrypto, Watched};
use super::{direction, initial, one_rtt, Direction, DESTINATION};
use crate::crypto::{Refused, Secret, TAG_LEN};
use crate::keys::{header_key, initial_secrets, next_secret, packet_keys};
use crate::protect::{open, retry_tag, seal, unmask, NotOpened, NotSealed};

const PAYLOAD: &[u8] = b"the frames of a packet";
const NUMBER: u64 = 7;

fn dialer() -> Direction<RingCrypto> {
    let secrets = initial_secrets(&RingCrypto, &DESTINATION).expect("the secrets");
    direction(&RingCrypto, &secrets.dialer)
}

/// The dialer's Initial packet, sealed, and where its number begins.
fn sealed(keys: &Direction<RingCrypto>) -> (Vec<u8>, usize) {
    let (mut packet, number_at) = initial(NUMBER as u32, PAYLOAD);
    seal(
        &RingCrypto,
        &keys.packet,
        &keys.header,
        &mut packet,
        number_at,
        NUMBER,
    )
    .expect("sealed");
    (packet, number_at)
}

/// Unmasks and opens `packet` as the packet numbered `packet_number`; the plaintext when it opens.
fn opened(
    keys: &Direction<RingCrypto>,
    mut packet: Vec<u8>,
    number_at: usize,
    packet_number: u64,
) -> Result<Vec<u8>, NotOpened> {
    let header = unmask(&RingCrypto, &keys.header, &mut packet, number_at)?;
    let len = open(
        &RingCrypto,
        &keys.packet,
        &mut packet,
        header.payload_at,
        packet_number,
    )?;
    Ok(packet[header.payload_at..header.payload_at + len].to_vec())
}

/// One bit of a sealed packet changed, whichever byte it is in, and the packet does not open.
#[test]
fn a_packet_changed_on_its_way_is_forged() {
    let keys = dialer();
    let (packet, number_at) = sealed(&keys);
    assert_eq!(
        opened(&keys, packet.clone(), number_at, NUMBER).as_deref(),
        Ok(PAYLOAD)
    );

    for at in 0..packet.len() {
        let mut changed = packet.clone();
        changed[at] ^= 0x10;
        assert_eq!(
            opened(&keys, changed, number_at, NUMBER),
            Err(NotOpened::Forged),
            "byte {at}"
        );
    }
}

/// The same with the mask already off, so that every byte the tag covers is changed as the tag
/// covers it: the header, the payload and the tag itself.
#[test]
fn a_packet_changed_under_its_mask_is_forged() {
    let keys = dialer();
    let (mut packet, number_at) = sealed(&keys);
    let header = unmask(&RingCrypto, &keys.header, &mut packet, number_at).expect("unmasked");
    let mut control = packet.clone();
    let len = open(
        &RingCrypto,
        &keys.packet,
        &mut control,
        header.payload_at,
        NUMBER,
    );
    assert_eq!(len, Ok(PAYLOAD.len()));

    for at in 0..packet.len() {
        let mut changed = packet.clone();
        changed[at] ^= 0x01;
        assert_eq!(
            open(
                &RingCrypto,
                &keys.packet,
                &mut changed,
                header.payload_at,
                NUMBER
            ),
            Err(NotOpened::Forged),
            "byte {at}"
        );
    }
}

/// A packet opens under its own number and its own direction's keys, and under no other.
#[test]
fn another_number_or_another_directions_key_is_forged() {
    let keys = dialer();
    let (packet, number_at) = sealed(&keys);
    assert_eq!(
        opened(&keys, packet.clone(), number_at, NUMBER).as_deref(),
        Ok(PAYLOAD)
    );

    assert_eq!(
        opened(&keys, packet.clone(), number_at, NUMBER + 1),
        Err(NotOpened::Forged)
    );
    let secrets = initial_secrets(&RingCrypto, &DESTINATION).expect("the secrets");
    let listener = direction(&RingCrypto, &secrets.listener);
    assert_eq!(
        opened(&listener, packet, number_at, NUMBER),
        Err(NotOpened::Forged)
    );
}

/// The shortest packet there is seals; one byte fewer, or a number said to begin where none
/// does, is no packet.
#[test]
fn bytes_of_no_packets_shape_are_not_sealed() {
    let keys = dialer();
    let seal_at = |packet: &mut [u8], number_at: usize| {
        seal(
            &RingCrypto,
            &keys.packet,
            &keys.header,
            packet,
            number_at,
            NUMBER,
        )
    };

    // A number of four bytes and nothing behind it but the tag.
    let (shortest, number_at) = initial(NUMBER as u32, &[]);
    assert_eq!(seal_at(&mut shortest.clone(), number_at), Ok(()));
    let mut cut = shortest[..shortest.len() - 1].to_vec();
    assert_eq!(seal_at(&mut cut, number_at), Err(NotSealed::Shape));
    assert_eq!(seal_at(&mut shortest.clone(), 0), Err(NotSealed::Shape));
    assert_eq!(
        seal_at(&mut shortest.clone(), usize::MAX),
        Err(NotSealed::Shape)
    );
    assert_eq!(seal_at(&mut [], 1), Err(NotSealed::Shape));

    // A number of one byte needs three bytes of payload behind it for the sample to be whole.
    let (three, number_at) = one_rtt(false, NUMBER, &[1, 1, 1]);
    assert_eq!(seal_at(&mut three.clone(), number_at), Ok(()));
    let (two, number_at) = one_rtt(false, NUMBER, &[1, 1]);
    assert_eq!(seal_at(&mut two.clone(), number_at), Err(NotSealed::Shape));
}

/// The shortest packet unmasks and opens; fewer bytes than a sample or a tag are no packet.
#[test]
fn bytes_too_short_are_not_unmasked_and_not_opened() {
    let keys = dialer();
    let (mut shortest, number_at) = initial(NUMBER as u32, &[]);
    seal(
        &RingCrypto,
        &keys.packet,
        &keys.header,
        &mut shortest,
        number_at,
        NUMBER,
    )
    .expect("sealed");
    let unmask_at = |packet: &mut [u8], number_at: usize| {
        unmask(&RingCrypto, &keys.header, packet, number_at).map(|header| header.payload_at)
    };
    let open_at = |packet: &mut [u8], payload_at: usize| {
        open(&RingCrypto, &keys.packet, packet, payload_at, NUMBER)
    };

    let mut control = shortest.clone();
    let payload_at = number_at + 4;
    assert_eq!(unmask_at(&mut control, number_at), Ok(payload_at));
    assert_eq!(open_at(&mut control, payload_at), Ok(0));

    let mut cut = shortest[..shortest.len() - 1].to_vec();
    assert_eq!(unmask_at(&mut cut, number_at), Err(NotOpened::Short));
    assert_eq!(unmask_at(&mut shortest.clone(), 0), Err(NotOpened::Short));
    assert_eq!(
        unmask_at(&mut shortest.clone(), usize::MAX),
        Err(NotOpened::Short)
    );

    // A payload of a tag's length is judged by its tag; a shorter one, or one said to begin past
    // the packet, is not judged at all.
    let len = shortest.len();
    assert_eq!(
        open_at(&mut shortest.clone(), len - TAG_LEN),
        Err(NotOpened::Forged)
    );
    assert_eq!(
        open_at(&mut shortest.clone(), len - TAG_LEN + 1),
        Err(NotOpened::Short)
    );
    assert_eq!(open_at(&mut shortest.clone(), len), Err(NotOpened::Short));
    assert_eq!(
        open_at(&mut shortest.clone(), len + 1),
        Err(NotOpened::Short)
    );
}

/// `run` makes `calls` calls of the library: answered them all it succeeds, and refused any one
/// of them it comes back with `refused` and leaves no key held.
fn refused_at_each_call<T, E: Copy + Debug + PartialEq>(
    calls: usize,
    refused: E,
    run: impl Fn(&Watched) -> Result<T, E>,
) {
    let crypto = Watched::answering(calls);
    assert!(run(&crypto).is_ok(), "answered {calls} calls");
    assert_eq!(crypto.held(), 0);
    for answered in 0..calls {
        let crypto = Watched::answering(answered);
        assert_eq!(run(&crypto).err(), Some(refused), "answered {answered}");
        assert_eq!(crypto.held(), 0, "answered {answered}");
    }
}

/// A library that refuses a call: the derivation, the seal or the opening it was part of comes
/// back refused, whichever call it was, and no key stays held.
#[test]
fn a_library_that_refuses_a_call_refuses_the_whole() {
    let secret: Secret = [0x5a; 32];
    refused_at_each_call(3, Refused, |crypto| initial_secrets(crypto, &DESTINATION));
    refused_at_each_call(3, Refused, |crypto| packet_keys(crypto, &secret));
    refused_at_each_call(2, Refused, |crypto| header_key(crypto, &secret));
    refused_at_each_call(1, Refused, |crypto| next_secret(crypto, &secret));
    refused_at_each_call(2, Refused, |crypto| retry_tag(crypto, &DESTINATION));

    // The keys are a willing library's; the calls made with them are counted by another.
    let willing = Watched::willing();
    let keys = direction(&willing, &secret);
    assert_eq!(willing.held(), 2);
    let (packet, number_at) = initial(NUMBER as u32, PAYLOAD);
    refused_at_each_call(2, NotSealed::Refused, |crypto| {
        seal(
            crypto,
            &keys.packet,
            &keys.header,
            &mut packet.clone(),
            number_at,
            NUMBER,
        )
    });
    let mut on_wire = packet;
    seal(
        &willing,
        &keys.packet,
        &keys.header,
        &mut on_wire,
        number_at,
        NUMBER,
    )
    .expect("sealed");
    refused_at_each_call(1, NotOpened::Refused, |crypto| {
        unmask(crypto, &keys.header, &mut on_wire.clone(), number_at)
    });
    let header = unmask(&willing, &keys.header, &mut on_wire, number_at).expect("unmasked");
    refused_at_each_call(1, NotOpened::Refused, |crypto| {
        open(
            crypto,
            &keys.packet,
            &mut on_wire.clone(),
            header.payload_at,
            NUMBER,
        )
    });

    drop(keys);
    assert_eq!(willing.held(), 0);
}
