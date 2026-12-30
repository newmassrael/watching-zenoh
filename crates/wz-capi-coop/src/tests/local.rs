// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Delivery to the session's own subscribers, which a session's `local-subscriber` policy turns on:
//! a put reaches them inside the call, after it has gone out on the link, by the destination it is
//! made with and the origin each subscriber admits; and a write filter or a matching listener that
//! counts the session's own entities counts them. With the policy off, as upstream's, the session
//! delivers nothing to them and counts none of them. The tests that listen on a key are a build's
//! with `key-matching-listener`: one without it refuses such a listener, the capability absent
//! from the build (`tests::entity_tables::a_build_without_key_listeners_refuses_one_as_not_built`).

#[cfg(feature = "key-matching-listener")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::FilteredPut;
use wz_capi_port::{EntityRow, FanoutError, FilterPlane, SubscriberSink, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, IpEngine, Sim};
use super::DoorPut;
use super::{CatchAll, Command};
use crate::EngineHold;

/// What each subscriber of [`subscribe_putting`] was handed: its index and the payload.
type Handed = Arc<Mutex<Vec<(usize, Vec<u8>)>>>;

/// The answer of the put the first subscriber of [`subscribe_putting`] made from its callback.
type InnerPut = Arc<Mutex<Option<Result<usize, FanoutError>>>>;

/// A subscriber that counts what it is handed.
fn subscribe(engine: &IpEngine, key: &str, origin: Locality) -> (EntityRow, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let into = count.clone();
    let id = engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(origin, {
                let into = into.clone();
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    into.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("a session with ids left declares")
        .id;
    (id, count)
}

fn put(engine: &IpEngine, key: &str, destination: Locality) {
    let opts = PublishOptions::put().with_locality(destination);
    engine
        .publish_on_wire_all(key, &WireKey::literal(), b"v", &opts)
        .expect("the publish is accepted");
}

/// A put reaches the session's own subscribers inside the call, with nothing stepped, and the
/// router's too: the one that admits any origin and the one that admits only the session's
/// own, and not the one that admits only a peer's. The destination decides the legs: the
/// session alone reaches no router, a peer alone reaches no subscriber of the session. The router
/// is told of the subscribers that admit a peer's alone. Turned red by a declaration told of the
/// one that admits only the session's own (`told_entity`).
#[test]
fn a_put_reaches_the_sessions_own_subscribers_by_destination_and_origin() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let (_, any) = subscribe(&engine, "demo/l/**", Locality::Any);
        let (_, own) = subscribe(&engine, "demo/l/**", Locality::SessionLocal);
        let (_, remote) = subscribe(&engine, "demo/l/**", Locality::Remote);
        sim.reads_until(&engine, "the router to hold the subscribers", || {
            router.seen(|s| s.declares) >= 2
        });

        put(&engine, "demo/l/a", Locality::Any);
        assert_eq!(
            (
                any.load(Ordering::SeqCst),
                own.load(Ordering::SeqCst),
                remote.load(Ordering::SeqCst)
            ),
            (1, 1, 0),
            "the callbacks ran inside the put: the session's own subscribers, not a peer-only one"
        );
        sim.reads_until(&engine, "the router to hear the put", || {
            router.seen(|s| s.samples.len()) == 1
        });

        put(&engine, "demo/l/b", Locality::SessionLocal);
        assert_eq!(
            (any.load(Ordering::SeqCst), own.load(Ordering::SeqCst)),
            (2, 2)
        );
        put(&engine, "demo/l/c", Locality::Remote);
        assert_eq!(
            (
                any.load(Ordering::SeqCst),
                own.load(Ordering::SeqCst),
                remote.load(Ordering::SeqCst)
            ),
            (2, 2, 0),
            "CONTROL: a put made for peers reaches none of the session's own"
        );
        sim.reads_until(&engine, "the router to hear the peer-only put", || {
            router.seen(|s| s.samples.len()) == 2
        });
        assert_eq!(
            router.seen(|s| s
                .samples
                .iter()
                .map(|(key, _)| key.clone())
                .collect::<Vec<_>>()),
            ["demo/l/a", "demo/l/c"],
            "CONTROL: the session-only put went to no router"
        );
        assert_eq!(
            router.seen(|s| s.declares),
            2,
            "the subscriber of the session's own puts alone was declared to no router"
        );
    });
}

/// A session with no link up still hands its own puts and deletes to its own subscribers inside the
/// call: each arrives with its key whole, whether the put named it whole or by a declaration, with
/// its payload, and as the kind it was made. A put for the session alone does whatever
/// `send-without-link` says, and one for the peers as well where it says `accept`, as zenoh's does
/// (`zenoh/src/api/session.rs` @ `let has_local_callbacks = !callbacks.is_empty();`); `refuse` is
/// `tests::step`'s (`a_put_with_no_transport_answers_the_link_lost_under_one_take`). The subscriber
/// that admits only a peer's put hears none of them. The CONTROL is the put for the peers alone,
/// which nobody hears. Turned red by a put that asks for a link before its own subscribers, by a
/// loopback leg that hands a declared key as anything but its text, or by one that hands every
/// sample as a put.
#[test]
fn with_no_link_up_a_put_and_a_delete_reach_the_sessions_own_subscribers() {
    use wz_capi_port::SessionApi;
    use wz_session_core::policy::SendWithoutLink;

    let both = [Locality::SessionLocal, Locality::Any];
    for (without_link, destinations) in [
        (SendWithoutLink::Accept, &both[..]),
        (SendWithoutLink::Refuse, &both[..1]),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let config = sim.config().with(|config| crate::CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                open_timeout_ms: 300,
                ..config
            });
            let mut policy = super::delivering_locally(&config);
            policy
                .select_send_without_link(without_link)
                .expect("the test build's domain holds every value");
            let engine = sim.open_ip_under(config, policy);
            router.send(Command::Close);
            drop(router);
            sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
            let heard = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
            for (origin, name) in [(Locality::Any, "any"), (Locality::Remote, "peers")] {
                let into = heard.clone();
                engine
                    .declare_entity_on_wire(
                        "demo/alone/**",
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            origin,
                            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                                into.lock().push((
                                    name,
                                    sample.keyexpr.to_owned(),
                                    sample.kind,
                                    sample.payload.to_vec(),
                                ));
                            }),
                        ),
                    )
                    .expect("a session with ids left declares");
            }
            let hold = engine
                .acquire_keyexpr("demo/alone/k")
                .expect("a session with ids left declares");
            let named =
                WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
            for wire in [WireKey::literal(), named] {
                for (made, payload) in [
                    (PublishOptions::put(), &b"v"[..]),
                    (PublishOptions::del(), &b""[..]),
                ] {
                    let kind = made.kind;
                    for destination in destinations {
                        let opts = made.clone().with_locality(*destination);
                        let at = format!(
                            "seed {seed:#x}, {without_link:?}: {kind:?} to {destination:?}"
                        );
                        assert!(
                            engine
                                .publish_on_wire_all("demo/alone/k", &wire, payload, &opts)
                                .is_ok(),
                            "{at}"
                        );
                        assert_eq!(
                            core::mem::take(&mut *heard.lock()),
                            [("any", "demo/alone/k".to_owned(), kind, payload.to_vec())],
                            "{at}"
                        );
                    }
                }
                let _ = engine.publish_on_wire_all(
                    "demo/alone/k",
                    &wire,
                    b"v",
                    &PublishOptions::put().with_locality(Locality::Remote),
                );
                assert!(heard.lock().is_empty(), "CONTROL: for the peers");
            }
            hold.release(&*engine);
        });
    }
}

/// A put that still names its key by a declaration its last holder let go of is heard by the key's
/// text: the session's own subscriber is handed it as before, and the router, which holds that
/// declaration no more, is sent the key whole, as zenoh's put hands its own subscribers what it
/// matched by the key's text (`zenoh/src/api/session.rs` @
/// `let has_local_callbacks = !callbacks.is_empty();`). The CONTROL is the put before the
/// declaration went. Turned red by a declaration whose row stays once its last holder let go of it
/// (`give_back_hold`), which a put then names to a router told that it went.
#[test]
fn a_put_named_by_a_declaration_let_go_of_is_heard_by_its_text() {
    use wz_capi_port::SessionApi;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let (_, own) = subscribe(&engine, "demo/gone/*", Locality::SessionLocal);
        let hold = engine
            .acquire_keyexpr("demo/gone/k")
            .expect("a session with ids left declares");
        let id = crate::tests::held_mapping(&hold);
        let named = WireKey::aliased(id, None).at_row(hold.row());
        let put = |payload: &[u8]| {
            engine
                .publish_on_wire_all("demo/gone/k", &named, payload, &PublishOptions::put())
                .expect("a put its link takes")
        };
        put(b"held");
        hold.release(&*engine);
        sim.reads_until(&engine, "the router to be told it went", || {
            router.seen(|s| s.undeclared_keyexprs.len()) == 1
        });
        put(b"gone");
        assert_eq!(
            own.load(Ordering::SeqCst),
            2,
            "the session's own hears both"
        );
        engine
            .publish_on_wire_all(
                "demo/gone/end",
                &WireKey::literal(),
                b"end",
                &PublishOptions::put(),
            )
            .expect("a put its link takes");
        sim.reads_until(&engine, "the router to hear the put after the two", || {
            router.seen(|s| s.samples.iter().any(|(key, _)| key == "demo/gone/end"))
        });
        let whole = |key: &str| (0, Some(key.to_owned()));
        assert_eq!(
            router.seen(|s| s.push_keys.clone()),
            [(id, None), whole("demo/gone/k"), whole("demo/gone/end")],
            "CONTROL: named by the declaration while it stood, and whole once it went"
        );
    });
}

