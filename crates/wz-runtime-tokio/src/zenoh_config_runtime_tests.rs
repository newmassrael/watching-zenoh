// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The configuration reader's tests that need this runtime: the scheme census against what
//! `bind_endpoint` opens, the mapping from `WzConfig` onto a stock node's document, and the
//! pubkey identity through the loader. The reader itself is `wz-open-plan`'s, and its own tests
//! are there.

use crate::zenoh_config::{
    link_scheme_feature, WhatAmI, ZenohNodeConfig, LINK_SCHEME_FEATURES, ZENOH_LINK_PROTOCOLS,
};

// R2070 (open-debt item 487) — the second column of the reader's scheme catalogue names the
// features of this runtime, the one that compiles each link backend in, so this crate's manifest
// is the one to read: a feature renamed here would otherwise leave the defect message telling an
// operator to enable a feature that no longer exists. The manifest is the crate's own file, not a
// fixture, so the assertion is about the crate rather than about a copy of it.
#[test]
fn every_scheme_names_a_cargo_feature_that_this_crate_actually_declares() {
    const MANIFEST: &str = include_str!("../Cargo.toml");
    // Every scheme upstream carries has a row, so no scheme escapes the check below.
    for proto in ZENOH_LINK_PROTOCOLS {
        assert!(
            LINK_SCHEME_FEATURES
                .iter()
                .any(|(scheme, _)| scheme == proto),
            "{proto} has no catalogue entry"
        );
    }
    for (scheme, feature) in LINK_SCHEME_FEATURES {
        assert!(
            MANIFEST
                .lines()
                .any(|line| line.starts_with(&format!("{feature} ="))),
            "{scheme} names the {feature} feature, which this crate does not declare"
        );
    }
}

// R2070 (open-debt item 487) — the census is only worth anything if it
// says what the BUILD does rather than what a list says, so the oracle
// here is `bind_locator` itself, asked once per upstream scheme. Gated on
// the session-open module's own predicate: without it there is nothing to
// ask, which is exactly the case `compiled_in_link_schemes` answers with
// an empty set.
#[cfg(all(feature = "transport-link-tcp", feature = "transport-unicast"))]
#[tokio::test]
async fn the_compiled_in_scheme_census_agrees_with_what_bind_locator_does() {
    use crate::session_open::{bind_endpoint, COMPILED_IN_LINK_SCHEMES, NOT_COMPILED_IN_MARKER};

    // One probe endpoint per scheme, each chosen so that a build which DOES
    // carry the backend leaves nothing behind: port 0 for the IP family
    // (an ephemeral bind, dropped at once), a path under `/proc` for the
    // two filesystem schemes (no directory can be made there, so no socket
    // can be left), and a device name that is not a tty for serial.
    const PROBES: &[(&str, &str)] = &[
        ("tcp", "tcp/127.0.0.1:0"),
        ("udp", "udp/127.0.0.1:0"),
        ("tls", "tls/127.0.0.1:0"),
        ("quic", "quic/127.0.0.1:0"),
        ("serial", "serial//dev/wz-no-such-tty#baudrate=9600"),
        ("unixsock-stream", "unixsock-stream//proc/wz-no-dir/x.sock"),
        ("unixpipe", "unixpipe//proc/wz-no-dir/x.pipe"),
        ("vsock", "vsock/2:0"),
        ("ws", "ws/127.0.0.1:0"),
    ];

    // The population is the UPSTREAM surface, so a scheme zenoh gains
    // arrives here as a missing probe rather than as silence.
    for proto in ZENOH_LINK_PROTOCOLS {
        assert!(
            PROBES.iter().any(|(scheme, _)| scheme == proto),
            "{proto} has no probe: a scheme entered ZENOH_LINK_PROTOCOLS \
             without anyone deciding whether this build can open it"
        );
    }
    // And the census may not name a scheme the upstream list does not —
    // the ratchet that keeps `quic-datagram` from acquiring a scheme of
    // its own here while its link crate keeps sharing `"quic"`.
    for scheme in COMPILED_IN_LINK_SCHEMES {
        assert!(
            ZENOH_LINK_PROTOCOLS.contains(scheme),
            "{scheme} is compiled in but is not a scheme stock zenoh carries"
        );
    }

    for (scheme, endpoint) in PROBES {
        let refusal = match bind_endpoint(endpoint).await {
            Ok(listener) => {
                drop(listener);
                None
            }
            // Every other failure — no cert, address unavailable, no such
            // device — means the backend IS here and the address is not.
            Err(e) => {
                let message = e.to_string();
                message.contains(NOT_COMPILED_IN_MARKER).then_some(message)
            }
        };
        assert_eq!(
            refusal.is_none(),
            COMPILED_IN_LINK_SCHEMES.contains(scheme),
            "{scheme}: the census says compiled-in={}, but bind_endpoint({endpoint:?}) says {}",
            COMPILED_IN_LINK_SCHEMES.contains(scheme),
            if refusal.is_some() {
                "the backend is absent"
            } else {
                "the backend is here"
            },
        );
        // And the SECOND column of the catalogue is checked against the
        // arm's own words. Each cfg-off arm names the feature that would
        // turn it on, a literal sitting beside the `#[cfg(feature = ...)]`
        // the compiler checks — so a scheme paired with the wrong feature
        // here is caught by the refusal itself rather than by a second
        // copy of the pairing. Nothing else reads that column, which is
        // how a hint like "enable transport-link-tls" could otherwise end
        // up printed for a `ws/...` endpoint.
        if let Some(message) = refusal {
            let feature = link_scheme_feature(scheme)
                .unwrap_or_else(|| panic!("{scheme} is refusable but has no catalogue entry"));
            assert!(
                message.contains(feature),
                "{scheme}: the catalogue says {feature}, but the arm refusing it says {message:?}"
            );
        }
    }
}

