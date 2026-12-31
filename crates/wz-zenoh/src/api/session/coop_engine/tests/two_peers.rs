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
// derivative and a modified one: what is here are this crate's own tests of what two peers of the
// cooperative engine tell each other of their entities and hand on; upstream has no file of them,
// and none of them is upstream's.

//! What two sessions of the cooperative engine hand each other: a put and a delete, a publisher's
//! data and its matching, a message cut into fragments, a namespace and the tokens. The sessions
//! meet in the simulated world (`crate::api::sim_world`), each test under each seed of the run: a
//! declaration has reached the other session once the world rests, so each act is made once, and
//! what a callback was handed is read whole, what it must not be handed with it.

use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

use wz_conformance_suite::upper::number_answered;
use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;
use zenoh_protocol::transport::id::KEEP_ALIVE;

use super::heard;
use crate::api::sim_world::{Node, World};

/// Everything `received` was told since it was last asked, in order.
pub(super) fn told<T>(received: &Receiver<T>) -> Vec<T> {
    received.try_iter().collect()
}

/// A watch of the transports of `session` from now on, and what it is told: the zid of each and
/// whether it came or went. The watch stands while the first of the two does.
#[cfg(feature = "unstable")]
pub(super) fn transports_told(session: &Node) -> (impl Sized, Receiver<String>) {
    let (teller, events) = channel();
    let teller = Mutex::new(teller);
    let watch = session
        .info()
        .transport_events_listener()
        .history(false)
        .callback(move |event| {
            let told = format!("{} {:?}", event.transport().zid(), event.kind());
            let _ = teller.lock().unwrap().send(told);
        })
        .wait()
        .expect("a watch of the transports is declared");
    (watch, events)
}

/// Two sessions, one that listens and one that dials it, each see the other alone by the id it
/// opened with, and once one closes the other sees none. Turned red by a peer list read off anything
/// but the engine's faces, or a close its peer is not told of.
#[test]
fn two_sessions_see_each_other_until_one_closes() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let peers = |session: &Node| session.info().peers_zid().wait().collect::<Vec<_>>();
        assert_ne!(listener.zid(), dialler.zid());
        assert_eq!(peers(&dialler), [listener.zid()]);
        assert_eq!(peers(&listener), [dialler.zid()]);
        drop(dialler);
        world.turns_to_rest();
        assert_eq!(peers(&listener), []);
    });
}

/// The keep-alives of a session opened for a driver are its driver's: of two that state a lease of one
/// second, the one nobody turns is let go of once a lease of the world's time passed since it was last
/// heard, and the one turned is not two leases after that. The node they dialled is asked by its watch
/// of its transports, which hears a peer that was lost and dialled again as one lost. CONTROL: the node
/// holds both while both are turned. Turned red by a driver that leaves the keep-alives to a task the
/// open did not start (the one turned is lost too), or by an open for a driver that starts such a task
/// (the other is kept).
#[cfg(feature = "unstable")]
#[test]
fn a_driven_session_keeps_its_lease_by_its_driver_and_one_nobody_turns_loses_it() {
    const LEASE_NS: u64 = 1_000_000_000;
    each_seed(|seed| {
        let world = World::seeded(seed);
        let at = World::locator(0);
        let node = world.opened(
            &format!(r#"{{ mode: "peer", listen: {{ endpoints: ["{at}"] }} }}"#),
            "the listening peer opens",
        );
        let (_watch, events) = transports_told(&node);
        let [turned, idle] = [(); 2].map(|()| {
            world.opened(
                &format!(
                    r#"{{ mode: "peer", connect: {{ endpoints: ["{at}"] }},
                          transport: {{ link: {{ tx: {{ lease: 1000 }} }} }} }}"#
                ),
                "a peer of a short lease opens",
            )
        });
        let mut both = [&turned, &idle].map(|session| format!("{} Put", session.zid()));
        both.sort();
        let heard = std::cell::RefCell::new(Vec::new());
        let told_of = |count: usize| {
            heard.borrow_mut().extend(events.try_iter());
            heard.borrow().len() >= count
        };
        world.turns_until("the node to hold both", || told_of(2));
        let mut held = heard.take();
        held.sort();
        assert_eq!(held, both);
        let _driver = idle.turned_no_more();
        world.turns_until("the node to let go of the one nobody turns", || told_of(1));
        let lost_at = world.now_ns();
        world.turns_until("two leases more", || {
            world.now_ns() - lost_at >= 2 * LEASE_NS
        });
        told_of(0);
        assert_eq!(heard.take(), [format!("{} Delete", idle.zid())]);
    });
}

