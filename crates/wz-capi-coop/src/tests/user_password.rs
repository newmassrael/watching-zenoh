// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The user-password authentication a session's links run (`OpenAsks::usrpwd`): a link the
//! session takes with a dictionary reaches Established only with a peer that presents a user of it
//! and that user's password, as upstream's responder admits
//! (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @
//! `async fn recv_open_syn(`), and a link it dials
//! presents its user and password, and owes them a challenge: a peer that asks nothing is not
//! reached by a session that presents a credential, as upstream's initiator refuses an InitAck
//! with no challenge.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it, under each seed of its list.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use super::client_config;
use super::sim::each_seed;
use super::transport_mode::{dial_one_that_must_reach, two_sessions_exchange_puts};
use crate::{CoopConfig, SessionUsrPwd};

/// A peer's config that asks each peer it takes for the user `alice` and the password `secret`.
fn asking() -> crate::tests::Stated {
    client_config().asking(|asks| crate::OpenAsks {
        usrpwd: Some(
            SessionUsrPwd::default().asking(vec![(b"alice".to_vec(), b"secret".to_vec())]),
        ),
        ..asks
    })
}

/// A client's config that presents the user `alice` with `password`.
fn presenting(password: &[u8]) -> crate::tests::Stated {
    client_config().asking(|asks| crate::OpenAsks {
        usrpwd: Some(SessionUsrPwd::default().presenting(b"alice".to_vec(), password.to_vec())),
        ..asks
    })
}

/// A client that presents a user of the listener's dictionary with its password reaches the
/// listener, and the puts go both ways. Turned red by a transport that installs no dispatch on the
/// links it dials, whose handshake the listener then refuses.
#[test]
fn a_client_that_presents_a_user_of_the_dictionary_exchanges_puts() {
    two_sessions_exchange_puts(asking, || presenting(b"secret"), false);
}

/// A listener that asks for `user` and a client that presents it, each advertising `batch_size`.
fn long_user_pair(user: &[u8], batch_size: u16) -> (crate::tests::Stated, crate::tests::Stated) {
    let at = |usrpwd: SessionUsrPwd| {
        client_config()
            .with(|config| CoopConfig {
                batch_size,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                usrpwd: Some(usrpwd),
                ..asks
            })
    };
    (
        at(SessionUsrPwd::default().asking(vec![(user.to_vec(), b"secret".to_vec())])),
        at(SessionUsrPwd::default().presenting(user.to_vec(), b"secret".to_vec())),
    )
}

/// A user whose OpenSyn is wider than the build's handshake reaches a listener that asks for it,
/// at a batch that holds the OpenSyn. Turned red by a step of the handshake that holds the user's
/// extension in less than its length.
#[test]
fn a_long_user_reaches_its_listener() {
    each_seed(|seed| {
        let (listener, client) = long_user_pair(&[b'u'; 300], client_config().batch_size);
        assert_eq!(dial_one_that_must_reach(seed, listener, client), (true, 1));
    });
}

/// The pair of [`a_long_user_reaches_its_listener`], each advertising a batch far shorter than its
/// handshake with the user, reach each other: each link's buffers hold the widest handshake
/// message with the user's extension, counted at the open from the user's length
/// (`arena::PlanShape::of`), so the client's OpenSyn with the user and its HMAC is sent and read
/// whole. Turned red by buffers that hold the build's handshake alone, which the OpenSyn of this
/// user overruns.
#[test]
fn a_long_user_reaches_its_listener_over_a_batch_shorter_than_its_handshake() {
    let (_, client) = long_user_pair(&[b'u'; 300], 64);
    assert!(
        client
            .asks
            .usrpwd
            .as_ref()
            .map(|usrpwd| usrpwd.handshake_chains().widest_message())
            > Some(crate::arena::LINK_HANDSHAKE_BYTES),
        "CONTROL: the user's OpenSyn is wider than the build's handshake"
    );
    each_seed(|seed| {
        let (listener, client) = long_user_pair(&[b'u'; 300], 64);
        assert_eq!(dial_one_that_must_reach(seed, listener, client), (true, 1));
    });
}

/// A listener that asks for a user admits no client that presents a wrong password or none: the
/// client's open, which must reach it, is refused, and the listener holds no face of it. The
/// CONTROL is the same open presenting the right password, which reaches the listener. Turned red
/// by a transport that installs no dispatch on the links it takes, which admits every client.
#[test]
fn a_listener_that_asks_admits_no_client_without_the_right_password() {
    each_seed(|seed| {
        assert_eq!(
            dial_one_that_must_reach(seed, asking(), presenting(b"secret")),
            (true, 1),
            "CONTROL: the right password reaches the listener"
        );
        assert_eq!(
            dial_one_that_must_reach(seed, asking(), presenting(b"wrong")),
            (false, 0),
            "a wrong password"
        );
        assert_eq!(
            dial_one_that_must_reach(seed, asking(), client_config()),
            (false, 0),
            "no credential"
        );
    });
}

/// A client that presents a credential reaches no listener that asks none: upstream's initiator
/// takes the challenge of the listener's InitAck as owed and ends a handshake whose InitAck
/// carries none (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @
/// `async fn recv_init_ack(`, the
/// initiator's `recv_init_ack`). The CONTROL is the same pair with neither stating anything,
/// which opens. Turned red by an initiator that presents its credential only when asked.
#[test]
fn a_client_that_presents_a_user_reaches_no_listener_that_asks_none() {
    each_seed(|seed| {
        assert_eq!(
            dial_one_that_must_reach(seed, client_config(), client_config()),
            (true, 1),
            "CONTROL: neither end states anything"
        );
        assert_eq!(
            dial_one_that_must_reach(seed, client_config(), presenting(b"secret")),
            (false, 0)
        );
    });
}
