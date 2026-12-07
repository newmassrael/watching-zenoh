// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The vectors of RFC 9001 appendix A over ring: the check a library is held to passes over a
//! right one and stops at a wrong one, and the keys the appendix prints are the ones the library
//! is handed.

use std::vec::Vec;

use super::hex;
use super::ring_crypto::{Fault, Faulty, RingCrypto, Watched};
use crate::conformance::rfc9001;
use crate::crypto::Secret;
use crate::keys::{header_key, packet_keys};

/// Every value of the appendix that holds for this crate's suite, over ring.
#[test]
fn the_rfcs_vectors_hold_over_ring() {
    rfc9001(&RingCrypto);
}

/// The check has teeth: a library whose expansion is off by a bit stops at the first secret.
#[test]
#[should_panic(expected = "A.1: the dialer's Initial secret")]
fn a_library_that_expands_wrongly_does_not_hold() {
    rfc9001(&Faulty(Fault::Expand));
}

/// One whose tag is off by a bit stops at the first packet it seals.
#[test]
#[should_panic(expected = "A.2: the packet as sealed")]
fn a_library_that_seals_wrongly_does_not_hold() {
    rfc9001(&Faulty(Fault::Seal));
}

/// So does one whose header mask is.
#[test]
#[should_panic(expected = "A.2: the packet as sealed")]
fn a_library_that_masks_wrongly_does_not_hold() {
    rfc9001(&Faulty(Fault::Mask));
}

/// A.1: the key, the IV and the header key of each Initial secret. The keys are read where the
/// library is handed them, since a key it holds is not read back.
#[test]
fn the_initial_keys_are_the_rfcs() {
    let cases = [
        (
            "c00cf151ca5be075ed0ebfb5c80323c42d6b7db67881289af4008f1f6c357aea",
            "1f369613dd76d5467730efcbe3b1a22d",
            "fa044b2f42a3fd3b46fb255c",
            "9f50449e04a0e810283a1e9933adedd2",
        ),
        (
            "3c199828fd139efd216c155ad844cc81fb82fa8d7446fa7d78be803acdda951b",
            "cf3a5331653c364c88f0f379b6067e37",
            "0ac1493ca1905853b0bba03e",
            "c206b8d9b9f0f37644430b490eeaa314",
        ),
    ];
    for (of, key, iv, header) in cases {
        let secret: Secret = hex(of).try_into().expect("a secret of 32 bytes");
        let crypto = Watched::willing();
        let packet = packet_keys(&crypto, &secret).expect("the packet key");
        assert_eq!(packet.iv.to_vec(), hex(iv));
        let _header = header_key(&crypto, &secret).expect("the header key");
        let handed: Vec<Vec<u8>> = crypto.handed().iter().map(|key| key.to_vec()).collect();
        assert_eq!(handed, [hex(key), hex(header)]);
    }
}