/// Each end of an idle link of sessions nobody configures sends a keep-alive each time the lease the
/// conformance suite's PICS answers divided by the keep-alives it answers has passed. Turned red by a
/// session that divides its lease by another number, or keeps another lease.
#[test]
fn an_idle_link_sends_the_keep_alives_in_a_lease_that_the_pics_answers() {
    const MS: u64 = 1_000_000;
    let answered = |item| number_answered("wz-zenoh", item).expect("a number");
    let every_ns = answered("T-LEASE") * MS / answered("T-KA-PER-LEASE");
    each_seed(|seed| {
        let world = World::seeded(seed);
        let ends = world.two_peers(["", ""]);
        world.keep_what_is_sent();
        for end in &ends {
            let keep_alive_at = || {
                let sent = || {
                    let batches = world.batches_sent(end);
                    batches
                        .iter()
                        .filter(|batch| **batch == [KEEP_ALIVE])
                        .count()
                };
                let before = sent();
                world.turns_until("the idle link's keep-alive", || sent() > before);
                world.now_ns()
            };
            let mut last = keep_alive_at();
            for _ in 0..2 {
                let next = keep_alive_at();
                // The world moves on by a millisecond where a session is due at once.
                assert!(
                    (every_ns..=every_ns + MS).contains(&(next - last)),
                    "{} sent one after {} ns, not {every_ns}",
                    end.zid(),
                    next - last
                );
                last = next;
            }
        }
    });
}

