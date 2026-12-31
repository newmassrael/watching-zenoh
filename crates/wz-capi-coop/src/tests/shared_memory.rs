// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The shared memory a session's links offer (`CoopConfig::shared_memory`): two sessions that
//! both offer it negotiate it in their handshake, each proving through the other's auth segment
//! that it reads this host's memory, and each face's tables then read what its peer names in
//! shared memory and hold the counters the peer named to acknowledge it by; a link either end of
//! which offers none runs without it, as upstream ANDs the two offers.
//!
//! A put of a buffer of shared memory (`SessionApi::publish_shm_on_wire_all`), plain, by passes
//! of an admission retry or to all of its faces or none, and a get whose value is one (`SessionApi::get_shm_on_wire`),
//! then go to a peer that negotiated it as the buffer's descriptor, which the peer reads the buffer
//! through, and to any other as the bytes. The C library's form (`c-library-form`) receives only what
//! it can lend (`wz-session-core/rx-lent-only`) and refuses a descriptor, counted, so a test whose
//! session is handed a buffer is ignored there.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it. The segments are the host's, which both sessions of a test map.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::link::RxBytes;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::sink::SampleRef;
use wz_session_core::{locality::Locality, publish_options::PublishOptions};
use wz_shm_host::shm_buffer::IssuedBuffer;

use super::client_config;
use super::sim::{each_seed, HandedSession, Sim};
use super::transport_mode::{hear, listener};
use crate::{CoopConfig, SessionShm};
use wz_host_test_support::seeds::SEEDS;

/// A client's config that offers shared memory, read through the process's reader.
fn offering() -> crate::tests::Stated {
    client_config().with(|config| CoopConfig {
        shared_memory: Some(SessionShm::of_process()),
        ..config
    })
}

/// What the two ends of a link said of shared memory once a put of each reached the other, the
/// listener's first: whether each face reports it, what each face's tables read of it
/// (`Session::faces_read_shm`), and whether each session says some peer of its negotiated it
/// (`SessionApi::has_shm_peer`).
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

/// A client on another host of the world offering what `offers` does, dialling `endpoint` under
/// the policy `adjust` makes of the one its config resolves, handed to the world once its face is
/// up at `listener`: `transport_mode::dialler` under a policy of the test's.
fn dial_under(
    sim: &Sim,
    listener: &HandedSession,
    endpoint: &str,
    offers: crate::tests::Stated,
    adjust: impl FnOnce(&mut SessionPolicy),
) -> HandedSession {
    dial_as(sim, listener, endpoint, offers, adjust, 0xc1, 3)
}

/// [`dial_under`] of a client of zid `zid` on host `10.0.0.{host}`, handed to the world once the
/// listener holds one face more than before it dialled: a second client of the same listener.
fn dial_as(
    sim: &Sim,
    listener: &HandedSession,
    endpoint: &str,
    offers: crate::tests::Stated,
    adjust: impl FnOnce(&mut SessionPolicy),
    zid: u8,
    host: u8,
) -> HandedSession {
    let before = listener.faces_up();
    let config = offers
        .asking(|asks| crate::OpenAsks {
            zid: super::config_zid(zid),
            ..asks
        })
        .dial(vec![endpoint.to_owned()]);
    let mut policy = crate::engine::resolve_policy(&config);
    adjust(&mut policy);
    let client = sim.hand(
        sim.open_ip_keyed(
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, host)),
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .expect("the client opens"),
    );
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == before + 1
    });
    client
}

/// A listener of `at_listener` and a client of `at_client` linked in `sim`, each put to the
/// other until it is heard, the listener's first.
fn link(
    sim: &Sim,
    at_listener: crate::tests::Stated,
    at_client: crate::tests::Stated,
) -> [HandedSession; 2] {
    link_under(sim, at_listener, at_client, |_| {})
}