/// A put lends the session's own subscribers its key, its payload and its options: the put
/// allocates nothing whether a subscriber of the session hears it or none does, to the session
/// alone and to the session and its peers. A subscriber that keeps the sample copies it itself,
/// as it keeps a peer's. CONTROL: the subscriber is handed each put once. Turned red by a loopback
/// leg that makes an owned sample of the put before any subscriber is asked
/// (`PublishOptions::loopback_record`).
#[test]
fn a_put_to_the_sessions_own_subscribers_allocates_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let counted = |destination: Locality| {
            let opts = PublishOptions::put().with_locality(destination);
            let publish = || {
                engine
                    .publish_on_wire_all("demo/n/k", &WireKey::literal(), b"payload", &opts)
                    .expect("the publish is accepted");
            };
            // What the first put of a key sets up once is no put's own.
            publish();
            super::redial_heap::counted(publish)
        };
        assert_eq!(
            counted(Locality::SessionLocal),
            0,
            "a put no subscriber of the session hears allocated"
        );
        assert_eq!(
            counted(Locality::Any),
            0,
            "a put to the session and its peers that no subscriber of the session hears allocated"
        );
        let (_, heard) = subscribe(&engine, "demo/n/**", Locality::Any);
        assert_eq!(
            counted(Locality::SessionLocal),
            0,
            "a put a subscriber of the session hears allocated"
        );
        assert_eq!(
            heard.load(Ordering::SeqCst),
            2,
            "CONTROL: it heard both puts"
        );
        assert_eq!(
            counted(Locality::Any),
            0,
            "a put to the session and its peers that a subscriber of the session hears allocated"
        );
        assert_eq!(
            heard.load(Ordering::SeqCst),
            4,
            "CONTROL: it heard every put"
        );
    });
}

/// With the session's `local-subscriber` policy off, as zenoh-pico's default build, a put reaches
/// no subscriber of the session whatever its destination and their origin, and still reaches the
/// router. CONTROL: the same build under the policy on delivers it
/// (`a_put_reaches_the_sessions_own_subscribers_by_destination_and_origin`). Turned red by a
/// delivery read off the build rather than the session's policy.
#[test]
fn with_the_policy_off_a_put_reaches_no_subscriber_of_the_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());
        let (_, any) = subscribe(&engine, "demo/l/**", Locality::Any);
        let (_, own) = subscribe(&engine, "demo/l/**", Locality::SessionLocal);
        sim.reads_until(
            &engine,
            "the router to hold the one subscriber it is told of",
            || router.seen(|s| s.declares) == 1,
        );
        put(&engine, "demo/l/a", Locality::Any);
        put(&engine, "demo/l/b", Locality::SessionLocal);
        assert_eq!(
            (any.load(Ordering::SeqCst), own.load(Ordering::SeqCst)),
            (0, 0),
            "no subscriber of the session is handed its own put"
        );
        sim.reads_until(&engine, "the router to hear the put", || {
            router.seen(|s| s.samples.len()) == 1
        });
    });
}

/// With the session's `local-subscriber` policy off, a write filter and a matching listener that
/// ask to count the session's own subscribers count none of them, so a plain put that one of them
/// would want is held back by its filter rather than given way to the general publish. CONTROL:
/// the same build under the policy on counts them
/// (`a_filter_and_a_listener_count_the_sessions_own_subscribers_when_asked`). Turned red by a
/// count or a give-way read off the build rather than the session's policy.
#[cfg(feature = "key-matching-listener")]
#[test]
fn with_the_policy_off_a_filter_and_a_listener_count_none_of_the_sessions_own() {
    each_seed(super::plain_put::counts_none_of_the_sessions_own);
}

/// Each matching listener owed a verdict is told it once, by the one hand-out, one pin at a time:
/// two listeners on a key are each told the match a subscriber of the session's own makes and
/// its end, a listener on another key is told nothing, and the subscriber is handed nothing by
/// the verdicts' walk. The CONTROL is every log before the subscriber. Turned red by the hand-out
/// ending a matching listener's call untold on a verdict's walk (`Walk::Verdict` in
/// `Session::call_pinned`), a pin that stops after the first listener, or one that tells a
/// listener twice; and, by the walks counted, by one that walks the table again for no listener
/// owed.
#[cfg(feature = "key-matching-listener")]
#[test]
fn the_one_hand_out_tells_each_owed_listener_its_verdict_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let listen = |key: &str| {
            let log = Arc::new(Mutex::new(Vec::new()));
            let into = log.clone();
            engine
                .declare_matching_listener(
                    FilterPlane::Subscribers,
                    key,
                    wz_capi_port::MatchingSink::shared(move |matching| {
                        into.lock().unwrap().push(matching)
                    }),
                    true,
                )
                .expect("a session with rows left declares");
            log
        };
        let heard = |log: &Arc<Mutex<Vec<bool>>>| log.lock().unwrap().clone();
        let walks = || engine.takes.verdict_pins.load(Ordering::SeqCst);
        let first = listen("demo/l/v");
        let second = listen("demo/l/v");
        let other = listen("demo/l/elsewhere");
        let (alone, _) = subscribe(&engine, "demo/l/elsewhere", Locality::Any);
        assert_eq!((walks(), heard(&other)), (1, vec![true]), "one is owed");
        engine.undeclare_entity(alone);
        assert_eq!((walks(), heard(&other)), (2, vec![true, false]));
        other.lock().unwrap().clear();
        assert_eq!(
            (heard(&first), heard(&second), heard(&other)),
            (vec![], vec![], vec![]),
            "CONTROL: nothing matches before the subscriber"
        );
        let (id, count) = subscribe(&engine, "demo/l/v", Locality::Any);
        assert_eq!(
            (heard(&first), heard(&second), heard(&other)),
            (vec![true], vec![true], vec![]),
            "each listener on the key is told the match once"
        );
        assert_eq!(walks(), 4, "a walk for each listener");
        // Told as it is declared, by a call no walk finds, with no other left owed.
        let late = listen("demo/l/v");
        assert_eq!((walks(), heard(&late)), (4, vec![true]));
        late.lock().unwrap().clear();
        engine.undeclare_entity(id);
        assert_eq!(
            (heard(&first), heard(&second), heard(&other)),
            (vec![true, false], vec![true, false], vec![]),
            "each listener on the key is told the end once"
        );
        assert_eq!(
            count.load(Ordering::SeqCst),
            0,
            "the verdicts' walk hands the subscriber nothing"
        );
    });
}

/// A verdict that moves while a matching listener's callback runs is told it once that call
/// returned, never inside it, and as the declarations leave it then: a subscriber of the session's
/// own that comes inside the call and stays is told after it, and one that comes and goes inside it
/// is told not at all, as zenoh's listener is called where the status it reads by then differs from
/// the last it was told (`zenoh/src/api/session.rs` @ `if *current != status_value {`). Turned red
/// by a hand-out that begins a call on a row whose call runs, one that leaves a verdict owed
/// inside a call untold, or one that tells every flip.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_verdict_moved_inside_a_matching_listeners_call_is_told_after_it() {
    for (stays, told) in [(false, &[true, false][..]), (true, &[true, false, true])] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            let running = Arc::new(AtomicUsize::new(0));
            let overlaps = Arc::new(AtomicUsize::new(0));
            let log = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
            let sink = {
                let (engine, running) = (engine.clone(), running.clone());
                let (overlaps, log) = (overlaps.clone(), log.clone());
                wz_capi_port::MatchingSink::shared(move |matching| {
                    if running.fetch_add(1, Ordering::SeqCst) != 0 {
                        overlaps.fetch_add(1, Ordering::SeqCst);
                    }
                    let nth = {
                        let mut log = log.lock();
                        log.push(matching);
                        log.len()
                    };
                    // The first subscriber went: another comes before this call returns.
                    if nth == 2 {
                        let (id, _) = subscribe(&engine, "demo/l/m", Locality::Any);
                        if !stays {
                            engine.undeclare_entity(id);
                        }
                    }
                    running.fetch_sub(1, Ordering::SeqCst);
                })
            };
            let listener = engine
                .declare_matching_listener(FilterPlane::Subscribers, "demo/l/m", sink, true)
                .expect("a session with rows left declares");
            let (first, _) = subscribe(&engine, "demo/l/m", Locality::Any);
            engine.undeclare_entity(first);
            assert_eq!(*log.lock(), told, "seed {seed:#x}, stays: {stays}");
            assert_eq!(
                overlaps.load(Ordering::SeqCst),
                0,
                "no call was made inside another"
            );
            // The sink holds the session, which the listener's going lets go of.
            engine.undeclare_matching_listener(listener);
        });
    }
}