/// A put on a key the client declared, whose retraction and the client's close follow it at once, as
/// zenoh-pico's `z_put` example sends them (`vendor/zenoh-pico/examples/unix/c11/z_put.c` @
/// `z_undeclare_keyexpr(z_loan(s), z_move(ke));`), is heard under the key: the world is not turned
/// from the declaration on, so the peer reads the four together and hands on what it read ahead of the
/// client's `Close`, as upstream's receive task does. CONTROL: the same put naming the key as written,
/// which the close alone follows. Turned red by a peer that reads the put's key after the
/// declaration is gone, or lets the retraction or the close overtake the put.
#[test]
fn a_put_on_a_declared_key_is_heard_though_the_client_retracts_it_and_closes() {
    for declared in [false, true] {
        each_seed(|seed| {
            let world = World::seeded(seed);
            let at = World::locator(0);
            let listener = world.opened(
                &format!(r#"{{ mode: "peer", listen: {{ endpoints: ["{at}"] }} }}"#),
                "the listening peer opens",
            );
            let (hears, received) = heard();
            let _subscriber = listener
                .declare_subscriber("lab/coop/**")
                .callback(hears)
                .wait()
                .expect("declares");
            let client = world.opened(
                &format!(r#"{{ mode: "client", connect: {{ endpoints: ["{at}"] }} }}"#),
                "the client opens",
            );
            world.turns_to_rest();
            if declared {
                let key = client.declare_keyexpr("lab/coop/named").wait();
                let key = key.expect("the key is declared");
                client.put(&key, "last").wait().expect("puts");
                client.undeclare(key).wait().expect("the key is retracted");
            } else {
                client.put("lab/coop/named", "last").wait().expect("puts");
            }
            drop(client);
            world.turns_to_rest();
            assert_eq!(
                told(&received),
                ["lab/coop/named Put last"],
                "declared: {declared}"
            );
        });
    }
}

/// A dialler whose dictionary covers two of three keys names those two by an id alone only to a
/// listener that holds the dictionary too, where the endpoint's link states `shared`: their text goes
/// to it in no message. One that holds none is told the entry each is named by, once for the two puts
/// of the key, so it reads the ids. Either hears every put, and the key the dictionary does not cover
/// goes as its text each time. CONTROL: under `literal` every key does. Turned red by an open that does
/// not hand the engine the document's key ids, whose links name no key by them, or by an id named to a
/// listener that holds no dictionary and was told no entry of it.
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_put_names_a_covered_key_by_its_id_alone_to_a_holder_of_the_dictionary() {
    const KEYS: [&str; 3] = ["lab/rig/alpha", "lab/rig/gamma", "lab/mark"];
    // The text of an entry, that of the other, which the first begins with, and the key of none.
    const TEXTS: [&str; 3] = ["lab/rig/alpha", "lab/rig", "lab/mark"];
    const DICTIONARY: &str =
        r#"dictionary: [ { id: 40, key: "lab/rig" }, { id: 41, key: "lab/rig/alpha" } ]"#;
    let with_dictionary =
        |links: &str| format!(r#"zext: {{ "key-ids": {{ {DICTIONARY}{links} }} }}"#);
    each_seed(|seed| {
        for (form, holds, said) in [
            ("shared", true, [0, 0, 2]),
            ("shared", false, [1, 2, 2]),
            ("literal", false, [2, 4, 2]),
        ] {
            let case = format!("under {form}, the listener holds the dictionary: {holds}");
            let world = World::seeded(seed);
            let at = World::locator(0);
            let listening = if holds {
                with_dictionary("")
            } else {
                String::new()
            };
            let dialling = with_dictionary(&format!(
                r#", links: [ {{ locator: "{at}", form: "{form}" }} ]"#
            ));
            let [listener, dialler] = world.two_peers([&listening, &dialling]);
            let (callback, received) = heard();
            let _subscriber = listener
                .declare_subscriber("lab/**")
                .callback(callback)
                .wait()
                .expect("declares");
            world.turns_to_rest();
            world.keep_what_is_sent();
            for key in KEYS.into_iter().chain(KEYS) {
                dialler.put(key, "x").wait().expect("puts");
            }
            world.turns_to_rest();
            let every = KEYS.map(|key| format!("{key} Put x"));
            assert_eq!(told(&received), [every.clone(), every].concat(), "{case}");
            let sent = world.batches_sent(&dialler);
            let named = TEXTS.map(|text| {
                let within = sent.iter().flat_map(|batch| batch.windows(text.len()));
                within.filter(|bytes| *bytes == text.as_bytes()).count()
            });
            assert_eq!(named, said, "{case}");
        }
    });
}

/// A put of either session reaches the other's subscriber once, and a delete after it; once the
/// subscriber is undeclared nothing more reaches its callback, a put its session is sent before the
/// other hears of the undeclaration among it. CONTROL: a second subscriber of the key, which stays
/// declared, hears that put. Turned red by a publish that is not handed to the engine, a
/// subscription the engine does not declare to its peer, or an undeclared subscriber still called.
#[test]
fn a_put_and_a_delete_cross_the_link_each_way() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        for (from, to, key) in [
            (&dialler, &listener, "lab/coop/in"),
            (&listener, &dialler, "lab/coop/out"),
        ] {
            let ((leaves, left), (stays, stayed)) = (heard(), heard());
            let leaving = to
                .declare_subscriber(key)
                .callback(leaves)
                .wait()
                .expect("declares");
            let _staying = to
                .declare_subscriber(key)
                .callback(stays)
                .wait()
                .expect("declares");
            world.turns_to_rest();
            from.put(key, "one").wait().expect("puts");
            from.delete(key).wait().expect("deletes");
            world.turns_to_rest();
            let both = [format!("{key} Put one"), format!("{key} Delete ")];
            assert_eq!(told(&left), both);
            assert_eq!(told(&stayed), both);
            leaving.undeclare().wait().expect("undeclares");
            from.put(key, "two").wait().expect("puts");
            world.turns_to_rest();
            assert_eq!(told(&stayed), [format!("{key} Put two")], "CONTROL");
            assert_eq!(told(&left), [""; 0], "an undeclared subscriber was called");
        }
    });
}

