// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `tls/` links of a session on the host's TCP. A client checks the name it dials,
//! `localhost`, against the listener's certificate, as zenoh-c's dial does where
//! `verify_name_on_connect` is unstated.

use wz_capi_c::result::{Z_EINVAL, Z_ENETWORK, Z_OK};
use wz_capi_c::session::z_internal_session_check;
use wz_host_test_support::localhost_cert_key_pem;

use crate::material::{rooted_in, Identity};
use crate::opened::Opened;
use crate::session::{a_put_crosses, dialled, dialling, listening, open, port_of};

/// A peer that presents an identity of its own on `tls/`, that identity, and where it is dialled. It
/// listens on its host by the name it is dialled by, so a listener that reads an address alone turns
/// every test here red.
fn presenting() -> (Opened, Identity, String) {
    let own = Identity::of(localhost_cert_key_pem());
    let peer = listening("tls/localhost:0", &own.presented());
    let at = format!("tls/localhost:{}", port_of(&peer));
    (peer, own, at)
}

/// A client that trusts the peer's certificate reaches it, and its put arrives whole: the secure
/// channel the config's material makes carries the session. Turned red by links built without
/// `with_tls` (the `tls/` endpoint is a scheme the stack does not carry and neither open answers
/// `Z_OK`), by a plan that does not read the material for this engine (`CARRIES.tls`), or by a
/// channel that drops what it carries.
#[test]
fn a_client_that_trusts_the_peers_certificate_reaches_it_over_tls() {
    let (peer, own, at) = presenting();
    a_put_crosses(&dialled(&at, &own.trusted()), &peer, "wz/links/tls", 7);
}

/// The sockets under a `tls/` link are placed as their endpoints state, read back from the kernel: the
/// peer's port on the device it names, the client's socket at the address it binds by, each with its
/// mark, and a put crosses the channel between them. Turned red by a stack that places the sockets of
/// its `tcp/` links alone.
#[cfg(target_os = "linux")]
#[test]
fn the_sockets_under_a_tls_link_are_placed_as_their_endpoints_state() {
    use wz_host_test_support::socket_place::{of_dial_to, of_listener};

    let own = Identity::of(localhost_cert_key_pem());
    let peer = listening("tls/127.0.0.1:0#iface=lo;dscp=0x28", &own.presented());
    let port = port_of(&peer);
    let held = of_listener(port);
    assert_eq!((held.device.as_str(), held.class), ("lo", 0x28));
    let at = format!("tls/localhost:{port}#bind=127.0.0.2:0;dscp=0x50");
    let client = dialled(&at, &own.trusted());
    let held = of_dial_to(port);
    assert_eq!((held.device.as_str(), held.class), ("", 0x50));
    assert_eq!(held.local.ip().octets(), [127, 0, 0, 2]);
    a_put_crosses(&client, &peer, "wz/links/tls-placed", 9);
}

/// A client that trusts another certificate than the one the peer presents reaches nothing, and so
/// does one that names no roots, which checks the peer's against the public ones: the handshake
/// refuses the chain, and the open answers zenoh-c's code for a session that could not be
/// established. Beside them, the CONTROL: a client that trusts the peer's own certificate opens at
/// the same port, so the refusal is the chain's and not the listener's absence. Turned red by a
/// dial that does not verify the chain against the roots it was given, or that falls back to the
/// public roots or to no channel.
#[test]
fn a_client_that_does_not_trust_the_peers_certificate_does_not_open() {
    let (_peer, own, at) = presenting();
    let stranger = Identity::of(localhost_cert_key_pem());
    for roots in [&stranger.trusted()[..], &[]] {
        let (code, refused) = dialling(&at, roots);
        assert_eq!(code, Z_ENETWORK, "{roots:?}");
        // SAFETY: the session the open wrote.
        assert!(!unsafe { z_internal_session_check(&*refused) });
    }
    dialled(&at, &own.trusted());
}

/// A `tls/` endpoint that states a key its link does not read refuses the open, to dial and to listen
/// on, with the code of a config the open cannot honour, wherever the key stands beside the checks
/// of its peer and where it is one of them misspelt: zenoh-c passes over such a key without a word,
/// and a check misspelt is made by nobody. Beside them, the CONTROL: the same dial with its checks
/// alone opens. Turned red by an open that passes over the key.
#[test]
fn a_tls_endpoint_that_states_a_key_its_link_does_not_read_opens_nothing() {
    let (_peer, own, at) = presenting();
    dialled(&format!("{at}#verify_name_on_connect=true"), &own.trusted());
    for unread in [
        "none=lo;verify_name_on_connect=true",
        "verify_name_on_connect=true;none=lo",
        "verify_names_on_connect=true",
        "root_ca_certificate_files=ca.pem",
    ] {
        let (code, _) = dialling(&format!("{at}#{unread}"), &own.trusted());
        assert_eq!(code, Z_EINVAL, "{unread}");
    }
    for unread in ["none=lo;enable_mtls=true", "enable_mlts=true"] {
        let mut stated = vec![
            ("mode", "\"peer\"".to_owned()),
            (
                "listen/endpoints",
                format!("[\"tls/localhost:0#{unread}\"]"),
            ),
        ];
        stated.extend(own.presented());
        stated.extend(own.trusted());
        let (code, _) = open(&stated);
        assert_eq!(code, Z_EINVAL, "{unread}");
    }
}

/// Read at the link, as zenoh-c's open reads it, a dial whose roots file is not there is refused as
/// it is made and nothing else: a client of it is refused as one that reached no node, as zenoh-c's
/// client is when its only endpoint fails, and a peer of it opens, as zenoh-c's peer does; a client
/// of the listener's own roots opens at the same port (the CONTROL). Turned red by the roots file
/// read at the open (`Build::CARRIES.tls_at_link` off, or the zenoh-c original's
/// `tls-material-at-link` off), which refuses both as unreadable material.
#[test]
fn a_dial_whose_roots_file_is_not_there_is_refused_alone() {
    let (_peer, own, at) = presenting();
    dialled(&at, &own.trusted());
    let gone = tempfile::tempdir().expect("a directory of the test's own");
    let no_roots = rooted_in(&gone.path().join("no-such-roots.pem"));

    let (code, refused) = dialling(&at, &no_roots);
    assert_eq!(code, Z_ENETWORK, "the client's one dial is refused");
    // SAFETY: the session the open wrote.
    assert!(!unsafe { z_internal_session_check(&*refused) });

    let mut unrooted = vec![
        ("mode", "\"peer\"".to_owned()),
        ("connect/endpoints", format!("[{at:?}]")),
    ];
    unrooted.extend(no_roots);
    let (code, _peer) = open(&unrooted);
    assert_eq!(code, Z_OK, "a peer whose roots file is not there opens");
}
