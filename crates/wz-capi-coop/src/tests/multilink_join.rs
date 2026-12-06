// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link whose handshake completed to a peer another face of the session is up to, where the
//! session holds more than one link to a peer (`CoopConfig::max_links`): it joins that face when
//! both links ran the multilink extension with the same key of the peer's, and is closed with
//! `INVALID` when the keys differ or one link ran it and the other did not, or with `MAX_LINKS`
//! when neither did or the face holds as many links taken off a port as the session admits, as
//! upstream's transport adds a link to the one it holds to the peer
//! (`io/zenoh-transport/src/unicast/manager.rs` @ `async fn init_existing_transport_unicast(`).
//! A link the session dialled is not counted against `max_links`. Either way the link is no face
//! of its own: each end holds one face to the other.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it, under each seed of its list, and dials it again.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use wz_capi_port::WireKey;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::WhatAmI;

use super::multilink_offer::holding;
use super::sim::{each_seed, HandedSession, Sim};
use super::transport_mode::{dialler, hear, listener};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// What a subscriber hears, each sample's key and payload.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// A listener of `at_listener` and a client of `at_client` that dialled it once, each holding the
/// face of the other, and the listener's endpoint.
fn linked(
    sim: &Sim,
    at_listener: CoopConfig,
    at_client: CoopConfig,
) -> (HandedSession, HandedSession, String) {
    let (listener, endpoint) = listener(sim, at_listener);
    let client = dialler(sim, &listener, &endpoint, at_client);
    sim.turns_until("the client to hold the listener's face", || {
        client.faces_up() == 1
    });
    (listener, client, endpoint)
}

/// `from` puts `text` on `lab/rig` until `heard` holds it: the subscriber's declaration reaches
/// `from` over the face as the puts go.
fn put_until_heard(sim: &Sim, from: &HandedSession, heard: &Heard, text: &'static [u8]) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    sim.turns_until("the put to be heard", || {
        let _ = from.publish_on_wire_all("lab/rig", &WireKey::literal(), text, &remote);
        heard.lock().unwrap().iter().any(|(_, got)| got == text)
    });
}

/// Each end holds one face, and `joined` links joined it, the listener's first.
fn hold(listener: &HandedSession, client: &HandedSession, joined: (usize, usize)) {
    assert_eq!(listener.faces_up(), 1, "the listener's faces");
    assert_eq!(client.faces_up(), 1, "the client's faces");
    assert_eq!(
        (listener.joined_links(), client.joined_links()),
        joined,
        "the links joined at the listener and at the client"
    );
}

/// A second link between two sessions that each hold more than one link to a peer joins the face
/// each holds, and the face carries the puts. Turned red by a link brought up as a face of its
/// own: each end would hold two faces and no joined link.
#[test]
fn a_second_link_joins_the_face_where_both_ends_hold_more_links() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let heard = hear(&listener, "lab/**");
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.turns_to_rest();
        hold(&listener, &client, (1, 1));
        put_until_heard(&sim, &client, &heard, b"over-two-links");
    });
}

/// Where one end holds one link to a peer the links run without the extension, and a second link
/// is closed with `MAX_LINKS` by the end that holds more: a listener that holds more refuses the
/// link it takes, a client that holds more the link it dials. Each end is left with its one face,
/// which carries the puts. Turned red by a join that lets a second link of a face that ran
/// without the extension through, or brings it up as a face of its own.
#[test]
fn a_second_link_is_refused_where_one_end_holds_one_link() {
    each_seed(|seed| {
        for (at_listener, at_client) in
            [(holding(2), client_config()), (client_config(), holding(2))]
        {
            let sim = Sim::new(seed);
            let (listener, client, endpoint) = linked(&sim, at_listener, at_client);
            let heard = hear(&listener, "lab/**");
            client
                .attach_face(&endpoint)
                .expect("the second dial reaches the port");
            sim.turns_to_rest();
            hold(&listener, &client, (0, 0));
            put_until_heard(&sim, &client, &heard, b"over-the-one");
        }
    });
}

/// A link of another session of the peer's zid, whose key is not the one the face's link ran
/// with, is closed with `INVALID`: the listener keeps the face of the first session, which goes
/// on carrying its puts, and the other session holds none. Turned red by a join that does not
/// compare the keys.
#[test]
fn a_link_with_another_key_of_the_peers_zid_is_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let heard = hear(&listener, "lab/**");
        let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
        let other = sim.hand(sim.open_ip_on(
            at,
            CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xc1),
                listen: vec![format!("tcp/{at}:0")],
                ..holding(2)
            },
        ));
        other
            .attach_face(&endpoint)
            .expect("the other session's dial reaches the port");
        sim.turns_to_rest();
        assert_eq!(other.faces_up(), 0, "the other session's faces");
        hold(&listener, &client, (0, 0));
        put_until_heard(&sim, &client, &heard, b"from-the-first");
    });
}

/// A listener that holds two links to a peer closes a third it takes with `MAX_LINKS`, and the
/// client, which dialled it and joined it to its face, loses it from that face: each end is left
/// with the one link that joined. Turned red by a join that does not count the links taken off a
/// port, where three would join at each end.
#[test]
fn a_taken_link_past_the_count_is_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(3));
        let heard = hear(&listener, "lab/**");
        for _ in 0..2 {
            client
                .attach_face(&endpoint)
                .expect("the dial reaches the port");
        }
        sim.turns_until("a second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() >= 1
        });
        sim.turns_to_rest();
        hold(&listener, &client, (1, 1));
        put_until_heard(&sim, &client, &heard, b"over-two-of-three");
    });
}

/// The links a session dials are not counted against its `max_links`: a client that holds two
/// links joins a third it dials to a listener that holds three. Turned red by a join that counts
/// the dialled links, where the client would close the third.
#[test]
fn a_dialled_link_past_the_count_joins() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(3), holding(2));
        let heard = hear(&listener, "lab/**");
        for _ in 0..2 {
            client
                .attach_face(&endpoint)
                .expect("the dial reaches the port");
        }
        sim.turns_until("both links to join at both ends", || {
            listener.joined_links() == 2 && client.joined_links() == 2
        });
        sim.turns_to_rest();
        hold(&listener, &client, (2, 2));
        put_until_heard(&sim, &client, &heard, b"over-three-links");
    });
}