/// A put past a batch crosses in fragments and is rejoined whole, up to the size upstream rejoins
/// (`transport/link/rx/max_message_size`) and not only up to the zenoh-pico preset's bound of the
/// build, and reaches the subscriber as the storage its fragments were rejoined in, handed on as a
/// reference to it and not a copy. CONTROL: a put that fits a batch, whose receive buffer the
/// engine names no storage of to this crate, is copied. Turned red by a build of this engine whose
/// chains are held to that bound (`grow-with-peers` dropped from `engine-coop`), by
/// `payload_of_sample` copying a payload whose storage the engine names, or by a rejoined message
/// handed up kept rather than lent (`OwnStaging::lend`, the lend of `face_rejoin`), or walked
/// without its storage as the frame (`walk_rejoined`).
#[test]
fn a_put_past_a_batch_is_rejoined_whole_and_handed_on_as_the_storage_it_lies_in() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let (teller, received) = channel();
        let teller = Mutex::new(teller);
        let _subscriber = listener
            .declare_subscriber("lab/coop/rejoined")
            .callback(move |sample| {
                let payload = sample.payload();
                let lent = super::super::super::port_glue::lies_in_received_storage(payload);
                let _ = teller
                    .lock()
                    .unwrap()
                    .send((payload.to_bytes().into_owned(), lent));
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        for (length, lent) in [(200_000, true), (64, false)] {
            let payload = counted(length);
            dialler
                .put("lab/coop/rejoined", payload.clone())
                .wait()
                .expect("puts");
            world.turns_to_rest();
            // Not `assert_eq!`, which would write the payloads out.
            assert!(
                told(&received) == [(payload, lent)],
                "a put of {length} bytes arrives once, whole, lent {lent}"
            );
        }
    });
}

/// `length` bytes whose period is no power of two, so a fragment out of its place shows.
fn counted(length: usize) -> Vec<u8> {
    (0..=250).cycle().take(length).collect()
}

/// A peer that states a batch of 64 bytes, under the room of its handshake's messages, opens a
/// client that dials it, and a put longer than that batch crosses each way in fragments and is
/// rejoined whole: the batch bounds what the link carries once open, not its handshake. Turned red
/// by an acceptor whose handshake reads or writes at the batch it states, or whose fragments of a
/// message overrun the batch it agreed.
#[test]
fn a_peer_of_a_batch_under_its_handshake_opens_a_client_and_rejoins_its_puts() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let at = World::locator(0);
        let listener = world.opened(
            &format!(
                r#"{{ mode: "peer", listen: {{ endpoints: ["{at}"] }},
                      transport: {{ link: {{ tx: {{ batch_size: 64 }} }} }} }}"#
            ),
            "the peer of a small batch opens",
        );
        let dialler = world.opened(
            &format!(r#"{{ mode: "client", connect: {{ endpoints: ["{at}"] }} }}"#),
            "a client of the peer of a small batch opens",
        );
        world.turns_to_rest();
        let payload = counted(300);
        for (from, to, key) in [
            (&dialler, &listener, "lab/coop/small/up"),
            (&listener, &dialler, "lab/coop/small/down"),
        ] {
            let (teller, received) = channel();
            let teller = Mutex::new(teller);
            let _subscriber = to
                .declare_subscriber(key)
                .callback(move |sample| {
                    let bytes = sample.payload().to_bytes().into_owned();
                    let _ = teller.lock().unwrap().send(bytes);
                })
                .wait()
                .expect("declares");
            world.turns_to_rest();
            from.put(key, payload.clone()).wait().expect("puts");
            world.turns_to_rest();
            assert_eq!(told(&received), [payload.as_slice()], "on {key}");
        }
    });
}

