// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! QUIC's packet protection before the library started: every call is refused, none reaches PSA
//! Crypto uninitialised. The library starts once per process and cannot be stopped, so this binary
//! runs in a process of its own, and its control, the same calls answered, comes after the start.

#![cfg(all(feature = "vendored", feature = "quic"))]

use wz_test_panics as _;

use wz_quic::crypto::{Crypto, Refused, IV_LEN, KEY_LEN, SAMPLE_LEN, TAG_LEN};
use wz_tls_mbedtls::channel::start;
use wz_tls_mbedtls::quic::PsaQuic;

const KEY: [u8; KEY_LEN] = [0x11; KEY_LEN];

/// Red if a call before the start reached PSA Crypto (its own state error is a refusal too, so
/// the C side's `started` test is what keeps the key store's statics unread), or if the control
/// after the start were refused, which would make the refusals before it say nothing.
#[test]
fn every_quic_call_before_the_library_started_is_refused() {
    assert_eq!(PsaQuic.extract(b"salt", b"input"), Err(Refused));
    let mut out = [0u8; 32];
    assert_eq!(PsaQuic.expand(&[0u8; 32], b"info", &mut out), Err(Refused));
    assert!(PsaQuic.packet_key(&KEY).is_err());
    assert!(PsaQuic.header_key(&KEY).is_err());

    let arena: &'static mut [u8] = vec![0u8; 256 << 10].leak();
    start(arena).expect("the library starts on its arena");

    // CONTROL: the same calls, answered.
    let secret = PsaQuic.extract(b"salt", b"input").expect("a secret");
    assert_eq!(PsaQuic.expand(&secret, b"info", &mut out), Ok(()));
    let packet = PsaQuic.packet_key(&KEY).expect("a packet key");
    let header = PsaQuic.header_key(&KEY).expect("a header key");
    let mut payload = [0u8; TAG_LEN];
    assert_eq!(
        PsaQuic.seal(&packet, &[0u8; IV_LEN], b"header", &mut payload),
        Ok(())
    );
    assert!(PsaQuic.header_mask(&header, &[0u8; SAMPLE_LEN]).is_ok());
}