/// [`link`], the client opened under the policy `adjust` makes ([`dial_under`]).
fn link_under(
    sim: &Sim,
    at_listener: crate::tests::Stated,
    at_client: crate::tests::Stated,
    adjust: impl FnOnce(&mut SessionPolicy),
) -> [HandedSession; 2] {
    let (listener, endpoint) = listener(sim, at_listener);
    let at_lab = hear(&listener, "lab/**");
    let client = dial_under(sim, &listener, &endpoint, at_client, adjust);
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
fn linked(at_listener: crate::tests::Stated, at_client: crate::tests::Stated, seed: u64) -> Ends {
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

/// The bytes the client writes into the buffer it puts or asks with.
const IN_BUFFER: &[u8] = b"in shared memory";

/// What a listener was handed of a buffer of shared memory its client sent, and what the buffer's
/// owner found of it while the listener kept what it was handed.
#[derive(Debug, PartialEq, Eq)]
struct Buffered {
    /// The payloads the listener was handed.
    heard: Vec<Vec<u8>>,
    /// Whether the owner held the buffer alone (`IssuedBuffer::is_unique`): no descriptor of it
    /// sent and no receiver holding it.
    alone: bool,
}

impl Buffered {
    /// The listener handed [`IN_BUFFER`] once, the owner holding the buffer `alone` or not.
    fn handed(alone: bool) -> Self {
        Self {
            heard: vec![IN_BUFFER.to_vec()],
            alone,
        }
    }
}

/// What a listener keeps of each payload or value it is handed: its bytes and a share of the
/// storage they lie in.
type Kept = Arc<Mutex<Vec<(Vec<u8>, Option<RxBytes>)>>>;

/// How the client sends the buffer to the listener.
#[derive(Clone, Copy)]
enum Sends {
    /// A put.
    Put,
    /// A put that states an admission retry, which offers each face its leg without a wait for
    /// room (`LinkLeg::offer_to`), from a client whose `publisher-admission-retry` is on.
    #[cfg(feature = "admission-retry")]
    RetriedPut,
    /// A put that states the all-or-none form, sent to each face under its promise of room
    /// (`Session::atomic_on_faces`), from a client whose `multi-route-atomic-tx` is on.
    #[cfg(wz_atomic_tx)]
    AtomicPut,
    /// A get whose value is the buffer, which a queryable of the listener is handed.
    #[cfg(all(feature = "query", feature = "queryable"))]
    Get,
}

impl Sends {
    /// The client's policy as this send needs it.
    fn adjust(self, policy: &mut SessionPolicy) {
        #[cfg(feature = "admission-retry")]
        if matches!(self, Self::RetriedPut) {
            policy
                .select_publisher_admission_retry(
                    wz_session_core::policy::PublisherAdmissionRetry::On,
                )
                .expect("a build with admission-retry admits it on");
        }
        #[cfg(wz_atomic_tx)]
        if matches!(self, Self::AtomicPut) {
            policy
                .select_multi_route_atomic_tx(wz_session_core::policy::MultiRouteAtomicTx::On)
                .expect("a build with atomic-tx admits it on");
        }
        let _ = (self, policy);
    }

    /// Have `listener` keep what it is handed of this send on `shm/**` into `kept`.
    fn receive(self, listener: &HandedSession, kept: &Kept) {
        let into = kept.clone();
        #[cfg(all(feature = "query", feature = "queryable"))]
        if matches!(self, Self::Get) {
            listener
                .declare_entity_on_wire(
                    "shm/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        wz_capi_port::QueryableSink::shared(
                            move |query: &wz_session_core::query_sink::QueryRef<'_>,
                                  _,
                                  _queryable: wz_capi_port::QblId| {
                                into.lock().unwrap().push((
                                    query.payload.unwrap_or_default().to_vec(),
                                    query.payload_shared.cloned(),
                                ));
                            },
                        ),
                    ),
                )
                .expect("the listener declares");
            return;
        }
        let order = wz_capi_port::ListenerAsk::subscriber(
            Locality::Any,
            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock()
                    .unwrap()
                    .push((sample.payload.to_vec(), sample.payload_shared_owned()));
            }),
        );
        listener
            .declare_entity_on_wire("shm/**", WireKey::literal(), None, order)
            .expect("the listener declares");
    }

    /// Send `buffer` from `client` on `shm/rig`, to its peers alone.
    fn send(self, client: &HandedSession, buffer: wz_session_core::extshm::ShmSendHandle) {
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        match self {
            Self::Put => {
                client
                    .publish_shm_on_wire_all("shm/rig", &WireKey::literal(), buffer, &remote)
                    .expect("the client puts the buffer");
            }
            #[cfg(feature = "admission-retry")]
            Self::RetriedPut => {
                let retried = remote.with_admission_retry(
                    wz_session_core::admission_retry::AdmissionRetry::new(3, 1_000)
                        .expect("a further pass"),
                );
                client
                    .publish_shm_on_wire_all("shm/rig", &WireKey::literal(), buffer, &retried)
                    .expect("the client puts the buffer by passes");
            }
            #[cfg(wz_atomic_tx)]
            Self::AtomicPut => {
                client
                    .publish_shm_on_wire_all(
                        "shm/rig",
                        &WireKey::literal(),
                        buffer,
                        &remote.with_atomic_tx(),
                    )
                    .expect("the client puts the buffer to all of its faces or none");
            }
            #[cfg(all(feature = "query", feature = "queryable"))]
            Self::Get => {
                let mut opts = wz_session_core::query_options::QueryOptions::get();
                opts.allowed_destination = Locality::Remote;
                opts.timeout_ms = 60_000;
                client
                    .get_shm_on_wire(
                        "shm/rig",
                        &WireKey::literal(),
                        &opts.ask(),
                        buffer,
                        None,
                        wz_capi_port::ReplyCallback::shared(
                            |_: &wz_session_core::reply_sink::ReplyRef<'_>| {},
                        ),
                    )
                    .expect("the client asks with the buffer");
            }
        }
    }
}