/// A key the program declares under `declared-key-announce` `at-first-match` is told on the link of
/// a peer that subscribes to it as it does, and on no other link under `write-filter-scope` `link`;
/// a put by the declared key names it by its id once every link was told it, and reaches each
/// subscriber. Told by how often the text of the key is in what the declaring session sent.
/// CONTROL: under `session` the first match tells it on both links, and under `at-declare` it is
/// told on both as it is declared. Turned red by a document whose value does not reach the session's
/// tables, or a key told to a link whose peer declared nothing (`Offer::passes_over`).
#[cfg(feature = "open-policies")]
#[test]
fn a_declared_key_is_told_on_the_link_of_a_peer_that_subscribed() {
    use crate::api::config::Config;

    const KEY: &str = "lab/coop/told/by/match";
    for (announce, scope, told_at) in [
        ("at-first-match", "link", [0, 1, 1, 0]),
        ("at-first-match", "session", [0, 2, 0, 0]),
        ("at-declare", "link", [2, 0, 0, 0]),
    ] {
        each_seed(|seed| {
            let world = World::seeded(seed);
            let at = World::locator(0);
            let mut document = Config::from_json5(&format!(
                r#"{{ mode: "peer", listen: {{ endpoints: ["{at}"] }} }}"#
            ))
            .expect("a configuration zenoh reads");
            for (policy, value) in [
                ("declared-key-announce", announce),
                ("write-filter-scope", scope),
            ] {
                document
                    .state_policy(policy, value)
                    .expect("a hosted build holds every value");
            }
            let listener = world.open(document).expect("the declaring peer opens");
            let peers = [(); 2].map(|()| {
                world.opened(
                    &format!(r#"{{ mode: "peer", connect: {{ endpoints: ["{at}"] }} }}"#),
                    "a peer dials it",
                )
            });
            world.keep_what_is_sent();
            world.turns_to_rest();
            let read = std::cell::Cell::new(world.batches_sent(&listener).len());
            let named = || {
                world.turns_to_rest();
                let sent = world.batches_sent(&listener);
                let since = &sent[read.replace(sent.len())..];
                let texts = since.iter().flat_map(|batch| batch.windows(KEY.len()));
                texts.filter(|bytes| *bytes == KEY.as_bytes()).count()
            };
            let declared = listener.declare_keyexpr(KEY).wait().expect("declares");
            let at_declaration = named();
            let ((hears, first), (hears_too, second)) = (heard(), heard());
            let _first = peers[0]
                .declare_subscriber(KEY)
                .callback(hears)
                .wait()
                .expect("declares");
            let first_told = named();
            let _second = peers[1]
                .declare_subscriber(KEY)
                .callback(hears_too)
                .wait()
                .expect("declares");
            let second_told = named();
            listener.put(&declared, "value").wait().expect("puts");
            let put = named();
            assert_eq!(
                [at_declaration, first_told, second_told, put],
                told_at,
                "{announce}, {scope}"
            );
            for heard in [first, second] {
                assert_eq!(told(&heard), [format!("{KEY} Put value")]);
            }
        });
    }
}

/// A session with a namespace sends what it puts under it and hears what arrives under it with
/// the namespace taken off, its program's keys bare, as upstream's session does through the
/// decorator its runtime sets on each face (`zenoh/src/net/runtime/mod.rs` @
/// `(face.state.id, Arc::new(Namespace::new(ns.clone(), face)))`). Turned red by a build without
/// the decorator (the open is refused) or one that sends the program's key as it is.
#[test]
fn a_namespace_prefixes_what_the_session_sends_and_strips_what_it_hears() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [plain, namespaced] = world.two_peers(["", r#"namespace: "lab""#]);
        let ((hears_outside, outside), (hears_inside, inside)) = (heard(), heard());
        let _outside = plain
            .declare_subscriber("lab/coop/ns")
            .callback(hears_outside)
            .wait()
            .expect("declares");
        let _inside = namespaced
            .declare_subscriber("coop/back")
            .callback(hears_inside)
            .wait()
            .expect("declares");
        world.turns_to_rest();
        namespaced.put("coop/ns", "in").wait().expect("puts");
        plain.put("lab/coop/back", "out").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(told(&outside), ["lab/coop/ns Put in"]);
        assert_eq!(told(&inside), ["coop/back Put out"]);
    });
}

