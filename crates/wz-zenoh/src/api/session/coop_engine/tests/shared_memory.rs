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
// derivative and a modified one: what is here are this crate's own tests of
// shared memory between two sessions of the cooperative engine;
// upstream has no file of them, and none of them is upstream's.

//! Shared memory between two sessions of the cooperative engine: what each end reads as a buffer of
//! shared memory and what as its bytes. The sessions meet in the simulated world
//! (`crate::api::sim_world`); the segments are the host's, and the watchdog that gives up on a buffer its
//! holders stopped confirming, which counts on the host's clock, watches none of the world's.

use std::sync::{mpsc, Arc, Mutex};

use zenoh_core::Wait;
use zenoh_shm::api::client_storage::ShmClientStorage;
use zenoh_shm::api::protocol_implementations::posix::posix_shm_provider_backend::PosixShmProviderBackend;
use zenoh_shm::api::provider::shm_provider::{ShmProvider, ShmProviderBuilder};

use super::two_peers::told;
use crate::api::bytes::ZBytes;
use crate::api::config::Config;
use crate::api::sim_world::{Node, World};
use crate::net::runtime::ShmProviderState;

/// A payload as a receiver tells it: its bytes, and whether it is shared memory.
type Told = (Vec<u8>, bool);

fn seen(payload: &ZBytes) -> Told {
    (payload.to_bytes().into_owned(), payload.as_shm().is_some())
}

/// A listening session and one that dialled it, in a world at rest, both with shared memory
/// `enabled` and copying a large message as `optimization`, the members of
/// `transport/shared_memory/transport_optimization`, says, each with its provider made; the listener
/// reads through clients the application gave it.
struct Linked {
    world: Arc<World>,
    listener: Node,
    dialler: Node,
    /// The program's provider, whose buffers are over when it is dropped.
    provider: ShmProvider<PosixShmProviderBackend>,
}

impl Linked {
    fn over(enabled: bool, optimization: &str) -> Self {
        let world = World::new();
        let stated = |end: &str| {
            Config::from_json5(&format!(
                r#"{{ mode: "peer", {end}: {{ endpoints: ["{}"] }},
                      transport: {{ shared_memory: {{ enabled: {enabled},
                          transport_optimization: {{ {optimization} }} }} }} }}"#,
                World::locator(0)
            ))
            .expect("a configuration zenoh reads")
        };
        let clients = Arc::new(
            ShmClientStorage::builder()
                .with_default_client_set()
                .build(),
        );
        let listener = world
            .open_by(stated("listen"), |open| open.with_shm_clients(clients))
            .expect("the listening peer opens");
        let dialler = world.open(stated("connect"));
        let dialler = dialler.expect("the dialling peer opens");
        for session in [&listener, &dialler] {
            if let Some(provider) = &session.0.shm_provider {
                let made = provider.made_here();
                assert!(matches!(made, ShmProviderState::Ready(_)), "{made:?}");
            }
        }
        world.turns_to_rest();
        assert_eq!(world.streams(), (1, 1), "the two peers hold one stream");
        Self {
            world,
            listener,
            dialler,
            provider: World::shm_provider(1 << 16),
        }
    }

    /// `body` in a buffer of shared memory of the program's provider.
    fn in_shm(&self, body: &[u8]) -> ZBytes {
        let mut buffer = self.provider.alloc(body.len()).wait().expect("a buffer");
        buffer.copy_from_slice(body);
        ZBytes::from(buffer)
    }

    /// Put `payload` on `key` from `from`, and what the one subscriber of `to`, and one of
    /// `from` itself, is each handed.
    fn put(&self, from: &Node, to: &Node, key: &str, payload: ZBytes) -> [Vec<Told>; 2] {
        let [(_remote, heard), (_own, own_heard)] = [to, from].map(|of| telling(of, key));
        self.world.turns_to_rest();
        from.put(key, payload).wait().expect("puts");
        self.world.turns_to_rest();
        [told(&heard), told(&own_heard)]
    }

    /// Ask for `key` from `asker` with `value`, which a queryable of `answerer` answers with
    /// `answer`: what the queryable was told, and what the asker was given.
    fn get(
        &self,
        asker: &Node,
        answerer: &Node,
        key: &'static str,
        value: ZBytes,
        answer: ZBytes,
    ) -> (Vec<Told>, Vec<Told>) {
        let (teller, values) = mpsc::channel();
        let teller = Mutex::new(teller);
        let _queryable = answerer
            .declare_queryable(key)
            .callback(move |query| {
                let value = query.payload().map_or((Vec::new(), false), seen);
                let _ = teller.lock().unwrap().send(value);
                query.reply(key, answer.clone()).wait().expect("replies");
            })
            .wait()
            .expect("declares");
        self.world.turns_to_rest();
        let replies = asker.get(key).payload(value).wait().expect("asks");
        self.world.turns_to_rest();
        let given = replies
            .try_iter()
            .map(|reply| seen(reply.result().expect("a sample, not an error").payload()))
            .collect();
        (told(&values), given)
    }
}

