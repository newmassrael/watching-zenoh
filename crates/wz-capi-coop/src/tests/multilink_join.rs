// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link whose handshake completed to a peer another face of the session is up to, where the
//! session holds more than one link to a peer (`OpenAsks::max_links`): it joins that face when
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

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionApi, WireKey};
use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::WhatAmI;

use super::multilink_offer::holding;
use super::sim::{each_seed, HandedSession, IpEngine, Sim, SESSION_HOST};
use super::transport_mode::{dialler, hear, listener, Heard};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// A listener of `at_listener` and a client of `at_client` that dialled it once, each holding the
/// face of the other, and the listener's endpoint.
fn linked(
    sim: &Sim,
    at_listener: crate::tests::Stated,
    at_client: crate::tests::Stated,
) -> (HandedSession, HandedSession, String) {
    let (listener, endpoint) = listener(sim, at_listener);
    let client = dialler(sim, &listener, &endpoint, at_client);
    sim.turns_until("the client to hold the listener's face", || {
        client.faces_up() == 1
    });
    (listener, client, endpoint)
}

/// The host the client dials from (`transport_mode::dialler`).
const CLIENT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// Where the client's newest link to the listener of `endpoint` is dialled from: the end of it
/// a test cuts (`Sim::end_stream_at`).
fn newest_link(sim: &Sim, endpoint: &str) -> SocketAddr {
    let to: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a stream endpoint");
    sim.dialled_from(CLIENT_HOST, to)
        .expect("the client dialled the listener")
}

/// `from` puts `text` on `key` until `heard` holds it: the subscriber's declaration reaches
/// `from` over the face as the puts go.
fn put_until_heard(sim: &Sim, from: &HandedSession, key: &str, heard: &Heard, text: &'static [u8]) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    sim.turns_until("the put to be heard", || {
        let _ = from.publish_on_wire_all(key, &WireKey::literal(), text, &remote);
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
        put_until_heard(&sim, &client, "lab/rig", &heard, b"over-two-links");
    });
}

/// A peer that dials two ports of one listener at its open, each endpoint a peer of its own
/// (`DialSet::Every`, what a peer's config gives it), dials the second once the first is up, and
/// that link joins the face the first brought up where both ends hold more than one link to a
/// peer: each end holds one face and one joined link. Turned red by an open that passes over the
/// second endpoint (no joined link) or brings its link up as a face of its own (two faces).
#[test]
fn a_peer_that_dials_two_ports_of_one_listener_at_its_open_joins_the_second_link() {
    a_second_dial_joins_the_first(|ports| ports);
}

/// An endpoint a peer's config lists twice is dialled twice, as zenoh starts a connector for each
/// listing (`zenoh/src/net/runtime/orchestrator.rs` @ `if let Err(e) = self.spawn_peer_connector(endpoint.clone()).await {`), and the
/// second link joins the face of the first. Turned red by an open that dials an address once however
/// often its config lists it.
#[test]
fn an_endpoint_a_peer_lists_twice_is_dialled_twice() {
    a_second_dial_joins_the_first(|ports| vec![ports[0].clone(); 2]);
}

/// A peer opens dialling the two endpoints `listed` makes of a listener's two ports, both ends
/// holding more than one link: each end holds one face, which the second link joined.
fn a_second_dial_joins_the_first(listed: impl Fn(Vec<String>) -> Vec<String>) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip_on(
            SESSION_HOST,
            holding(2)
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{SESSION_HOST}:0"); 2]),
        );
        let ports = crate::tests::listened(&engine);
        assert_eq!(ports.len(), 2, "two ports are bound");
        let listener = sim.hand(engine);
        let dialler = sim.hand(
            sim.open_ip_on(
                CLIENT_HOST,
                holding(2)
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        max_faces: 1,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xc1),
                        dial_set: crate::DialSet::Every,
                        ..asks
                    })
                    .dial(listed(ports)),
            ),
        );
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && dialler.joined_links() == 1
        });
        sim.turns_to_rest();
        hold(&listener, &dialler, (1, 1));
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
            put_until_heard(&sim, &client, "lab/rig", &heard, b"over-the-one");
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
        let other = sim.hand(
            sim.open_ip_on(
                at,
                holding(2)
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xc1),
                        ..asks
                    })
                    .listen(vec![format!("tcp/{at}:0")]),
            ),
        );
        other
            .attach_face(&endpoint)
            .expect("the other session's dial reaches the port");
        sim.turns_to_rest();
        assert_eq!(other.faces_up(), 0, "the other session's faces");
        hold(&listener, &client, (0, 0));
        put_until_heard(&sim, &client, "lab/rig", &heard, b"from-the-first");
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
        put_until_heard(&sim, &client, "lab/rig", &heard, b"over-two-of-three");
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
        put_until_heard(&sim, &client, "lab/rig", &heard, b"over-three-links");
    });
}

/// A listener of `at_listener` and a client of `at_client` that dialled it once, as [`linked`]
/// opens them, each admitting its links (`link-admission` on) and listening on a port of its own,
/// so the links of each end ask its admission, the one it dialled too.
#[cfg(feature = "link-admission")]
fn linked_admitting(
    sim: &Sim,
    at_listener: crate::tests::Stated,
    at_client: crate::tests::Stated,
) -> (HandedSession, HandedSession, String) {
    let open = |host: IpAddr, config: crate::tests::Stated| {
        sim.open_ip_keyed(host, config, super::admitting(), crate::OpenKeyIds::none())
            .expect("the session opens")
    };
    let engine = open(
        SESSION_HOST,
        at_listener
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{SESSION_HOST}:0")]),
    );
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    let listener = sim.hand(engine);
    let client = sim.hand(open(
        CLIENT_HOST,
        at_client
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![endpoint.clone()])
            .listen(vec![format!("tcp/{CLIENT_HOST}:0")]),
    ));
    sim.turns_until("each end to hold the other's face", || {
        listener.faces_up() == 1 && client.faces_up() == 1
    });
    (listener, client, endpoint)
}

/// Where each end admits its links (`link-admission` on), a second link that ran the multilink
/// extension at both ends is the join's: the admission lets it through and it joins the face each
/// end holds, which carries the puts. The CONTROL is a client that holds one link, whose second
/// link runs without the extension and is refused, each end left with its one face. Turned red by
/// an admission that refuses a link of a session that holds more links to the node, where the
/// second link would join at neither end.
#[cfg(feature = "link-admission")]
#[test]
fn with_the_admission_a_second_link_joins_where_both_ends_hold_more_links() {
    each_seed(|seed| {
        for (at_client, joined) in [(holding(2), (1, 1)), (client_config(), (0, 0))] {
            let sim = Sim::new(seed);
            let (listener, client, endpoint) = linked_admitting(&sim, holding(2), at_client);
            let heard = hear(&listener, "lab/**");
            client
                .attach_face(&endpoint)
                .expect("the second dial reaches the port");
            if joined == (1, 1) {
                sim.turns_until("the second link to join at both ends", || {
                    listener.joined_links() == 1 && client.joined_links() == 1
                });
            }
            sim.turns_to_rest();
            hold(&listener, &client, joined);
            put_until_heard(&sim, &client, "lab/rig", &heard, b"admitted-and-joined");
        }
    });
}

/// Whether `stream` holds `bytes` anywhere.
#[cfg(feature = "session-extqos")]
fn carried(stream: &[u8], bytes: &[u8]) -> bool {
    stream.windows(bytes.len()).any(|window| window == bytes)
}

/// A listener on two ports and a client that dialled the first, then the second to an endpoint that
/// states a band (`prio=6-7`), which joined the client's face at both ends, and where the two
/// ports are. What crosses the second port is tapped.
#[cfg(feature = "session-extqos")]
fn banded(sim: &Sim) -> (HandedSession, HandedSession, [SocketAddr; 2]) {
    banded_of(sim, |stated| stated)
}

/// [`banded`], each end opened with what `adjust` makes of its config.
#[cfg(feature = "session-extqos")]
fn banded_of(
    sim: &Sim,
    adjust: impl Fn(crate::tests::Stated) -> crate::tests::Stated,
) -> (HandedSession, HandedSession, [SocketAddr; 2]) {
    let qos = || {
        adjust(holding(2)).with(|config| CoopConfig {
            transport_mode: Some(crate::SessionTransport::Qos),
            // A put past a full link is dropped after one tick of the world's clock, not after the
            // seconds zenoh-pico's queue waits.
            tx_queue: wz_session_core::session_init_params::TxQueueConf {
                wait_before_drop_us: 1_000,
                ..config.tx_queue
            },
            ..config
        })
    };
    let engine = sim.open_ip_on(
        SESSION_HOST,
        qos()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{SESSION_HOST}:0"); 2]),
    );
    let ports = crate::tests::listened(&engine);
    assert_eq!(ports.len(), 2, "two ports are bound");
    let at = [&ports[0], &ports[1]].map(|port| -> SocketAddr {
        port.trim_start_matches("tcp/")
            .parse()
            .expect("a port's address")
    });
    let listener = sim.hand(engine);
    let client = dialler(sim, &listener, &ports[0], qos());
    sim.tap_streams_at(at[1]);
    client
        .attach_face(&format!("{}?prio=6-7", ports[1]))
        .expect("the dial to the second port reaches it");
    sim.turns_until("the second link to join at both ends", || {
        listener.joined_links() == 1 && client.joined_links() == 1
    });
    (listener, client, at)
}

/// A send at a priority goes on the link whose band holds it, at both ends, where the second link
/// was dialled to an endpoint that states a band (`prio=6-7`) and the first to one that states
/// none: the listener, whose port states none, adopts the band the client's link offered, as
/// upstream's acceptor takes the initiator's narrower band, and each end routes a priority to
/// the link whose settled band holds it, else to the first
/// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `ps.filter(|ps| ps.contains(&priority))`).
/// Read on the second link's port: a background put crosses it both ways, a put at the default
/// priority (`Data`), which the band does not hold, does not. Turned red by an endpoint's band
/// not offered by its link, or not settled on it, where every put rides the first link, or by a
/// send that ignores the band.
#[cfg(feature = "session-extqos")]
#[test]
fn a_send_at_a_priority_rides_the_link_whose_band_holds_it() {
    use wz_session_core::qos::Priority;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _) = banded(&sim);
        let heard = hear(&listener, "lab/**");
        let back = hear(&client, "back/**");
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        let low = remote.clone().with_priority(Priority::Background);
        for (from, key, at, opts, text) in [
            (&client, "lab/low", &heard, &low, b"low-band-out".as_slice()),
            (
                &client,
                "lab/data",
                &heard,
                &remote,
                b"data-band-out".as_slice(),
            ),
            (
                &listener,
                "back/low",
                &back,
                &low,
                b"low-band-back".as_slice(),
            ),
            (
                &listener,
                "back/data",
                &back,
                &remote,
                b"data-band-back".as_slice(),
            ),
        ] {
            sim.turns_until("the put to be heard", || {
                let _ = from.publish_on_wire_all(key, &WireKey::literal(), text, opts);
                at.lock().unwrap().iter().any(|(_, got)| got == text)
            });
        }
        let tapped = sim.tapped();
        assert!(
            carried(&tapped.towards, b"low-band-out") && carried(&tapped.from, b"low-band-back"),
            "a background put rides the link whose band holds it, both ways"
        );
        assert!(
            !carried(&tapped.towards, b"data-band-out")
                && !carried(&tapped.from, b"data-band-back"),
            "a put the band does not hold rides the first link"
        );
    });
}

