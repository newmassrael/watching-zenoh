// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The levels a session's links announce in place of its own (`CoopConfig::handshake_offer`)
//! and the axes each face's handshake settled (`Session::negotiated_axes`): a client that
//! lowers its patch level and its request-id resolution settles both ends of its link on them,
//! the listener answering the lower of its own and the client's, as upstream's acceptor does
//! (`io/zenoh-transport/src/unicast/establishment/ext/patch.rs` @
//! `Ok(min(PatchType::CURRENT, state.patch))`), and one that states nothing
//! settles both on the session's own. A session's queries are asked under request ids of the
//! resolution so settled.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it, under each seed of its list.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use wz_session_core::extpatch::{CURRENT_PATCH, NO_PATCH};
use wz_session_core::handshake_axes::NegotiatedAxes;

use super::client_config;
use super::sim::{each_seed, HandedSession, Sim};
use super::transport_mode::{dialler, listener};
use crate::{CoopConfig, SessionHandshakeOffer};

/// The axes `engine` lists for its one face.
fn one_face(engine: &HandedSession) -> NegotiatedAxes {
    match engine.negotiated_axes().as_slice() {
        [(_, axes)] => *axes,
        listed => panic!("one face's axes, listed {}", listed.len()),
    }
}

/// The axes the client and the listener settled on the link a client of `at_client` dials.
fn settled(seed: u64, at_client: crate::tests::Stated) -> (NegotiatedAxes, NegotiatedAxes) {
    let sim = Sim::new(seed);
    let (listener, endpoint) = listener(&sim, client_config());
    assert!(
        listener.negotiated_axes().is_empty(),
        "a session that holds no link lists no axes"
    );
    let client = dialler(&sim, &listener, &endpoint, at_client);
    (one_face(&client), one_face(&listener))
}

/// A client that states no offer settles its link on the session's own levels at both ends; one
/// that lowers its patch level and its request-id resolution settles both ends on the lowered
/// ones. Turned red by a transport that drops the offer before the link's handshake (both ends
/// read the CONTROL's levels), and by a face record of the session's own levels in place of the
/// settled ones.
#[test]
fn a_dialled_offer_settles_both_ends_on_its_levels() {
    let lowering = || {
        client_config().with(|config| CoopConfig {
            handshake_offer: Some(
                SessionHandshakeOffer::new()
                    .with_patch(NO_PATCH)
                    .and_then(|offer| offer.with_req_id_res(1))
                    .expect("levels the build carries"),
            ),
            ..config
        })
    };
    each_seed(|seed| {
        let (client, listener) = settled(seed, client_config());
        assert!(
            client.patch_was_negotiated(),
            "CONTROL: the client read an InitAck"
        );
        assert_eq!(client.negotiated_patch(), CURRENT_PATCH, "CONTROL");
        assert_eq!(client.init_ack_params().req_id_res, 2, "CONTROL");
        assert_eq!(listener, client, "CONTROL: both ends");

        let (client, listener) = settled(seed, lowering());
        assert!(client.patch_was_negotiated());
        assert_eq!(client.negotiated_patch(), NO_PATCH);
        assert_eq!(client.init_ack_params().req_id_res, 1);
        assert!(listener.patch_was_negotiated());
        assert_eq!(
            listener.negotiated_patch(),
            NO_PATCH,
            "the listener answers the lower of the two levels"
        );
        assert_eq!(listener.init_ack_params().req_id_res, 1);
    });
}

/// A client whose link settled on request ids of eight bits asks each query under an id within
/// them, however many it asked before, and each is answered and ended. CONTROL: under the session's
/// own resolution the second query's id is past eight bits. Turned red by a leg that carries the id
/// of its get's row (`Session::issue_get`), and by a face brought up without telling the tables the
/// resolution its link settled on.
#[cfg(feature = "query")]
#[test]
fn a_query_is_asked_under_an_id_of_the_resolution_its_link_settled_on() {
    let asked = |seed: u64, code: u8, gets: usize| {
        let sim = Sim::new(seed);
        let config = sim.config().with(|config| CoopConfig {
            handshake_offer: Some(
                SessionHandshakeOffer::new()
                    .with_req_id_res(code)
                    .expect("a level the build carries"),
            ),
            ..config
        });
        super::get::answered_ids(&sim, config, gets)
    };
    each_seed(|seed| {
        assert_eq!(asked(seed, 2, 2), [1, 0x101], "CONTROL");
        let within: Vec<u32> = (1..=255).chain(1..=5).collect();
        assert_eq!(asked(seed, 0, 260), within);
        assert_eq!(asked(seed, 1, 3), [1, 2, 3]);
    });
}