/// A subscriber of `session` on `key` that tells what it is handed, and the receiver it tells.
fn telling(
    session: &crate::Session,
    key: &str,
) -> (crate::pubsub::Subscriber<()>, mpsc::Receiver<Told>) {
    let (teller, heard) = mpsc::channel();
    let teller = Mutex::new(teller);
    let subscriber = session
        .declare_subscriber(key.to_owned())
        .callback(move |sample| {
            let _ = teller.lock().unwrap().send(seen(sample.payload()));
        })
        .wait()
        .expect("declares");
    (subscriber, heard)
}

/// What a callback finds of a payload it is handed: `Writable` shared memory that it may write as it
/// holds it alone, `ReadOnly` of a buffer another holds a reference of, `HeldBeside` where the slice
/// itself is held by another, so not even its kind is told by `as_shm_mut`, and `Bytes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Found {
    Writable,
    ReadOnly,
    HeldBeside,
    Bytes,
}

fn found(payload: &mut ZBytes) -> Found {
    if payload.as_shm().is_none() {
        return Found::Bytes;
    }
    payload.as_shm_mut().map_or(Found::HeldBeside, |shm| {
        <&mut zenoh_shm::api::buffer::zshmmut::zshmmut>::try_from(shm)
            .map_or(Found::ReadOnly, |_| Found::Writable)
    })
}

/// A subscriber of `session` on `key` that tells what it finds of each payload while its callback runs.
fn finding(
    session: &crate::Session,
    key: &str,
) -> (crate::pubsub::Subscriber<()>, mpsc::Receiver<Found>) {
    let (teller, heard) = mpsc::channel();
    let teller = Mutex::new(teller);
    let subscriber = session
        .declare_subscriber(key.to_owned())
        .callback(move |mut sample| {
            let _ = teller.lock().unwrap().send(found(sample.payload_mut()));
        })
        .wait()
        .expect("declares");
    (subscriber, heard)
}

