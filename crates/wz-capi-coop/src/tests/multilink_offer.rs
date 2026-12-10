// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multilink extension a session's links run when it holds more than one link to a peer
//! (`CoopConfig::max_links`): each link's handshake carries the session's key and learns the
//! peer's when both ends hold more than one, and a link whose peer holds one runs without it, as
//! upstream's extension stands down on a first message that carries none
//! (`io/zenoh-transport/src/unicast/establishment/ext/multilink.rs` @
//! `state.pubkey = None;`).
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use super::client_config;
use super::sim::SEEDS;
use super::transport_mode::{tapped_exchange_between, two_sessions_exchange_puts};
use crate::{CoopConfig, SessionMaxLinks};

/// The client's config, holding up to `max_links` links to a peer.
pub(super) fn holding(max_links: usize) -> CoopConfig {
    CoopConfig {
        max_links: Some(SessionMaxLinks::new(max_links).expect("more than one link")),
        ..client_config()
    }
}

/// The modulus of the session's key, which the extension's first message of each direction
/// carries.
const KEY_BYTES: usize = 512 / 8;

/// The first unit of one direction of a stream, behind its length of two bytes: the Init of that
/// direction.
fn init_of(stream: &[u8]) -> &[u8] {
    let len = usize::from(u16::from_le_bytes([stream[0], stream[1]]));
    &stream[2..2 + len]
}

/// The lengths of the InitSyn and the InitAck of a link between a listener of `at_listener` and
/// a client of `at_client` that exchanged puts.
fn init_lengths(at_listener: CoopConfig, at_client: CoopConfig) -> (usize, usize) {
    let tap = tapped_exchange_between(at_listener, at_client, b"put", SEEDS[0]);
    (init_of(&tap.towards).len(), init_of(&tap.from).len())
}

/// Two sessions that each hold more than one link to a peer reach each other, and the puts go
/// both ways. Turned red by a dispatch of the wrong side, whose messages do not answer each other,
/// which ends the handshake.
#[test]
fn sessions_that_each_hold_more_links_exchange_puts() {
    two_sessions_exchange_puts(|| holding(2), || holding(3), false);
}

/// The InitSyn of a client that holds more than one link carries its key, and the listener
/// answers with its own only when it holds more than one too; a link either end of which holds
/// one carries no key the other way, and its handshake still ends, so the puts go both ways. The
/// CONTROL is the link between two ends that hold one. Turned red by a transport that installs no
/// dispatch on its links, whose handshakes are the CONTROL's, or by one that installs it on a
/// session that holds one link.
#[test]
fn the_handshake_carries_the_key_only_where_its_end_holds_more_links() {
    let (syn, ack) = init_lengths(client_config(), client_config());
    let (both_syn, both_ack) = init_lengths(holding(2), holding(2));
    assert!(both_syn >= syn + KEY_BYTES, "{both_syn} against {syn}");
    assert!(both_ack >= ack + KEY_BYTES, "{both_ack} against {ack}");
    let (client_syn, client_ack) = init_lengths(client_config(), holding(2));
    assert_eq!(client_syn, both_syn, "the client offers its key");
    assert_eq!(client_ack, ack, "a listener that holds one answers none");
    let (listener_syn, listener_ack) = init_lengths(holding(2), client_config());
    assert_eq!(listener_syn, syn, "a client that holds one offers none");
    assert_eq!(listener_ack, ack, "nor is it answered with a key");
}
