// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The user-password authentication a session's links run (`CoopConfig::usrpwd`): a link the
//! session takes with a dictionary reaches Established only with a peer that presents a user of it
//! and that user's password, as upstream's responder admits
//! (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs`), and a link it dials
//! presents its user and password, and owes them a challenge: a peer that asks nothing is not
//! reached by a session that presents a credential, as upstream's initiator refuses an InitAck
//! with no challenge.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it, under each seed of its list.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use std::net::{IpAddr, Ipv4Addr};

use super::sim::{each_seed, Sim};
use super::transport_mode::{listener, two_sessions_exchange_puts};
use super::{client_config, config_zid};
use crate::{CoopConfig, OpenPersistence, SessionUsrPwd};

/// A peer's config that asks each peer it takes for the user `alice` and the password `secret`.
fn asking() -> CoopConfig {
    CoopConfig {
        usrpwd: Some(
            SessionUsrPwd::default().asking(vec![(b"alice".to_vec(), b"secret".to_vec())]),
        ),
        ..client_config()
    }
}

/// A client's config that presents the user `alice` with `password`.
fn presenting(password: &[u8]) -> CoopConfig {
    CoopConfig {
        usrpwd: Some(SessionUsrPwd::default().presenting(b"alice".to_vec(), password.to_vec())),
        ..client_config()
    }
}

/// A client that presents a user of the listener's dictionary with its password reaches the
/// listener, and the puts go both ways. Turned red by a transport that installs no dispatch on the
/// links it dials, whose handshake the listener then refuses.
#[test]
fn a_client_that_presents_a_user_of_the_dictionary_exchanges_puts() {
    two_sessions_exchange_puts(asking, || presenting(b"secret"), false);
}

/// The open of a client of `config` that must reach a listener of `at_listener`, and whether the
/// listener then holds the client's face: what a refused handshake leaves at both ends.
fn dial_one_that_must_reach(
    seed: u64,
    at_listener: CoopConfig,
    config: CoopConfig,
) -> (bool, usize) {
    let sim = Sim::new(seed);
    let (listener, endpoint) = listener(&sim, at_listener);
    let config = CoopConfig {
        endpoints: vec![endpoint],
        zid: config_zid(0xc1),
        persistence: OpenPersistence {
            connect_required: true,
            ..OpenPersistence::default()
        },
        ..config
    };
    let policy = crate::engine::resolve_policy(&config);
    let opened = sim
        .open_ip_keyed(
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)),
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .is_ok();
    (opened, listener.faces_up())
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
/// carries none (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs`, the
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