/// A matching listener is told the one verdict of all the subscribers on its key: a second one's
/// coming and the first's going while the second stays tell it nothing, and the last's going tells
/// it the end. Undeclared while its key matches, it is let go of by that call and told nothing of
/// the subscriber's going after it; a second undeclaration of it lets go of nothing. Turned red by a
/// listener told of each subscriber, or a row left behind its undeclaration.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_matching_listener_is_told_the_union_and_nothing_once_it_is_undeclared() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let log = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
        let held = Arc::downgrade(&log);
        let into = log.clone();
        let listener = engine
            .declare_matching_listener(
                FilterPlane::Subscribers,
                "demo/l/u",
                wz_capi_port::MatchingSink::shared(move |matching| into.lock().push(matching)),
                true,
            )
            .expect("a session with rows left declares");
        let (first, _) = subscribe(&engine, "demo/l/u", Locality::Any);
        let (second, _) = subscribe(&engine, "demo/l/*", Locality::Any);
        engine.undeclare_entity(first);
        assert_eq!(*log.lock(), [true], "the second still matches");
        engine.undeclare_entity(second);
        assert_eq!(*log.lock(), [true, false], "the last went");

        let (last, _) = subscribe(&engine, "demo/l/u", Locality::Any);
        assert_eq!(*log.lock(), [true, false, true]);
        assert_eq!(held.strong_count(), 2, "CONTROL: its callback is held");
        engine.undeclare_matching_listener(listener);
        assert_eq!(held.strong_count(), 1, "let go of by the undeclaration");
        engine.undeclare_entity(last);
        assert_eq!(
            *log.lock(),
            [true, false, true],
            "an undeclared listener is told nothing"
        );
        engine.undeclare_matching_listener(listener);
        assert_eq!(held.strong_count(), 1, "nothing is let go of twice");
    });
}

/// A matching listener undeclared from inside another listener's call is let go of by that
/// undeclaration, as no call of its own holds it: only a listener whose call runs is let go of as
/// the call returns (`tests::closure_drops`). Turned red by an undeclaration made inside a delivery
/// that leaves every callback to the delivery's end.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listener_no_call_holds_is_let_go_of_at_once_inside_anothers_call() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let listen = |key: &str, sink| {
            engine
                .declare_matching_listener(FilterPlane::Subscribers, key, sink, true)
                .expect("a session with rows left declares")
        };
        let token = Arc::new(());
        let idle_held = Arc::downgrade(&token);
        let idle = listen(
            "demo/l/idle",
            wz_capi_port::MatchingSink::shared(move |_: bool| {
                let _ = &token;
            }),
        );
        let let_go = Arc::new(AtomicBool::new(false));
        let caller = {
            let (engine, idle_held, let_go) = (engine.clone(), idle_held.clone(), let_go.clone());
            wz_capi_port::MatchingSink::shared(move |matching: bool| {
                if matching {
                    engine.undeclare_matching_listener(idle);
                    let_go.store(idle_held.upgrade().is_none(), Ordering::SeqCst);
                }
            })
        };
        assert!(idle_held.upgrade().is_some(), "CONTROL: held until then");
        let calling = listen("demo/l/calls", caller);
        let (_, _) = subscribe(&engine, "demo/l/calls", Locality::Any);
        assert!(
            let_go.load(Ordering::SeqCst),
            "let go of before the undeclaration returned"
        );
        // The sink holds the session, which the listener's going lets go of.
        engine.undeclare_matching_listener(calling);
    });
}

/// The close tells no matching listener the end of its match, as zenoh's close takes its matching
/// listeners out before anything of the session goes (`zenoh/src/api/session.rs` @
/// `let _matching_listeners = std::mem::take(&mut state.matching_listeners);`): a listener whose
/// row the close's walk reaches after the subscriber's hears nothing of the subscriber's going.
/// The CONTROL is the match each listener was told before the close. Turned red by a close that
/// reads and tells the verdicts as an undeclaration does (`Session::matching_moved` in
/// `Session::let_go_of_rows`).
#[cfg(feature = "key-matching-listener")]
#[test]
fn the_close_tells_no_matching_listener_the_end_of_its_match() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let listen = |key: &str| {
            let log = Arc::new(Mutex::new(Vec::new()));
            let into = log.clone();
            engine
                .declare_matching_listener(
                    FilterPlane::Subscribers,
                    key,
                    wz_capi_port::MatchingSink::shared(move |matching| {
                        into.lock().unwrap().push(matching)
                    }),
                    true,
                )
                .expect("a session with rows left declares");
            log
        };
        let heard = |log: &Arc<Mutex<Vec<bool>>>| log.lock().unwrap().clone();
        let before = listen("demo/l/v");
        let _ = subscribe(&engine, "demo/l/v", Locality::Any);
        let after = listen("demo/l/v");
        assert_eq!(
            (heard(&before), heard(&after)),
            (vec![true], vec![true]),
            "CONTROL: each listener is told the subscriber's match"
        );
        wz_capi_port::SessionDrive::close(&*engine);
        assert_eq!(
            (heard(&before), heard(&after)),
            (vec![true], vec![true]),
            "the close told no listener the match's end"
        );
    });
}

/// A matching listener is named by the word of its own row, and a subscriber stands in a row of
/// the same table of entities, so a word may name the subscriber's row: retracting a listener by
/// that word leaves the subscriber's callback where it was, and the subscriber's id, numbered apart
/// from the rows, names no listener either. Turned red by a retraction that reads a word as a row of
/// any kind.
#[cfg(feature = "key-matching-listener")]
#[test]
fn retracting_a_matching_listener_leaves_the_subscriber_of_its_number() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let (subscriber, count) = subscribe(&engine, "demo/l/same", Locality::SessionLocal);
        let id = u64::from(
            engine
                .entity_id_of(subscriber)
                .expect("the subscriber stands"),
        );
        let (row, _) = wz_session_core::session_tables::DeclaredRow::in_word(subscriber.bits())
            .expect("the subscriber's word names its row");
        let row_word = u64::from(row.row.get());
        let listener = engine
            .declare_matching_listener(
                FilterPlane::Subscribers,
                "demo/l/other",
                wz_capi_port::MatchingSink::shared(|_: bool| {}),
                false,
            )
            .expect("a session with rows left declares");
        assert_ne!(listener, row_word, "the listener holds a row of its own");
        engine.undeclare_matching_listener(row_word);
        engine.undeclare_matching_listener(id);
        engine.undeclare_matching_listener(listener);

        put(&engine, "demo/l/same", Locality::SessionLocal);
        assert_eq!(
            count.load(Ordering::SeqCst),
            1,
            "the subscriber's callback is still held"
        );
    });
}

/// A write filter and a matching listener that count the session's own subscribers match
/// once one is declared and no more once it is retracted, with no peer subscribing at all; the
/// ones that do not count them match nothing, and a plain put that a subscriber of the session
/// wants gives way to the general publish, as its filter's word says with nothing taken. A
/// subscriber that admits only a peer's put matches the listener on the key and leaves the
/// entity's filter shut. Turned red by a word that does not keep the session's own subscribers'
/// want (`Declarations::wanted_here`), and by a listener on a key that reads the session's own by the
/// origin they admit (`SessionTables::local_matches`).
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_filter_and_a_listener_count_the_sessions_own_subscribers_when_asked() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let heard = |log: &Arc<Mutex<Vec<bool>>>| log.lock().unwrap().clone();
        let listen = |count_local: bool| {
            let log = Arc::new(Mutex::new(Vec::new()));
            let into = log.clone();
            let id = engine
                .declare_matching_listener(
                    FilterPlane::Subscribers,
                    "demo/l/x",
                    wz_capi_port::MatchingSink::shared(move |matching| {
                        into.lock().unwrap().push(matching)
                    }),
                    count_local,
                )
                .expect("a session with rows left declares");
            (id, log)
        };
        let (_, counting) = listen(true);
        let (_, blind) = listen(false);
        let filter = |count_local: bool| {
            engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/l/x",
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some("demo/l/x"),
                        aggregate: false,
                    }),
                    if count_local {
                        Locality::Any
                    } else {
                        Locality::Remote
                    },
                    None,
                )
                .expect("a session with ids left declares")
                .id
        };
        let counting_filter = filter(true);
        let blind_filter = filter(false);
        // Each listener and each filter asks an Interest of its own on the key.
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        assert!(
            engine.write_filter_active(counting_filter),
            "nothing matches yet"
        );

        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let (id, _) = subscribe(&engine, "demo/l/**", Locality::Any);
        assert_eq!(
            heard(&counting),
            [true],
            "the session's own subscriber matches"
        );
        assert!(
            heard(&blind).is_empty(),
            "one that does not count it hears nothing"
        );
        assert!(!engine.write_filter_active(counting_filter));
        assert!(
            engine.write_filter_active(blind_filter),
            "CONTROL: a filter that does not count it still suppresses"
        );
        let takes = engine.takes.core.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            engine.put_plain_filtered(counting_filter, b"v", &params),
            FilteredPut::NotPlain,
            "a put the session's own subscriber wants is the general publish's"
        );
        assert_eq!(
            engine.takes.core.load(std::sync::atomic::Ordering::SeqCst),
            takes,
            "its filter's word answers it, nothing taken"
        );

        engine.undeclare_entity(id);
        assert_eq!(heard(&counting), [true, false]);
        assert!(engine.write_filter_active(counting_filter));
        assert!(heard(&blind).is_empty());

        // A subscriber that admits only a peer's put hears none of the session's own, so the
        // entity's filter, which reads what its put would reach, stays shut, as zenoh-pico's counts
        // a local subscriber only where its origin admits the session
        // (`vendor/zenoh-pico/src/net/filtering.c` @ `if (_z_locality_allows_local(sub->_allowed_origin) &&`).
        // A listener on the key reads the session's own subscribers whatever their origin, as
        // zenoh's matching status does (`zenoh/src/api/session.rs` @ `fn matching_status_local(`),
        // so it matches again.
        let (remote_only, _) = subscribe(&engine, "demo/l/**", Locality::Remote);
        assert_eq!(
            heard(&counting),
            [true, false, true],
            "a listener on the key counts the session's own subscriber of any origin"
        );
        assert!(
            heard(&blind).is_empty(),
            "one that does not count the session's own hears nothing"
        );
        assert!(
            engine.write_filter_active(counting_filter),
            "the entity's filter counts only a subscriber its put reaches"
        );
        engine.undeclare_entity(remote_only);
        assert_eq!(
            heard(&counting),
            [true, false, true, false],
            "the listener is told the end of the session's own subscriber of any origin"
        );
    });
}