/// A slice of shared memory is acknowledged to the peer of the link it came in on, by the counters
/// that peer named in the Open message of that link, as upstream's handoff is a link's
/// (`io/zenoh-transport/src/common/shm/interop.rs` @ `pub struct LinkShmHandoffConfig {`): of two
/// links of one face, a buffer that crosses the second, whose band holds its priority, leaves the
/// sender owed nothing on either once it is read, and so does one that crosses the first, turn
/// after turn and both ways. The CONTROL is the count before the peer reads: one slice, on the link
/// the put took. Turned red by a face's tables that acknowledge every slice by one link's counters,
/// the link that stamped them last (`Dispatch::acknowledge_by`): the other link's sender is owed the
/// slice for the life of the link, and keeps the buffer it names.
#[cfg(all(
    feature = "transport-shm",
    feature = "session-extqos",
    feature = "router"
))]
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_slice_is_acknowledged_to_the_peer_of_the_link_it_came_in_on() {
    use wz_session_core::qos::Priority;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _) = banded_of(&sim, |stated| {
            stated.with(|config| CoopConfig {
                shared_memory: Some(crate::SessionShm::of_process()),
                ..config
            })
        });
        let heard = hear(&listener, "shm/out");
        let back = hear(&client, "shm/back");
        sim.turns_to_rest();
        let mut expected = [0, 0];
        for priority in [
            Priority::Data,
            Priority::Background,
            Priority::Data,
            Priority::Background,
        ] {
            let first = priority == Priority::Data;
            for (at, from, key, to) in [
                (0, &client, "shm/out", &heard),
                (1, &listener, "shm/back", &back),
            ] {
                let mut issued = wz_shm_host::shm_buffer::IssuedBuffer::alloc(4)
                    .expect("the host gives a buffer");
                issued.write(b"held");
                let remote = PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_priority(priority);
                from.publish_shm_on_wire_all(
                    key,
                    &WireKey::literal(),
                    Arc::new(issued).send_handle(),
                    &remote,
                )
                .expect("the buffer is put");
                assert_eq!(
                    from.links_owed_shm(),
                    if first { [1, 0] } else { [0, 1] },
                    "CONTROL: {key} at {priority:?} is counted on the link it took, once"
                );
                expected[at] += 1;
                sim.turns_until("the buffer to be heard", || {
                    to.lock().unwrap().len() == expected[at]
                });
                sim.turns_to_rest();
                assert_eq!(
                    from.links_owed_shm(),
                    [0, 0],
                    "{key} at {priority:?} is acknowledged by the peer of the link it took"
                );
            }
        }
    });
}

/// [`banded`], each end's queue answering a droppable put it dropped as `held_drop` says.
#[cfg(all(feature = "session-extqos", feature = "link-facts"))]
fn banded_dropping(
    sim: &Sim,
    held_drop: wz_session_core::session_init_params::HeldDrop,
) -> (HandedSession, HandedSession, [SocketAddr; 2]) {
    banded_of(sim, |stated| {
        stated.with(|config| CoopConfig {
            tx_queue: wz_session_core::session_init_params::TxQueueConf {
                held_drop,
                ..config.tx_queue
            },
            ..config
        })
    })
}

/// What each row of `client`'s one face says its link lost in its life.
#[cfg(all(feature = "session-extqos", feature = "link-facts"))]
fn lost_by_row(client: &HandedSession) -> Vec<Option<u64>> {
    (0..)
        .map_while(|at| client.face_link_facts_at(at))
        .map(|(_, _, facts)| facts.messages_lost_this_life)
        .collect()
}

/// `client` makes droppable puts at `priority`, more than a link with no room can hold: how many
/// of them it was told were dropped.
#[cfg(all(feature = "session-extqos", feature = "link-facts"))]
fn told_dropped(client: &HandedSession, priority: wz_session_core::qos::Priority) -> usize {
    // Each put is a frame of its own and more than half a batch, so no buffer of a link holds two:
    // more of them than a link's loose records and the blocks of its lane find one full.
    const PUTS: usize =
        wz_session_core::tx_ring::RING_RECORDS + wz_session_core::link::TxQueueShape::MAX_SIZE + 2;

    let text = vec![0x5a; usize::from(client_config().batch_size) / 2 + 1];
    let opts = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(wz_session_core::qos::CongestionControl::Drop)
        .with_express(true)
        .with_priority(priority);
    (0..PUTS)
        .filter(|_| {
            match client.publish_on_wire_all("lab/full", &WireKey::literal(), &text, &opts) {
                Ok(_) => false,
                Err(wz_capi_port::FanoutError::HeldConduit) => true,
                Err(why) => panic!("a droppable put is sent or dropped: {why:?}"),
            }
        })
        .count()
}

/// Each row of a face two links carry says what its own link lost: the puts the second link had no
/// room for are its row's alone, and those the first had none for are the first's. The queue is
/// zenoh's, which answers such a put as sent and so accepted it. The CONTROL is both rows before a
/// link was full, which lost nothing. The session counts both links and the sum
/// of their losses (`SessionApi::session_link_counts`). Turned red by a row that reads the face's
/// own link whichever link it is of (`EngineState::face_link_facts_at`), where the second's loss is
/// read by no row and the first's by both, or by a count of the face's own link alone, or one that
/// takes the session once a link.
#[cfg(all(feature = "session-extqos", feature = "link-facts"))]
#[test]
fn each_row_of_a_joined_face_says_what_its_own_link_lost() {
    use wz_session_core::qos::Priority;
    use wz_session_core::session_init_params::HeldDrop;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, ports) = banded_dropping(&sim, HeldDrop::WaitForRoom);
        let heard = hear(&listener, "lab/**");
        put_until_heard(&sim, &client, "lab/first", &heard, b"heard");
        sim.turns_to_rest();
        assert_eq!(
            lost_by_row(&client),
            [Some(0), Some(0)],
            "CONTROL: seed {seed:#x}: a row for each link, none lost"
        );
        let fill = |priority| {
            assert_eq!(
                told_dropped(&client, priority),
                0,
                "seed {seed:#x}: zenoh's queue tells no drop"
            );
        };
        sim.withhold_room(ports[1]);
        fill(Priority::Background);
        let [first, Some(second)] = lost_by_row(&client)[..] else {
            panic!("seed {seed:#x}: a row for each link");
        };
        assert_eq!(first, Some(0), "seed {seed:#x}: the first link lost none");
        assert!(
            second > 0,
            "seed {seed:#x}: the second link lost what it had no room for"
        );
        sim.withhold_room(ports[0]);
        fill(Priority::Data);
        let [Some(first), after] = lost_by_row(&client)[..] else {
            panic!("seed {seed:#x}: a row for each link");
        };
        assert!(
            first > 0,
            "seed {seed:#x}: the first link lost what it had no room for"
        );
        assert_eq!(
            after,
            Some(second),
            "seed {seed:#x}: the second link lost no more"
        );
        let takes = || client.takes.core.load(std::sync::atomic::Ordering::SeqCst);
        let before = takes();
        let counts = SessionApi::session_link_counts(&*client);
        assert_eq!(
            takes() - before,
            1,
            "seed {seed:#x}: every link counted in one hold of the session"
        );
        assert_eq!(
            (
                counts.dialled,
                counts.accepted,
                counts.messages_lost_this_life
            ),
            (2, 0, first + second),
            "seed {seed:#x}: both links counted, their losses summed"
        );
        // The close then writes what the links owe, and waits for no peer's room.
        for port in ports {
            sim.give_room(port);
        }
    });
}

/// A put whose caller is told it was dropped is lost by the row of the link that had no room for it,
/// once, and by no other (`LinkFacts::messages_lost_this_life`), whichever link that was and whether
/// its queue asked for some first. The CONTROL is that puts were told dropped at each link. Turned
/// red by a told drop no row counts, or one counted twice.
#[cfg(all(feature = "session-extqos", feature = "link-facts"))]
#[test]
fn a_put_told_dropped_is_lost_by_the_row_of_its_link_alone() {
    use wz_session_core::qos::Priority;
    use wz_session_core::session_init_params::HeldDrop;

    for held_drop in [HeldDrop::WaitThenTell, HeldDrop::DropAtOnce] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (listener, client, ports) = banded_dropping(&sim, held_drop);
            let heard = hear(&listener, "lab/**");
            put_until_heard(&sim, &client, "lab/first", &heard, b"heard");
            sim.turns_to_rest();
            let mut lost = [Some(0), Some(0)];
            for (row, priority) in [(1, Priority::Background), (0, Priority::Data)] {
                sim.withhold_room(ports[row]);
                let dropped = told_dropped(&client, priority);
                lost[row] = u64::try_from(dropped).ok();
                assert!(
                    dropped > 0,
                    "CONTROL: {held_drop:?}, seed {seed:#x}: puts at {priority:?} are told dropped"
                );
                assert_eq!(
                    lost_by_row(&client),
                    lost,
                    "{held_drop:?}, seed {seed:#x}: each on its link"
                );
            }
            // The close then writes what the links owe, and waits for no peer's room.
            for port in ports {
                sim.give_room(port);
            }
        });
    }
}

/// A second link joined, both ends; then the first link of the two is lost, and each end's face
/// goes on over the second: the listener and the client, the face's own links ended at each.
fn lose_the_first_of_two(sim: &Sim) -> (HandedSession, HandedSession, String) {
    let (listener, client, endpoint) = linked(sim, holding(2), holding(2));
    let first = newest_link(sim, &endpoint);
    client
        .attach_face(&endpoint)
        .expect("the second dial reaches the port");
    sim.turns_until("the second link to join at both ends", || {
        listener.joined_links() == 1 && client.joined_links() == 1
    });
    sim.end_stream_at(first);
    sim.turns_until("each end to lose the first link", || {
        listener.carried_faces() == 1 && client.carried_faces() == 1
    });
    (listener, client, endpoint)
}

/// Each link of a face that joined two counts once as it goes: the first lost while the second
/// carries the face, at each end, then the second, which takes the face with it, at the listener,
/// whose session stands on (the client's ends with its one face). The CONTROL is the count once
/// the first went, one at each end. Turned red by a link counted where its face goes on
/// over another (`own_link_left`), or the last joined link counted both as a joined link and as
/// the face's (`joined_link_lost`, `lose_face_link`).
#[cfg(feature = "session-counts")]
#[test]
fn links_lost_count_a_joined_faces_links_once_each() {
    use wz_capi_port::SessionApi;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = lose_the_first_of_two(&sim);
        let counts = |side: &HandedSession| {
            SessionApi::session_counts(&**side).expect("an open session reads its counts")
        };
        let lost = |side: &HandedSession| counts(side).links_lost;
        assert_eq!(
            (lost(&listener), lost(&client)),
            (1, 1),
            "CONTROL, seed {seed:#x}: the first link went"
        );
        #[cfg(feature = "link-loss-detail")]
        assert_eq!(
            counts(&listener).declared_links_lost,
            1,
            "seed {seed:#x}: of a face whose peer was told"
        );
        sim.end_stream_at(newest_link(&sim, &endpoint));
        sim.turns_until("the listener to lose the face", || listener.faces_up() == 0);
        sim.turns_to_rest();
        assert_eq!(lost(&listener), 2, "seed {seed:#x}: the second link once");
        #[cfg(feature = "link-loss-detail")]
        assert_eq!(
            counts(&listener).declared_links_lost,
            2,
            "seed {seed:#x}: the second too"
        );
    });
}

