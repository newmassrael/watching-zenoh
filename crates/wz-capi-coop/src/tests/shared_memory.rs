// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The shared memory a session's links offer (`CoopConfig::shared_memory`): two sessions that
//! both offer it negotiate it in their handshake, each proving through the other's auth segment
//! that it reads this host's memory, and each face's tables then read what its peer names in
//! shared memory and hold the counters the peer named to acknowledge it by; a link either end of
//! which offers none runs without it, as upstream ANDs the two offers.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it. The segments are the host's, which both sessions of a test map.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use wz_capi_port::{SessionEngine, WireKey};
use wz_session_core::{locality::Locality, publish_options::PublishOptions};

use super::client_config;
use super::sim::{each_seed, HandedSession, Sim, SEEDS};
use super::transport_mode::{dialler, hear, listener};
use crate::{CoopConfig, SessionShm};

/// A client's config that offers shared memory, read through the process's reader.
fn offering() -> CoopConfig {
    CoopConfig {
        shared_memory: Some(SessionShm::of_process()),
        ..client_config()
    }
}

/// What the two ends of a link said of shared memory once a put of each reached the other, the
/// listener's first: whether each face reports it, and what each face's tables read of it
/// (`CoopEngine::faces_read_shm`).
#[derive(Debug, PartialEq, Eq)]
struct Ends {
    reported: [Vec<bool>; 2],
    read: [Vec<(bool, bool)>; 2],
}

impl Ends {
    /// Ends whose one face each reports `negotiated` and whose tables read it, holding a handoff
    /// exactly where it was negotiated.
    fn each(negotiated: bool) -> Self {
        Self {
            reported: [vec![negotiated], vec![negotiated]],
            read: [
                vec![(negotiated, negotiated)],
                vec![(negotiated, negotiated)],
            ],
        }
    }
}

/// A listener of `at_listener` and a client of `at_client` linked in the world of `seed`, each
/// put to the other until it is heard, and what each end then says of shared memory.
fn linked(at_listener: CoopConfig, at_client: CoopConfig, seed: u64) -> Ends {
    let sim = Sim::new(seed);
    let (listener, endpoint) = listener(&sim, at_listener);
    let at_lab = hear(&listener, "lab/**");
    let client = dialler(&sim, &listener, &endpoint, at_client);
    let back = hear(&client, "back/**");
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    sim.turns_until("the listener to hear the client's put", || {
        let _ = client.publish_on_wire_all("lab/rig", &WireKey::literal(), b"out", &remote);
        !at_lab.lock().unwrap().is_empty()
    });
    sim.turns_until("the client to hear the listener's put", || {
        let _ = listener.publish_on_wire_all("back/rig", &WireKey::literal(), b"back", &remote);
        !back.lock().unwrap().is_empty()
    });
    let reported = |end: &HandedSession| -> Vec<bool> {
        end.face_snapshots()
            .iter()
            .map(|face| face.is_shm)
            .collect()
    };
    Ends {
        reported: [reported(&listener), reported(&client)],
        read: [listener.faces_read_shm(), client.faces_read_shm()],
    }
}

/// Two sessions that both offer shared memory negotiate it: each end reports it on its face, and
/// its face's tables read what the peer names in it and hold the counters the peer named; the puts
/// go both ways. Turned red by a transport that stages no offer or installs no challenge on its
/// links (each end then reports none), or by a read that leaves a face's tables unstamped after
/// the handshake.
#[test]
fn sessions_that_both_offer_shared_memory_negotiate_it() {
    each_seed(|seed| {
        assert_eq!(linked(offering(), offering(), seed), Ends::each(true));
    });
}

/// A link either end of which offers no shared memory runs without it: neither end reports it,
/// and neither face's tables read it or hold a handoff, and the puts go both ways. The CONTROL is
/// the link between two ends that offer none. Turned red by an end that reads its own offer as
/// negotiated.
#[test]
fn a_link_one_end_of_which_offers_none_runs_without_shared_memory() {
    for (at_listener, at_client, what) in [
        (client_config(), client_config(), "CONTROL: neither offers"),
        (offering(), client_config(), "the listener alone offers"),
        (client_config(), offering(), "the client alone offers"),
    ] {
        assert_eq!(
            linked(at_listener, at_client, SEEDS[0]),
            Ends::each(false),
            "{what}"
        );
    }
}
