// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The shared memory a session's links offer (`CoopConfig::shared_memory`): two sessions that
//! both offer it negotiate it in their handshake, each proving through the other's auth segment
//! that it reads this host's memory, and each face's tables then read what its peer names in
//! shared memory and hold the counters the peer named to acknowledge it by; a link either end of
//! which offers none runs without it, as upstream ANDs the two offers.
//!
//! A put of a buffer of shared memory (`SessionEngine::publish_shm_on_wire_all`) then goes to a
//! peer that negotiated it as the buffer's descriptor, which the peer reads the buffer through,
//! and to any other as the bytes.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it. The segments are the host's, which both sessions of a test map.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionEngine, SubscriberSink, WireKey};
use wz_session_core::link::RxBytes;
use wz_session_core::sink::SampleRef;
use wz_session_core::{locality::Locality, publish_options::PublishOptions};
use wz_shm_host::shm_buffer::IssuedBuffer;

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
/// listener's first: whether each face reports it, what each face's tables read of it
/// (`CoopEngine::faces_read_shm`), and whether each session says some peer of its negotiated it
/// (`SessionEngine::has_shm_peer`).
#[derive(Debug, PartialEq, Eq)]
struct Ends {
    reported: [Vec<bool>; 2],
    read: [Vec<(bool, bool)>; 2],
    peer: [bool; 2],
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
            peer: [negotiated, negotiated],
        }
    }
}

/// A listener of `at_listener` and a client of `at_client` linked in `sim`, each put to the
/// other until it is heard, the listener's first.
fn link(sim: &Sim, at_listener: CoopConfig, at_client: CoopConfig) -> [HandedSession; 2] {
    let (listener, endpoint) = listener(sim, at_listener);
    let at_lab = hear(&listener, "lab/**");
    let client = dialler(sim, &listener, &endpoint, at_client);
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
    [listener, client]
}

/// The ends [`link`] links in the world of `seed`, and what each then says of shared memory.
fn linked(at_listener: CoopConfig, at_client: CoopConfig, seed: u64) -> Ends {
    let sim = Sim::new(seed);
    let [listener, client] = link(&sim, at_listener, at_client);
    let reported = |end: &HandedSession| -> Vec<bool> {
        end.face_snapshots()
            .iter()
            .map(|face| face.is_shm)
            .collect()
    };
    Ends {
        reported: [reported(&listener), reported(&client)],
        read: [listener.faces_read_shm(), client.faces_read_shm()],
        peer: [listener.has_shm_peer(), client.has_shm_peer()],
    }
}

/// The bytes the client of [`put_buffer`] writes into its buffer.
const IN_BUFFER: &[u8] = b"in shared memory";

/// What a listener heard of a buffer of shared memory its client put, and what the buffer's
/// owner found of it while the listener kept what it heard.
#[derive(Debug, PartialEq, Eq)]
struct Buffered {
    /// The payloads the listener heard.
    heard: Vec<Vec<u8>>,
    /// Whether the owner held the buffer alone (`IssuedBuffer::is_unique`): no descriptor of it
    /// sent and no receiver holding it.
    alone: bool,
}

/// The ends [`link`] links in the world of `seed`, the client then putting a buffer of shared
/// memory holding [`IN_BUFFER`] once, until the listener, which keeps a share of what it hears,
/// heard it.
fn put_buffer(at_listener: CoopConfig, at_client: CoopConfig, seed: u64) -> Buffered {
    let sim = Sim::new(seed);
    let [listener, client] = link(&sim, at_listener, at_client);
    let kept: Arc<Mutex<Vec<(Vec<u8>, Option<RxBytes>)>>> = Arc::default();
    let into = kept.clone();
    listener
        .declare_entity_on_wire(
            "shm/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.payload.to_vec(), sample.payload_shared_owned()));
                }),
            },
        )
        .expect("the listener declares");
    let mut issued = IssuedBuffer::alloc(IN_BUFFER.len()).expect("the host gives a buffer");
    issued.write(IN_BUFFER);
    let issued = Arc::new(issued);
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    // The subscriber's declaration reaches the client before the put does: a put the client
    // sends before it knows the subscriber is not routed.
    sim.turns_to_rest();
    client
        .publish_shm_on_wire_all(
            "shm/rig",
            &WireKey::literal(),
            issued.send_handle(),
            &remote,
        )
        .expect("the client puts the buffer");
    sim.turns_until("the listener to hear the buffer", || {
        !kept.lock().unwrap().is_empty()
    });
    let heard = kept
        .lock()
        .unwrap()
        .iter()
        .map(|(bytes, _)| bytes.clone())
        .collect();
    let alone = issued.is_unique();
    kept.lock().unwrap().clear();
    Buffered { heard, alone }
}

/// A buffer of shared memory put to a peer that negotiated shared memory reaches it as the
/// buffer's descriptor: the peer hears the bytes the buffer holds, read through the descriptor,
/// and while it keeps them its owner does not hold the buffer alone. Turned red by a leg that
/// sends the bytes to every peer (the owner then holds it alone), or by a descriptor the peer
/// cannot read (nothing is heard).
#[test]
fn a_buffer_put_to_a_peer_that_reads_shared_memory_goes_as_its_descriptor() {
    each_seed(|seed| {
        assert_eq!(
            put_buffer(offering(), offering(), seed),
            Buffered {
                heard: vec![IN_BUFFER.to_vec()],
                alone: false,
            }
        );
    });
}

/// A buffer of shared memory put over a link that did not negotiate it reaches the peer as its
/// bytes, and its owner holds it alone once the put returned: no descriptor of it was sent. The
/// CONTROL is the link neither end of which offers it. Turned red by a leg that sends a descriptor
/// to a peer that does not read shared memory (nothing is heard, or the owner shares the buffer).
#[test]
fn a_buffer_put_to_a_peer_that_does_not_read_shared_memory_goes_as_its_bytes() {
    for (at_listener, at_client, what) in [
        (client_config(), client_config(), "CONTROL: neither offers"),
        (offering(), client_config(), "the listener alone offers"),
        (client_config(), offering(), "the client alone offers"),
    ] {
        assert_eq!(
            put_buffer(at_listener, at_client, SEEDS[0]),
            Buffered {
                heard: vec![IN_BUFFER.to_vec()],
                alone: true,
            },
            "{what}"
        );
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