/// A face whose first link is lost while a second joined it goes on over the second at both ends:
/// neither end's face goes, and the puts go both ways. Turned red by a loss that takes the face and
/// closes the links that joined it, as a face with one link goes.
#[test]
fn a_face_goes_on_over_a_joined_link_when_its_first_is_lost() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _) = lose_the_first_of_two(&sim);
        let heard = hear(&listener, "lab/**");
        let back = hear(&client, "back/**");
        sim.turns_to_rest();
        hold(&listener, &client, (1, 1));
        put_until_heard(&sim, &client, "lab/rig", &heard, b"after-the-first");
        put_until_heard(&sim, &listener, "back/rig", &back, b"back-after-the-first");
    });
}

/// The links each end lists of its face (`SessionApi::face_snapshots`, `SessionApi::face_link_at`):
/// a face a second link joined lists both, each by its own ends, under one transport, a row for
/// each numbered among the face's two; its first link lost, the one that joined alone. Read at
/// each end by the client's end of the first link, which its locator names on the client and the
/// peer's names on the listener. Turned red by a listing that reads the row the face came up with
/// alone: one link while two carry the face, and the lost one after.
#[test]
fn a_face_lists_the_links_that_joined_it() {
    // Whether each link the session's one face lists names `first`, at either end.
    fn listed(end: &HandedSession, first: SocketAddr) -> Vec<bool> {
        let faces = SessionApi::face_snapshots(&**end);
        assert_eq!(faces.len(), 1, "one transport");
        let rows: Vec<_> = (0..)
            .map_while(|at| SessionApi::face_link_at(&**end, at))
            .map(|(row, _)| (row.link, row.links))
            .collect();
        let links = faces[0].links.len();
        assert_eq!(
            rows,
            (0..links).map(|at| (at, links)).collect::<Vec<_>>(),
            "a row for each link the snapshot lists"
        );
        let names = |text: &str| text.ends_with(&format!(":{}", first.port()));
        faces[0]
            .links
            .iter()
            .map(|link| names(&link.src) || names(&link.dst))
            .collect()
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let first = newest_link(&sim, &endpoint);
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.turns_to_rest();
        for end in [&listener, &client] {
            assert_eq!(
                listed(end, first),
                [true, false],
                "the face's own link, then the joined"
            );
        }
        sim.end_stream_at(first);
        sim.turns_until("each end to lose the first link", || {
            listener.carried_faces() == 1 && client.carried_faces() == 1
        });
        sim.turns_to_rest();
        for end in [&listener, &client] {
            assert_eq!(listed(end, first), [false], "the joined link alone");
        }
    });
}

/// A face goes with the last of its links: the first lost and then the one that joined, the
/// listener holds no face, and no row goes on over a joined link. Turned red by a face left
/// standing over no link once its last joined link went.
#[test]
fn a_face_goes_with_the_last_of_its_links() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, endpoint) = lose_the_first_of_two(&sim);
        sim.end_stream_at(newest_link(&sim, &endpoint));
        sim.turns_until("the listener to lose the face", || listener.faces_up() == 0);
        assert_eq!(
            (listener.joined_links(), listener.carried_faces()),
            (0, 0),
            "the listener's joined links and faces carried over them"
        );
    });
}

/// What a watcher of a session's faces was told: each change's kind and, for each link of the
/// face it was told with, whether the link is the first, named at either end by the client's end
/// of it.
type ToldLinks = Arc<Mutex<Vec<(FaceEventKind, Vec<bool>)>>>;

/// A watcher of `end`'s faces from now on, told what [`ToldLinks`] keeps.
fn watch_links(end: &IpEngine, first: SocketAddr) -> ToldLinks {
    let told: ToldLinks = Arc::default();
    let into = told.clone();
    let port = format!(":{}", first.port());
    SessionApi::watch_faces(
        end,
        FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, face: &FaceSnapshot| {
            let names = |text: &str| text.ends_with(&port);
            let links = face
                .links
                .iter()
                .map(|link| names(&link.src) || names(&link.dst))
                .collect();
            into.lock().unwrap().push((kind, links));
        })),
    )
    .expect("an open session watches its faces");
    told
}

/// A link that joins a face that stands, and then leaves it, is told to the watchers of each end
/// as a change of that link alone, the face standing: its arrival, then its departure, each with
/// the joined link and not the face's own. Turned red by a join told to no watcher, or told as
/// the face (`FaceEventKind::Up`), or with the face's other link, and by a loss of a joined link
/// told to none.
#[test]
fn a_link_that_joins_a_face_and_leaves_it_is_told_as_its_link_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let first = newest_link(&sim, &endpoint);
        // Both ends' faces up and told before the watch, which is told no face then.
        sim.turns_to_rest();
        let told = [watch_links(&listener, first), watch_links(&client, first)];
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.turns_to_rest();
        for told in &told {
            assert_eq!(
                *told.lock().unwrap(),
                [(FaceEventKind::LinkUp, vec![false])],
                "the joined link came, alone"
            );
        }
        sim.end_stream_at(newest_link(&sim, &endpoint));
        sim.turns_until("each end to lose the joined link", || {
            listener.joined_links() == 0 && client.joined_links() == 0
        });
        sim.turns_to_rest();
        hold(&listener, &client, (0, 0));
        for told in &told {
            assert_eq!(
                *told.lock().unwrap(),
                [
                    (FaceEventKind::LinkUp, vec![false]),
                    (FaceEventKind::LinkDown, vec![false])
                ],
                "the joined link went, the face standing"
            );
        }
    });
}

/// A look of a row whose link may leave its face holds the face's send place from before the
/// session's lock, and reads the rows' joins again under the lock: a reading before the lock that
/// asks no place, as one made before a join would, is found under the lock, which the look lets go
/// of to take the place first, once. The joined link then leaves, the face standing, as with no
/// such reading. The CONTROL is that no look took the lock again while the readings held.
/// Turned red by a look that takes its places off the reading before the lock alone: the joined
/// link leaves the face's links with the face's place free, which a debug build stops at.
#[cfg(all(wz_joins_apart, debug_assertions))]
#[test]
fn a_look_that_read_no_join_before_the_lock_takes_the_place_before_it_again() {
    use std::sync::atomic::Ordering;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.turns_to_rest();
        let retakes = || listener.takes.parting_retakes.load(Ordering::SeqCst);
        assert_eq!(retakes(), 0, "CONTROL, seed {seed:#x}: each reading held");
        listener.takes.parting_unread.store(true, Ordering::SeqCst);
        sim.end_stream_at(newest_link(&sim, &endpoint));
        sim.turns_until("each end to lose the joined link", || {
            listener.joined_links() == 0 && client.joined_links() == 0
        });
        sim.turns_to_rest();
        hold(&listener, &client, (0, 0));
        assert!(
            !listener.takes.parting_unread.load(Ordering::SeqCst),
            "seed {seed:#x}: a look of a row with a joined link read before the lock"
        );
        assert_eq!(retakes(), 1, "seed {seed:#x}: the lock taken again once");
    });
}

/// Where the faces share the session's send lock, a look of a row whose joined link leaves takes
/// it before that face's place, as a send takes them, so the link leaves its face's links
/// (`del_link`) under the one lock every writer of the face's batches holds, the face's place: a
/// send holds the send lock too while it holds the place, so none holds the place once the lock is
/// taken, and an operation that holds the lock finds the place free. The CONTROL is that no look took the send lock while
/// no row held a joined link. Turned red by a look that takes the place without the send lock
/// first, or neither (`Session::hold_parting`); a debug build stops a link that leaves with the
/// place free.
#[cfg(all(wz_joins_apart, wz_send_lock, debug_assertions))]
#[test]
fn a_joined_link_leaves_under_the_send_lock_and_its_faces_place() {
    use std::sync::atomic::Ordering;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        sim.turns_to_rest();
        let sends = || listener.takes.parting_sends.load(Ordering::SeqCst);
        assert_eq!(
            sends(),
            0,
            "CONTROL, seed {seed:#x}: no look takes the send lock with no joined link"
        );
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.turns_to_rest();
        sim.end_stream_at(newest_link(&sim, &endpoint));
        sim.turns_until("each end to lose the joined link", || {
            listener.joined_links() == 0 && client.joined_links() == 0
        });
        sim.turns_to_rest();
        hold(&listener, &client, (0, 0));
        assert!(
            sends() >= 1,
            "seed {seed:#x}: the look the joined link left at took the send lock first"
        );
    });
}

/// A face whose own link is lost while a joined link carries it tells its watchers that link
/// went, the face standing, and goes with the joined link as that link: the face's departure is
/// told with the link it last held. Turned red by an own link lost and told to no watcher, and by
/// a departure told with the link the face came up with, which went before.
#[test]
fn a_face_carried_over_a_joined_link_tells_its_own_link_went_and_goes_as_the_last() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let first = newest_link(&sim, &endpoint);
        // Both ends' faces up and told before the watch, which is told no face then.
        sim.turns_to_rest();
        let told = [watch_links(&listener, first), watch_links(&client, first)];
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        let second = newest_link(&sim, &endpoint);
        sim.end_stream_at(first);
        sim.turns_until("each end to lose the first link", || {
            listener.carried_faces() == 1 && client.carried_faces() == 1
        });
        sim.turns_to_rest();
        for told in &told {
            assert_eq!(
                *told.lock().unwrap(),
                [
                    (FaceEventKind::LinkUp, vec![false]),
                    (FaceEventKind::LinkDown, vec![true])
                ],
                "the face's own link went, the face standing"
            );
        }
        sim.end_stream_at(second);
        sim.turns_until("each end to be told its face went", || {
            told.iter().all(|told| told.lock().unwrap().len() >= 3)
        });
        for told in &told {
            assert_eq!(
                told.lock().unwrap()[2],
                (FaceEventKind::Down, vec![false]),
                "the face went as the joined link, its last"
            );
        }
    });
}

