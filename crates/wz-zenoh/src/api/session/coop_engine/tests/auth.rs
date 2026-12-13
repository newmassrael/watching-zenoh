//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a session's link
// authentication on the cooperative engine; upstream has no file of them, and none of them is
// upstream's.

//! The authentication a document states for a session's links on the cooperative engine, as
//! upstream's default build runs it (`transport/auth/usrpwd` and `transport/auth/pubkey`,
//! `io/zenoh-transport/src/unicast/establishment/ext/auth/`): a peer that listens over a
//! dictionary admits a client that presents a user of it and no other, and a session that holds
//! an RSA identity presents it and reaches no listener that asks none.

use zenoh_core::Wait;

use super::{free_port, heard, put_until_heard};
use crate::api::config::Config;

/// A dictionary file of the users a listener admits, removed when it is dropped.
pub(super) struct Dictionary(std::path::PathBuf);

impl Dictionary {
    pub(super) fn of(name: &str, entries: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "wz-zenoh-coop-usrpwd-{name}-{}",
            std::process::id()
        ));
        std::fs::write(&path, entries).expect("the dictionary is written");
        Self(path)
    }

    /// The path as a json5 string.
    pub(super) fn quoted(&self) -> String {
        format!("{:?}", self.0.to_str().expect("a temp path in UTF-8"))
    }
}