/// The ends [`link`] links in the world of `seed`, the client then sending a buffer of shared
/// memory holding [`IN_BUFFER`] once as `sends` says, until the listener, which keeps a share of
/// what it is handed, was handed it.
fn send_buffer(
    at_listener: crate::tests::Stated,
    at_client: crate::tests::Stated,
    seed: u64,
    sends: Sends,
) -> Buffered {
    let sim = Sim::new(seed);
    let [listener, client] =
        link_under(&sim, at_listener, at_client, |policy| sends.adjust(policy));
    let kept: Kept = Arc::default();
    sends.receive(&listener, &kept);
    let mut issued = IssuedBuffer::alloc(IN_BUFFER.len()).expect("the host gives a buffer");
    issued.write(IN_BUFFER);
    let issued = Arc::new(issued);
    // The listener's declaration reaches the client before the buffer does: one the client sends
    // before it knows the entity is not routed.
    sim.turns_to_rest();
    sends.send(&client, issued.send_handle());
    sim.turns_until("the listener to be handed the buffer", || {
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

/// The ends of a link neither or only one of which offers shared memory, as a CONTROL and the two
/// halves of the AND upstream makes of the offers, each named.
fn unshared() -> [(crate::tests::Stated, crate::tests::Stated, &'static str); 3] {
    [
        (client_config(), client_config(), "CONTROL: neither offers"),
        (offering(), client_config(), "the listener alone offers"),
        (client_config(), offering(), "the client alone offers"),
    ]
}

/// A buffer of shared memory put to a peer that negotiated shared memory reaches it as the
/// buffer's descriptor: the peer hears the bytes the buffer holds, read through the descriptor,
/// and while it keeps them its owner does not hold the buffer alone. Turned red by a leg that
/// sends the bytes to every peer (the owner then holds it alone), or by a descriptor the peer
/// cannot read (nothing is heard).
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_buffer_put_to_a_peer_that_reads_shared_memory_goes_as_its_descriptor() {
    each_seed(|seed| {
        assert_eq!(
            send_buffer(offering(), offering(), seed, Sends::Put),
            Buffered::handed(false)
        );
    });
}

/// A buffer whose owner gave it up to a put reaches its one peer as a buffer that peer holds
/// alone from the moment the frame is written: the put moves its owner's reference into the frame
/// rather than taking another and giving its own back after the send, as upstream's sender has let
/// go of the message that held its buffer before its transport writes the frame
/// (`io/zenoh-transport/src/common/pipeline.rs` @ `fn try_pull_deep(&mut self) -> Pull {`), so
/// the peer, which may read the buffer at once, finds it writable
/// (`commons/zenoh-shm/src/api/buffer/zshmmut.rs` @ `impl TryFrom<&mut zshm> for &mut zshmmut {`).
/// The header is read after each write the put makes, before it returns; the CONTROL is that the
/// put wrote its frame inside the call at all. Turned red by a leg that takes a reference of its
/// own for the peer while the put still holds the owner's (the header then counts two).
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_buffer_given_up_to_one_peer_is_held_by_that_peer_alone_once_its_frame_is_written() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use wz_shm_host::shm_buffer::{reference_state, ReferenceState};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let [listener, client] = link(&sim, offering(), offering());
        let kept: Kept = Arc::default();
        Sends::Put.receive(&listener, &kept);
        let mut issued = IssuedBuffer::alloc(IN_BUFFER.len()).expect("the host gives a buffer");
        issued.write(IN_BUFFER);
        let descriptor = issued.descriptor();
        sim.turns_to_rest();
        let seen: Rc<RefCell<Vec<Option<ReferenceState>>>> = Rc::default();
        let into = Rc::clone(&seen);
        sim.beside_stream_writes(move || {
            into.borrow_mut().push(reference_state(&descriptor));
        });
        Sends::Put.send(&client, IssuedBuffer::into_send_handle(Arc::new(issued)));
        sim.stop_beside_stream_writes();
        let seen = seen.borrow().clone();
        assert!(
            !seen.is_empty(),
            "CONTROL: the put wrote its frame inside the call"
        );
        assert_eq!(
            seen.last(),
            Some(&Some(ReferenceState::Held(1))),
            "the header the frame's write left, the put's last write; every write: {seen:?}"
        );
        sim.turns_until("the listener to be handed the buffer", || {
            !kept.lock().unwrap().is_empty()
        });
        let heard: Vec<Vec<u8>> = kept
            .lock()
            .unwrap()
            .iter()
            .map(|(bytes, _)| bytes.clone())
            .collect();
        assert_eq!(heard, vec![IN_BUFFER.to_vec()]);
        kept.lock().unwrap().clear();
    });
}

/// A buffer given up to a put that reaches one peer and a subscriber of the session's own is held
/// by the two once both are handed it, and by nothing more: the put counts the subscriber under
/// the take that decides it, so the frame names the buffer with both references taken and the
/// subscriber's view is handed one of them, and once the subscriber lets go the peer holds the
/// buffer alone. The CONTROL is the same put with the session's own subscriber on another key,
/// which the put does not count: its frame leaves the peer the buffer's one holder. Turned red
/// by a plan that leaves the session's own subscribers out (their view would take a reference
/// past the plan, which a debug build asserts against), or by one that counts a subscriber the
/// key does not reach (the CONTROL's frame would leave two).
#[cfg(feature = "local-subscriber")]
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_buffer_given_up_to_a_peer_and_an_own_subscriber_is_held_by_the_two_alone() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use wz_shm_host::shm_buffer::{reference_state, ReferenceState};

    for (own_key, at_write, own_handed) in [("shm/**", 2, 1), ("other/**", 1, 0)] {
        let sim = Sim::new(SEEDS[0]);
        let [listener, client] = link_under(&sim, offering(), offering(), |policy| {
            policy
                .select_local_subscriber(wz_session_core::policy::LocalSubscriber::On)
                .expect("a build carrying local-subscriber admits it on");
        });
        let kept: Kept = Arc::default();
        Sends::Put.receive(&listener, &kept);
        let own: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let into = own.clone();
        client
            .declare_entity_on_wire(
                own_key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::SessionLocal,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        if sample.payload_shared.is_some() {
                            into.lock().unwrap().push(sample.payload.to_vec());
                        }
                    }),
                ),
            )
            .expect("a session with ids left declares");
        let mut issued = IssuedBuffer::alloc(IN_BUFFER.len()).expect("the host gives a buffer");
        issued.write(IN_BUFFER);
        let descriptor = issued.descriptor();
        sim.turns_to_rest();
        let seen: Rc<RefCell<Vec<Option<ReferenceState>>>> = Rc::default();
        let record = Rc::clone(&seen);
        sim.beside_stream_writes(move || {
            record.borrow_mut().push(reference_state(&descriptor));
        });
        client
            .publish_shm_on_wire_all(
                "shm/rig",
                &WireKey::literal(),
                IssuedBuffer::into_send_handle(Arc::new(issued)),
                &PublishOptions::put(),
            )
            .expect("the client puts the buffer");
        sim.stop_beside_stream_writes();
        assert_eq!(
            seen.borrow().last(),
            Some(&Some(ReferenceState::Held(at_write))),
            "the header the frame's write left under {own_key}; every write: {:?}",
            seen.borrow()
        );
        assert_eq!(
            own.lock().unwrap().len(),
            own_handed,
            "the session's own subscriber on {own_key} handed the buffer"
        );
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "the peer's frame holds the buffer alone once the put returned under {own_key}"
        );
        sim.turns_until("the listener to be handed the buffer", || {
            !kept.lock().unwrap().is_empty()
        });
        kept.lock().unwrap().clear();
    }
}

