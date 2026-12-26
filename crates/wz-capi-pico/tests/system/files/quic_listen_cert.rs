// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A `quic/` listen through the pico C ABI is made of the certificate chain and key whose files the
//! `Z_CONFIG_TLS_LISTEN_*` keys name: zenoh feeds one listen block to its `tls/` and its `quic/`
//! acceptor, so the keys are the ones a `tls/` listen reads. The open binds and waits for no peer,
//! so its answer is all that is read, and the close of a listener no peer reached ends.

use wz_capi_pico::{
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
};
use wz_host_test_support::localhost_cert_key_pem;

use crate::links::program_time::ProgramTime;
use crate::links::scratch::Scratch;
use crate::links::session::{config, value, Opened};

/// The listen opens with the keys, and is refused without them (the CONTROL). Turned red by a
/// listener bound with no certificate in place of the one the keys name.
#[test]
fn z_open_listen_quic_with_cert_config_binds() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let scratch = Scratch::new("quic-listen");
    let (cert, key) = localhost_cert_key_pem();
    let at = (Z_CONFIG_LISTEN_KEY, value("quic/127.0.0.1:0"));
    let bare = Opened::asked(config(&time, std::slice::from_ref(&at)));
    assert!(bare.is_err(), "CONTROL: a listen of no certificate opened");
    let keys = [
        at,
        (
            Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
            scratch.file("cert.pem", &cert),
        ),
        (
            Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
            scratch.file("key.pem", &key),
        ),
    ];
    Opened::of(config(&time, &keys), "the listen of a certificate");
}
