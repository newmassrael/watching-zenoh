// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A client's put on a key it declared, sent as zenoh-pico's `z_put` example sends it to the
//! node it dials: the key declared under the client's first id
//! (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_declaration_t declaration = _z_make_decl_keyexpr(*out_id, &expr);`),
//! the Push naming that id in the sender's mapping with no suffix
//! (`vendor/zenoh-pico/src/session/keyexpr.c` @ `expr._mapping = _Z_KEYEXPR_MAPPING_LOCAL;`),
//! the declaration retracted and the session closed right after
//! (`vendor/zenoh-pico/examples/unix/c11/z_put.c` @ `z_undeclare_keyexpr(z_loan(s), z_move(ke));`),
//! each in a batch of its own. The client is a stand-in that dials the listener over a stream of
//! the simulated world (`Sim::tcp_stand_in_dialling`), every step a turn of it, under each seed of
//! its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, Sim, StandIn, SESSION_HOST};
use super::{client_config, config_zid, Command};
use crate::CoopConfig;

/// Where the listener takes its peers.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the client dials from.
const CLIENT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The id zenoh-pico's client gives the first key it declares, in its own space.
const KEY_ID: wz_session_core::wire_id::ExprId = 1;

/// The key the client puts on, under the listener's subscriber.
const KEY: &str = "home/kitchen/temp";

/// The keys the client subscribes to, apart from the listener's subscriber.
const CLIENT_KEYS: &str = "home/hall/**";

/// A key the listener puts on, to the client's subscriber alone.
const TO_CLIENT: &str = "home/hall/lamp";

/// What a subscriber heard, each sample's key and payload.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// A peer listener handed to the world, holding a subscriber on `home/kitchen/**`, and a client
/// stand-in that dialled it, once the listener holds the client's face and the world rests.
fn a_client_dials_the_listener(sim: &Sim) -> (HandedSession, StandIn, Heard) {
    let listener = sim.open_handed_under(
        SESSION_HOST,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{LISTENER_AT}")]),
        wz_session_core::policy::SessionPolicy::defaults(),
    );
    let heard: Heard = Arc::default();
    let into = heard.clone();
    listener
        .declare_entity_on_wire(
            "home/kitchen/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                }),
            ),
        )
        .expect("the listener declares its subscriber");
    let client = sim.tcp_stand_in_dialling(CLIENT_HOST, LISTENER_AT, 0xc1, WhatAmI::Client);
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    sim.turns_to_rest();
    (listener, client, heard)
}

/// The put of a key the client declared is heard under the key, though the client retracts the
/// declaration and closes right after it. Turned red by a listener that lets the retraction or
/// the close overtake the put, or reads the put's key in another space than the sender's.
#[test]
fn a_pico_clients_put_on_its_declared_key_is_heard_though_it_retracts_and_closes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, heard) = a_client_dials_the_listener(&sim);
        client.send(Command::DeclaredPutThenClose(KEY_ID, KEY, b"declared"));
        sim.turns_until("the client's face to go", || listener.faces_up() == 0);
        sim.turns_to_rest();
        assert_eq!(
            *heard.lock().unwrap(),
            [(KEY.to_owned(), b"declared".to_vec())]
        );
    });
}

/// The control of
/// [`a_pico_clients_put_on_its_declared_key_is_heard_though_it_retracts_and_closes`]: the same put
/// naming its key as written, the close alone after it. Green where the scenario is red names the
/// declared key as what turns it red, and not the close.
#[test]
fn a_clients_put_on_a_written_key_is_heard_though_it_closes_at_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, heard) = a_client_dials_the_listener(&sim);
        client.push(KEY, b"written");
        client.send(Command::Close);
        sim.turns_until("the client's face to go", || listener.faces_up() == 0);
        sim.turns_to_rest();
        assert_eq!(
            *heard.lock().unwrap(),
            [(KEY.to_owned(), b"written".to_vec())]
        );
    });
}