/// A buffer given up to a put that reaches one peer reading shared memory and one sent its bytes
/// is held by the reader alone once its frame is written: the put counts only the faces its legs
/// send the descriptor to, by the one rule a leg chooses the descriptor by, so the face sent the
/// bytes leaves no reference of the plan behind until the put returns. The CONTROL is that both
/// peers are handed the buffer, the reader as shared memory and the other as bytes. Turned red by
/// a count of every face the put reaches (the header then counts a reference for the face sent
/// the bytes while the reader may read the buffer).
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_buffer_given_up_to_a_reader_and_a_peer_sent_its_bytes_is_held_by_the_reader_alone() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use wz_shm_host::shm_buffer::{reference_state, ReferenceState};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (publisher, endpoint) = listener(&sim, offering());
        let reader = dial_as(&sim, &publisher, &endpoint, offering(), |_| {}, 0xc1, 3);
        let plain = dial_as(
            &sim,
            &publisher,
            &endpoint,
            client_config(),
            |_| {},
            0xc2,
            4,
        );
        let at_reader: Kept = Arc::default();
        Sends::Put.receive(&reader, &at_reader);
        let at_plain: Kept = Arc::default();
        Sends::Put.receive(&plain, &at_plain);
        let mut issued = IssuedBuffer::alloc(IN_BUFFER.len()).expect("the host gives a buffer");
        issued.write(IN_BUFFER);
        let descriptor = issued.descriptor();
        sim.turns_to_rest();
        let seen: Rc<RefCell<Vec<Option<ReferenceState>>>> = Rc::default();
        let record = Rc::clone(&seen);
        sim.beside_stream_writes(move || {
            record.borrow_mut().push(reference_state(&descriptor));
        });
        Sends::Put.send(&publisher, IssuedBuffer::into_send_handle(Arc::new(issued)));
        sim.stop_beside_stream_writes();
        assert_eq!(
            seen.borrow().last(),
            Some(&Some(ReferenceState::Held(1))),
            "the header the put's last write left; every write: {:?}",
            seen.borrow()
        );
        sim.turns_until("both peers to be handed the buffer", || {
            !at_reader.lock().unwrap().is_empty() && !at_plain.lock().unwrap().is_empty()
        });
        let as_shm = |kept: &Kept| -> Vec<(Vec<u8>, bool)> {
            kept.lock()
                .unwrap()
                .iter()
                .map(|(bytes, shared)| {
                    let shm = shared
                        .as_ref()
                        .is_some_and(|shared| shared.shm_chunk().is_some());
                    (bytes.clone(), shm)
                })
                .collect()
        };
        assert_eq!(
            (as_shm(&at_reader), as_shm(&at_plain)),
            (
                vec![(IN_BUFFER.to_vec(), true)],
                vec![(IN_BUFFER.to_vec(), false)]
            ),
            "CONTROL: the reader handed shared memory, the other peer bytes"
        );
        at_reader.lock().unwrap().clear();
        at_plain.lock().unwrap().clear();
    });
}