/// A watcher that asks for the history is told a face that stands with the link that joined it, and
/// that link's arrival, still owed to the watchers, no second time. CONTROL: a watcher from before
/// the join is told it as the hand-out goes on. Turned red by a history of the face's own link
/// alone, and by a watch owed the changes not yet told.
#[test]
fn a_history_tells_a_face_with_the_link_that_joined_it_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let first = newest_link(&sim, &endpoint);
        sim.turns_to_rest();
        let before = watch_links(&listener, first);
        let _ = listener.begin_face_history();
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        let told: Arc<Mutex<Vec<(FaceEventKind, usize)>>> = Arc::default();
        let into = told.clone();
        let sink = move |kind: FaceEventKind, face: &FaceSnapshot| {
            into.lock().unwrap().push((kind, face.links.len()));
        };
        listener
            .watch_faces_with(FaceEventSink::of_arc(Arc::new(sink)), true)
            .expect("an open session watches its faces");
        listener.end_face_history();
        sim.turns_to_rest();
        assert_eq!(
            *told.lock().unwrap(),
            [(FaceEventKind::Up, 2)],
            "seed {seed:#x}"
        );
        assert_eq!(
            *before.lock().unwrap(),
            [(FaceEventKind::LinkUp, vec![false])],
            "CONTROL: seed {seed:#x}"
        );
    });
}

/// A link's departure is told with the texts its link had as it went, not as they read when it is
/// handed out: a history of the listener's faces holds the hand-out over the loss of the face's
/// own link and then of the joined link it went on over, and the own link's departure, handed out
/// after both, names the first link. Turned red by texts read at the hand-out, where the face's
/// place names the joined link by then.
#[cfg(feature = "connectivity")]
#[test]
fn a_links_departure_is_told_with_its_texts_as_it_went() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let first = newest_link(&sim, &endpoint);
        sim.turns_to_rest();
        let told = watch_links(&listener, first);
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.turns_to_rest();
        let second = newest_link(&sim, &endpoint);
        let _ = listener.begin_face_history();
        sim.end_stream_at(first);
        sim.turns_until("the listener to lose the first link", || {
            listener.carried_faces() == 1
        });
        sim.end_stream_at(second);
        sim.turns_until("the listener to lose the face", || listener.faces_up() == 0);
        assert_eq!(
            told.lock().unwrap().len(),
            1,
            "CONTROL: the history held both losses untold"
        );
        listener.end_face_history();
        assert_eq!(
            *told.lock().unwrap(),
            [
                (FaceEventKind::LinkUp, vec![false]),
                (FaceEventKind::LinkDown, vec![true]),
                (FaceEventKind::Down, vec![false])
            ],
            "each change told as its link was"
        );
    });
}

/// A face that comes, is joined by a second link that goes again, and then goes itself, all while a
/// history of the listener's faces holds the hand-out, is told in the order its changes were held:
/// its arrival, the joined link's arrival and departure, then its departure. The face's changes
/// and the joined link's lie in two places, so their order is the session's one order of its
/// faces' changes, not each place's. The CONTROL is that the history held every change untold.
/// Turned red by a hand-out that tells a place's changes together (the face's arrival and
/// departure before the joined link's), or one that tells by place.
#[cfg(feature = "connectivity")]
#[test]
fn a_face_joined_and_left_inside_a_history_is_told_in_the_order_held() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, holding(2));
        let told: Arc<Mutex<Vec<FaceEventKind>>> = Arc::default();
        let into = told.clone();
        let end: &IpEngine = &listener;
        SessionApi::watch_faces(
            end,
            FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                into.lock().unwrap().push(kind);
            })),
        )
        .expect("an open session watches its faces");
        let _ = listener.begin_face_history();
        let client = dialler(&sim, &listener, &endpoint, holding(2));
        sim.turns_until("the client to hold the listener's face", || {
            client.faces_up() == 1
        });
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.end_stream_at(newest_link(&sim, &endpoint));
        sim.turns_until("the listener to lose the joined link", || {
            listener.joined_links() == 0
        });
        drop(client);
        sim.turns_until("the listener to lose the face", || listener.faces_up() == 0);
        assert!(
            told.lock().unwrap().is_empty(),
            "CONTROL: the history held every change untold"
        );
        listener.end_face_history();
        assert_eq!(
            *told.lock().unwrap(),
            [
                FaceEventKind::Up,
                FaceEventKind::LinkUp,
                FaceEventKind::LinkDown,
                FaceEventKind::Down
            ],
            "each change in the order it was held"
        );
    });
}

/// A face that reads its peer's Close of the session on one of its links while a link joined it
/// goes whole, whichever link reads it, and tells the joined link went before the face, with its
/// own link: upstream's receiver deletes the whole transport on a Close of the session read on any
/// of its links and removes the one link only on a Close of the link
/// (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if session {`). A peer writes a
/// Close of the session once it holds one link to this end (`close_scope_is_session`), so the
/// listener loses one of the two connections (`Sim::end_stream_at`), whose end reaches the
/// dialler late (`Sim::hold_input_at`), and then closes its session over the other: the dialler
/// still holds both links when the Close comes, read on its own link where the joined connection
/// went, and on the joined link where its own went. Turned red by a face carried over its joined
/// link once its own read the Close of the session, which tells its own link went and the face
/// after it with the joined link, and by a face left standing over its own link once the joined
/// link read it, which takes no input of its own while its connection's end is in flight.
#[cfg(not(feature = "close-scope-link"))]
#[test]
fn a_face_ended_beside_a_joined_link_tells_the_link_went_before_the_face() {
    each_seed(|seed| {
        for own_went in [false, true] {
            let sim = Sim::new(seed);
            let peer = holding(2).with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            });
            let (listener, dialler, endpoint) = linked(&sim, holding(2), peer);
            let first = newest_link(&sim, &endpoint);
            sim.turns_to_rest();
            let told = watch_links(&dialler, first);
            dialler
                .attach_face(&endpoint)
                .expect("the second dial reaches the port");
            sim.turns_until("the second link to join at both ends", || {
                listener.joined_links() == 1 && dialler.joined_links() == 1
            });
            sim.turns_to_rest();
            let went = if own_went {
                first
            } else {
                newest_link(&sim, &endpoint)
            };
            sim.hold_input_at(went);
            sim.end_stream_at(went);
            sim.turns_until("the listener to hold one link", || {
                if own_went {
                    listener.carried_faces() == 1
                } else {
                    listener.joined_links() == 0
                }
            });
            sim.turns_to_rest();
            assert_eq!(
                (dialler.joined_links(), dialler.carried_faces()),
                (1, 0),
                "CONTROL: the dialler holds both links, the end in flight"
            );
            drop(listener);
            sim.turns_until("the dialler to be told its face went", || {
                told.lock()
                    .unwrap()
                    .iter()
                    .any(|(kind, _)| *kind == FaceEventKind::Down)
            });
            sim.turns_to_rest();
            assert_eq!(
                *told.lock().unwrap(),
                [
                    (FaceEventKind::LinkUp, vec![false]),
                    (FaceEventKind::LinkDown, vec![false]),
                    (FaceEventKind::Down, vec![true])
                ],
                "the joined link went, then the face with its own, the {} connection gone",
                if own_went { "own" } else { "joined" }
            );
        }
    });
}

/// A face that leaves the view while a link joined it, its own link ended at the refusal
/// (`declaration-refusal-excludes`), tells the joined link went before the face, with its own
/// link, as upstream's transport tells each link it removes before it tells the transport closed
/// (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `callback.del_link(link);`). The
/// refusal is a blocking get's past its wait under the `tx-expiry-keeps-session` policy: the
/// listener's links take nothing more (`Sim::withhold_room`), the leg finds no room within its
/// wait, and the session, kept, answers it as its link's refusal, which takes the face out of the
/// view (`GetSend::excludes`). The CONTROL is a get the face is asked before the room is
/// withheld, and no face out of the view then. Turned red by the joined link's departure left to
/// its own loss (`DirectIo::end_joined_links`), and by a refused leg that keeps its face.
#[cfg(all(
    feature = "query",
    feature = "queryable",
    feature = "declaration-refusal-excludes"
))]
#[test]
fn a_face_a_refused_get_takes_out_of_the_view_tells_its_joined_link_went_first() {
    use super::get::{ask, remote_get};
    use wz_capi_port::QueryableSink;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::query_sink::QueryRef;
    use wz_session_core::session_init_params::TxQueueConf;

    /// How long the dialler's blocking get waits for its link's room, in microseconds.
    const WAIT_US: u64 = 100_000;
    /// The most gets made into the full links before one is refused: the stream takes the first
    /// leg's frame or owes it, and a leg after it asks for room it does not find, where the link is
    /// lent one batch of the session's tables.
    #[cfg(not(wz_link_pipeline))]
    const GETS_AT_MOST: usize = 4;
    /// The most gets made into the full links before one is refused where a link's buffers are its
    /// pipeline's (`link-pipeline`): the link takes frames into its loose records and the blocks of
    /// its lane, at most `TxQueueShape::MAX_SIZE` of them, before a leg asks for room.
    #[cfg(wz_link_pipeline)]
    const GETS_AT_MOST: usize =
        wz_session_core::tx_ring::RING_RECORDS + wz_session_core::link::TxQueueShape::MAX_SIZE + 2;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let at_dialler = holding(2);
        let tx_queue = TxQueueConf {
            wait_before_close_us: WAIT_US,
            no_progress_us: None,
            expiry_keeps_session: true,
            ..at_dialler.tx_queue
        };
        let peer = at_dialler.with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            tx_queue,
            ..config
        });
        let (listener, dialler, endpoint) = linked(&sim, holding(2), peer);
        listener
            .declare_entity_on_wire(
                "lab/q/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    QueryableSink::shared(
                        |_query: &QueryRef<'_>,
                         _row: wz_capi_port::QueryRow,
                         _queryable: wz_capi_port::QblId| {},
                    ),
                ),
            )
            .expect("the listener declares its queryable");
        let first = newest_link(&sim, &endpoint);
        sim.turns_to_rest();
        let told = watch_links(&dialler, first);
        dialler
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && dialler.joined_links() == 1
        });
        sim.turns_to_rest();
        let blocking = remote_get().with_congestion_control(CongestionControl::Block);
        let (asked, _control) = ask(&*dialler, "lab/q/a", &blocking, None);
        assert_eq!(asked, Ok(1), "CONTROL: the face is asked");
        assert_eq!(
            dialler.excluded_faces(),
            0,
            "CONTROL: no face is out of the view"
        );
        sim.turns_to_rest();
        sim.withhold_room(
            endpoint
                .trim_start_matches("tcp/")
                .parse()
                .expect("a stream endpoint"),
        );
        let mut gets = 0;
        while dialler.excluded_faces() == 0 && gets < GETS_AT_MOST {
            let _ = ask(&*dialler, "lab/q/b", &blocking, None);
            gets += 1;
        }
        assert_eq!(
            dialler.excluded_faces(),
            1,
            "a leg past its wait took the face out of the view"
        );
        sim.turns_until("the dialler to be told its face went", || {
            told.lock()
                .unwrap()
                .iter()
                .any(|(kind, _)| *kind == FaceEventKind::Down)
        });
        assert_eq!(
            told.lock()
                .unwrap()
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>(),
            [
                (FaceEventKind::LinkUp, vec![false]),
                (FaceEventKind::LinkDown, vec![false]),
                (FaceEventKind::Down, vec![true])
            ],
            "the joined link went, then the face with its own"
        );
    });
}