/// A write filter whose entity sends to its own session alone is opened by no peer's subscriber,
/// and its listener is told of none, as zenoh-pico's filter of that locality takes a target from
/// no peer (`vendor/zenoh-pico/src/net/filtering.c` @
/// `return ((peer == NULL) && ctx->allow_local) || ((peer != NULL) && ctx->allow_remote);`); the
/// session's own subscriber opens it and its listener is told. The CONTROL is the filter beside
/// it for every destination, which the router's subscriber opens. Turned red by an order that
/// asks the row to count the peers whatever its destination (`filter_row`).
#[test]
fn a_filter_for_the_sessions_own_alone_is_opened_by_no_peers_subscriber() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let filter = |destination: Locality| {
            engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/l/own",
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some("demo/l/own"),
                        aggregate: false,
                    }),
                    destination,
                    None,
                )
                .expect("a session with ids left declares")
                .id
        };
        let any = filter(Locality::Any);
        let own = filter(Locality::SessionLocal);
        let told = Arc::new(Mutex::new(Vec::new()));
        let into = told.clone();
        engine
            .declare_filter_matching_listener(
                own,
                wz_capi_port::MatchingSink::shared(move |matching| {
                    into.lock().unwrap().push(matching)
                }),
            )
            .expect("a session with rows left declares");
        router.send(Command::DeclareSubscriber(1, "demo/l/own"));
        sim.reads_until(
            &engine,
            "the router's subscriber to open the filter that counts it",
            || !engine.write_filter_active(any),
        );
        assert!(
            engine.write_filter_active(own),
            "no peer's subscriber opens it"
        );
        assert!(
            told.lock().unwrap().is_empty(),
            "its listener is told of none"
        );
        let (_, _) = subscribe(&engine, "demo/l/own", Locality::Any);
        assert!(
            !engine.write_filter_active(own),
            "the session's own subscriber opens it"
        );
        sim.reads_until(&engine, "the listener to be told", || {
            !told.lock().unwrap().is_empty()
        });
        assert_eq!(*told.lock().unwrap(), [true]);
    });
}

/// A put a subscriber's callback makes from inside itself on its own subscriber's key reaches it
/// again at once, from inside itself, as zenoh-pico's recursion does
/// (`session/subscription.c`, `_z_trigger_subscriptions_impl`): each nested put is handed out to
/// depth 3 before the one around it returns, and every other subscriber is handed each put once,
/// the innermost first. The CONTROL is each put's answer: it reached both subscribers.
#[test]
fn a_put_made_inside_a_callback_reaches_it_again_to_depth_three() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let handed = Arc::new(Mutex::new(Vec::<(usize, Vec<u8>)>::new()));
        let answers = Arc::new(Mutex::new(Vec::new()));
        let session = EngineHold::downgrade(&engine);
        let (into, said) = (handed.clone(), answers.clone());
        engine
            .declare_entity_on_wire(
                "demo/l/deep",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::SessionLocal,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let depth = sample.payload.first().copied().unwrap_or(0);
                        into.lock().unwrap().push((0, sample.payload.to_vec()));
                        if depth < 3 {
                            if let Some(engine) = session.upgrade() {
                                let sent = put_own(&engine, "demo/l/deep", &[depth + 1]);
                                said.lock().unwrap().push(sent);
                            }
                        }
                    }),
                ),
            )
            .expect("a session with ids left declares");
        let into = handed.clone();
        engine
            .declare_entity_on_wire(
                "demo/l/*",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::SessionLocal,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push((1, sample.payload.to_vec()));
                    }),
                ),
            )
            .expect("a session with ids left declares");

        assert_eq!(put_own(&engine, "demo/l/deep", &[0]), Ok(2));
        assert_eq!(
            *handed.lock().unwrap(),
            [
                (0, vec![0]),
                (0, vec![1]),
                (0, vec![2]),
                (0, vec![3]),
                (1, vec![3]),
                (1, vec![2]),
                (1, vec![1]),
                (1, vec![0]),
            ],
            "each nested put is handed out before the one around it goes on"
        );
        assert_eq!(*answers.lock().unwrap(), [Ok(2), Ok(2), Ok(2)]);
    });
}

/// A put a callback makes from inside itself that does not reach that callback's subscriber is
/// handed to the others inside the call, as zenoh-pico's is.
#[test]
fn a_put_made_inside_a_callback_reaches_the_other_subscribers_inside_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let handed = Arc::new(Mutex::new(Vec::<(usize, Vec<u8>)>::new()));
        let inner = Arc::new(Mutex::new(None));
        subscribe_putting(&engine, &handed, &inner, "demo/l/side");

        put_own(&engine, "demo/l/fan", b"outer").expect("the publish is accepted");
        assert_eq!(
            *inner.lock().unwrap(),
            Some(Ok(2)),
            "the inner put reached the two others"
        );
        let outer = b"outer".to_vec();
        let nested = b"inner".to_vec();
        assert_eq!(
            *handed.lock().unwrap(),
            [
                (0, outer.clone()),
                (1, nested.clone()),
                (2, nested),
                (1, outer.clone()),
                (2, outer)
            ],
            "the others are handed the inner put inside the first callback"
        );
    });
}

/// Three subscribers of the session's own, each recording what it is handed in `handed`: the
/// first on `demo/l/fan`, the other two on `demo/l/*`. The first, handed `outer`, puts `inner`
/// on `inner_key` from inside its callback and records the put's answer.
fn subscribe_putting(
    engine: &EngineHold<IpEngine>,
    handed: &Handed,
    inner: &InnerPut,
    inner_key: &'static str,
) {
    let session = EngineHold::downgrade(engine);
    for subscriber in 0..3usize {
        let handed = handed.clone();
        let inner = inner.clone();
        let key = if subscriber == 0 {
            "demo/l/fan"
        } else {
            "demo/l/*"
        };
        engine
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::SessionLocal,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        handed
                            .lock()
                            .unwrap()
                            .push((subscriber, sample.payload.to_vec()));
                        if subscriber == 0 && sample.payload == b"outer" {
                            if let Some(engine) = session.upgrade() {
                                let sent = put_own(&engine, inner_key, b"inner");
                                *inner.lock().unwrap() = Some(sent);
                            }
                        }
                    }),
                ),
            )
            .expect("a session with ids left declares");
    }
}

/// A put of `payload` on `key` for the session's own subscribers alone.
fn put_own(engine: &IpEngine, key: &str, payload: &[u8]) -> Result<usize, FanoutError> {
    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    engine.publish_on_wire_all(key, &WireKey::literal(), payload, &opts)
}

/// A session the world was handed, let go of as its thread unwinds from a panic its subscriber's
/// callback raised, is left and not closed, so the test ends with what the callback said: the call
/// the panic left begun is one the close of the session waits for. The CONTROL is the put's
/// unwind. Turned red by a drop that lets the engine's hold close the session (`HandedSession`'s
/// drop), where the test waits for good.
#[test]
fn a_handed_session_let_go_as_its_callback_unwinds_ends_the_test_with_what_it_said() {
    let unwound = std::panic::catch_unwind(|| {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::Held);
            let session = sim.hand(sim.open_delivering());
            session
                .declare_entity_on_wire(
                    "demo/unwinds",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {
                            panic!("the subscriber's own panic")
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            let _ = put_own(&session, "demo/unwinds", b"x");
        });
    });
    let said = unwound.expect_err("CONTROL: the callback's panic unwinds the put");
    let said = said.downcast_ref::<String>().map(String::as_str);
    assert!(
        said.is_some_and(|said| said.ends_with("the subscriber's own panic")),
        "the test ends with what the callback said: {said:?}"
    );
}

