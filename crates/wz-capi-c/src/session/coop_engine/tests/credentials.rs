// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session presents of itself on the links it dials and asks of those it accepts, by its
//! config, on sessions of this library that meet in the simulated world (`crate::sim_world`): a
//! client a listener serves holds its stream, and one it does not ends.

use super::pair::Entries;

use crate::result::Z_ESESSION_CLOSED;
use crate::sim_world::{Node, World};

/// Asserts whether the listener of `world` serves a client that dials it and states `stated`: one it
/// serves holds the one stream that stands, and one it does not has no attempt left and ends.
fn dial(world: &std::sync::Arc<World>, stated: &Entries, served: bool, what: &str) {
    let mut entries = vec![
        ("mode", "\"client\"".to_owned()),
        ("connect/endpoints", format!("[\"{}\"]", World::locator(0))),
    ];
    entries.extend_from_slice(stated);
    let dialled = world.streams().0;
    let client = world.opened(&entries, what);
    if served {
        world.turns_to_rest();
        assert_eq!(world.streams(), (dialled + 1, 1), "{what}");
        world.let_go([client]);
    } else {
        assert_eq!(world.turns_until_ended(client), Z_ESESSION_CLOSED, "{what}");
        assert_eq!(world.streams(), (dialled + 1, 0), "{what}");
    }
    world.turns_to_rest();
}

/// A peer that listens on the world's first locator and states `stated`.
fn listener(world: &std::sync::Arc<World>, stated: &Entries) -> Node {
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
    ];
    entries.extend_from_slice(stated);
    world.opened(&entries, "the peer listens")
}

/// A peer whose config names a usrpwd dictionary admits only a client that presents a user of it with
/// that user's password: a wrong password and no credential are not served, and the CONTROL, the
/// right password, is. Turned red by an open that leaves the document's dictionary or credential out
/// of the engine's config (the CONTROL is not served, or every client is).
#[cfg(feature = "auth_usrpwd")]
#[test]
fn a_peer_with_a_dictionary_admits_only_the_password_it_holds() {
    use std::io::Write as _;

    let mut dictionary = tempfile::NamedTempFile::new().expect("a temp file");
    writeln!(dictionary, "alice:secret").expect("the dictionary is written");
    let dictionary = format!("{:?}", dictionary.path().to_str().expect("a UTF-8 path"));
    let world = World::new();
    let peer = listener(
        &world,
        &[("transport/auth/usrpwd/dictionary_file", dictionary)],
    );
    let credential = |password: &str| {
        [
            ("transport/auth/usrpwd/user", "\"alice\"".to_owned()),
            ("transport/auth/usrpwd/password", format!("{password:?}")),
        ]
    };
    dial(
        &world,
        &credential("secret"),
        true,
        "CONTROL: the right password",
    );
    dial(&world, &credential("wrong"), false, "a wrong password");
    dial(&world, &[], false, "no credential");
    world.end([peer]);
}

/// An RSA identity, a test key generated for these tests alone.
#[cfg(feature = "auth_pubkey")]
const PUBLIC_PEM: &str = "-----BEGIN RSA PUBLIC KEY-----
MEgCQQDD3nfu/5PR//5VHKTIFoTCVF+JT969Np0Qm4pmi6ZJ89OdtSSa/09HL5ZB
3Gpx0cf+IyLn9b6yiWJrvKVNRp6ZAgMBAAE=
-----END RSA PUBLIC KEY-----
";
#[cfg(feature = "auth_pubkey")]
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

/// A config's RSA identity is the session's on both sides of its links, as upstream's is: a peer
/// that states one asks a key of the clients that dial it and admits none, since the set of peer
/// keys a config builds is empty, whether the client presents a key or none; and a client that
/// states one presents it, so a peer that asks none does not serve it. The CONTROL, neither stating
/// one, is served. Turned red by an open that leaves the document's identity out of the engine's
/// config (every client is served), or that admits every key it is shown.
#[cfg(feature = "auth_pubkey")]
#[test]
fn a_pubkey_identity_is_asked_and_presented_on_the_sessions_links() {
    let identity = [
        (
            "transport/auth/pubkey/public_key_pem",
            format!("{PUBLIC_PEM:?}"),
        ),
        (
            "transport/auth/pubkey/private_key_pem",
            format!("{PRIVATE_PEM:?}"),
        ),
    ];
    let none: &Entries = &[];
    let world = World::new();
    let plain = listener(&world, none);
    dial(&world, none, true, "CONTROL: neither states an identity");
    dial(&world, &identity, false, "a peer that asks no key");
    world.end([plain]);
    let world = World::new();
    let keyed = listener(&world, &identity);
    dial(&world, none, false, "a client that presents no key");
    let unknown = "a key the peer's empty set does not hold";
    dial(&world, &identity, false, unknown);
    world.end([keyed]);
}