/// A face owned by a thread of the read team (`wz_owners`) whose joined link, owned by another
/// thread of the team, reads its peer's Close of the session ends at its owner's next turn, which
/// the read of the joined link wakes: the owner's set holds the face's own link alone, whose end is
/// in flight (`Sim::hold_input_at`), so nothing of the face's own makes its wait end, as upstream
/// deletes the whole transport on a Close of the session read on any of its links
/// (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if session {`). The dialler's read
/// is a driven team of two owners the world turns only where the wait of each would end, the clock
/// standing still, so the order of the turns is the world's alone and nothing sleeps. CONTROL: the
/// face went to an owner, each link to an owner of its own, and the dialler holds both links once
/// the own connection went. Turned red by a loss of the joined link that does not wake the face's
/// owner (`Session::wake_owner`), whose face then stands until its wait's bound, which the clock
/// never reaches. An owner that holds both links reads the Close and turns the face in one pass.
#[cfg(all(
    wz_owners,
    wz_face_joins,
    feature = "driven-reader",
    feature = "connectivity",
    not(feature = "close-scope-link")
))]
#[test]
fn an_owned_face_whose_joined_link_reads_the_session_close_ends_at_its_owners_next_turn() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_session_core::policy::ConcurrentReads;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, holding(2));
        let config = holding(2)
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![endpoint.clone()]);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_concurrent_reads(ConcurrentReads::On)
            .expect("a build carrying concurrent-reads admits it on");
        let dialler = sim.hand_team(
            sim.open_ip_keyed(CLIENT_HOST, config, policy, crate::OpenKeyIds::none())
                .expect("the session opens"),
            2,
        );
        sim.turns_until("each end to hold the other's face", || {
            listener.faces_up() == 1 && dialler.faces_up() == 1
        });
        let first = newest_link(&sim, &endpoint);
        sim.turns_to_rest();
        let told = watch_links(&dialler, first);
        dialler
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && dialler.joined_links() == 1
        });
        sim.turns_to_rest();
        assert!(
            dialler.takes.faces_owned.load(SeqCst) > dialler.takes.owned_given_back.load(SeqCst),
            "CONTROL: the dialler's face went to an owner"
        );
        assert_eq!(
            dialler.owners_made(),
            2,
            "CONTROL: each link of the face went to an owner of its own"
        );
        sim.hold_input_at(first);
        sim.end_stream_at(first);
        sim.turns_until("the listener to hold one link", || {
            listener.carried_faces() == 1
        });
        sim.turns_to_rest();
        assert_eq!(
            (dialler.joined_links(), dialler.carried_faces()),
            (1, 0),
            "CONTROL: the dialler holds both links, the end in flight"
        );
        drop(listener);
        sim.turns_until("the dialler to be told its face went", || {
            told.lock()
                .unwrap()
                .iter()
                .any(|(kind, _)| *kind == FaceEventKind::Down)
        });
        assert_eq!(
            *told.lock().unwrap(),
            [
                (FaceEventKind::LinkUp, vec![false]),
                (FaceEventKind::LinkDown, vec![false]),
                (FaceEventKind::Down, vec![true])
            ],
            "the joined link went, then the face with its own"
        );
    });
}

/// A joined link lost while a send of the face it joined holds the face's place is let go of only
/// once that send lets go: the face's sends resolve the joined link under the face's place, not
/// under the joined row's (`DirectFace::let_go`). A thread takes the listener's face's place once
/// the second link's end was stepped, before the read's look at it: the look waits for the place
/// (`Session::lock_parting`), so the face's links still count the joined link, and its row holds
/// it, until the place is let go of, and the link goes after. The CONTROL is the join before the
/// cut. Turned red by a loss that takes the link out of the face's links, or lets it go, under the
/// session's lock alone. A debug build's: the hold of the place a test takes is compiled there
/// (`Session::holding_the_send_place_of`). A build of the send-lock form holds a face's place only
/// under the session's send lock, which the loss takes before it lets the link go, so the test is
/// of each face's own place (`wz_face_places`).
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
#[test]
fn a_lost_joined_link_goes_only_once_its_faces_place_is_let_go_of() {
    use std::time::{Duration, Instant};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        let second = newest_link(&sim, &endpoint);
        let face = listener
            .joined_face_at()
            .expect("CONTROL: the listener's face holds a joined link");
        let engine: &super::sim::IpEngine = &listener;
        std::thread::scope(|scope| {
            let (held, holds) = std::sync::mpsc::channel();
            let (take, taken) = std::sync::mpsc::channel();
            let holder = scope.spawn(move || {
                taken.recv_timeout(TAKEN_WITHIN).ok()?;
                engine.holding_the_send_place_of(face, || {
                    let _ = held.send(());
                    // Long enough for a look that waits for no place to take the link out.
                    let begun = Instant::now();
                    while engine.links_standing_joined() != 0
                        && begun.elapsed() < Duration::from_millis(50)
                    {
                        std::thread::yield_now();
                    }
                    (
                        engine.links_standing_joined(),
                        engine.rows_holding_joined_links(),
                    )
                })
            });
            listener.takes.before_ended_look.set(Box::new(move || {
                let _ = take.send(());
                let _ = holds.recv();
            }));
            sim.end_stream_at(second);
            sim.turns_until("the joined link to go", || {
                listener.rows_holding_joined_links() == 0
            });
            assert_eq!(
                holder.join().expect("the holder"),
                Some((1, 1)),
                "the lost joined link stands in its face and its row while the face's place is held"
            );
        });
    });
}

/// A KeepAlive a joined link owes is written under the place of the face it joined, whose kernel the
/// two links share, and beside no other hold of it: while another thread holds that place, as a
/// send on the face does, nothing leaves on the joined link past its KeepAlives' dues, and the
/// KeepAlive leaves once the place is let go of. The CONTROL is a KeepAlive on the joined link with
/// the place free. Turned red by a read that writes a joined link under its own row's place
/// (`DirectSink::sends`): its KeepAlive drains the face's batches beside the holder.
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
#[test]
fn a_joined_links_keep_alive_waits_for_the_place_of_its_face() {
    /// Of both ends, whose KeepAlives are due at least once in half of it.
    const LEASE_MS: u64 = 4_000;
    /// How far the clock moves at each turn.
    const STEP_MS: u64 = 20;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let leasing = || {
            holding(2).with(|config| CoopConfig {
                lease_ms: LEASE_MS,
                ..config
            })
        };
        let (listener, client, endpoint) = linked(&sim, leasing(), leasing());
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.turns_to_rest();
        sim.tap_streams_at(newest_link(&sim, &endpoint));
        let sent = || sim.tapped().from.len();
        sim.turns_with_time(STEP_MS, "CONTROL: the joined link's KeepAlive", || {
            sent() > 0
        });
        let face = client
            .joined_face_at()
            .expect("CONTROL: the client's face holds a joined link");
        let engine: &IpEngine = &client;
        std::thread::scope(|scope| {
            let (held, holds) = std::sync::mpsc::channel();
            let (go, waits) = std::sync::mpsc::channel::<()>();
            let holder = scope.spawn(move || {
                engine.holding_the_send_place_of(face, || {
                    let _ = held.send(());
                    let _ = waits.recv();
                })
            });
            holds.recv().expect("the holder holds the face's place");
            let before = sent();
            for _ in 0..(LEASE_MS / 2 / STEP_MS) {
                sim.turn();
                sim.advance_ms(STEP_MS);
            }
            assert_eq!(
                sent(),
                before,
                "seed {seed:#x}: the joined link is written beside a hold of its face's place"
            );
            drop(go);
            assert!(holder.join().expect("the holder").is_some());
            sim.turns_with_time(STEP_MS, "the KeepAlive owed meanwhile", || sent() > before);
        });
        hold(&listener, &client, (1, 1));
    });
}

/// Put `text` on "lab/rig" for the peers of `engine` from a thread of its own, which ends with it.
#[cfg(wz_joins_apart)]
fn put_beside(engine: &IpEngine, text: &'static [u8]) {
    std::thread::scope(|scope| {
        let put = scope.spawn(move || {
            let remote = PublishOptions::put().with_locality(Locality::Remote);
            engine
                .publish_on_wire_all("lab/rig", &WireKey::literal(), text, &remote)
                .is_ok()
        });
        assert!(put.join().expect("the put's thread"), "the put is taken");
    });
}

/// The KeepAlive a program asks for is written on each link of a face of two under that face's
/// place: a put of another thread takes the face's batches under it, so one written on the joined
/// link under its own row's place would take them under no lock the two share, which a debug build
/// stops at (the lockset check). The CONTROL is the put heard before it. Turned red by a leg that
/// holds each row's own place (`Session::write_leg`).
#[cfg(wz_joins_apart)]
#[test]
fn an_asked_keep_alive_on_a_joined_link_is_written_under_the_faces_place() {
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
        put_until_heard(&sim, &client, "lab/rig", &heard, b"declared");
        put_beside(&client, b"ahead");
        sim.turns_until("CONTROL: the put before the KeepAlive", || {
            heard.lock().unwrap().iter().any(|(_, got)| got == b"ahead")
        });
        sim.turns_to_rest();
        sim.tap_streams_at(newest_link(&sim, &endpoint));
        client.send_keep_alive().expect("the session is open");
        assert!(
            !sim.tapped().from.is_empty(),
            "seed {seed:#x}: the joined link carries no KeepAlive"
        );
        hold(&listener, &client, (1, 1));
    });
}

/// The program's hold of every link's transmit admission holds a face two links carry whole by the
/// face's own place, which every write on the joined link takes first: the take is not refused as
/// busy for the row of the joined link, a droppable put of another thread finds the face held and
/// sends on neither link, and once let go of the same put is heard. The CONTROL is that put heard
/// before the take. Turned red by a take that asks the joined row's places too
/// (`TransmitKept::try_keep`): it finds the face's held, by its own thread.
#[cfg(all(wz_transmit_hold, wz_face_places))]
#[test]
fn a_hold_of_every_link_keeps_a_face_of_two_by_the_faces_place() {
    use wz_capi_port::{FanoutError, SessionDrive};
    use wz_session_core::qos::CongestionControl;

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
        put_until_heard(&sim, &client, "lab/rig", &heard, b"declared");
        let hears = |text: &[u8]| heard.lock().unwrap().iter().any(|(_, got)| got == text);
        let engine: &IpEngine = &client;
        let put = |text: &'static [u8]| {
            let droppable = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop);
            std::thread::scope(|scope| {
                scope
                    .spawn(move || {
                        engine
                            .publish_on_wire_all("lab/rig", &WireKey::literal(), text, &droppable)
                            .map(|_| ())
                    })
                    .join()
                    .expect("the put's thread")
            })
        };
        assert_eq!(put(b"ahead"), Ok(()));
        sim.turns_until("CONTROL: the put before the take", || hears(b"ahead"));
        assert_eq!(SessionDrive::hold_transmit(engine, true, 0), Ok(()));
        assert_eq!(put(b"held"), Err(FanoutError::HeldConduit));
        assert_eq!(SessionDrive::hold_transmit(engine, false, 0), Ok(()));
        assert_eq!(put(b"after"), Ok(()));
        sim.turns_until("the put after the let go", || hears(b"after"));
        assert!(!hears(b"held"), "the put made meanwhile was sent");
        hold(&listener, &client, (1, 1));
    });
}