/// A buffer of shared memory put over a link that did not negotiate it reaches the peer as its
/// bytes, and its owner holds it alone once the put returned: no descriptor of it was sent. The
/// CONTROL is the link neither end of which offers it. Turned red by a leg that sends a descriptor
/// to a peer that does not read shared memory (nothing is heard, or the owner shares the buffer).
#[test]
fn a_buffer_put_to_a_peer_that_does_not_read_shared_memory_goes_as_its_bytes() {
    for (at_listener, at_client, what) in unshared() {
        assert_eq!(
            send_buffer(at_listener, at_client, SEEDS[0], Sends::Put),
            Buffered::handed(true),
            "{what}"
        );
    }
}

/// A buffer of shared memory put by passes of an admission retry reaches a peer that negotiated
/// shared memory as its descriptor, as a put that waits for room does: upstream maps the message
/// its transport schedules, not the way it waits. The CONTROL is the same put over a link that did
/// not negotiate it, which goes as the bytes. Turned red by a retried put's offer that sends the
/// bytes to every peer (`LinkLeg::offer_shm` passed over: the owner then holds the buffer alone).
#[cfg(feature = "admission-retry")]
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_buffer_put_by_passes_of_a_retry_goes_as_its_descriptor_where_the_peer_reads_it() {
    each_seed(|seed| {
        assert_eq!(
            send_buffer(offering(), offering(), seed, Sends::RetriedPut),
            Buffered::handed(false)
        );
    });
    assert_eq!(
        send_buffer(
            client_config(),
            client_config(),
            SEEDS[0],
            Sends::RetriedPut
        ),
        Buffered::handed(true),
        "CONTROL: neither offers"
    );
}