/// A panic that unwinds out of a subscriber's callback, where a caller catches it, ends every call
/// the put's pin began: the one that panicked and those left in the room for the subscribers after
/// it, none of which is made. A subscriber undeclared from inside the callback before it panicked is
/// let go of by the end of its call left in the room, a later put reaches the subscribers that
/// stand, and the close returns. The CONTROL is the put's unwind. Turned red by a hand-out that ends
/// a call only as its callback returns (`CallsLeft`'s drop in `engine/pinned.rs`), whose close waits
/// for good; the count of the calls running fails first.
#[test]
fn a_panic_inside_a_call_ends_the_calls_left_and_the_close_returns() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let weak = EngineHold::downgrade(&engine);
        let session = sim.hand(engine);
        let handed = Arc::new(Mutex::new(Vec::new()));
        let last: Arc<Mutex<Option<EntityRow>>> = Arc::default();
        let drops: [Arc<AtomicUsize>; 3] = Default::default();
        for (index, dropped) in drops.iter().enumerate() {
            let (handed, taken) = (handed.clone(), last.clone());
            let owned = Dropped(dropped.clone());
            let id = session
                .declare_entity_on_wire(
                    "demo/unwinds",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            let _owned = &owned;
                            handed.lock().unwrap().push(index);
                            let row = taken.lock().unwrap().take();
                            if let (Some(row), Some(engine)) = (row, weak.upgrade()) {
                                engine.undeclare_entity(row);
                                drop(engine);
                                panic!("the subscriber's own panic");
                            }
                        }),
                    ),
                )
                .expect("the session declares the subscriber")
                .id;
            if index == 2 {
                *last.lock().unwrap() = Some(id);
            }
        }

        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            put_own(&session, "demo/unwinds", b"x")
        }));
        assert!(
            unwound.is_err(),
            "CONTROL: the callback's panic unwinds the put"
        );
        assert_eq!(
            *handed.lock().unwrap(),
            [0],
            "no call left in the room is made"
        );
        let running = session.read_tables(|tables| {
            tables
                .entity_rows()
                .filter(|(_, row)| row.callback().running())
                .count()
        });
        assert_eq!(running, 0, "every call begun is ended");
        let dropped = || drops.each_ref().map(|count| count.load(Ordering::SeqCst));
        assert_eq!(
            dropped(),
            [0, 0, 1],
            "the subscriber undeclared inside the call goes with its last call"
        );

        assert_eq!(
            put_own(&session, "demo/unwinds", b"y"),
            Ok(2),
            "the session stands, its next put reaching both subscribers left"
        );
        assert_eq!(*handed.lock().unwrap(), [0, 0, 1]);
        drop(session);
        assert_eq!(dropped(), [1, 1, 1], "the close returned, every row let go");
    });
}

/// Counts its own drop: what the callback of a subscriber holds, to tell when it was let go of.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A callback that undeclares its own subscriber from inside a put's call of it does not wait for
/// itself: the undeclaration returns inside the call, and the row is let go of once the call has
/// returned, before the put does. A put after it reaches nothing; the CONTROL is the first put,
/// which reached the subscriber.
#[test]
fn a_callback_that_undeclares_its_own_subscriber_does_not_wait_for_itself() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let dropped = Arc::new(AtomicUsize::new(0));
        let calls = Arc::new(AtomicUsize::new(0));
        let own: Arc<Mutex<Option<EntityRow>>> = Arc::default();
        let guard = Dropped(dropped.clone());
        let session = EngineHold::downgrade(&engine);
        let id = engine
            .declare_entity_on_wire(
                "demo/self/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let (calls, own) = (Arc::clone(&calls), Arc::clone(&own));
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let _held = &guard;
                        calls.fetch_add(1, Ordering::SeqCst);
                        let id = own.lock().unwrap().take();
                        if let (Some(id), Some(engine)) = (id, session.upgrade()) {
                            engine.undeclare_entity(id);
                        }
                    })
                }),
            )
            .expect("declared")
            .id;
        *own.lock().unwrap() = Some(id);
        assert_eq!(
            put_own(&engine, "demo/self/a", b"v"),
            Ok(1),
            "CONTROL: the put reached the subscriber"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "let go of once its own call returned, before the put did"
        );
        assert_eq!(
            put_own(&engine, "demo/self/b", b"v"),
            Ok(0),
            "nothing is left to reach"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "let go of once");
    });
}

/// Records the thread its drop ran on: what the callback of a subscriber holds, to tell who let it
/// go.
struct DroppedOn(Arc<Mutex<Option<std::thread::ThreadId>>>);

impl Drop for DroppedOn {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = Some(std::thread::current().id());
    }
}

/// An undeclaration made from inside its own subscriber's call, in either form, returns inside
/// that call with the callback standing, and the callback is dropped once the call has returned,
/// by its end on the call's own thread, before the put that made it returns. The CONTROL is the
/// call itself: it ran, and the undeclaration inside it returned. Turned red by an undeclaration
/// that waits for its own thread's call (it never returns), or by a drop made while the call
/// that holds the callback still runs.
#[test]
fn an_undeclare_in_its_own_callback_returns_and_the_drop_follows_the_call() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let dropped_on: Arc<Mutex<Option<std::thread::ThreadId>>> = Arc::default();
        let seen_at_return: Arc<Mutex<Option<Option<std::thread::ThreadId>>>> = Arc::default();
        let own: Arc<Mutex<Option<EntityRow>>> = Arc::default();
        let guard = DroppedOn(Arc::clone(&dropped_on));
        let session = EngineHold::downgrade(&engine);
        let id = engine
            .declare_entity_on_wire(
                "demo/own/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let (own, seen, dropped_on) = (
                        Arc::clone(&own),
                        Arc::clone(&seen_at_return),
                        Arc::clone(&dropped_on),
                    );
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let _held = &guard;
                        let id = own.lock().unwrap().take();
                        if let (Some(id), Some(engine)) = (id, session.upgrade()) {
                            engine.undeclare_entity(id);
                            *seen.lock().unwrap() = Some(*dropped_on.lock().unwrap());
                        }
                    })
                }),
            )
            .expect("declared")
            .id;
        *own.lock().unwrap() = Some(id);
        assert_eq!(put_own(&engine, "demo/own/a", b"v"), Ok(1));
        assert_eq!(
            *seen_at_return.lock().unwrap(),
            Some(None),
            "CONTROL: the undeclaration returned inside its own call, the callback standing"
        );
        assert_eq!(
            *dropped_on.lock().unwrap(),
            Some(std::thread::current().id()),
            "dropped once the call returned, by its end on this thread, before the put returned"
        );
        assert_eq!(
            put_own(&engine, "demo/own/b", b"v"),
            Ok(0),
            "nothing is left to reach"
        );
    });
}

/// A subscriber a callback declares while a sample is handed out is handed the samples after it
/// and not that one: the rows a sample reaches are those the session's tables held when it was
/// taken, as zenoh-pico's delivery calls the subscriptions it took under its lock
/// (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_trigger_subscriptions_impl`). The
/// CONTROL is the next put, which reaches the new subscriber. Turned red by a delivery that looks
/// for the rows after a call in the tables as the call left them.
#[test]
fn a_subscriber_declared_inside_a_callback_is_handed_the_next_sample_and_not_that_one() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let (first, late) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let declared: Arc<Mutex<Option<EntityRow>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        engine
            .declare_entity_on_wire(
                "demo/snap/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let (first, late, declared) = (first.clone(), late.clone(), declared.clone());
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        first.fetch_add(1, Ordering::SeqCst);
                        let mut declared = declared.lock().unwrap();
                        if declared.is_some() {
                            return;
                        }
                        if let Some(engine) = session.upgrade() {
                            let late = late.clone();
                            let id = engine
                                .declare_entity_on_wire(
                                    "demo/snap/**",
                                    WireKey::literal(),
                                    None,
                                    wz_capi_port::ListenerAsk::subscriber(
                                        Locality::Any,
                                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                                            late.fetch_add(1, Ordering::SeqCst);
                                        }),
                                    ),
                                )
                                .expect("a callback declares a subscriber")
                                .id;
                            *declared = Some(id);
                        }
                    })
                }),
            )
            .expect("declared");
        assert_eq!(
            put_own(&engine, "demo/snap/a", b"v"),
            Ok(1),
            "the put reached the one subscriber there was"
        );
        assert!(
            declared.lock().unwrap().is_some(),
            "the callback declared the second"
        );
        assert_eq!(
            late.load(Ordering::SeqCst),
            0,
            "the subscriber declared inside the call was not handed that sample"
        );
        assert_eq!(
            put_own(&engine, "demo/snap/b", b"v"),
            Ok(2),
            "CONTROL: the next put reaches both"
        );
        assert_eq!(
            (first.load(Ordering::SeqCst), late.load(Ordering::SeqCst)),
            (2, 1)
        );
    });
}