/// Attach a second link to a face of two engines while another thread holds the send place of the
/// joining row (`of_the_face` false) or of the face it joins (true), held from before the look
/// that joins it, as a send that took the place first holds it, and let go of once the link joined
/// or that look came to wait for the place. Whether the link joined under the hold.
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
fn joins_beside_a_hold(sim: &Sim, of_the_face: bool) -> bool {
    use std::sync::atomic::Ordering;

    let (listener, client, endpoint) = linked(sim, holding(2), holding(2));
    sim.turns_to_rest();
    let engine: &IpEngine = &client;
    let joined = std::thread::scope(|scope| {
        let (at_join, joining) = std::sync::mpsc::channel();
        let (held, holds) = std::sync::mpsc::channel();
        client.takes.before_join.set(Box::new(move |at| {
            let _ = at_join.send(at);
            let _ = holds.recv();
        }));
        let holder = scope.spawn(move || {
            let row: usize = joining.recv().expect("a look comes to join the link");
            // The client's one face is the dial role's, at the first row.
            let at = if of_the_face { 0 } else { row };
            engine.holding_the_send_place_of(at, || {
                let _ = held.send(());
                wz_host_test_support::stall::until(
                    "the join, or a look that waits for the place",
                    || {
                        engine.joined_links() == 1
                            || engine.takes.join_waits.load(Ordering::SeqCst) != 0
                    },
                );
                engine.joined_links() == 1
            })
        });
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        holder
            .join()
            .expect("the holder")
            .expect("the place holds a link")
    });
    sim.turns_to_rest();
    hold(&listener, &client, (1, 1));
    joined
}

/// A link joins a face with the send places of its row and of that face held by the look that
/// joins it: a send that took either place before finds the kernel it writes through the same
/// until it lets go. Turned red by a join that swaps the row's kernel under the session's lock
/// alone (`Session::lock_parting`), which goes on beside the hold.
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
#[test]
fn a_link_joins_a_face_only_with_both_rows_places_free() {
    each_seed(|seed| {
        for of_the_face in [false, true] {
            assert!(
                !joins_beside_a_hold(&Sim::new(seed), of_the_face),
                "seed {seed:#x}: the link joined beside a hold, of the face's place: {of_the_face}"
            );
        }
    });
}

/// A thread that keeps the program's hold of every link's transmit steps the session at each turn of
/// a link's join to a face and of its loss: each step answers at once and reads nothing, and the
/// turns made with the hold let go of join the link and lose it. Turned red by a step made under
/// the hold (`Session::read_direct`): its look waits for a place that thread holds, to join a link
/// (`Session::hold_joining`), to lose one (`Session::hold_parting`) or to answer a handshake, which
/// a debug build fails.
#[cfg(all(wz_joins_apart, wz_transmit_hold))]
#[test]
fn a_step_under_its_threads_own_hold_waits_on_no_link() {
    use wz_capi_port::{SessionDrive, StepRefused};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let engine: &IpEngine = &client;
        let turns_until = |what: &str, joined: usize| {
            sim.turns_until(what, || {
                assert_eq!(SessionDrive::hold_transmit(engine, true, 0), Ok(()));
                assert_eq!(
                    SessionDrive::step_once(engine, 0),
                    Err(StepRefused::ReadUnderWay)
                );
                assert_eq!(SessionDrive::hold_transmit(engine, false, 0), Ok(()));
                client.joined_links() == joined && listener.joined_links() == joined
            });
        };
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        turns_until("the second link to join at both ends", 1);
        sim.end_stream_at(newest_link(&sim, &endpoint));
        turns_until("each end to lose the joined link", 0);
        hold(&listener, &client, (0, 0));
    });
}

/// The program's batch window steps the batches of a face of two links under that face's place
/// alone: a put of another thread on the face takes them under it, so a window stepped after under
/// the joined row's place would take them under no lock the two share, which a debug build stops
/// at (the lockset check). The CONTROL is the put heard before the window. The put made inside the
/// window is heard once the window stops. Turned red by a step that holds each row's own place
/// (`Session::step_face_windows`).
#[cfg(wz_joins_apart)]
#[test]
fn a_window_over_a_face_of_two_links_steps_under_the_faces_place() {
    use wz_capi_port::BatchStep;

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
        put_until_heard(&sim, &client, "lab/rig", &heard, b"declared");
        let hears = |text: &[u8]| heard.lock().unwrap().iter().any(|(_, got)| got == text);
        put_beside(&client, b"ahead");
        sim.turns_until("CONTROL: the put before the window", || hears(b"ahead"));
        client.batch_all(BatchStep::Start);
        put_beside(&client, b"inside");
        client.batch_all(BatchStep::Flush);
        client.batch_all(BatchStep::Stop);
        sim.turns_until("the put made inside the window", || hears(b"inside"));
        hold(&listener, &client, (1, 1));
    });
}

/// A session's close writes the end of a link that joined a face under that face's send place, the
/// one a put on the face holds as it writes on the link: here a put another thread made on a face
/// that goes on over its joined link, its own link lost. The CONTROL is that put, heard. Turned red
/// by a close that holds the joined row's own place alone (`PeerSite::face_site`): the link's
/// conduits are then taken by a second thread under no lock the put held, which the lockset check
/// fails.
#[cfg(all(wz_joins_apart, debug_assertions))]
#[test]
fn a_close_ends_a_joined_link_under_the_place_its_faces_sends_hold() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _) = lose_the_first_of_two(&sim);
        let heard = hear(&listener, "lab/**");
        put_until_heard(&sim, &client, "lab/rig", &heard, b"over-the-joined");
        let engine: &IpEngine = &client;
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let remote = PublishOptions::put().with_locality(Locality::Remote);
                engine
                    .publish_on_wire_all("lab/rig", &WireKey::literal(), b"beside", &remote)
                    .expect("the face takes the put");
            });
        });
        sim.turns_until("CONTROL: the other thread's put to be heard", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|(_, got)| got == b"beside")
        });
        wz_capi_port::SessionDrive::close(engine);
        sim.turns_until("the listener to lose the face", || listener.faces_up() == 0);
    });
}

/// What a session its program drives writes last, for what other threads left on a link that joined a
/// face, is written under that face's send place too, the one a put on the face holds as it writes on
/// the link: here a put another thread made on a face that goes on over its joined link, its own link
/// lost. The CONTROL is that put, heard. Turned red by a last write that holds the joined row's own
/// place alone (`Session::write_left`), which the lockset check fails as it does an end told so.
#[cfg(all(wz_joins_apart, feature = "app-transport", debug_assertions))]
#[test]
fn the_last_writes_of_a_joined_link_are_made_under_the_place_its_faces_sends_hold() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _) = lose_the_first_of_two(&sim);
        let heard = hear(&listener, "lab/**");
        put_until_heard(&sim, &client, "lab/rig", &heard, b"over-the-joined");
        let engine: &IpEngine = &client;
        engine.driven_by_program();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let remote = PublishOptions::put().with_locality(Locality::Remote);
                engine
                    .publish_on_wire_all("lab/rig", &WireKey::literal(), b"beside", &remote)
                    .expect("the face takes the put");
            });
        });
        sim.turns_until("CONTROL: the other thread's put to be heard", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|(_, got)| got == b"beside")
        });
        wz_capi_port::SessionDrive::close(engine);
        sim.turns_until("the listener to lose the face", || listener.faces_up() == 0);
    });
}

/// How many Close messages, each a batch of its own on its stream, `bytes` holds.
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
fn closes_in(mut bytes: &[u8]) -> usize {
    let mut closes = 0;
    while let [low, high, rest @ ..] = bytes {
        let (batch, after) = rest.split_at(usize::from(u16::from_le_bytes([*low, *high])));
        closes += usize::from(matches!(batch, [head, _] if head & 0x1f == 0x03));
        bytes = after;
    }
    closes
}

/// A session closed while another thread holds the send place of a face a second link joined tells
/// neither link its end until the place is let go of, and then tells each once: the face's own by
/// the place's holder as it lets go, the joined one by the look that loses it, which waits for the
/// place. The CONTROL is the count before the close, none. Turned red by a joined link's Close
/// written while the place is held (`SiteWire::close`), and by one never written, its link gone
/// with no Close (`PeerSite::leave_close`).
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
#[test]
fn a_close_beside_a_held_face_place_tells_a_joined_link_once_it_is_let_go_of() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.turns_to_rest();
        let at: SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a stream endpoint");
        sim.tap_streams_at(at);
        let face = client
            .joined_face_at()
            .expect("CONTROL: the client's face holds a joined link");
        assert_eq!(closes_in(&sim.tapped().towards), 0, "CONTROL");
        let engine: &IpEngine = &client;
        let told_held = Arc::new(Mutex::new(None));
        std::thread::scope(|scope| {
            let (held, holds) = std::sync::mpsc::channel();
            let (go, gone) = std::sync::mpsc::channel::<()>();
            let holder = scope.spawn(move || {
                engine.holding_the_send_place_of(face, || {
                    let _ = held.send(());
                    gone.recv().is_ok()
                })
            });
            holds.recv().expect("the place is held");
            let into = told_held.clone();
            client.takes.close_window.set(Box::new(move |_| {
                *into.lock().unwrap() = Some(closes_in(&super::sim::tapped_beside().towards));
                let _ = go.send(());
            }));
            wz_capi_port::SessionDrive::close(engine);
            assert_eq!(holder.join().expect("the holder"), Some(true));
        });
        assert_eq!(
            *told_held.lock().unwrap(),
            Some(0),
            "seed {seed:#x}: neither link is told while the place is held"
        );
        assert_eq!(
            closes_in(&sim.tapped().towards),
            2,
            "seed {seed:#x}: each link is told once"
        );
        sim.turns_until("the listener to lose the face", || listener.faces_up() == 0);
    });
}

/// How long a thread waits to be told to take the place, of the host's time.
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
const TAKEN_WITHIN: std::time::Duration = std::time::Duration::from_secs(60);

/// The thread that takes the send place of the listener's face as the next lost joined link left
/// the face and before its parts are paid (`Takes::before_joined_payment`), as a send does that
/// waited for the place while the loss held it, and lets it go once `go` says so or ten seconds
/// passed: whether `go` said so, `None` where no joined link was lost or the place holds no link.
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
fn hold_from_the_loss<'s>(
    scope: &'s std::thread::Scope<'s, '_>,
    engine: &'s super::sim::IpEngine,
    face: usize,
    go: std::sync::mpsc::Receiver<()>,
) -> std::thread::ScopedJoinHandle<'s, Option<bool>> {
    let (held, holds) = std::sync::mpsc::channel();
    let (take, taken) = std::sync::mpsc::channel();
    engine.takes.before_joined_payment.set(Box::new(move || {
        let _ = take.send(());
        let _ = holds.recv();
    }));
    scope.spawn(move || {
        taken.recv_timeout(TAKEN_WITHIN).ok()?;
        engine.holding_the_send_place_of(face, || {
            let _ = held.send(());
            go.recv_timeout(std::time::Duration::from_secs(10)).is_ok()
        })
    })
}