// R2070 — the census the binary actually answers with must agree with the
// module's, which is what makes `compiled_in_link_schemes()` safe to call
// from a caller that has no session-open module to reach into.
#[test]
fn the_always_compiled_accessor_answers_what_the_module_holds() {
    #[cfg(all(feature = "transport-link-tcp", feature = "transport-unicast"))]
    assert_eq!(
        crate::compiled_in_link_schemes(),
        crate::session_open::COMPILED_IN_LINK_SCHEMES
    );
    #[cfg(not(all(feature = "transport-link-tcp", feature = "transport-unicast")))]
    assert!(
        crate::compiled_in_link_schemes().is_empty(),
        "a build with no session-open module can open no scheme at all"
    );
}

#[test]
fn wz_transport_parameters_carry_onto_the_emitted_node() {
    // Built by FIELD ASSIGNMENT, not a struct literal with
    // `..Default::default()`: under `routing-peer` `WzConfig` carries a
    // PRIVATE `interceptors` field, and the literal form then fails to
    // compile with E0451 — on that feature arm only, which is why Layer
    // C1bf's per-crate `--all-features` clippy is where it surfaces and
    // why clippy's `field_reassign_with_default` suggestion must be
    // declined here.
    #[allow(clippy::field_reassign_with_default)]
    let wz = {
        let mut wz = crate::config::WzConfig::default();
        wz.whatami = WhatAmI::Router;
        wz.batch_size = 4096;
        wz.lease_ms = 7000;
        wz
    };
    let z = ZenohNodeConfig::from(&wz);
    assert_eq!(z.mode, WhatAmI::Router);
    assert_eq!(z.batch_size, wz.batch_size);
    assert_eq!(z.lease_ms, wz.lease_ms);
    let json = z.to_json5();
    assert!(json.contains("\"mode\": \"router\""), "{json}");
    assert!(
        json.contains(&format!("\"batch_size\": {}", wz.batch_size)),
        "{json}"
    );
    assert!(
        json.contains(&format!("\"lease\": {}", wz.lease_ms)),
        "{json}"
    );
}

/// R2627 — the JOIN: a config document, through the reader, through
/// `pubkey_pem_config`, through the loader, yields the key it named.
///
/// The reader test above and the loader's own tests are each correct about
/// their half, and the transposition this guards against lives in neither —
/// it lives in the mapping between them. A real keypair is used, because the
/// assertion is that the SAME key comes back, and only a real key can be
/// wrong in the way a swapped mapping would make it wrong: the public and
/// private PEMs are not interchangeable text, so a swap fails to decode.
#[cfg(feature = "access-extauth-pubkey")]
#[test]
fn a_configured_pubkey_identity_loads_through_the_one_mapping() {
    use wz_auth::pubkey::generate_keypair;
    use wz_auth::pubkey::rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};
    use wz_auth::pubkey::rsa::RsaPublicKey;

    let private = generate_keypair(512).expect("512-bit test RSA key");
    let public_pem = RsaPublicKey::from(&private)
        .to_pkcs1_pem(LineEnding::LF)
        .expect("public PEM");
    let private_pem = private.to_pkcs1_pem(LineEnding::LF).expect("private PEM");

    // Built as a JSON value so the multi-line PEM is escaped correctly rather
    // than hand-quoted into a raw string.
    let doc = serde_json::json!({
        "transport": { "auth": { "pubkey": {
            "public_key_pem": public_pem,
            "private_key_pem": private_pem.as_str(),
        } } }
    })
    .to_string();

    let ingest = ZenohNodeConfig::from_json5(&doc).unwrap();
    let loaded =
        crate::extauth_pubkey_identity::keypair_from_config(ingest.config.pubkey_pem_config())
            .expect("a configured, matched pair loads")
            .expect("and is reported configured");
    assert_eq!(loaded, private);
}

#[test]
fn the_zero_sentinel_of_an_unpopulated_wz_config_is_not_emitted() {
    // A default `WzConfig` carries `0` for the handshake-fixed fields (it
    // has not opened anything yet). Emitting that produces a config zenoh
    // accepts and cannot run, so the sentinel takes zenoh's default.
    let wz = crate::config::WzConfig::default();
    assert_eq!(wz.batch_size, 0);
    let z = ZenohNodeConfig::from(&wz);
    assert_eq!(z.batch_size, 65_535);
    assert_eq!(z.lease_ms, 10_000);
    assert!(z.validate().is_empty(), "{:?}", z.validate());
}