/// A sample that reaches more subscribers than the room of one pin holds is handed to each of them
/// once, room after room, and a subscriber the first one's callback declares is not handed it: the
/// walk is fenced where its first room filled, so its later pins reach the rows the tables held
/// then, as zenoh-pico's delivery calls the subscriptions it listed under its lock however many
/// (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_trigger_subscriptions_impl`). The
/// CONTROL is the next put, which reaches the new subscriber. Turned red by a later pin that
/// reaches a row declared after the first room filled (the fence in `SessionTables::pin`), or one
/// that loses a row where a room ends.
#[test]
fn a_subscriber_declared_inside_the_first_rooms_call_is_not_handed_that_sample() {
    use wz_session_core::session_tables::PINNED_ROWS;

    const {
        assert!(
            PINNED_ROWS + 2 <= wz_session_core::caps::MAX_SUBSCRIPTIONS,
            "the subscribers the build holds pass a pin's room"
        );
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let (heard, late) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let declared = Arc::new(Mutex::new(false));
        let session = EngineHold::downgrade(&engine);
        let rows = PINNED_ROWS + 1;
        for index in 0..rows {
            let (heard, late, declared, session) =
                (heard.clone(), late.clone(), declared.clone(), session);
            engine
                .declare_entity_on_wire(
                    "demo/chunk/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            heard.fetch_add(1, Ordering::SeqCst);
                            let mut declared = declared.lock().unwrap();
                            if index != 0 || *declared {
                                return;
                            }
                            if let Some(engine) = session.upgrade() {
                                let late = late.clone();
                                engine
                                    .declare_entity_on_wire(
                                        "demo/chunk/**",
                                        WireKey::literal(),
                                        None,
                                        wz_capi_port::ListenerAsk::subscriber(
                                            Locality::Any,
                                            SubscriberSink::shared(move |_: &SampleRef<'_>| {
                                                late.fetch_add(1, Ordering::SeqCst);
                                            }),
                                        ),
                                    )
                                    .expect("a callback declares a subscriber");
                                *declared = true;
                            }
                        }),
                    ),
                )
                .expect("the build holds more subscribers than a pin's room");
        }
        assert_eq!(
            put_own(&engine, "demo/chunk/a", b"v"),
            Ok(rows),
            "the put reached every subscriber it found, past one room"
        );
        assert!(*declared.lock().unwrap(), "the first callback declared one");
        assert_eq!(
            (heard.load(Ordering::SeqCst), late.load(Ordering::SeqCst)),
            (rows, 0),
            "each found once, the one declared inside a call not at all"
        );
        assert_eq!(
            put_own(&engine, "demo/chunk/b", b"v"),
            Ok(rows + 1),
            "CONTROL: the next put reaches it"
        );
        assert_eq!(
            (heard.load(Ordering::SeqCst), late.load(Ordering::SeqCst)),
            (2 * rows, 1)
        );
    });
}

/// A subscriber a callback undeclares while a sample is handed out is still handed it, by its own
/// callback, when its turn comes: its row keeps its slot until that call ended, so a subscriber
/// the same callback declares does not take it, and the row is let go of once the call ended,
/// before the put returns. The put after reaches the first and the new subscriber alone. Turned
/// red by a slot given to a declaration while a call pinned on it is owed, where the new
/// subscriber's callback is called in the place of the undeclared one's.
#[test]
fn a_subscriber_undeclared_inside_a_callback_is_handed_that_sample_and_keeps_its_slot() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let (first, gone, late) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        );
        let dropped = Arc::new(AtomicUsize::new(0));
        let undeclared: Arc<Mutex<Option<EntityRow>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        engine
            .declare_entity_on_wire(
                "demo/slot/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let (first, late, undeclared) =
                        (first.clone(), late.clone(), undeclared.clone());
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        first.fetch_add(1, Ordering::SeqCst);
                        let Some(id) = undeclared.lock().unwrap().take() else {
                            return;
                        };
                        if let Some(engine) = session.upgrade() {
                            engine.undeclare_entity(id);
                            let late = late.clone();
                            engine
                                .declare_entity_on_wire(
                                    "demo/slot/**",
                                    WireKey::literal(),
                                    None,
                                    wz_capi_port::ListenerAsk::subscriber(
                                        Locality::Any,
                                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                                            late.fetch_add(1, Ordering::SeqCst);
                                        }),
                                    ),
                                )
                                .expect("a callback declares a subscriber");
                        }
                    })
                }),
            )
            .expect("declared");
        let guard = Dropped(dropped.clone());
        let id = engine
            .declare_entity_on_wire(
                "demo/slot/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let gone = gone.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let _held = &guard;
                        gone.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("declared")
            .id;
        *undeclared.lock().unwrap() = Some(id);
        assert_eq!(
            put_own(&engine, "demo/slot/a", b"v"),
            Ok(2),
            "the put reached both subscribers it found"
        );
        assert_eq!(
            (
                first.load(Ordering::SeqCst),
                gone.load(Ordering::SeqCst),
                late.load(Ordering::SeqCst)
            ),
            (1, 1, 0),
            "the undeclared subscriber's own callback was handed the sample, the new one's was not"
        );
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the undeclared subscriber was let go of once its call ended, before the put returned"
        );
        assert_eq!(
            put_own(&engine, "demo/slot/b", b"v"),
            Ok(2),
            "CONTROL: the next put reaches the first and the new subscriber"
        );
        assert_eq!(
            (
                first.load(Ordering::SeqCst),
                gone.load(Ordering::SeqCst),
                late.load(Ordering::SeqCst)
            ),
            (2, 1, 1)
        );
    });
}

/// A put to the session's own subscribers takes the session's lock as often for three subscribers
/// as for one: every row a sample reaches is pinned in the one hold that reads it, and the calls
/// after it take the lock no more. Turned red by a delivery that takes the lock again after each
/// call to find the next row.
#[test]
fn a_put_takes_the_session_as_often_for_three_subscribers_as_for_one() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let (_, one) = subscribe(&engine, "demo/takes/one", Locality::Any);
        let three: Vec<Arc<AtomicUsize>> = (0..3)
            .map(|_| subscribe(&engine, "demo/takes/three", Locality::Any).1)
            .collect();
        let takes = || engine.takes.core.load(Ordering::SeqCst);
        let before = takes();
        assert_eq!(
            put_own(&engine, "demo/takes/one", b"v"),
            Ok(1),
            "CONTROL: one subscriber reached"
        );
        let for_one = takes() - before;
        let before = takes();
        assert_eq!(
            put_own(&engine, "demo/takes/three", b"v"),
            Ok(3),
            "CONTROL: three subscribers reached"
        );
        let for_three = takes() - before;
        assert_eq!(one.load(Ordering::SeqCst), 1);
        assert!(three.iter().all(|count| count.load(Ordering::SeqCst) == 1));
        assert_eq!(
            for_three, for_one,
            "the subscribers a put reaches add no take of the session"
        );
    });
}

/// A callback that closes its session leaves the subscribers after its own unhanded, though every
/// row the sample reaches was pinned before the first call: no callback runs after the close. The
/// CONTROL is the first subscriber, which ran. Turned red by a delivery that makes the calls it
/// pinned without asking whether the session is still open.
#[test]
fn a_callback_that_closes_its_session_leaves_the_subscribers_after_it_unhanded() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_capi_port::SessionDrive;

        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let closing = Arc::new(AtomicUsize::new(0));
        let session = EngineHold::downgrade(&engine);
        engine
            .declare_entity_on_wire(
                "demo/close/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let closing = closing.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        closing.fetch_add(1, Ordering::SeqCst);
                        if let Some(engine) = session.upgrade() {
                            SessionDrive::close(&*engine);
                        }
                    })
                }),
            )
            .expect("declared");
        let (_, after) = subscribe(&engine, "demo/close/**", Locality::Any);
        assert_eq!(
            put_own(&engine, "demo/close/a", b"v"),
            Ok(1),
            "the put handed the one subscriber before the close"
        );
        assert_eq!(
            closing.load(Ordering::SeqCst),
            1,
            "CONTROL: the first subscriber ran and closed the session"
        );
        assert_eq!(
            after.load(Ordering::SeqCst),
            0,
            "no callback after the close"
        );
    });
}

/// A Push the router sends, read where its frame lies, and a put of the session's own, the sample
/// held in the put's frame, reach the same subscribers in one order, the table's: each sample is
/// handed by the subscribers' one hand-out, as zenoh-pico's `_z_trigger_subscriptions_impl` hands
/// a sample of either source. The CONTROL is the Push, handed to every subscriber in the order they
/// were declared. Turned red by a source that hands its sample by a body of its own (the count of
/// the one hand-out's calls short of the callbacks run) or in another order.
#[test]
fn a_held_and_a_lent_push_reach_the_same_callbacks_in_one_order() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        const SUBSCRIBERS: usize = 3;
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let handed: Handed = Arc::default();
        for index in 0..SUBSCRIBERS {
            let into = handed.clone();
            engine
                .declare_entity_on_wire(
                    "demo/both/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push((index, sample.payload.to_vec()));
                        }),
                    ),
                )
                .expect("a session with ids left declares");
        }
        sim.reads_until(&engine, "the router to hold the subscribers", || {
            router.seen(|s| s.declares) >= SUBSCRIBERS
        });
        let calls = engine.takes.pinned_calls.load(Ordering::SeqCst);
        router.send(Command::Push("demo/both/lent", b"lent"));
        sim.reads_until(&engine, "the Push at every subscriber", || {
            handed.lock().unwrap().len() >= SUBSCRIBERS
        });
        let own = PublishOptions::put().with_locality(Locality::SessionLocal);
        engine
            .publish_on_wire_all("demo/both/held", &WireKey::literal(), b"held", &own)
            .expect("the publish is accepted");
        let expected: Vec<(usize, Vec<u8>)> = [b"lent".as_slice(), b"held".as_slice()]
            .into_iter()
            .flat_map(|payload| (0..SUBSCRIBERS).map(move |index| (index, payload.to_vec())))
            .collect();
        assert_eq!(
            *handed.lock().unwrap(),
            expected,
            "each sample handed to every subscriber in the order they were declared"
        );
        assert_eq!(
            engine.takes.pinned_calls.load(Ordering::SeqCst) - calls,
            2 * SUBSCRIBERS,
            "every callback of both samples run by the subscribers' one hand-out"
        );
    });
}