/// A joined link that left its face, a send taking the face's place before the link's parts are paid,
/// leaves them owed to that place, and the read goes on: the turns return while the place is held, the row
/// owes the parts and the table is marked so (`Session::pay_joined`). The row the link left is
/// not a free place while it owes them (`Session::room_takes_link`): the next link taken is
/// passed over that row and, the listener holding two faces at most, refused, its handshake never
/// begun. Once the place is let go of, the parts are paid, the table's mark goes, and the next
/// link dialled is given the row and joins the face.
///
/// # Control
///
/// Before the cut the second link joined at both ends, and the place was held until the test let
/// it go.
///
/// Turned red by a payment that waits for the held place (the turns never return), one that lets the
/// parts go while it is held (no row owes them), a row that owes them given a link (none is passed
/// over, or the third link joins at the client while they are owed), or owed parts never paid (it
/// never joins).
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
#[test]
fn a_joined_link_lost_under_its_faces_held_place_owes_its_parts_and_its_row_places_after() {
    use std::sync::atomic::Ordering;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(
            &sim,
            holding(2).with(|config| CoopConfig {
                max_faces: 2,
                ..config
            }),
            holding(2),
        );
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("CONTROL: the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        let second = newest_link(&sim, &endpoint);
        let face = listener
            .joined_face_at()
            .expect("CONTROL: the listener's face holds a joined link");
        let engine: &super::sim::IpEngine = &listener;
        std::thread::scope(|scope| {
            let (go, told) = std::sync::mpsc::channel();
            let holder = hold_from_the_loss(scope, engine, face, told);
            sim.end_stream_at(second);
            sim.turns_until("the lost link's parts to be owed", || {
                listener.rows_owing_joined_parts() == (1, true)
            });
            assert_eq!(
                listener.rows_holding_joined_links(),
                1,
                "seed {seed:#x}: the parts lie in the row while the place is held"
            );
            assert_eq!(
                listener.walked_rows(),
                1,
                "seed {seed:#x}: the row's face went, the face's alone walked"
            );
            let passed = listener.takes.rows_passed_over.load(Ordering::SeqCst);
            client
                .attach_face(&endpoint)
                .expect("the third dial reaches the port");
            sim.turns_until("the third link to pass over the owing row", || {
                listener.takes.rows_passed_over.load(Ordering::SeqCst) > passed
            });
            for _ in 0..64 {
                sim.turn();
            }
            assert_eq!(
                listener.walked_rows(),
                1,
                "seed {seed:#x}: no row is given the third link while the parts are owed"
            );
            assert_eq!(
                client.joined_links(),
                0,
                "seed {seed:#x}: no handshake is begun in a row that owes parts"
            );
            assert_eq!(
                listener.rows_owing_joined_parts(),
                (1, true),
                "seed {seed:#x}: the parts are owed while the place is held"
            );
            let _ = go.send(());
            assert_eq!(
                holder.join().expect("the holder"),
                Some(true),
                "CONTROL: the place was held until let go of"
            );
        });
        sim.turns_until("the parts to be paid and the mark let go of", || {
            listener.rows_owing_joined_parts() == (0, false)
        });
        client
            .attach_face(&endpoint)
            .expect("the fourth dial reaches the port");
        sim.turns_until(
            "the fourth link to be given the row and join at both ends",
            || client.joined_links() == 1 && listener.joined_links() == 1,
        );
    });
}

/// A joined link lost, a send taking its face's place before the link's parts are paid, the face's own
/// link lost before, so the face goes with it: the face's row is free and no look of it comes again, yet the parts owed to its
/// place are paid. What pays them is the tell the owing left to the place: as the holder lets go,
/// it wakes the session's reader, before any turn of the world, and the next turn pays them. The
/// rows and their buffers come back: a client that dials after is given the face's row, whose
/// kernel the parts held, and comes up. The listener holds two faces at most.
///
/// # Control
///
/// The face goes on over the joined link before the cut, and the place was held until the test
/// let it go.
///
/// Turned red by an owing that leaves no tell (no wake as the place is let go of), owed parts left
/// once the face went (no payment), or a kernel the parts kept (the next client is refused).
#[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
#[test]
fn parts_owed_to_the_place_of_a_face_that_went_with_them_are_paid_by_the_places_tell() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(
            &sim,
            holding(2).with(|config| CoopConfig {
                max_faces: 2,
                ..config
            }),
            holding(2),
        );
        let first = newest_link(&sim, &endpoint);
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.end_stream_at(first);
        sim.turns_until("CONTROL: the face to go on over the joined link", || {
            listener.carried_faces() == 1
        });
        let second = newest_link(&sim, &endpoint);
        let face = listener
            .joined_face_at()
            .expect("CONTROL: the listener's face holds a joined link");
        let engine: &super::sim::IpEngine = &listener;
        std::thread::scope(|scope| {
            let (go, told) = std::sync::mpsc::channel();
            let holder = hold_from_the_loss(scope, engine, face, told);
            sim.end_stream_at(second);
            sim.turns_until("the face to go and the parts to be owed", || {
                listener.faces_up() == 0 && listener.rows_owing_joined_parts() == (1, true)
            });
            sim.quiet_wakes();
            let _ = go.send(());
            assert_eq!(
                holder.join().expect("the holder"),
                Some(true),
                "CONTROL: the place was held until let go of"
            );
            assert!(
                sim.woken_wakes() > 0,
                "seed {seed:#x}: the place's let-go woke the reader through the owing's tell"
            );
        });
        sim.turns_until("the owed parts to be paid", || {
            listener.rows_owing_joined_parts() == (0, false)
                && listener.rows_holding_joined_links() == 0
        });
        let next = dialler(&sim, &listener, &endpoint, holding(2));
        sim.turns_until("the next client's face to come up", || {
            listener.faces_up() == 1 && next.faces_up() == 1
        });
    });
}

/// A Push read over a face two links carry is handed with the session held, never over what one
/// link's read kept of the peer's naming, which the peer may change over the other link. The
/// CONTROL is the same subscriber over one link, whose Pushes are handed as a run. Turned red by a read that hands Pushes apart while its face
/// holds a joined link (`DirectSink::one_link`).
#[cfg(wz_push_runs)]
#[test]
fn a_face_two_links_carry_hands_no_push_apart() {
    use std::sync::atomic::Ordering;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let heard = hear(&listener, "lab/**");
        let aparts = || listener.takes.repeats.load(Ordering::SeqCst);
        for text in [&b"one-a"[..], b"one-b", b"one-c"] {
            put_until_heard(&sim, &client, "lab/rig", &heard, text);
        }
        assert!(
            aparts() > 0,
            "CONTROL: a face of one link hands its Pushes apart"
        );
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        let before = aparts();
        for text in [&b"two-a"[..], b"two-b", b"two-c"] {
            put_until_heard(&sim, &client, "lab/rig", &heard, text);
        }
        assert_eq!(aparts(), before, "a face of two links hands no Push apart");
    });
}

/// What a link's read kept of the peer's naming before a second link joined its face is forgotten
/// once that link came, though it went again with no Push read between: the peer may have named
/// its keys anew over it. So the key of the first Push after is read again with the session held, and
/// no other's. The CONTROL is that the Pushes before the join were
/// handed apart, and that the second link joined and went. Turned red by a read that asks only
/// whether a link stands joined now (`DirectSink::one_link`).
#[cfg(wz_push_runs)]
#[test]
fn what_was_kept_before_a_link_joined_is_forgotten_though_the_link_went() {
    use std::sync::atomic::Ordering;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, endpoint) = linked(&sim, holding(2), holding(2));
        let heard = hear(&listener, "lab/**");
        let aparts = || listener.takes.repeats.load(Ordering::SeqCst);
        let named = || listener.takes.keys_named.load(Ordering::SeqCst);
        for text in [&b"one-a"[..], b"one-b", b"one-c"] {
            put_until_heard(&sim, &client, "lab/rig", &heard, text);
        }
        assert!(aparts() > 0, "CONTROL: one link's Pushes are handed apart");
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        sim.end_stream_at(newest_link(&sim, &endpoint));
        sim.turns_until("the joined link to go at both ends", || {
            listener.joined_links() == 0 && client.joined_links() == 0
        });
        let before = named();
        for text in [&b"after"[..], b"apart"] {
            put_until_heard(&sim, &client, "lab/rig", &heard, text);
            assert_eq!(
                named(),
                before + 1,
                "the first Push's key alone is read again with the session held"
            );
        }
    });
}