/// The put of a client that closed and let its stream go is heard though the listener's own write
/// to the client fails before the listener reads it: the ended stream refuses the write while what
/// the client sent before its end still waits to be read, as a peer that resets its connection
/// leaves what it sent first in the other end's buffer. Turned red by a link that a failed write
/// ends before its receive has read what the stream holds. The control is
/// [`a_pico_clients_put_on_its_declared_key_is_heard_though_it_retracts_and_closes`], which
/// writes nothing to the client.
#[test]
fn a_clients_put_is_heard_though_a_write_to_it_fails_before_it_is_read() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, heard) = a_client_dials_the_listener(&sim);
        client.send(Command::DeclareSubscriber(1, CLIENT_KEYS));
        sim.turns_to_rest();
        client.send(Command::DeclaredPutThenClose(KEY_ID, KEY, b"declared"));
        // Written at once, before the listener's next read: the stream's end refuses it.
        let _ = listener.publish_on_wire_all(
            TO_CLIENT,
            &WireKey::literal(),
            b"to the client",
            &PublishOptions::put().with_locality(Locality::Remote),
        );
        sim.turns_until("the client's face to go", || listener.faces_up() == 0);
        sim.turns_to_rest();
        assert_eq!(
            *heard.lock().unwrap(),
            [(KEY.to_owned(), b"declared".to_vec())]
        );
    });
}

/// Have the listener declare a queryable on the client's key: a queryable is told to every face,
/// whatever its peer asks.
#[cfg(feature = "queryable")]
fn the_listener_declares_a_queryable(listener: &HandedSession) {
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::QueryRef;
    listener
        .declare_entity_on_wire(
            "home/kitchen/**",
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
}

/// The put of a client that closed and let its stream go is heard though a declaration the
/// listener makes before it reads the client finds the stream ended: a link whose sends ended
/// under its declarations is left to its receive, which reads what the client sent before its end.
/// Turned red by a refused declaration that ends the link at once whatever ended its sends
/// (`exclude_refusing`, `Session::leg_refused`). The control is
/// [`a_clients_put_is_heard_though_a_write_to_it_fails_before_it_is_read`], whose refused write
/// is a put's.
#[cfg(feature = "queryable")]
#[test]
fn a_clients_put_is_heard_though_a_declaration_to_it_finds_its_stream_ended() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, heard) = a_client_dials_the_listener(&sim);
        client.send(Command::DeclaredPutThenClose(KEY_ID, KEY, b"declared"));
        // Declared at once, before the listener's next read: the write of the first finds the
        // stream's end, and the link whose writer it found gone refuses the second.
        the_listener_declares_a_queryable(&listener);
        the_listener_declares_a_queryable(&listener);
        sim.turns_until("the client's face to go", || listener.faces_up() == 0);
        sim.turns_to_rest();
        assert_eq!(
            *heard.lock().unwrap(),
            [(KEY.to_owned(), b"declared".to_vec())]
        );
    });
}

/// The put of a client that closed and let its stream go is heard though the listener tells it
/// everything it holds again before it reads the client, as a link that has just come up is told:
/// a replay whose send finds the link's sends ended is given up and the link left to its receive.
/// Turned red by a replay that ends the link on such a refusal (`Replay::end_turn`,
/// `Session::leg_refused`).
#[cfg(feature = "queryable")]
#[test]
fn a_clients_put_is_heard_though_a_replay_to_it_finds_its_stream_ended() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, heard) = a_client_dials_the_listener(&sim);
        the_listener_declares_a_queryable(&listener);
        sim.turns_to_rest();
        client.send(Command::DeclaredPutThenClose(KEY_ID, KEY, b"declared"));
        // Told again at once, before the listener's next read: the stream's end refuses it.
        let _ = listener.redeclare();
        sim.turns_until("the client's face to go", || listener.faces_up() == 0);
        sim.turns_to_rest();
        assert_eq!(
            *heard.lock().unwrap(),
            [(KEY.to_owned(), b"declared".to_vec())]
        );
    });
}