/// A buffer of shared memory put to the session's own subscribers is handed to them as the buffer:
/// a subscriber that keeps the payload holds a share of it, which goes back with the subscriber's
/// drop. The CONTROL is the buffer's bytes put as bytes, which the subscriber keeps a copy of and
/// the owner then holds the buffer alone. Turned red by a local leg that hands a buffer's bytes
/// (the owner holds it alone while the subscriber keeps them), or one whose share outlives the
/// subscriber's drop.
#[cfg(feature = "transport-shm")]
#[test]
fn a_buffer_put_to_the_sessions_own_subscriber_is_handed_as_the_buffer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_session_core::link::RxBytes;
        use wz_shm_host::shm_buffer::IssuedBuffer;
        /// What the subscriber kept of each sample: its bytes, and the share of a buffer it took.
        type Kept = Mutex<Vec<(Vec<u8>, Option<RxBytes>)>>;

        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let kept: Arc<Kept> = Arc::default();
        let into = kept.clone();
        engine
            .declare_entity_on_wire(
                "demo/shm/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::SessionLocal,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock()
                            .unwrap()
                            .push((sample.payload.to_vec(), sample.payload_shared_owned()));
                    }),
                ),
            )
            .expect("a session with ids left declares");
        let mut issued = IssuedBuffer::alloc(3).expect("the host gives a buffer");
        issued.write(b"own");
        let issued = Arc::new(issued);
        let own = PublishOptions::put().with_locality(Locality::SessionLocal);
        let heard = |kept: &Kept| -> Vec<Vec<u8>> {
            kept.lock()
                .unwrap()
                .iter()
                .map(|(bytes, _)| bytes.clone())
                .collect()
        };

        engine
            .publish_shm_on_wire_all(
                "demo/shm/a",
                &WireKey::literal(),
                issued.send_handle(),
                &own,
            )
            .expect("the publish is accepted");
        assert_eq!(heard(&kept), [b"own".to_vec()]);
        assert!(
            !issued.is_unique(),
            "the subscriber that keeps the payload holds a share of the buffer"
        );
        kept.lock().unwrap().clear();
        assert!(issued.is_unique(), "the share goes back with its drop");

        engine
            .publish_on_wire_all("demo/shm/a", &WireKey::literal(), issued.bytes(), &own)
            .expect("the publish is accepted");
        assert_eq!(heard(&kept), [b"own".to_vec()]);
        assert!(
            issued.is_unique(),
            "CONTROL: the bytes put as bytes are kept as a copy"
        );
    });
}

/// A buffer its owner gave up, put to the session's own subscriber, is that subscriber's one
/// holder while it is called, as upstream hands the last of its own subscribers the put's own
/// payload (`zenoh/src/api/session.rs` @ `if let Some((cb, key_expr)) = last {`); the CONTROL is
/// a buffer its owner still holds, which is not. The one call of each put says it is the last that
/// reads the payload. Turned red by a leg to the session's own subscribers called while the put still
/// holds its handle of the buffer, or one that says nothing of its last call.
#[cfg(feature = "transport-shm")]
#[test]
fn a_buffer_given_up_is_its_own_subscribers_one_holder() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_session_core::sink::LastCall;
        use wz_shm_host::shm_buffer::IssuedBuffer;

        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        let alone: Arc<Mutex<Vec<(bool, LastCall)>>> = Arc::default();
        let into = alone.clone();
        engine
            .declare_entity_on_wire(
                "demo/shm/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::SessionLocal,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let unique = sample
                            .payload_shared
                            .and_then(|bytes| bytes.shm_chunk().map(|view| view.is_unique()))
                            .unwrap_or(false);
                        into.lock().unwrap().push((unique, sample.last_call));
                    }),
                ),
            )
            .expect("a session with ids left declares");
        let buffer = || {
            let mut issued = IssuedBuffer::alloc(3).expect("the host gives a buffer");
            issued.write(b"own");
            Arc::new(issued)
        };
        let own = PublishOptions::put().with_locality(Locality::SessionLocal);

        engine
            .publish_shm_on_wire_all(
                "demo/shm/a",
                &WireKey::literal(),
                IssuedBuffer::into_send_handle(buffer()),
                &own,
            )
            .expect("the publish is accepted");
        let kept = buffer();
        engine
            .publish_shm_on_wire_all("demo/shm/a", &WireKey::literal(), kept.send_handle(), &own)
            .expect("the publish is accepted");
        assert_eq!(
            *alone.lock().unwrap(),
            [(true, LastCall::Now), (false, LastCall::Now)],
            "the one holder of a buffer given up; CONTROL: not of one its owner holds"
        );
        drop(kept);
    });
}

/// A publisher's reach changed under its write filter (`Session::reach_write_filter`) moves what
/// the filter counts and tells its listener, and a put is judged by the reach it states whatever
/// the row keeps: a filter for the peers alone, with no peer declaring and the session's own
/// subscriber beside it, holds back; changed to every destination it is opened by that subscriber,
/// and its listener is told the match; a plain put made with the reach before is still held back,
/// one made with the new reach is not; changed back, it holds back again and the listener is told.
/// A filter the session does not hold is passed over. CONTROL: the plain put of the reach before,
/// held back before the change. Turned red by a change that leaves the row's counts as they were,
/// tells no listener, or a put judged by the row's reach rather than its own.
#[test]
fn a_reach_changed_under_a_filter_moves_its_count_and_a_put_goes_by_its_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stream_stand_in();
        let engine = sim.open_delivering_on(super::sim::SESSION_HOST, sim.stream_config());
        let filter = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/l/r",
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some("demo/l/r"),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        let told = Arc::new(Mutex::new(Vec::new()));
        let into = told.clone();
        engine
            .declare_filter_matching_listener(
                filter,
                wz_capi_port::MatchingSink::shared(move |matching| {
                    into.lock().unwrap().push(matching)
                }),
            )
            .expect("a session with rows left declares");
        let (_, heard) = subscribe(&engine, "demo/l/**", Locality::Any);
        let params = |destination| {
            PublishOptions::put()
                .with_locality(destination)
                .plain_put_params()
                .expect("a plain put")
        };
        let remote = params(Locality::Remote);
        // The router ended its answer to the filter's Interest.
        sim.rest(&engine);
        assert!(
            engine.write_filter_active(filter),
            "for the peers alone, none declares"
        );
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &remote),
            wz_capi_port::FilteredPut::Suppressed,
            "CONTROL: held back by the reach the filter was declared with"
        );

        engine.reach_write_filter(filter, Locality::Any);
        assert!(
            !engine.write_filter_active(filter),
            "the session's own subscriber opens it"
        );
        sim.reads_until(&engine, "the listener to be told the match", || {
            told.lock().unwrap().last() == Some(&true)
        });
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &remote),
            wz_capi_port::FilteredPut::Suppressed,
            "a put made with the reach before is judged by it"
        );
        assert_ne!(
            engine.put_plain_filtered(filter, b"v", &params(Locality::Any)),
            wz_capi_port::FilteredPut::Suppressed,
            "a put made with the new reach goes"
        );
        assert_eq!(
            heard.load(Ordering::SeqCst),
            0,
            "a plain put hands nothing to the session"
        );

        engine.reach_write_filter(filter, Locality::Remote);
        assert!(engine.write_filter_active(filter), "changed back");
        sim.reads_until(&engine, "the listener to be told the end", || {
            told.lock().unwrap().last() == Some(&false)
        });
        engine.undeclare_write_filter(filter);
        engine.reach_write_filter(filter, Locality::Any);
        assert!(
            !engine.write_filter_addressed(filter),
            "a filter gone is no one's"
        );
    });
}

/// A change of what a write filter's entity sends with is made under one hold of the session
/// (`Session::change_write_filter`): the plain way it withdraws there is gone for the bare put
/// after it, the reach it answers moves what the filter counts and is told to its listener, and
/// each change takes the session once, but for a telling it owes. A filter the session does not hold is
/// passed over, its change not made. CONTROL: the bare put before the change, its filter lifted,
/// goes the plain way the row kept. Turned red by a change that takes the session for each of its steps, a plain way
/// left kept, or a reach not counted.
#[test]
fn a_filter_is_changed_under_one_hold_of_the_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let filter = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/l/h",
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some("demo/l/h"),
                    aggregate: false,
                }),
                Locality::Any,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        let told = Arc::new(Mutex::new(Vec::new()));
        let into = told.clone();
        engine
            .declare_filter_matching_listener(
                filter,
                wz_capi_port::MatchingSink::shared(move |matching| {
                    into.lock().unwrap().push(matching)
                }),
            )
            .expect("a session with rows left declares");
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        engine.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                WireKey::literal().declared(),
            )),
        );
        // Lifted, the filter holds no write back, so a bare put goes as its row's way says.
        assert!(engine.lift_write_filter(filter), "lifted");
        let bare = wz_capi_port::FilteredWrite::Bare(
            crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
                &params,
            )),
            wz_session_core::publish_options::WriteOwn::NONE,
        );
        assert!(
            matches!(engine.put_as_door(filter, b"v", bare), FilteredPut::Sent(_)),
            "CONTROL: the plain way the row keeps"
        );
        let takes = || engine.takes.core.load(Ordering::SeqCst);

        let before = takes();
        let answer = engine.change_write_filter(filter, |held| {
            assert!(!held.addressed(), "declared for no one node");
            #[cfg(feature = "filter-room")]
            {
                assert_eq!(held.room(), None, "none before it is asked");
                let room = held.keep_room(8).expect("a session with room");
                assert_eq!(held.room(), Some(room), "kept under the same hold");
            }
            held.withdraw_plain();
            (7, None)
        });
        assert_eq!(answer, Some(7));
        assert_eq!(takes() - before, 1, "one hold for every step");
        assert_eq!(
            engine.put_as_door(filter, b"v", bare),
            FilteredPut::NotPlain,
            "withdrawn: no plain way is left"
        );

        // The session's own subscriber opens the filter for every destination.
        let (_, _heard) = subscribe(&engine, "demo/l/**", Locality::Any);
        sim.reads_until(&engine, "the listener to be told the match", || {
            told.lock().unwrap().last() == Some(&true)
        });

        assert_eq!(
            engine.change_write_filter(filter, |_| ((), Some(Locality::Remote))),
            Some(())
        );
        assert!(
            engine.write_filter_active(filter),
            "for the peers alone, none declares"
        );
        sim.reads_until(&engine, "the listener to be told the end", || {
            told.lock().unwrap().last() == Some(&false)
        });
        // A reach that moves no verdict owes no telling: the change and its reach are one hold.
        let before = takes();
        assert_eq!(
            engine.change_write_filter(filter, |_| ((), Some(Locality::Remote))),
            Some(())
        );
        assert_eq!(takes() - before, 1, "the reach under the change's hold");

        engine.undeclare_write_filter(filter);
        let made = core::cell::Cell::new(false);
        assert_eq!(
            engine.change_write_filter(filter, |_| {
                made.set(true);
                ((), None)
            }),
            None,
            "a filter gone"
        );
        assert!(!made.get(), "its change not made");
    });
}