/// A client of `holding(2)` dialling the listener of `endpoint` whose session carries the
/// all-or-none form and a stated retry out (policies `multi-route-atomic-tx` and
/// `publisher-admission-retry` on), handed to the world once its face is up at `listener`.
#[cfg(all(wz_atomic_tx, feature = "admission-retry"))]
fn stating_dialler(sim: &Sim, listener: &HandedSession, endpoint: &str) -> HandedSession {
    use wz_session_core::policy::{MultiRouteAtomicTx, PublisherAdmissionRetry};

    let config = holding(2)
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xc1),
            ..asks
        })
        .dial(vec![endpoint.to_owned()]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_multi_route_atomic_tx(MultiRouteAtomicTx::On)
        .expect("the test build's domain holds every value");
    policy
        .select_publisher_admission_retry(PublisherAdmissionRetry::On)
        .expect("the test build's domain holds every value");
    let client = sim.hand(
        sim.open_ip_keyed(CLIENT_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens"),
    );
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    client
}

/// A publish of the all-or-none form, and one that states a retry, on a face two links carry are
/// each heard once by the peer, carried in the form the build's locks take: a build that joins
/// links keeps each face's own send place where the face's locks are made, and sends a stated
/// publish under it (`Session::atomic_on_faces`, `Session::retry_on_faces`: the publish
/// tries the face's place), and only a build the locks are withheld from
/// (`WZ_COOP_VALUE_LOCKS=off`) sends it under the session's one lock
/// (`Session::atomic_on_links`, `Session::retry_on_links`). The CONTROL is a plain
/// publish on the same face: it leaves on the first of the face's two links alone, which no band
/// sets apart from the second, crosses once and is heard once. Turned red by joins that choose the
/// one-lock form again, by a stated publish sent past the face's place, by one a face of two links
/// drops or sends twice, and by a joined link taken for a face of its own (`Face::up`), which
/// sends every publish to the peer again.
#[cfg(all(wz_atomic_tx, feature = "admission-retry"))]
#[test]
fn a_face_two_links_carry_takes_a_stated_publish_in_the_form_of_its_locks() {
    #[cfg(wz_face_places)]
    use std::sync::atomic::Ordering;

    use wz_session_core::admission_retry::AdmissionRetry;

    let withheld = option_env!("WZ_COOP_VALUE_LOCKS") == Some("off");
    let face_locks = !withheld
        && cfg!(all(
            any(unix, windows),
            target_has_atomic = "8",
            target_has_atomic = "64"
        ));
    assert_eq!(
        cfg!(wz_one_lock),
        cfg!(feature = "threads") && !face_locks,
        "a build that joins links takes the one lock only where the face's locks are not made"
    );
    assert_eq!(
        cfg!(wz_face_places),
        !cfg!(wz_one_lock) && cfg!(feature = "face-send-places"),
        "a build that joins links keeps each face's place apart where it names the switch"
    );
    let remote = || PublishOptions::put().with_locality(Locality::Remote);
    let retry = AdmissionRetry::new(2, 1_000).expect("a further pass");
    let stated = [
        (remote().with_atomic_tx(), &b"all-or-none"[..]),
        (remote().with_admission_retry(retry), &b"retried"[..]),
    ];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, holding(2));
        let client = stating_dialler(&sim, &listener, &endpoint);
        let heard = hear(&listener, "lab/**");
        let first = newest_link(&sim, &endpoint);
        client
            .attach_face(&endpoint)
            .expect("the second dial reaches the port");
        sim.turns_until("the second link to join at both ends", || {
            listener.joined_links() == 1 && client.joined_links() == 1
        });
        let second = newest_link(&sim, &endpoint);
        sim.turns_to_rest();
        hold(&listener, &client, (1, 1));
        put_until_heard(&sim, &client, "lab/rig", &heard, b"declared");
        let count_in = |stream: &[u8], payload: &[u8]| {
            stream
                .windows(payload.len())
                .filter(|window| *window == payload)
                .count()
        };
        // Each link's end at the client, tapped in turn: a plain publish leaves by one link of
        // the two, the first, which no band sets apart from the second.
        let mut on_each = [0; 2];
        for (at, (link, payload)) in [
            (first, b"plain-a".as_slice()),
            (second, b"plain-b".as_slice()),
        ]
        .into_iter()
        .enumerate()
        {
            sim.tap_streams_at(link);
            let sent =
                client.publish_on_wire_all("lab/rig", &WireKey::literal(), payload, &remote());
            assert!(sent.is_ok(), "CONTROL: a plain publish: {sent:?}");
            sim.turns_until("the plain publish to be heard", || {
                heard
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(_, got)| got.as_slice() == payload)
            });
            sim.turns_to_rest();
            on_each[at] = count_in(&sim.tapped().from, payload);
        }
        let port: SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("the listener's address");
        sim.tap_streams_at(port);
        let plain = client.publish_on_wire_all("lab/rig", &WireKey::literal(), b"plain", &remote());
        assert!(plain.is_ok(), "CONTROL: a plain publish: {plain:?}");
        sim.turns_until("the plain publish to be heard", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|(_, got)| got.as_slice() == b"plain")
        });
        for (options, payload) in &stated {
            #[cfg(wz_face_places)]
            let tried = client.takes.place_tries.load(Ordering::Relaxed);
            let sent = client.publish_on_wire_all("lab/rig", &WireKey::literal(), payload, options);
            assert!(
                sent.is_ok(),
                "a stated publish on a face two links carry: {sent:?}"
            );
            #[cfg(wz_face_places)]
            assert!(
                client.takes.place_tries.load(Ordering::Relaxed) > tried,
                "the stated publish was sent under the face's own place"
            );
            sim.turns_until("the stated publish to be heard", || {
                heard
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(_, got)| got.as_slice() == *payload)
            });
        }
        sim.turns_to_rest();
        hold(&listener, &client, (1, 1));
        let towards = sim.tapped().towards;
        let crossed = |payload: &[u8]| count_in(&towards, payload);
        let times = |payload: &[u8]| {
            heard
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, got)| got.as_slice() == payload)
                .count()
        };
        let payloads = [
            b"plain".as_slice(),
            b"all-or-none".as_slice(),
            b"retried".as_slice(),
        ];
        assert_eq!(
            (on_each, payloads.map(crossed), payloads.map(times)),
            ([1, 0], [1, 1, 1], [1, 1, 1]),
            "a plain publish (the CONTROL) left on the first of the face's two links alone, and \
             each publish, the plain one and each stated one, crossed to the peer once and was \
             heard once"
        );
    });
}

/// The links a node that gossip names is given: one for each pair of priority band and
/// reliability among the locators it declares, in their order, as upstream connects to a node it
/// was told of (`zenoh/src/net/runtime/orchestrator.rs` @ `l.priorities == priorities`). The rig is
/// a hub, a node B that dials it and listens on the ports a test states, and a session C that
/// dials the hub after, listens on nothing, and is told of B by the hub's list.
#[cfg(all(feature = "gossip", feature = "session-extqos"))]
mod told_of {
    use super::*;
    use wz_router_core::gossip::GossipPolicy;

    use crate::GossipAsk;

    /// The host C dials from.
    const ASKER: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));

    /// What a session holds to one peer at most, `None` for one that runs no multilink extension.
    fn links(most: Option<usize>) -> crate::tests::Stated {
        most.map_or_else(client_config, holding)
    }

    /// The peer `id` on `host`, holding up to `most` links to a peer, listening on `listens` and
    /// dialling `dials`, with the address of each port it is bound to.
    fn node(
        sim: &Sim,
        host: IpAddr,
        id: u8,
        most: Option<usize>,
        listens: Vec<String>,
        dials: &[String],
    ) -> (HandedSession, Vec<SocketAddr>) {
        let engine = sim.open_ip_on(
            host,
            links(most)
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    transport_mode: Some(crate::SessionTransport::Qos),
                    gossip: Some(GossipAsk::of(GossipPolicy::shipped(WhatAmI::Peer))),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(id),
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .listen(listens)
                .dial(dials.to_vec()),
        );
        let bound = crate::tests::listened(&engine)
            .iter()
            .map(|at| {
                at.trim_start_matches("tcp/")
                    .parse()
                    .expect("a stream port")
            })
            .collect();
        (sim.hand(engine), bound)
    }

    /// The hub, B listening on one port for each of `stated`, the text of each port's endpoint
    /// after its address, and C, B and C holding up to `most` links to a peer, at rest: B, C and
    /// where B's ports are.
    fn told(
        sim: &Sim,
        stated: &[&str],
        (most_b, most_c): (Option<usize>, Option<usize>),
        c_dials: impl FnOnce(&[SocketAddr]) -> Vec<String>,
    ) -> ([HandedSession; 3], Vec<SocketAddr>) {
        let at = |last: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
        let (hub, hub_at) = node(sim, at(2), 0xa1, None, vec!["tcp/10.0.0.2:0".into()], &[]);
        let hub_at = format!("tcp/{}", hub_at[0]);
        let listens = stated
            .iter()
            .map(|stated| format!("tcp/{}:0{stated}", at(3)))
            .collect();
        let dials = std::slice::from_ref(&hub_at);
        let (b, ports) = node(sim, at(3), 0xb2, most_b, listens, dials);
        sim.turns_until("B to hold the hub", || b.faces_up() == 1);
        let mut dials = vec![hub_at.clone()];
        dials.extend(c_dials(&ports));
        let (c, _) = node(sim, ASKER, 0xc3, most_c, Vec::new(), &dials);
        sim.turns_until("C to hold the hub and B", || {
            c.faces_up() == 2 && b.faces_up() == 2
        });
        sim.turns_to_rest();
        ([hub, b, c], ports)
    }

    /// How many times C dialled each of `ports`.
    fn made(sim: &Sim, ports: &[SocketAddr]) -> Vec<usize> {
        ports
            .iter()
            .map(|at| sim.dialled(ASKER, *at).made)
            .collect()
    }

    /// Each port of B's that declares a pair no port before it does is given a link, whatever its
    /// address, and every link is of the one face each end holds to the other. The CONTROL is a
    /// session that holds one link to a peer, which dials the first alone. Turned red by a node
    /// dialled at the first of its locators alone, by a link for each locator, or by a pair read
    /// off the band alone.
    #[test]
    fn each_band_a_node_told_of_declares_is_given_a_link() {
        let several = (Some(4), Some(4));
        for (stated, most, dialled) in [
            (&[""][..], several, &[1][..]),
            (&["", ""], several, &[1, 0]),
            (&["?prio=1-3", "?prio=1-3"], several, &[1, 0]),
            (&["?prio=0-3", "?prio=4-7"], several, &[1, 1]),
            (&["", "?prio=4-7", "?prio=5"], several, &[1, 1, 1]),
            (&["", "?rel=1", "?rel=0"], several, &[1, 0, 1]),
            (&["?prio=0-3", "?prio=4-7"], (None, None), &[1, 0]),
            (&["?prio=0-3", "?prio=4-7"], (None, Some(4)), &[1, 0]),
        ] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let ([_hub, b, c], ports) = told(&sim, stated, most, |_| Vec::new());
                assert_eq!(made(&sim, &ports), dialled, "{stated:?} held {most:?}");
                let joined = dialled.iter().sum::<usize>() - 1;
                assert_eq!((b.joined_links(), c.joined_links()), (joined, joined));
                assert_eq!((b.faces_up(), c.faces_up()), (2, 2), "{stated:?}");
            });
        }
    }

    /// The session that dials counts no link against its own `max_links`, the one that is dialled
    /// refuses each link past its own, and a refused pair is dialled no more while the node is
    /// held, however often gossip names it: here as a fourth node joins the hub. As upstream, whose
    /// connect asks no count and whose transport counts the links it took alone
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `if let TransportLinkUnicastDirection::Inbound = link.inner_config().direction {`), and which
    /// connects to no node it holds a transport to (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `if !has_unicast && !has_multicast {`). Turned red by a walk that stops at the dialling end's
    /// count, or by one begun again for a node held.
    #[test]
    fn the_end_that_takes_the_links_counts_them() {
        let stated = ["?prio=0-1", "?prio=2-4", "?prio=5-7"];
        for (most, joined) in [((4, 2), 2), ((2, 4), 1)] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let most = (Some(most.0), Some(most.1));
                let ([hub, b, c], ports) = told(&sim, &stated, most, |_| Vec::new());
                assert_eq!(made(&sim, &ports), [1, 1, 1], "each pair is dialled");
                assert_eq!((b.joined_links(), c.joined_links()), (joined, joined));
                let hub_at = crate::tests::listened(&hub);
                let late = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
                let (d, _) = node(&sim, late, 0xd4, None, Vec::new(), &hub_at);
                sim.turns_until("the hub to hold D", || hub.faces_up() == 3);
                sim.turns_to_rest();
                assert_eq!(d.faces_up(), 2, "CONTROL: gossip named B to D");
                assert_eq!(made(&sim, &ports), [1, 1, 1], "a refused pair is not again");
                assert_eq!((b.joined_links(), c.joined_links()), (joined, joined));
            });
        }
    }

    /// A locator one of the session's own endpoints names is that endpoint's to dial, and the
    /// node's other locators are dialled beside it: B's second port is C's own endpoint, so it is
    /// dialled once. Turned red by a walk that dials the session's endpoints too.
    #[test]
    fn a_locator_the_session_dials_itself_is_left_out_of_the_walk() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let stated = ["?prio=0-3", "?prio=4-7"];
            let ([_hub, b, c], ports) = told(&sim, &stated, (Some(4), Some(4)), |ports| {
                vec![format!("tcp/{}{}", ports[1], stated[1])]
            });
            assert_eq!(made(&sim, &ports)[1], 1, "the session's own dial alone");
            assert_eq!((b.faces_up(), c.faces_up()), (2, 2));
        });
    }
}