/// A publisher's put and delete reach the other session's subscriber, and a put of a publisher
/// that writes to its own session alone reaches that session's subscriber and not the peer's.
/// Turned red by a publisher the engine does not declare, or a publisher's put that does not keep
/// its destination.
#[test]
fn a_publishers_data_reaches_the_subscribers_its_destination_names() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let key = "lab/coop/published";
        let hearing = |session: &Node| {
            let (callback, received) = heard();
            let subscriber = session
                .declare_subscriber(key)
                .callback(callback)
                .wait()
                .expect("declares");
            (subscriber, received)
        };
        let ((_own, at_own), (_peers, at_peers)) = (hearing(&dialler), hearing(&listener));
        world.turns_to_rest();
        let everywhere = dialler.declare_publisher(key).wait().expect("declares");
        let here = dialler
            .declare_publisher(key)
            .allowed_destination(crate::sample::Locality::SessionLocal)
            .wait()
            .expect("declares");
        everywhere.put("one").wait().expect("puts");
        everywhere.delete().wait().expect("deletes");
        world.turns_to_rest();
        let both = [format!("{key} Put one"), format!("{key} Delete ")];
        assert_eq!(told(&at_peers), both, "CONTROL: the peer hears the key");
        assert_eq!(told(&at_own), both);
        here.put("here").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(told(&at_own), [format!("{key} Put here")]);
        assert_eq!(
            told(&at_peers),
            [""; 0],
            "a session-local publisher's put reached a peer"
        );
        everywhere.undeclare().wait().expect("undeclares");
        here.undeclare().wait().expect("undeclares");
    });
}

/// A publisher's matching listener is told when a peer's subscriber on its key comes and when it
/// goes, once each, and its matching status reads the same; a publisher that writes to its peers
/// alone does not count its own session's subscriber. Turned red by a matching listener or status
/// the engine does not carry, a destination not handed to the engine, or a peer's subscriber not
/// counted.
#[test]
fn a_publishers_matching_follows_the_subscribers_its_destination_counts() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let key = "lab/coop/matched";
        let publisher = dialler.declare_publisher(key).wait().expect("declares");
        let matching = |publisher: &crate::pubsub::Publisher<'_>| {
            publisher
                .matching_status()
                .wait()
                .expect("a matching status")
                .matching()
        };
        let (teller, statuses) = channel();
        let teller = Mutex::new(teller);
        let _listening = publisher
            .matching_listener()
            .callback(move |status: crate::matching::MatchingStatus| {
                let _ = teller.lock().unwrap().send(status.matching());
            })
            .wait()
            .expect("a matching listener");
        world.turns_to_rest();
        assert!(!matching(&publisher), "nothing subscribes yet");
        assert_eq!(told(&statuses), [false; 0]);
        let subscriber = listener
            .declare_subscriber(key)
            .callback(|_| {})
            .wait()
            .expect("declares");
        world.turns_to_rest();
        assert_eq!(told(&statuses), [true]);
        assert!(matching(&publisher), "a peer's subscriber matches");
        subscriber.undeclare().wait().expect("undeclares");
        world.turns_to_rest();
        assert_eq!(told(&statuses), [false]);
        assert!(!matching(&publisher), "the peer's subscriber is gone");

        let remote_only = dialler
            .declare_publisher(key)
            .allowed_destination(crate::sample::Locality::Remote)
            .wait()
            .expect("declares");
        let _own = dialler
            .declare_subscriber(key)
            .callback(|_| {})
            .wait()
            .expect("declares");
        world.turns_to_rest();
        assert!(matching(&publisher), "the session's own subscriber counts");
        assert!(
            !matching(&remote_only),
            "a publisher to the peers alone counts no subscriber of its own session"
        );
    });
}

