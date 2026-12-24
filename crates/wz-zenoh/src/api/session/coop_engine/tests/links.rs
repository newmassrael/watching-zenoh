//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a session's links on
// the cooperative engine; upstream has no file of them, and none of them is upstream's.

//! One transport to a node on the cooperative engine, as upstream's transport manager holds one
//! for each zid (`io/zenoh-transport/src/unicast/manager.rs` @
//! `self.init_existing_transport_unicast(`), and refuses a link past it with MAX_LINKS where no
//! multilink runs (`io/zenoh-transport/src/unicast/universal/transport.rs` @
//! `close::reason::MAX_LINKS`): a second link to a node the session holds is no transport of its own.
//! The sessions meet in the simulated world (`crate::api::sim_world`); what the host's stack names
//! a link by is the host's (`tests/system/files/listeners.rs`).

use zenoh_core::Wait;

use std::sync::mpsc::channel;
use std::sync::Mutex;

use super::heard;
use super::two_peers::told;
use crate::api::config::Config;
use crate::api::sim_world::World;

/// A peer listening on `listen` and dialling `connect`, each a list of the world's locators or
/// empty.
fn peer(listen: &str, connect: &str) -> String {
    format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }} }}"#
    )
}

/// The transports and the links `session` holds.
fn held(session: &crate::Session) -> (usize, usize) {
    (
        session.info().transports().wait().count(),
        session.info().links().wait().count(),
    )
}

/// Whether what `from` puts on `key`, once the world rests, reaches `to`'s subscriber.
fn crosses(world: &World, from: &crate::Session, to: &crate::Session, key: &str) -> bool {
    let (callback, received) = heard();
    let _subscriber = to
        .declare_subscriber(key)
        .callback(callback)
        .wait()
        .expect("declares");
    world.turns_to_rest();
    from.put(key, "in").wait().expect("puts");
    world.turns_to_rest();
    received.try_recv().is_ok()
}

/// A peer that dials two locators of one listener, upstream's one link to a node, holds one
/// transport of one link to it: the second link is refused, the first kept, and the transport
/// carries a put each way. Turned red by a second link brought up as a transport of its own, which
/// the session without its link admission makes of it.
#[test]
fn a_peer_that_dials_two_ports_of_one_listener_holds_one_transport_to_it() {
    let world = World::new();
    let both = format!(r#""{}", "{}""#, World::locator(0), World::locator(1));
    let listener = world.opened(&peer(&both, ""), "the listener opens");
    let dialler = world.opened(&peer("", &both), "the dialler opens");
    world.turns_to_rest();
    assert_eq!(held(&dialler), (1, 1), "the dialler");
    assert_eq!(held(&listener), (1, 1), "the listener");
    assert_eq!(world.streams(), (2, 1), "two streams accepted, one kept");
    assert!(crosses(&world, &dialler, &listener, "lab/coop/links/in"));
    assert!(crosses(&world, &listener, &dialler, "lab/coop/links/out"));
}

/// A face that comes up is told to a watch of the session's transports as a put of its peer's zid,
/// and its going down as a delete. Turned red by a watch the engine refuses, or one told nothing as the
/// peer dials and closes.
#[test]
fn a_face_that_comes_and_goes_is_told_to_a_transport_events_listener() {
    let world = World::new();
    let at = format!("{:?}", World::locator(0));
    let listener = world.opened(&peer(&at, ""), "the listener opens");
    let (teller, events) = channel();
    let teller = Mutex::new(teller);
    let _watch = listener
        .info()
        .transport_events_listener()
        .history(false)
        .callback(move |event| {
            let _ = teller.lock().unwrap().send(format!(
                "{} {:?}",
                event.transport().zid(),
                event.kind()
            ));
        })
        .wait()
        .expect("a watch of the transports is declared");
    let dialler = world.opened(&peer("", &at), "the dialler opens");
    world.turns_to_rest();
    let zid = dialler.zid();
    assert_eq!(told(&events), [format!("{zid} Put")]);
    drop(dialler);
    world.turns_to_rest();
    assert_eq!(told(&events), [format!("{zid} Delete")]);
}

/// Two sessions whose endpoints state connection keys in their `#` config, which the open reads, open
/// over them and hold each other, as the pairs above do without it; an endpoint key upstream's link
/// acts on and this engine's links do not refuses the open by its name. Turned red by a key the open
/// reads handed to the engine, whose reader refuses the endpoint, or a key the links would drop let
/// through.
#[test]
fn an_endpoints_connection_keys_open_and_a_key_its_links_drop_refuses_the_open() {
    let world = World::new();
    let at = |keys: &str| format!("{:?}", format!("{}#{keys}", World::locator(0)));
    let listener = world.opened(
        &peer(&at("retry_period_init_ms=250"), ""),
        "a listener whose endpoint states connection keys opens",
    );
    let dialler = world.opened(
        &peer("", &at("retry_period_max_ms=4000")),
        "a dial whose endpoint states connection keys opens",
    );
    world.turns_to_rest();
    assert_eq!(held(&dialler), (1, 1), "the dial reaches the listener");
    assert_eq!(held(&listener), (1, 1));
    let dropped = Config::from_json5(&peer(&at("iface=lo"), "")).expect("a configuration");
    let refused = world.open(dropped).err().expect("a key the links drop");
    assert!(refused.to_string().contains("iface"), "{refused}");
}

/// A peer whose one listener is taken is refused in the words the tokio engine's session says it in,
/// which name the listener as upstream's link does (`open_document::listener_failure`); the engine's
/// refusal names its row. CONTROL: the first to listen there opens. Turned red by an open that reports
/// the engine's refusal as it is.
#[test]
fn a_listener_on_a_taken_locator_is_refused_in_upstreams_words() {
    let world = World::new();
    let taken = peer(&format!("{:?}", World::locator(0)), "");
    let _first = world.opened(&taken, "CONTROL: the first to listen there opens");
    let second = Config::from_json5(&taken).expect("a configuration zenoh reads");
    let refused = world.open(second).err().expect("a locator that is taken");
    let words = "Can not create a new TCP listener bound to 192.0.2.1:7447: the address cannot be \
                 bound";
    assert!(refused.to_string().contains(words), "{refused}");
}