impl Drop for Dictionary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A peer that looks for nobody and listens on `endpoint`, its links under `auth`.
fn listener(endpoint: &str, auth: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "peer", listen: {{ endpoints: [{endpoint}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ auth: {{ {auth} }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// A client that dials `endpoint` once, its links under `auth`.
fn client(endpoint: &str, auth: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "client", connect: {{ endpoints: [{endpoint}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ auth: {{ {auth} }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

fn presenting(password: &str) -> String {
    format!(r#"usrpwd: {{ user: "alice", password: "{password}" }}"#)
}

/// A client that presents a user of the listener's dictionary with its password opens, and what
/// it puts reaches the listener's subscriber. Turned red by a build whose cooperative engine
/// carries no user-password authentication, which refuses both documents by the key.
#[test]
fn a_client_that_presents_a_user_of_the_dictionary_reaches_the_listener() {
    let dictionary = Dictionary::of("admits", "alice:secret\n");
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let asking = format!("usrpwd: {{ dictionary_file: {} }}", dictionary.quoted());
    let listening = crate::open(listener(&endpoint, &asking))
        .wait()
        .expect("a peer that asks for a user of its dictionary opens");
    let presented = crate::open(client(&endpoint, &presenting("secret")))
        .wait()
        .expect("a client that presents the right password opens");
    let (callback, received) = heard();
    let _subscriber = listening
        .declare_subscriber("lab/coop/auth")
        .callback(callback)
        .wait()
        .expect("declares");
    assert_eq!(
        put_until_heard(&presented, "lab/coop/auth", "in", &received).as_deref(),
        Some("lab/coop/auth Put in")
    );
}

/// A listener that asks for a user admits no client that presents a wrong password or none: the
/// client's open, which dials only the listener, fails. The CONTROL is the same client with the
/// right password, which opens. Turned red by a listener that runs no authentication on the links
/// it takes, which admits every client.
#[test]
fn a_listener_that_asks_for_a_user_admits_no_client_without_its_password() {
    let dictionary = Dictionary::of("refuses", "alice:secret\n");
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let asking = format!("usrpwd: {{ dictionary_file: {} }}", dictionary.quoted());
    let _listening = crate::open(listener(&endpoint, &asking))
        .wait()
        .expect("a peer that asks for a user of its dictionary opens");
    let opens = |auth: &str| crate::open(client(&endpoint, auth)).wait().is_ok();
    assert!(opens(&presenting("secret")), "CONTROL: the right password");
    assert!(!opens(&presenting("wrong")), "a wrong password");
    assert!(!opens(""), "no credential");
}

/// An RSA identity, a test key generated for these tests alone.
const PUBLIC_PEM: &str = "-----BEGIN RSA PUBLIC KEY-----
MEgCQQDD3nfu/5PR//5VHKTIFoTCVF+JT969Np0Qm4pmi6ZJ89OdtSSa/09HL5ZB
3Gpx0cf+IyLn9b6yiWJrvKVNRp6ZAgMBAAE=
-----END RSA PUBLIC KEY-----
";
const PRIVATE_PEM: &str = "-----BEGIN RSA PRIVATE KEY-----
MIIBPQIBAAJBAMPed+7/k9H//lUcpMgWhMJUX4lP3r02nRCbimaLpknz0521JJr/
T0cvlkHcanHRx/4jIuf1vrKJYmu8pU1GnpkCAwEAAQJBAJwAAxvKWQxnzEQzlRZ7
wO8ZziGKCIhBCCWjDD8SOLYqZP2rZj/s9Xz1yLC3LM9oA+6cv+IXtpXWtADBYyr2
J1ECIQDkKlgYxC8rO2zzcRmwKj4gFNFeOebUhWo3lf7hTLGUtQIhANvDgELMHEQw
vme2vjK+8ruZkabdwulOMj3fNwAQ4NTVAiEA0w60ZVx8wYH7+4kgmQvKYgS/02i+
NNKg+YA/wIsgLY0CIQCs+bR63y1gfv1fpPcP+jwUbUu3i9Veza2+BXPFGYPeAQIh
AMfWTALt/yrw3nAqwcdvq31a4EbUatCzbmvgdIQv6RPn
-----END RSA PRIVATE KEY-----
";

fn holding_the_identity() -> String {
    format!("pubkey: {{ public_key_pem: {PUBLIC_PEM:?}, private_key_pem: {PRIVATE_PEM:?} }}")
}

/// A session that holds an RSA identity opens and presents it on each link it dials: it reaches
/// no listener that asks for no key, as upstream's initiator ends a handshake whose answer carries
/// none, and no listener that holds an identity of its own, which admits no peer key since its
/// document can name none, as upstream's reads none. The CONTROL is the same client with no
/// identity, which reaches the listener that asks none. Turned red by a build whose cooperative
/// engine carries no public-key authentication, which refuses the identity's document by the key,
/// or one that dials without presenting it.
#[test]
fn a_session_that_holds_an_identity_presents_it_on_the_links_it_dials() {
    let plain_at = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let _plain = crate::open(listener(&plain_at, ""))
        .wait()
        .expect("a peer that asks for nothing opens");
    let keyed_at = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let _keyed = crate::open(listener(&keyed_at, &holding_the_identity()))
        .wait()
        .expect("a peer that holds an identity opens");
    let opens = |endpoint: &str, auth: &str| crate::open(client(endpoint, auth)).wait().is_ok();
    assert!(opens(&plain_at, ""), "CONTROL: no identity, no ask");
    assert!(
        !opens(&plain_at, &holding_the_identity()),
        "an identity presented to a listener that asks none"
    );
    assert!(
        !opens(&keyed_at, &holding_the_identity()),
        "an identity presented to a listener that admits no key"
    );
}

/// A key added to a listener that holds an identity is admitted from its next handshake: the client
/// that presents it, refused while the listener's set was empty, opens once the key is added. The
/// CONTROL is the same client before the add. Turned red by a door that adds to a set the links'
/// methods do not read, which leaves the client refused.
#[cfg(feature = "internal")]
#[test]
fn a_key_added_to_a_listener_is_admitted_from_its_next_handshake() {
    let keyed_at = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let keyed = crate::open(listener(&keyed_at, &holding_the_identity()))
        .wait()
        .expect("a peer that holds an identity opens");
    let opens = || {
        crate::open(client(&keyed_at, &holding_the_identity()))
            .wait()
            .is_ok()
    };
    assert!(!opens(), "CONTROL: the listener admits no key yet");
    keyed
        .add_pubkey(PUBLIC_PEM)
        .expect("a PKCS#1 public key is added to a session that holds an identity");
    assert!(opens(), "the key the listener was given");
    keyed
        .add_pubkey(PUBLIC_PEM)
        .expect("a key the set holds already is added as it was");
    assert!(opens(), "the key, added twice, is still admitted");
}

/// A session whose document names no identity runs no public-key authentication and has no set
/// to add to; and text that is no PKCS#1 public key, the private half among them, is refused and
/// admits nobody. Turned red by a door that answers Ok where nothing was added.
#[cfg(feature = "internal")]
#[test]
fn a_key_is_refused_by_a_session_with_no_identity_and_as_text_that_is_no_public_key() {
    let plain_at = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let plain = crate::open(listener(&plain_at, ""))
        .wait()
        .expect("a peer that asks for nothing opens");
    assert!(
        plain.add_pubkey(PUBLIC_PEM).is_err(),
        "a session with no identity has no set of peer keys"
    );
    let keyed_at = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let keyed = crate::open(listener(&keyed_at, &holding_the_identity()))
        .wait()
        .expect("a peer that holds an identity opens");
    assert!(
        keyed.add_pubkey("not a key").is_err(),
        "text that is no PEM"
    );
    assert!(
        keyed.add_pubkey(PRIVATE_PEM).is_err(),
        "a private key is no public key"
    );
    assert!(
        crate::open(client(&keyed_at, &holding_the_identity()))
            .wait()
            .is_err(),
        "a refused add admits nobody"
    );
}