/// The keys of the tokens a liveliness get of `key` from `session` is answered with, sorted, its
/// replies ended by the time the world rests.
fn tokens_alive(world: &Arc<World>, session: &Node, key: &str) -> Vec<String> {
    let replies = session
        .liveliness()
        .get(key)
        .wait()
        .expect("the liveliness get is asked");
    world.turns_to_rest();
    let mut keys: Vec<String> = replies
        .try_iter()
        .map(|reply| {
            let token = reply.result().expect("a token");
            token.key_expr().to_string()
        })
        .collect();
    assert!(
        replies.is_disconnected(),
        "the liveliness get of {key} is over"
    );
    keys.sort();
    keys
}

/// A token one session declares is told to the other session's liveliness subscriber, to one
/// declared after it with its history, and answers the other's liveliness get; its undeclaration
/// is told as a delete and leaves the get unanswered. Turned red by an engine that refuses the
/// token, the subscriber or the get, by a subscriber declared with its history that is not told of
/// a token already alive, or by a retraction that is not told.
#[test]
fn a_token_reaches_the_other_sessions_liveliness_subscribers_and_get() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let ((hears, early), (hears_late, late)) = (heard(), heard());
        let _early = listener
            .liveliness()
            .declare_subscriber("lab/live/**")
            .callback(hears)
            .wait()
            .expect("a liveliness subscriber is declared");
        let token = dialler
            .liveliness()
            .declare_token("lab/live/a")
            .wait()
            .expect("a token is declared");
        world.turns_to_rest();
        assert_eq!(told(&early), ["lab/live/a Put "]);

        let _late = listener
            .liveliness()
            .declare_subscriber("lab/live/**")
            .history(true)
            .callback(hears_late)
            .wait()
            .expect("a liveliness subscriber with its history is declared");
        world.turns_to_rest();
        assert_eq!(told(&late), ["lab/live/a Put "]);
        assert_eq!(
            tokens_alive(&world, &listener, "lab/live/**"),
            ["lab/live/a"]
        );

        token.undeclare().wait().expect("the token is undeclared");
        world.turns_to_rest();
        assert_eq!(told(&early), ["lab/live/a Delete "]);
        assert_eq!(told(&late), ["lab/live/a Delete "]);
        assert_eq!(tokens_alive(&world, &listener, "lab/live/**"), [""; 0]);
    });
}

/// A session's own token is told to its own liveliness subscriber and answers its own liveliness
/// get, as upstream's session tells and answers it. Turned red by a session opened with its tokens
/// told to its peers alone (`liveliness_to_self`).
#[test]
fn a_sessions_own_token_reaches_its_own_liveliness_subscriber_and_get() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let session = world.opened(r#"{ mode: "peer" }"#, "a peer opens alone");
        let (hears, live) = heard();
        let _subscriber = session
            .liveliness()
            .declare_subscriber("lab/own/**")
            .callback(hears)
            .wait()
            .expect("a liveliness subscriber is declared");
        let token = session
            .liveliness()
            .declare_token("lab/own/a")
            .wait()
            .expect("a token is declared");
        world.turns_to_rest();
        assert_eq!(told(&live), ["lab/own/a Put "]);
        assert_eq!(tokens_alive(&world, &session, "lab/own/**"), ["lab/own/a"]);
        token.undeclare().wait().expect("the token is undeclared");
        world.turns_to_rest();
        assert_eq!(told(&live), ["lab/own/a Delete "]);
    });
}