/// What one thread ends while another thread's call of a callback runs, every schedule of the two
/// run by the model checker: a wait nothing ends is a deadlock, which the checker reports with the
/// schedule that led there.
#[cfg(all(feature = "threads", feature = "model"))]
mod searches {
    use super::super::sim::every_schedule;
    use super::*;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::atomic::AtomicBool;
    use wz_host_sync::model::{scope, switch_point};
    use wz_host_sync::Parker;

    /// Where the second session of a test runs, and where its stand-in accepts.
    const OTHER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));
    const OTHER_STAND_IN_AT: SocketAddr =
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

    /// An undeclaration made on a thread no call of the session runs on, while a put's call of the
    /// subscriber's callback runs on another, returns only once that call has returned and the
    /// callback was let go of, which it does itself: the call that ends last wakes it and leaves the
    /// row to it, as zenoh-pico's undeclare waits on its row's sync group (P11). The CONTROL is the
    /// put, which reaches the subscriber once, and reaches none after. Turned red by an undeclaration
    /// that returns before the drop, by a last call that lets the joined row go itself (the drop then
    /// runs on the put's thread), and, as a deadlock, by a joined row's last call that tells no waiter
    /// (`CallEnd::Joined` handled as `CallEnd::Running`).
    #[test]
    fn an_undeclare_waits_for_the_running_call_and_drops_the_callback_itself() {
        every_schedule(|sim| {
            let _router = sim.stand_in(CatchAll::Held);
            let engine = sim.open_delivering();
            let dropped_on: Arc<Mutex<Option<std::thread::ThreadId>>> = Arc::default();
            let (entered, ended) = (Arc::new(Parker::new()), Arc::new(AtomicBool::new(false)));
            let sink = {
                let guard = DroppedOn(Arc::clone(&dropped_on));
                let (entered, ended) = (entered.clone(), ended.clone());
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    let _held = &guard;
                    entered.unpark();
                    switch_point();
                    ended.store(true, Ordering::SeqCst);
                })
            };
            let id = engine
                .declare_entity_on_wire(
                    "demo/wait/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("declared")
                .id;
            scope(|threads| {
                let undeclaring = threads.spawn(|| {
                    entered.park();
                    engine.undeclare_entity(id);
                    let at_return = (ended.load(Ordering::SeqCst), *dropped_on.lock().unwrap());
                    (at_return, std::thread::current().id())
                });
                assert_eq!(
                    put_own(&engine, "demo/wait/a", b"v"),
                    Ok(1),
                    "CONTROL: the put reached the subscriber once"
                );
                let ((call_ended, dropped_at_return), undeclarer) = undeclaring.join();
                assert!(call_ended, "the undeclaration waits while the call runs");
                assert_eq!(
                    dropped_at_return,
                    Some(undeclarer),
                    "the undeclaration dropped the callback itself, before it returned"
                );
            });
            assert_eq!(
                put_own(&engine, "demo/wait/b", b"v"),
                Ok(0),
                "the row went with its undeclaration"
            );
        });
    }

    /// A column's let-go deferred behind a delivery in flight on another thread is joined by the
    /// engine's join of its let-goes (`wz_capi_port::SessionApi::join_let_gos`), made as a teardown
    /// makes it after its retractions: it returns once the delivery returned and the let-go ran where
    /// it did. The CONTROL is a schedule in which the undeclaration of the column's row returned with
    /// the let-go deferred. Turned red by a join that counts no deferred let-go (`Deliveries::defer`
    /// owing nothing), or by `join_let_gos` left to the port's answer.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_join_of_the_let_goes_waits_for_one_deferred_behind_a_delivery_on_another_thread() {
        let deferred = Arc::new(AtomicBool::new(false));
        let seen_deferred = deferred.clone();
        every_schedule(move |sim| {
            let _router = sim.stand_in(CatchAll::Held);
            let engine = sim.open_delivering();
            let (entered, ended) = (Arc::new(Parker::new()), Arc::new(AtomicBool::new(false)));
            let sink = {
                let (entered, ended) = (entered.clone(), ended.clone());
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    entered.unpark();
                    switch_point();
                    ended.store(true, Ordering::SeqCst);
                })
            };
            engine
                .declare_entity_on_wire(
                    "demo/deferred/held/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("declared");
            let row = engine
                .declare_entity_on_wire(
                    "demo/deferred/column",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("declared")
                .id;
            let (life, runs) = super::super::column::counted_life();
            // SAFETY: the machine and the life are leaked.
            unsafe { engine.attach_column(row, super::super::column::leaked_column(), life) }
                .expect("a subscriber of the session holds a column");
            scope(|threads| {
                let joining = threads.spawn(|| {
                    entered.park();
                    engine.undeclare_entity(row);
                    if runs.load(Ordering::SeqCst) == 0 {
                        seen_deferred.store(true, Ordering::SeqCst);
                    }
                    engine.join_let_gos();
                    (ended.load(Ordering::SeqCst), runs.load(Ordering::SeqCst))
                });
                assert_eq!(
                    put_own(&engine, "demo/deferred/held/a", b"v"),
                    Ok(1),
                    "the put reached the held subscriber once"
                );
                assert_eq!(
                    joining.join(),
                    (true, 1),
                    "the delivery returned and the let-go ran before the join returned"
                );
            });
            wz_capi_port::SessionDrive::close(&*engine);
        });
        assert!(
            deferred.load(Ordering::SeqCst),
            "CONTROL: in some schedule the let-go waited behind the delivery in flight"
        );
    }

    /// An undeclare made inside a subscriber callback of another session waits for the subscriber's
    /// call on another thread to end, and returns with the callback let go of (P11): a thread
    /// delivering for one session is no delivery of another. Turned red by one delivery mark for
    /// every engine, or an undeclare that skips its wait inside any callback.
    #[test]
    fn an_undeclare_inside_another_sessions_callback_waits_for_the_call() {
        every_schedule(|sim| {
            let _router = sim.stand_in(CatchAll::Held);
            let _other_router = sim.stand_in_as(OTHER_STAND_IN_AT, 0xc4, CatchAll::Held);
            let one = sim.open_delivering();
            let other = sim.open_delivering_on(
                OTHER_HOST,
                sim.config().dial(vec![format!("udp/{OTHER_STAND_IN_AT}")]),
            );
            let dropped = Arc::new(AtomicUsize::new(0));
            let (entered, ended) = (Arc::new(Parker::new()), Arc::new(AtomicBool::new(false)));
            let sink = {
                let guard = Dropped(dropped.clone());
                let (entered, ended) = (entered.clone(), ended.clone());
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    let _held = &guard;
                    entered.unpark();
                    switch_point();
                    ended.store(true, Ordering::SeqCst);
                })
            };
            let id = one
                .declare_entity_on_wire(
                    "demo/across/sub",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("declared")
                .id;

            let undeclared: Arc<Mutex<Option<(bool, usize)>>> = Arc::default();
            let session = EngineHold::downgrade(&one);
            let into = undeclared.clone();
            other
                .declare_entity_on_wire(
                    "demo/across/other",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            if let Some(engine) = session.upgrade() {
                                engine.undeclare_entity(id);
                                let at_return =
                                    (ended.load(Ordering::SeqCst), dropped.load(Ordering::SeqCst));
                                *into.lock().unwrap() = Some(at_return);
                            }
                        }),
                    ),
                )
                .expect("declared");
            scope(|threads| {
                let putting = threads.spawn(|| {
                    entered.park();
                    put_own(&other, "demo/across/other", b"v")
                });
                assert_eq!(
                    put_own(&one, "demo/across/sub", b"v"),
                    Ok(1),
                    "the put reached the subscriber once"
                );
                assert_eq!(
                    putting.join(),
                    Ok(1),
                    "CONTROL: the other session's subscriber was reached"
                );
            });
            assert_eq!(
                undeclared.lock().unwrap().take(),
                Some((true, 1)),
                "the undeclare returned after the call it retracts, its callback let go of"
            );
        });
    }
}