/// A plain payload of `size` bytes.
fn plain(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

/// The document's threshold at which a large plain message is copied here.
const THRESHOLD: &str = "message_size_threshold: 1024";

/// The watchdog of the process watches no buffer of a world's: neither those a session of it sends
/// from its own provider nor those of a provider the world gives a test. Turned red by a session of
/// a world, or a provider of its, left to the host's clock.
#[test]
fn no_provider_of_a_world_is_watched_by_the_hosts_clock() {
    let linked = Linked::over(true, "");
    assert!(!linked.provider.is_watched(), "the test's own");
    for session in [&linked.listener, &linked.dialler] {
        let provider = session.get_shm_provider().into_option();
        assert!(!provider.expect("it is made").is_watched(), "a session's");
    }
}

/// A buffer of a provider the test makes itself, which the watchdog watches, is refused on the thread
/// of a world while the world stands, and not before it is made or after it ends (the CONTROLs).
/// Turned red by a world that holds no thread, with which such a buffer's receiver reads it or not by
/// the host's clock.
#[test]
#[should_panic(expected = "is taken on a simulated world's thread")]
fn a_buffer_the_watchdog_watches_is_refused_on_a_worlds_thread() {
    let provider = ShmProviderBuilder::default_backend(1usize << 12).wait();
    let provider = provider.expect("a provider");
    let take = || drop(provider.alloc(64usize).wait().expect("a buffer"));
    take();
    drop(World::new());
    take();
    let _world = World::new();
    take();
}

/// A get whose value is a buffer of shared memory reaches the queryable of the other session as one,
/// and the reply it answers with in a buffer reaches the getter as one, each way across the link, the
/// listener reading through the clients it was opened with. Turned red by an open that refuses or drops
/// shared memory, a value or a reply read back as bytes, or a reader over the application's clients that
/// lists protocols it does not map.
#[test]
fn a_value_and_a_reply_in_shared_memory_cross_the_link_as_shared_memory() {
    const VALUE: &[u8] = b"a value in shared memory";
    const REPLY: &[u8] = b"a reply in shared memory";
    let linked = Linked::over(true, "");
    for (who, asker, answerer, key) in [
        (
            "the dialler",
            &linked.dialler,
            &linked.listener,
            "lab/shm/in",
        ),
        (
            "the listener",
            &linked.listener,
            &linked.dialler,
            "lab/shm/out",
        ),
    ] {
        let (value, reply) = linked.get(
            asker,
            answerer,
            key,
            linked.in_shm(VALUE),
            linked.in_shm(REPLY),
        );
        assert_eq!(
            value,
            [(VALUE.to_vec(), true)],
            "the value {who} asked with"
        );
        assert_eq!(reply, [(REPLY.to_vec(), true)], "the reply {who} was given");
    }
}

/// A put whose payload is a buffer of shared memory reaches the subscriber of the other session as one,
/// each way across the link, and the putting session's own subscriber as one. Turned red by a put that
/// is sent as its bytes (`CoopSession::publish` passing over `port_glue::put_buffer`), or a session's own
/// subscriber handed a copy.
#[test]
fn a_put_in_shared_memory_reaches_each_subscriber_as_shared_memory() {
    const BODY: &[u8] = b"a put in shared memory";
    let linked = Linked::over(true, "");
    for (who, from, to, key) in [
        (
            "the dialler",
            &linked.dialler,
            &linked.listener,
            "lab/shm/put/in",
        ),
        (
            "the listener",
            &linked.listener,
            &linked.dialler,
            "lab/shm/put/out",
        ),
    ] {
        let as_put = [(BODY.to_vec(), true)];
        let [heard, own] = linked.put(from, to, key, linked.in_shm(BODY));
        assert_eq!(heard, as_put, "the put {who} sent, at its peer");
        assert_eq!(own, as_put, "the put {who} sent, at itself");
    }
}

/// A buffer of shared memory put to a peer is the peer's one subscriber's alone while its callback
/// runs, so the callback may write it, as upstream moves the message into the last callback
/// (`zenoh/src/api/session.rs` @ `if let Some((cb, key_expr)) = last {`), each way across the link.
/// Where two subscribers hear it, the first finds the message still held for the second, and the
/// second is the last. The callback drops the buffer as it returns, so an engine that read the payload
/// after its last call would read a buffer let go of, which `ReceivedBuffer` refuses in a build with
/// debug assertions. Turned red by an engine that holds its reference through the last call, or marks
/// an earlier call as the last.
#[test]
fn a_put_in_shared_memory_is_its_last_subscribers_to_write_in_the_callback() {
    const BODY: &[u8] = b"a put to be written over";
    let linked = Linked::over(true, "");
    for (who, from, to, key) in [
        (
            "the dialler's peer",
            &linked.dialler,
            &linked.listener,
            "lab/shm/own/in",
        ),
        (
            "the listener's peer",
            &linked.listener,
            &linked.dialler,
            "lab/shm/own/out",
        ),
    ] {
        let (_subscriber, heard) = finding(to, key);
        linked.world.turns_to_rest();
        from.put(key, linked.in_shm(BODY)).wait().expect("puts");
        linked.world.turns_to_rest();
        assert_eq!(told(&heard), [Found::Writable], "{who}");
        let (_second, heard_too) = finding(to, key);
        linked.world.turns_to_rest();
        from.put(key, linked.in_shm(BODY)).wait().expect("puts");
        linked.world.turns_to_rest();
        let mut both = [told(&heard), told(&heard_too)].concat();
        both.sort();
        assert_eq!(both, [Found::Writable, Found::HeldBeside], "{who}: two");
    }
}

/// A buffer of shared memory put to the session's own subscribers is the last one's alone while its
/// callback runs, so the callback may write it, as upstream moves the put's own payload into the last
/// callback (`zenoh/src/api/session.rs` @ `if let Some((cb, key_expr)) = last {`), and the first of two
/// finds it still held for the second. CONTROL: a buffer its program kept a copy of is no
/// subscriber's alone. Turned red by a put that keeps the buffer it was given while its own
/// subscribers are called.
#[test]
fn a_put_in_shared_memory_is_the_sessions_own_last_subscribers_to_write_in_the_callback() {
    const BODY: &[u8] = b"a put of the session to itself";
    const KEY: &str = "lab/shm/own/here";
    let linked = Linked::over(true, "");
    let session = &linked.dialler;
    let put = |payload: ZBytes| {
        session
            .put(KEY, payload)
            .allowed_destination(crate::sample::Locality::SessionLocal)
            .wait()
            .expect("puts");
        linked.world.turns_to_rest();
    };
    let (_subscriber, heard) = finding(session, KEY);
    linked.world.turns_to_rest();
    put(linked.in_shm(BODY));
    assert_eq!(told(&heard), [Found::Writable]);
    let kept = linked.in_shm(BODY);
    put(kept.clone());
    assert_eq!(told(&heard), [Found::HeldBeside], "CONTROL: kept beside");
    assert_eq!(seen(&kept), (BODY.to_vec(), true), "the program's own");
    let (_second, heard_too) = finding(session, KEY);
    linked.world.turns_to_rest();
    put(linked.in_shm(BODY));
    let mut both = [told(&heard), told(&heard_too)].concat();
    both.sort();
    assert_eq!(both, [Found::Writable, Found::HeldBeside], "two");
}

/// A reply in a buffer of shared memory is the getter's alone while its callback runs, as upstream
/// moves it out of the message (`zenoh/src/api/sample.rs` @
/// `payload: mem::take(&mut put.payload).into(),`): one handed as it came, to a get that consolidates
/// nothing, and one its get held to its end, as the default consolidation does. Turned red by an engine
/// that holds its reference through the get's call, on either way.
#[test]
fn a_reply_in_shared_memory_is_the_getters_to_write_in_the_callback() {
    const BODY: &[u8] = b"a reply to be written over";
    let linked = Linked::over(true, "");
    let answers = Mutex::new(vec![linked.in_shm(BODY), linked.in_shm(BODY)]);
    let _queryable = linked
        .listener
        .declare_queryable("lab/shm/own/get")
        .callback(move |query| {
            let answer = answers.lock().unwrap().pop().expect("asked twice");
            query
                .reply("lab/shm/own/get", answer)
                .wait()
                .expect("replies");
        })
        .wait()
        .expect("declares");
    linked.world.turns_to_rest();
    for mode in [
        crate::query::ConsolidationMode::None,
        crate::query::ConsolidationMode::Latest,
    ] {
        let (teller, heard) = mpsc::channel();
        let teller = Mutex::new(teller);
        linked
            .dialler
            .get("lab/shm/own/get")
            .consolidation(mode)
            .callback(move |mut reply| {
                let sample = reply.result_mut().expect("a sample, not an error");
                let _ = teller.lock().unwrap().send(found(sample.payload_mut()));
            })
            .wait()
            .expect("asks");
        linked.world.turns_to_rest();
        assert_eq!(told(&heard), [Found::Writable], "{mode:?}");
    }
}

/// A reply in a buffer of shared memory that the session's own queryable makes is the session's own
/// getter's alone while its callback runs, as upstream moves the reply's payload into the message
/// (`zenoh/src/api/queryable.rs` @ `payload: sample.payload.into(),`) and out of it into the callback
/// (`zenoh/src/api/sample.rs` @ `payload: mem::take(&mut put.payload).into(),`): one handed as it came
/// and one its get held to its end. CONTROL: a buffer its queryable kept a copy of is not the
/// getter's alone, and is the program's as it was after. Turned red by an answer lent to the engine,
/// which its maker holds while the getter is called, or by a call that is not said to be the last that
/// reads the payload.
#[test]
fn a_reply_in_shared_memory_is_the_sessions_own_getters_to_write_in_the_callback() {
    const BODY: &[u8] = b"a reply of the session to itself";
    const KEY: &str = "lab/shm/own/answer";
    let linked = Linked::over(true, "");
    let session = &linked.dialler;
    let answers = Arc::new(Mutex::new(Vec::new()));
    let given = answers.clone();
    let _queryable = session
        .declare_queryable(KEY)
        .callback(move |query| {
            let answer: ZBytes = given.lock().unwrap().pop().expect("one for each get");
            query.reply(KEY, answer).wait().expect("replies");
        })
        .wait()
        .expect("declares");
    linked.world.turns_to_rest();
    let asked = |mode: crate::query::ConsolidationMode, answer: ZBytes| {
        answers.lock().unwrap().push(answer);
        let (teller, heard) = mpsc::channel();
        let teller = Mutex::new(teller);
        session
            .get(KEY)
            .allowed_destination(crate::sample::Locality::SessionLocal)
            .consolidation(mode)
            .callback(move |mut reply| {
                let sample = reply.result_mut().expect("a sample, not an error");
                let _ = teller.lock().unwrap().send(found(sample.payload_mut()));
            })
            .wait()
            .expect("asks");
        linked.world.turns_to_rest();
        told(&heard)
    };
    for mode in [
        crate::query::ConsolidationMode::None,
        crate::query::ConsolidationMode::Latest,
    ] {
        assert_eq!(
            asked(mode, linked.in_shm(BODY)),
            [Found::Writable],
            "{mode:?}"
        );
        let kept = linked.in_shm(BODY);
        assert_eq!(
            asked(mode, kept.clone()),
            [Found::HeldBeside],
            "CONTROL: kept beside, {mode:?}"
        );
        assert_eq!(seen(&kept), (BODY.to_vec(), true), "the program's own");
    }
}

/// An error reply whose payload is a buffer of shared memory is the session's own getter's alone as
/// the buffer while its callback runs, as upstream moves it there (`zenoh/src/api/session.rs` @
/// `payload: mem::take(&mut e.payload).into(),`), and reaches another session as its bytes, as
/// upstream's codec writes them (`commons/zenoh-codec/src/zenoh/err.rs` @
/// `let bodec = Zenoh080Bounded::<u32>::new();`). Turned red by an error reply lent to the engine as its
/// bytes, or one the getter's callback reads as such.
#[test]
fn an_error_reply_in_shared_memory_is_the_sessions_own_getters_as_the_buffer() {
    const BODY: &[u8] = b"why the session cannot answer itself";
    const KEY: &str = "lab/shm/own/error";
    let linked = Linked::over(true, "");
    let answers = Arc::new(Mutex::new(vec![linked.in_shm(BODY), linked.in_shm(BODY)]));
    let _queryable = linked
        .dialler
        .declare_queryable(KEY)
        .callback(move |query| {
            let why = answers.lock().unwrap().pop().expect("one for each get");
            query.reply_err(why).wait().expect("replies");
        })
        .wait()
        .expect("declares");
    linked.world.turns_to_rest();
    for (who, session, as_what) in [
        ("the session itself", &linked.dialler, Found::Writable),
        ("its peer", &linked.listener, Found::Bytes),
    ] {
        let (teller, heard) = mpsc::channel();
        let teller = Mutex::new(teller);
        session
            .get(KEY)
            .callback(move |mut reply| {
                let error = reply.result_mut().expect_err("an error, not a sample");
                let whole = *error.payload().to_bytes() == *BODY;
                let _ = teller
                    .lock()
                    .unwrap()
                    .send((whole, found(error.payload_mut())));
            })
            .wait()
            .expect("asks");
        linked.world.turns_to_rest();
        assert_eq!(told(&heard), [(true, as_what)], "{who}");
    }
}

/// The value of the session's own get in a buffer of shared memory is not its queryable's to write in
/// the callback, as upstream keeps the query beside every callback it clones it for
/// (`zenoh/src/api/session.rs` @ `cb.call(query.clone());`), and is once the get returned, of a query its
/// program kept. Turned red by a get whose issue keeps a reference to its value past its return.
#[test]
fn a_value_in_shared_memory_is_a_kept_querys_to_write_once_its_get_returned() {
    const KEY: &str = "lab/shm/own/value";
    let linked = Linked::over(true, "");
    let session = &linked.dialler;
    let (teller, heard) = mpsc::channel();
    let (teller, kept) = (Mutex::new(teller), Arc::new(Mutex::new(None)));
    let keeps = kept.clone();
    let _queryable = session
        .declare_queryable(KEY)
        .callback(move |mut query| {
            let value = query.payload_mut().expect("the get names a value");
            let _ = teller.lock().unwrap().send(found(value));
            *keeps.lock().unwrap() = Some(query);
        })
        .wait()
        .expect("declares");
    linked.world.turns_to_rest();
    session
        .get(KEY)
        .payload(linked.in_shm(b"a value of the session to itself"))
        .allowed_destination(crate::sample::Locality::SessionLocal)
        .callback(|_| {})
        .wait()
        .expect("asks");
    linked.world.turns_to_rest();
    assert_eq!(told(&heard), [Found::HeldBeside], "in the callback");
    let mut query = kept.lock().unwrap().take().expect("the query is kept");
    let value = query.payload_mut().expect("the get named a value");
    assert_eq!(found(value), Found::Writable, "once the get returned");
}

/// A large plain put, a large plain value and a large plain reply, from the threshold the document
/// states, reach the other session in shared memory: the sender copies each into its provider for the
/// link that negotiated it. One below the threshold goes as its bytes. Turned red by a session that
/// copies nothing, or that copies by another threshold than its document's.
#[test]
fn a_large_message_is_copied_into_shared_memory_from_the_threshold() {
    let linked = Linked::over(true, THRESHOLD);
    let (listener, dialler) = (&linked.listener, &linked.dialler);
    for (size, copied) in [(2048, true), (512, false)] {
        let body = plain(size);
        let expected = [(body.clone(), copied)];
        let [heard, _] = linked.put(dialler, listener, "lab/shm/put", ZBytes::from(&body[..]));
        assert_eq!(heard, expected, "a put of {size} bytes");
        let [value, answer] = [(); 2].map(|()| ZBytes::from(&body[..]));
        let (value, reply) = linked.get(dialler, listener, "lab/shm/get", value, answer);
        assert_eq!(value, expected, "a value of {size} bytes");
        assert_eq!(reply, expected, "a reply of {size} bytes");
    }
}

/// A declared publisher's put of a buffer of shared memory reaches the other session's subscriber as
/// one, and its large plain put, from the threshold the document states, is copied into shared memory as
/// a put of the session is: a publisher's data goes by the put path's door. Turned red by a publisher's
/// put sent as its bytes, or one the session's copy passes over.
#[test]
fn a_publishers_put_reaches_the_subscriber_in_shared_memory() {
    const BODY: &[u8] = b"a publisher's put in shared memory";
    let linked = Linked::over(true, THRESHOLD);
    let (_subscriber, heard) = telling(&linked.listener, "lab/shm/published");
    let publisher = linked.dialler.declare_publisher("lab/shm/published").wait();
    let publisher = publisher.expect("declares");
    linked.world.turns_to_rest();
    let large = plain(2048);
    for (what, payload, expected) in [
        ("a buffer", linked.in_shm(BODY), BODY),
        ("a large plain put", ZBytes::from(&large[..]), &large[..]),
    ] {
        publisher.put(payload).wait().expect("puts");
        linked.world.turns_to_rest();
        assert_eq!(told(&heard), [(expected.to_vec(), true)], "{what}");
    }
}

/// With shared memory disabled the link negotiates none, and a put, a value and a reply that are
/// buffers of shared memory reach the other session as their bytes. Turned red by a session that offers
/// shared memory its document turned off.
#[test]
fn with_shared_memory_disabled_a_buffer_crosses_as_its_bytes() {
    const BODY: &[u8] = b"a buffer over a plain link";
    let linked = Linked::over(false, "");
    let (listener, dialler) = (&linked.listener, &linked.dialler);
    let as_bytes = [(BODY.to_vec(), false)];
    let [put, _] = linked.put(dialler, listener, "lab/shm/off/put", linked.in_shm(BODY));
    assert_eq!(put, as_bytes, "the put");
    let (value, reply) = linked.get(
        dialler,
        listener,
        "lab/shm/off/get",
        linked.in_shm(BODY),
        linked.in_shm(BODY),
    );
    assert_eq!(value, as_bytes, "the value");
    assert_eq!(reply, as_bytes, "the reply");
}

/// A document that lists the messages to copy has the session copy those alone: listing a put, a large
/// put reaches the other session in shared memory, and a large query value and reply reach it as their
/// bytes. Turned red by a refusal of the list (the session's reach naming fewer messages than it
/// copies), or a copy of a message the list leaves out.
#[test]
fn a_list_of_messages_to_copy_is_what_the_session_copies() {
    let linked = Linked::over(true, &format!(r#"{THRESHOLD}, messages: ["put"]"#));
    let (listener, dialler) = (&linked.listener, &linked.dialler);
    let body = plain(2048);
    let [payload, value, answer] = [(); 3].map(|()| ZBytes::from(&body[..]));
    let [put, _] = linked.put(dialler, listener, "lab/shm/listed/put", payload);
    assert_eq!(put, [(body.clone(), true)], "a put the list names");
    let (value, reply) = linked.get(dialler, listener, "lab/shm/listed/get", value, answer);
    let as_bytes = [(body, false)];
    assert_eq!(value, as_bytes, "a value the list leaves out");
    assert_eq!(reply, as_bytes, "a reply the list leaves out");
}