/// A buffer of shared memory put to all of its faces or none reaches a peer that negotiated shared
/// memory as its descriptor, promised and sent under the promise as a Push of bytes is: upstream
/// maps the message its transport schedules, not the way it is admitted. The CONTROL is the same
/// put over a link that did not negotiate it, which goes as the bytes. Turned red by a promised
/// Push that is the bytes on every link (`LinkLeg::promise_on` passing over `shm_push`: the
/// owner then holds the buffer alone).
#[cfg(wz_atomic_tx)]
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_buffer_put_to_all_of_its_faces_or_none_goes_as_its_descriptor_where_the_peer_reads_it() {
    each_seed(|seed| {
        assert_eq!(
            send_buffer(offering(), offering(), seed, Sends::AtomicPut),
            Buffered::handed(false)
        );
    });
    assert_eq!(
        send_buffer(client_config(), client_config(), SEEDS[0], Sends::AtomicPut),
        Buffered::handed(true),
        "CONTROL: neither offers"
    );
}

/// A get whose value is a buffer of shared memory reaches a queryable of a peer that negotiated
/// shared memory with the buffer's descriptor for its value, as upstream maps a Query's value
/// (`io/zenoh-transport/src/common/shm/interop.rs` @ `impl MapShm for Query {`): the queryable is
/// handed the bytes the buffer holds, and while it keeps them the owner does not hold the buffer
/// alone. The CONTROL is each link that did not negotiate it, whose queryable is handed the bytes
/// with the owner holding the buffer alone. Turned red by a get's leg that asks every peer with
/// the bytes (`GetSend::send_shm` passed over), or one that sends a descriptor to a peer that
/// does not read it.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_get_whose_value_is_a_buffer_goes_with_its_descriptor_where_the_peer_reads_it() {
    each_seed(|seed| {
        assert_eq!(
            send_buffer(offering(), offering(), seed, Sends::Get),
            Buffered::handed(false)
        );
    });
    for (at_listener, at_client, what) in unshared() {
        assert_eq!(
            send_buffer(at_listener, at_client, SEEDS[0], Sends::Get),
            Buffered::handed(true),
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

/// A client of a protocol of its own that attaches nothing: a storage that holds it lists the
/// protocol, and maps no segment of it.
#[derive(Debug)]
struct Unattached(wz_shm_host::shm_reader::ProtocolID);

impl wz_shm_host::shm_reader::WithProtocolID for Unattached {
    fn id(&self) -> wz_shm_host::shm_reader::ProtocolID {
        self.0
    }
}

impl wz_shm_host::shm_reader::ShmClient for Unattached {
    fn attach(
        &self,
        _segment: wz_shm_host::shm_reader::SegmentID,
    ) -> wz_shm_host::shm_reader::ZResult<Arc<dyn wz_shm_host::shm_reader::ShmSegment>> {
        Err("this client attaches nothing".into())
    }
}

/// A client's config that offers shared memory read through a storage of the program's: the
/// default client set where `default_set`, and a client of a protocol of its own.
fn offering_over_clients(default_set: bool) -> crate::tests::Stated {
    use wz_shm_host::shm_reader::{ShmClient, ShmClientStorage};
    let clients = [Arc::new(Unattached(9)) as Arc<dyn ShmClient>];
    let builder = ShmClientStorage::builder();
    let storage = Arc::new(if default_set {
        builder
            .with_default_client_set()
            .with_clients(&clients)
            .build()
    } else {
        builder.with_clients(&clients).build()
    });
    client_config().with(|config| CoopConfig {
        shared_memory: Some(
            SessionShm::over_clients(storage).expect("two protocols fit an auth segment"),
        ),
        ..config
    })
}

/// A session that reads shared memory through a storage of the program's lists exactly that
/// storage's protocols to its peers: a listener whose storage maps no POSIX segment is put a POSIX
/// buffer as its bytes, though the link negotiated shared memory. The CONTROL is the listener whose
/// storage holds the default client set beside the same client, which is put the buffer's
/// descriptor. Turned red by an offer that lists POSIX whatever the storage maps (the first is
/// then sent a descriptor it cannot read, and nothing is heard).
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_session_over_a_storage_of_its_own_lists_the_protocols_it_maps() {
    assert_eq!(
        send_buffer(
            offering_over_clients(true),
            offering(),
            SEEDS[0],
            Sends::Put
        ),
        Buffered::handed(false),
        "CONTROL: the storage maps POSIX"
    );
    assert_eq!(
        linked(offering_over_clients(false), offering(), SEEDS[0]),
        Ends::each(true),
        "the link negotiated shared memory all the same"
    );
    assert_eq!(
        send_buffer(
            offering_over_clients(false),
            offering(),
            SEEDS[0],
            Sends::Put
        ),
        Buffered::handed(true)
    );
}

/// What a face's tables hold of the session's shared memory, the reader of its storage and the
/// counters its peer named, goes with the face: once both ends of a link that negotiated it are
/// closed, nothing of either holds the storage the listener read through, as upstream's transport
/// lets its shared-memory context go with it. The CONTROL is the storage while the two are open,
/// which the listener's reader holds. Turned red by a face let go of where its tables lie in the
/// arena's spans with the reader and the handoff left in them.
#[test]
fn closed_ends_of_a_shared_memory_link_hold_nothing_of_the_reader() {
    use wz_shm_host::shm_reader::ShmClientStorage;
    each_seed(|seed| {
        let storage = Arc::new(
            ShmClientStorage::builder()
                .with_default_client_set()
                .build(),
        );
        let at_listener = client_config().with(|config| CoopConfig {
            shared_memory: Some(
                SessionShm::over_clients(Arc::clone(&storage))
                    .expect("the default set fits an auth segment"),
            ),
            ..config
        });
        let sim = Sim::new(seed);
        let ends = link(&sim, at_listener, offering());
        assert!(
            Arc::strong_count(&storage) > 1,
            "CONTROL: the open listener reads through the storage"
        );
        drop(ends);
        drop(sim);
        assert_eq!(Arc::strong_count(&storage), 1);
    });
}

/// In the one-lock form, a droppable put of a buffer of shared memory made while a send on one
/// client's face holds the session is kept for the other face as the buffer: the other client is
/// handed it in shared memory though it is longer than a place a put is kept in, and the session keeps
/// no handle of it once it was sent. The CONTROL is the same payload put as bytes, which is
/// too long to keep, so it is dropped on both faces and its caller told. Turned red by a kept put that
/// copies the buffer's bytes (`Session::handed_payload`), or one sent as its bytes
/// (`Session::send_handed_now`).
#[cfg(all(
    feature = "std",
    feature = "threads",
    feature = "query",
    feature = "queryable",
    wz_one_lock
))]
#[test]
fn a_buffer_put_behind_a_send_on_one_face_reaches_the_other_face_as_the_buffer() {
    use super::sim::{world_listener_under, IpEngine, SESSION_HOST};
    use wz_session_core::policy::HeldPublishDrop;
    use wz_session_core::qos::CongestionControl;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.max_faces = 2;
                config.shared_memory = Some(SessionShm::of_process());
            },
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_held_publish_drop(HeldPublishDrop::HeldFaces)
                    .expect("the build's domain holds the value");
                policy
            },
        );
        let listener = sim.hand(listener);
        let clients = [(0xc1, 3), (0xc2, 4)]
            .map(|(zid, host)| dial_as(&sim, &listener, &endpoint, offering(), |_| {}, zid, host));
        let kept: [Kept; 2] = Default::default();
        for (client, kept) in clients.iter().zip(&kept) {
            Sends::Put.receive(client, kept);
        }
        sim.turns_to_rest();
        assert_eq!(
            listener.faces_read_shm(),
            [(true, true); 2],
            "both links read shared memory"
        );

        // Longer than any batch, which is the size of a kept put's place.
        let body = vec![0x5a_u8; 2 * usize::from(u16::MAX)];
        let mut issued = IssuedBuffer::alloc(body.len()).expect("the host gives a buffer");
        issued.write(&body);
        let issued = Arc::new(issued);
        let session: &IpEngine = &listener;
        let put_while_held = |in_buffer: bool| {
            let mut answer = None;
            std::thread::scope(|scope| {
                session.holding_as_a_send_on(0, || {
                    let put = scope.spawn(|| {
                        let key = WireKey::literal();
                        let put = PublishOptions::put()
                            .with_locality(Locality::Remote)
                            .with_congestion_control(CongestionControl::Drop);
                        if in_buffer {
                            let buffer = issued.send_handle();
                            session.publish_shm_on_wire_all("shm/rig", &key, buffer, &put)
                        } else {
                            session.publish_on_wire_all("shm/rig", &key, &body, &put)
                        }
                    });
                    answer = Some(put.join().expect("the put returns"));
                });
            });
            sim.turns_to_rest();
            answer.expect("the put was made")
        };
        let heard = || {
            let each = kept.iter().map(|kept| kept.lock().unwrap().len());
            each.sum::<usize>()
        };

        assert_eq!(
            put_while_held(false),
            Err(wz_capi_port::FanoutError::HeldConduit),
            "CONTROL: the bytes are kept for no face"
        );
        assert_eq!(heard(), 0, "CONTROL");
        assert_eq!(put_while_held(true), Ok(0), "kept for the other face");
        assert_eq!(heard(), 1, "and dropped on the held one");
        for kept in &kept {
            for (bytes, share) in kept.lock().unwrap().drain(..) {
                assert_eq!(bytes, body);
                assert!(
                    share.is_some_and(|share| share.is_shared_memory()),
                    "the buffer, not its bytes"
                );
            }
        }
        assert_eq!(Arc::strong_count(&issued), 1, "let go of once it was sent");
    });
}
