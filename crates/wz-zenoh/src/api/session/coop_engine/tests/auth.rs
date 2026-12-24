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
//! an RSA identity presents it and reaches no listener that asks none. The sessions meet in the
//! simulated world (`crate::api::sim_world`), each test under each seed of the run: a client that is
//! refused is one that holds no link once the world rests, though its dial reached the listener.

use std::sync::Arc;

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::heard;
use super::two_peers::told;
use crate::api::sim_world::{Node, World};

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

/// A peer that listens on the world's locator `n`, its links under `auth`.
fn listener(world: &Arc<World>, n: u16, auth: &str) -> Node {
    world.opened(
        &format!(
            r#"{{ mode: "peer", listen: {{ endpoints: ["{}"] }},
                  transport: {{ auth: {{ {auth} }} }} }}"#,
            World::locator(n)
        ),
        "a peer whose document states how its links are authenticated opens",
    )
}

/// A client that dialled the world's locator `n`, its links under `auth`, the world at rest.
/// CONTROL: its dial reached the listener, so one that holds no link was refused there or gave up
/// itself, which ends its session.
fn client(world: &Arc<World>, n: u16, auth: &str) -> Node {
    let (before, _) = world.streams();
    let client = world.opened(
        &format!(
            r#"{{ mode: "client", connect: {{ endpoints: ["{}"] }},
                  transport: {{ auth: {{ {auth} }} }} }}"#,
            World::locator(n)
        ),
        "a client begins its dial",
    );
    client.may_end();
    world.turns_to_rest();
    let (accepted, _) = world.streams();
    assert!(accepted > before, "CONTROL: the dial reached the listener");
    client
}

/// Whether a client that dials the world's locator `n` under `auth` is admitted by the peer there:
/// it sees that peer once the world rests, and its session, whose one dial that was, is over where
/// it does not.
fn admitted(world: &Arc<World>, n: u16, auth: &str) -> bool {
    let client = client(world, n, auth);
    let met = client.info().peers_zid().wait().count() == 1;
    assert_eq!(client.is_over(), !met, "a refused client's session is over");
    met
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
    let asking = format!("usrpwd: {{ dictionary_file: {} }}", dictionary.quoted());
    each_seed(|seed| {
        let world = World::seeded(seed);
        let listening = listener(&world, 0, &asking);
        let presented = client(&world, 0, &presenting("secret"));
        let (callback, received) = heard();
        let _subscriber = listening
            .declare_subscriber("lab/coop/auth")
            .callback(callback)
            .wait()
            .expect("declares");
        world.turns_to_rest();
        presented.put("lab/coop/auth", "in").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(told(&received), ["lab/coop/auth Put in"]);
    });
}

/// A listener that asks for a user admits no client that presents a wrong password or none: the
/// client, which dials only the listener, sees nobody and its session is over. The CONTROL is the
/// same client with the right password, which sees the listener. Turned red by a listener that runs
/// no authentication on the links it takes, which admits every client.
#[test]
fn a_listener_that_asks_for_a_user_admits_no_client_without_its_password() {
    let dictionary = Dictionary::of("refuses", "alice:secret\n");
    let asking = format!("usrpwd: {{ dictionary_file: {} }}", dictionary.quoted());
    each_seed(|seed| {
        let world = World::seeded(seed);
        let _listening = listener(&world, 0, &asking);
        assert!(
            admitted(&world, 0, &presenting("secret")),
            "CONTROL: the right password"
        );
        assert!(
            !admitted(&world, 0, &presenting("wrong")),
            "a wrong password"
        );
        assert!(!admitted(&world, 0, ""), "no credential");
    });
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
    each_seed(|seed| {
        let world = World::seeded(seed);
        let _plain = listener(&world, 0, "");
        let _keyed = listener(&world, 1, &holding_the_identity());
        assert!(admitted(&world, 0, ""), "CONTROL: no identity, no ask");
        assert!(
            !admitted(&world, 0, &holding_the_identity()),
            "an identity presented to a listener that asks none"
        );
        assert!(
            !admitted(&world, 1, &holding_the_identity()),
            "an identity presented to a listener that admits no key"
        );
    });
}

/// A key added to a listener that holds an identity is admitted from its next handshake: the client
/// that presents it, refused while the listener's set was empty, is admitted once the key is added. The
/// CONTROL is the same client before the add. Turned red by a door that adds to a set the links'
/// methods do not read, which leaves the client refused.
#[cfg(feature = "internal")]
#[test]
fn a_key_added_to_a_listener_is_admitted_from_its_next_handshake() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let keyed = listener(&world, 0, &holding_the_identity());
        let presented = || admitted(&world, 0, &holding_the_identity());
        assert!(!presented(), "CONTROL: the listener admits no key yet");
        keyed
            .add_pubkey(PUBLIC_PEM)
            .expect("a PKCS#1 public key is added to a session that holds an identity");
        assert!(presented(), "the key the listener was given");
        keyed
            .add_pubkey(PUBLIC_PEM)
            .expect("a key the set holds already is added as it was");
        assert!(presented(), "the key, added twice, is still admitted");
    });
}

/// A session whose document names no identity runs no public-key authentication and has no set
/// to add to; and text that is no PKCS#1 public key, the private half among them, is refused and
/// admits nobody. Turned red by a door that answers Ok where nothing was added.
#[cfg(feature = "internal")]
#[test]
fn a_key_is_refused_by_a_session_with_no_identity_and_as_text_that_is_no_public_key() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let plain = listener(&world, 0, "");
        assert!(
            plain.add_pubkey(PUBLIC_PEM).is_err(),
            "a session with no identity has no set of peer keys"
        );
        let keyed = listener(&world, 1, &holding_the_identity());
        assert!(
            keyed.add_pubkey("not a key").is_err(),
            "text that is no PEM"
        );
        assert!(
            keyed.add_pubkey(PRIVATE_PEM).is_err(),
            "a private key is no public key"
        );
        assert!(
            !admitted(&world, 1, &holding_the_identity()),
            "a refused add admits nobody"
        );
    });
}
