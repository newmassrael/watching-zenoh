// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key a `tls/` link presents and a pre-shared one leave no block of the heap holding them
//! once the last session made of them is gone: none given back as it was, and none kept for the
//! program (`wz_capi_coop::tls`). The allocator that looks is this executable's own, which is why
//! the file is an executable of its own.

#![cfg(any(feature = "tls-mbedtls", feature = "tls-rustls"))]

use wz_test_panics as _;

#[path = "../../wz-platform/tests/support/freed_secret.rs"]
mod freed_secret;

use freed_secret::{left_by, FreedSecrets};
use rcgen::{CertificateParams, KeyPair};
use wz_capi_coop::tls::{HostChannel, HostTls};
use wz_platform::tls_material::CapiTlsConfig;
use wz_runtime_posix::host;

#[global_allocator]
static GLOBAL: FreedSecrets = FreedSecrets;

/// The links of one session of `config`.
fn open<H: HostChannel>(config: CapiTlsConfig) -> HostTls<host::TcpDial, host::Clock, H> {
    HostTls::from_config(host::TcpDial::DEFAULT, &config, 1_000, &host::Clock)
        .unwrap_or_else(|refused| panic!("the material makes a listener: {refused}"))
}

/// Two sessions of one material, the first closed while the second is open, leave none of
/// `secret`. The library is started, and the table of the open material given its room, by a
/// session before them. CONTROL: a session never closed leaves it.
#[cfg(feature = "tls-mbedtls")]
fn leaves_nothing<H: HostChannel>(config: impl Fn() -> CapiTlsConfig, secret: &[u8]) {
    drop(open::<H>(config()));
    let secrets: &'static [&'static [u8]] = vec![&*secret.to_vec().leak()].leak();
    let left = left_by(secrets, || {
        let first = open::<H>(config());
        let second = open::<H>(config());
        drop(first);
        assert!(second.carries_any());
    });
    assert_eq!(left, 0);
    let kept = left_by(secrets, || std::mem::forget(open::<H>(config())));
    assert!(kept > 0, "CONTROL: a session that stays open holds it");
}

/// The material of a listener that presents `key`.
fn listening(key: &KeyPair) -> impl Fn() -> CapiTlsConfig {
    let params = CertificateParams::new(vec![String::from("localhost")]).expect("parameters");
    let chain = params.self_signed(key).expect("a certificate").pem();
    let key = key.serialize_pem();
    move || CapiTlsConfig {
        listen_cert_pem: Some(chain.clone().into_bytes()),
        listen_key_pem: Some(key.clone().into_bytes().into()),
        ..CapiTlsConfig::default()
    }
}

/// Mbed TLS: the text of the key as the config states it. Turned red by a table that keeps the
/// text beside an identity made for the program, or by the copy handed to the library dropped as
/// it is (`identity_of`).
#[cfg(feature = "tls-mbedtls")]
#[test]
fn an_mbedtls_identity_leaves_nothing_of_its_key() {
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let pem = key.serialize_pem();
    let text = pem.lines().nth(2).expect("a second line of the key");
    leaves_nothing::<wz_capi_coop::tls::MbedTls>(listening(&key), text.as_bytes());
}

/// rustls: the key as its PEM decodes, which the provider signs with in a form of its own. The
/// text is not looked for: rustls' PEM reader gives back the base64 it gathered as it is. Turned
/// red by an identity that keeps the bytes it was read from, or gives them back as they are
/// (`KeyBytes`).
#[cfg(feature = "tls-rustls")]
#[test]
fn a_rustls_identity_leaves_nothing_of_its_keys_bytes() {
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let der = key.serialize_der();
    let scalar = der.get(36..68).expect("the private scalar of a P-256 key");
    let config = listening(&key);
    drop(open::<wz_capi_coop::tls::RustlsTls>(config()));
    let secrets: &'static [&'static [u8]] = vec![&*scalar.to_vec().leak()].leak();
    let left = left_by(secrets, || {
        drop(open::<wz_capi_coop::tls::RustlsTls>(config()));
    });
    assert_eq!(left, 0);
}

/// A pre-shared key. Turned red by a table that keeps the key for the program.
#[cfg(all(feature = "tls-mbedtls", feature = "link-tls-psk"))]
#[test]
fn a_pre_shared_key_leaves_nothing() {
    use wz_platform::tls_material::{PskMaterial, TlsPsk};

    const KEY: &[u8] = b"0badc0de-5eed-0badc0de";
    let config = || CapiTlsConfig {
        psk: PskMaterial::of(TlsPsk {
            key: KEY.to_vec().into(),
            identity: b"device".to_vec(),
            takes_tls12: false,
        }),
        ..CapiTlsConfig::default()
    };
    leaves_nothing::<wz_capi_coop::tls::MbedTls>(config, KEY);
}
