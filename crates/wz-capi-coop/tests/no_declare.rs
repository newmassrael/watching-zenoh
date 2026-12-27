// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A build that only puts (`declare` off): what its session answers a program that declares, and
//! what it does with a peer that does. The crate's unit tests compile in this form and are not run in
//! it: most of them declare entities. This file is the form's own.
#![cfg(all(feature = "push", feature = "runtime-plan", not(feature = "declare")))]

use wz_test_panics as _;

use std::cell::RefCell;
use std::rc::Rc;

use wz_capi_port::{
    FilterPlane, ListenerAsk, MatchingSink, PeerLists, Refusal, SessionApi, SessionDrive,
    SubscriberSink, WireKey,
};
use wz_host_test_support::fed_input::CountingAlloc;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_wire_fixtures::craft_frame_wire;

// The fuzz target's body reads every kind of declaration, which this form refuses.
#[allow(dead_code)]
#[path = "support/coop_read.rs"]
mod fed;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const KEY: &str = "demo/no-declare";

/// The units a session sent its far end, in order.
type Units = Rc<RefCell<Vec<Vec<u8>>>>;

/// A session opened on a far end that keeps every unit the session sent it.
fn opened() -> (fed::Queue, Units, wz_capi_coop::EngineHold<fed::Engine>) {
    let queue = fed::Queue::default();
    let sent = Units::default();
    let kept = sent.clone();
    let engine = fed::open(
        &queue,
        Rc::new(move |unit: &[u8]| kept.borrow_mut().push(unit.to_vec())),
    );
    (queue, sent, engine)
}

/// Every declaration of the port is refused by name, with nothing sent to the peer: a key, a
/// subscriber, a write filter and a matching listener. Turned red by a door that holds a row no
/// peer is told of, or by a filter that would hold every write back for a subscriber the session
/// never hears of.
#[test]
fn a_build_without_the_declare_refuses_each_declaration_by_name() {
    let (_queue, sent, engine) = opened();
    let session: &fed::Engine = &engine;
    let at_open = sent.borrow().len();
    assert_eq!(
        SessionApi::acquire_keyexpr(session, KEY).err(),
        Some(Refusal::NotBuilt),
        "a key"
    );
    assert_eq!(
        SessionApi::declare_entity_on_wire(
            session,
            KEY,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .err(),
        Some(Refusal::NotBuilt),
        "a subscriber"
    );
    assert_eq!(
        SessionApi::declare_write_filter(
            session,
            FilterPlane::Subscribers,
            KEY,
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .err(),
        Some(Refusal::NotBuilt),
        "a write filter"
    );
    assert_eq!(
        SessionApi::declare_matching_listener(
            session,
            FilterPlane::Subscribers,
            KEY,
            MatchingSink::shared(|_: bool| {}),
            false,
        )
        .err(),
        Some(Refusal::NotBuilt),
        "a matching listener"
    );
    assert_eq!(sent.borrow().len(), at_open, "nothing was sent");
}

/// A peer's Declare is passed over: the session it came in on stands, and its put goes out with its
/// key whole. Turned red by a read that ends a session on a record its build has no plane for.
#[test]
fn a_peers_declare_is_passed_over_and_a_put_goes_out() {
    let (queue, sent, engine) = opened();
    let session: &fed::Engine = &engine;
    // A Frame carrying one Declare (0x1e) of a subscriber (0x02, its key's rest named: 0x20) of id
    // 1 on the key KEY, named by no declaration (0).
    let mut declares = craft_frame_wire(0, true);
    declares.extend([0x1e, 0x22, 1, 0, KEY.len() as u8]);
    declares.extend(KEY.as_bytes());
    queue.borrow_mut().push_back(declares);
    assert!(SessionDrive::read(session, false).is_ok());
    assert!(queue.borrow().is_empty(), "the Declare was read");
    assert_eq!(session.peer_identities().len(), 1, "the link stands");
    let before = sent.borrow().len();
    assert_eq!(
        SessionApi::publish_on_wire_all(
            session,
            KEY,
            &WireKey::literal(),
            b"value",
            &PublishOptions::put(),
        ),
        Ok(0),
        "the put is taken, and no subscriber of the session's own is handed it"
    );
    let sent = sent.borrow();
    let put: Vec<u8> = sent[before..].concat();
    let holds = |bytes: &[u8]| put.windows(bytes.len()).any(|at| at == bytes);
    assert!(holds(KEY.as_bytes()), "the put names its key whole");
    assert!(holds(b"value"), "the put carries its value");
}
