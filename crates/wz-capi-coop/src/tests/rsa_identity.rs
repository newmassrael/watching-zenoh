// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The public-key authentication a session's links run (`CoopConfig::pubkey`): a link the session
//! takes reaches Established only with a peer that presents an RSA key of the session's set and
//! proves it holds its private half, and a link it dials presents the session's identity and owes
//! the peer's in return, as upstream's two sides read
//! (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @
//! `async fn recv_init_syn(`, `recv_init_syn` and
//! `recv_init_ack`): a peer that asks nothing is not reached by a session that presents a key.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it, under each seed of its list.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use wz_auth::pubkey::generate_keypair;
use wz_auth::pubkey::rsa::{RsaPrivateKey, RsaPublicKey};
use wz_auth::pubkey::PubKeyLookup;

use super::client_config;
use super::sim::each_seed;
use super::transport_mode::{dial_one_that_must_reach, two_sessions_exchange_puts};
use crate::{CoopConfig, SessionPubKey};

fn key() -> RsaPrivateKey {
    generate_keypair(512).expect("a 512-bit test key")
}

/// A config that holds the identity `key` and admits the peer keys `admits`.
fn holding(key: &RsaPrivateKey, admits: &[RsaPublicKey]) -> crate::tests::Stated {
    client_config().with(|config| CoopConfig {
        pubkey: Some(SessionPubKey::new(
            key.clone(),
            PubKeyLookup::gated(admits.to_vec()),
        )),
        ..config
    })
}

/// A client whose key the listener admits reaches it, and the puts go both ways. Turned red by a
/// transport that installs no method on the links it dials, whose handshake the listener then
/// refuses.
#[test]
fn a_client_whose_key_the_listener_admits_exchanges_puts() {
    let (client, listener) = (key(), key());
    let admitted = [RsaPublicKey::from(&client)];
    two_sessions_exchange_puts(
        || holding(&listener, &admitted),
        || holding(&client, &[]),
        false,
    );
}

/// A listener admits no client whose key its set does not hold, an empty set none at all, and no
/// client that presents no key: the client's open, which must reach it, is refused, and the
/// listener holds no face of it. The CONTROL is the same open by a client whose key it admits.
/// Turned red by a transport that installs no method on the links it takes, which admits every
/// client.
#[test]
fn a_listener_admits_no_client_whose_key_it_does_not_hold() {
    let (client, listener, stranger) = (key(), key(), key());
    let admitted = [RsaPublicKey::from(&client)];
    each_seed(|seed| {
        assert_eq!(
            dial_one_that_must_reach(seed, holding(&listener, &admitted), holding(&client, &[])),
            (true, 1),
            "CONTROL: an admitted key reaches the listener"
        );
        assert_eq!(
            dial_one_that_must_reach(seed, holding(&listener, &admitted), holding(&stranger, &[])),
            (false, 0),
            "a key the set does not hold"
        );
        assert_eq!(
            dial_one_that_must_reach(seed, holding(&listener, &[]), holding(&client, &[])),
            (false, 0),
            "an empty set"
        );
        assert_eq!(
            dial_one_that_must_reach(seed, holding(&listener, &admitted), client_config()),
            (false, 0),
            "no key"
        );
    });
}

/// A client that presents a key reaches no listener that asks none: upstream's initiator ends a
/// handshake whose InitAck carries no key of the peer (`recv_init_ack`, "Missing PubKey
/// extension"). The CONTROL is the same pair with neither stating anything, which opens. Turned
/// red by an initiator that presents its key only when asked.
#[test]
fn a_client_that_presents_a_key_reaches_no_listener_that_asks_none() {
    let client = key();
    each_seed(|seed| {
        assert_eq!(
            dial_one_that_must_reach(seed, client_config(), client_config()),
            (true, 1),
            "CONTROL: neither end states anything"
        );
        assert_eq!(
            dial_one_that_must_reach(seed, client_config(), holding(&client, &[])),
            (false, 0)
        );
    });
}

/// A session that states both methods runs both on each link, in one dispatch: a client that
/// presents both reaches a listener that asks both, and one that presents its key alone does not.
/// Turned red by a transport that installs one method's dispatch over the other's.
#[cfg(feature = "auth-usrpwd")]
#[test]
fn a_session_that_states_both_methods_runs_both_on_each_link() {
    use crate::SessionUsrPwd;

    let (client, listener) = (key(), key());
    let admitted = [RsaPublicKey::from(&client)];
    let asking_both = || {
        holding(&listener, &admitted).with(|config| CoopConfig {
            usrpwd: Some(
                SessionUsrPwd::default().asking(vec![(b"alice".to_vec(), b"secret".to_vec())]),
            ),
            ..config
        })
    };
    let presenting_both = || {
        holding(&client, &[]).with(|config| CoopConfig {
            usrpwd: Some(
                SessionUsrPwd::default().presenting(b"alice".to_vec(), b"secret".to_vec()),
            ),
            ..config
        })
    };
    each_seed(|seed| {
        assert_eq!(
            dial_one_that_must_reach(seed, asking_both(), presenting_both()),
            (true, 1),
            "CONTROL: both presented"
        );
        assert_eq!(
            dial_one_that_must_reach(seed, asking_both(), holding(&client, &[])),
            (false, 0),
            "the key alone"
        );
    });
}
