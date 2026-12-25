// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `quic/` links of a session on the host's UDP, and the link of QUIC datagrams alone. A client
//! checks the address it dials against the listener's certificate, as zenoh-c's dial does where
//! `verify_name_on_connect` is unstated.

use wz_capi_c::result::Z_ENETWORK;
use wz_capi_c::session::z_internal_session_check;
use wz_host_test_support::named_cert_key_pem;

use crate::material::Identity;
use crate::opened::Opened;
use crate::session::{a_put_crosses, dialled, dialling, listening, port_of};

/// A certificate for the loopback address, and its key.
fn loopback_identity() -> Identity {
    Identity::of(named_cert_key_pem(&["127.0.0.1"]))
}

/// A peer that presents an identity of its own on `quic/` with `metadata` after the port, that
/// identity, and where it is dialled.
fn presenting(metadata: &str) -> (Opened, Identity, String) {
    let own = loopback_identity();
    let peer = listening(&format!("quic/127.0.0.1:0{metadata}"), &own.presented());
    let at = format!("quic/127.0.0.1:{}{metadata}", port_of(&peer));
    (peer, own, at)
}

/// A client that trusts the peer's certificate reaches it, and a put crosses each way whole, each
/// on a key of its own so neither session hears its own.
fn puts_cross_a_quic_link(metadata: &str) {
    let (peer, own, at) = presenting(metadata);
    let client = dialled(&at, &own.trusted());
    a_put_crosses(&client, &peer, "wz/links/quic/to-peer", 7);
    a_put_crosses(&peer, &client, "wz/links/quic/to-client", 11);
}

/// The QUIC connections under the config's material carry the session. Turned red by links built
/// without `with_quic` (the `quic/` endpoint is a scheme the stack does not carry and neither open
/// answers `Z_OK`), by a plan that reads no material for this engine (`CARRIES.tls`), or by QUIC TLS
/// made of other material than the config's.
#[test]
fn a_client_that_trusts_the_peers_certificate_reaches_it_over_quic() {
    puts_cross_a_quic_link("");
}

/// The same over the link of QUIC datagrams alone (`rel=0`): every frame of the session goes on a
/// datagram of its own. Turned red by a build that reads `rel=0` as a link it does not carry
/// (`wz-capi-coop`'s `quic-datagram` not forwarded), or by a datagram link that drops what it
/// carries.
#[cfg(feature = "transport_quic_datagram")]
#[test]
fn a_client_reaches_its_peer_over_a_link_of_quic_datagrams() {
    puts_cross_a_quic_link("?rel=0");
}

/// A client that trusts another certificate than the one the peer presents reaches nothing, and
/// the open answers zenoh-c's code for a session that could not be established. The CONTROL: a
/// client that trusts the peer's own certificate opens at the same endpoint. Turned red by a QUIC
/// dial that does not verify the chain against the roots it was given.
#[test]
fn a_quic_client_that_trusts_another_certificate_does_not_open() {
    let (_peer, own, at) = presenting("");
    let (code, refused) = dialling(&at, &loopback_identity().trusted());
    assert_eq!(code, Z_ENETWORK);
    // SAFETY: the session the open wrote.
    assert!(!unsafe { z_internal_session_check(&*refused) });
    dialled(&at, &own.trusted());
}
