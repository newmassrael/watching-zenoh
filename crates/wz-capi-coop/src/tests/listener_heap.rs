// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a listening peer allocates after its open while the faces of the nodes that dial it come
//! and go: a client's face, its puts and its close, then the face of a second node and its puts,
//! the sequence the listener of the no-heap program counts through
//! (`crates/wz-capi-pico/tests/c/pico_no_heap_after_open.c`). The listener is read on the test's
//! thread, each phase counted apart so a red names the phase that allocates; the nodes that dial
//! it are stand-ins of the simulated world (`tests::sim`), whose work is left out of the count.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::session_init_params::SESSION_FIXED_STORAGE;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::redial_heap::{counted, held_after, uncounted};
use super::sim::{each_seed, IpEngine, Sim, StandIn};
use super::{client_config, config_zid, Command};
use crate::CoopConfig;

/// The key the dialling nodes put on, under the listener's subscriber.
const KEY: &str = "demo/heap/x";

/// The puts each dialling node makes.
const PUTS: usize = 3;

/// The phases counted, in the order they run.
const PHASES: [&str; 5] = [
    "the client's face",
    "the client's puts",
    "the client's close",
    "the second node's face",
    "the second node's puts",
];

/// Whether a face that comes up after the open lies in the memory the open reserved: where a
/// session's storage is fixed at its open. Its link's batches are then all it may take of the heap ([`link_blocks`]).
pub(super) const FACES_LIE_IN_THE_OPENS_MEMORY: bool = SESSION_FIXED_STORAGE;

/// The book of a pipeline link's records, and its list.
const BOOK: u64 = 2;
/// The buffer such a link's handshake is read into, and its list.
const HANDSHAKE_BUFFER: u64 = 2;
/// The lists such a link's queue is shaped by once its session is established.
const QUEUE_LISTS: u64 = 2;

/// The blocks the link of a face takes of the heap as it comes up, `sent` the messages it sent
/// until then (`Sim::sent_by`): none, but where a link's batches are its pipeline's
/// (`link-pipeline`, docs/design/link-buffer-supply.md section 4). Such a link takes [`BOOK`],
/// [`HANDSHAKE_BUFFER`], the batch of each message and [`QUEUE_LISTS`]; a `stream` link then takes
/// its receive pool, a list and as many buffers as its receive buffer size holds batches. The
/// messages are counted and not stated, since which of them a side sends is the protocol's: a side
/// that dials tells its peer it is alive at its establishment, and one that accepts does not. A
/// message after the queue is shaped makes the batch of its lane, and no lane sends two by then.
pub(super) fn link_blocks(stream: bool, sent: u64) -> u64 {
    if !cfg!(feature = "link-pipeline") {
        return 0;
    }
    let config = client_config();
    let pool = config
        .link_rx
        .pool_shape(usize::from(config.batch_size))
        .buffers;
    let pool = u64::try_from(pool).expect("a pool's buffers are counted");
    let batches = BOOK + HANDSHAKE_BUFFER + sent + QUEUE_LISTS;
    batches + if stream { 1 + pool } else { 0 }
}

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// The reads of `listener` until `done`, the world turned before each, uncounted: what a stand-in
/// was told to send leaves when the world turns, and a read that finds nothing to read waits for
/// nothing.
fn reads_until(sim: &Sim, listener: &IpEngine, what: &str, mut done: impl FnMut() -> bool) {
    sim.reads_until(listener, what, || {
        uncounted(|| sim.turn());
        done()
    });
}

/// The reads of `listener` until the subscriber has heard the `PUTS` puts `from` makes.
fn puts(sim: &Sim, listener: &IpEngine, from: &StandIn, heard: &AtomicUsize, what: &str) {
    let before = heard.load(Ordering::Relaxed);
    for _ in 0..PUTS {
        uncounted(|| from.push(KEY, b"heap"));
    }
    reads_until(sim, listener, what, || {
        heard.load(Ordering::Relaxed) == before + PUTS
    });
}

/// What the reads of a listening peer with a subscriber allocate in each of [`PHASES`], in a world
/// of `seed`, the second node announcing itself as `second`, and the messages the listener sent as
/// each of the two faces came up. The client's face, where faces lie in the open's memory, gives
/// back every block it took as it goes.
fn faces_in_turn_counted(seed: u64, second: WhatAmI) -> ([u64; 5], [u64; 2]) {
    let sim = Sim::new(seed);
    let at = host(2);
    let listener = sim.open_ip_on(
        at,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa1),
                ..config
            })
            .listen(vec![format!("tcp/{at}:0")]),
    );
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let to: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let heard = Arc::new(AtomicUsize::new(0));
    let into = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/heap/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    into.fetch_add(1, Ordering::Relaxed);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    let mut counts = [0; 5];
    let mut sent = [0; 2];
    let client = uncounted(|| sim.tcp_stand_in_dialling(host(3), to, 0xc1, WhatAmI::Client));
    let held = held_after(|| {
        let before = sim.sent_by(at);
        counts[0] = counted(|| {
            reads_until(&sim, &listener, "CONTROL: the client's face", || {
                listener.faces_up() == 1
            });
        });
        sent[0] = sim.sent_by(at) - before;
        counts[1] = counted(|| {
            puts(
                &sim,
                &listener,
                &client,
                &heard,
                "CONTROL: the client's puts",
            )
        });
        counts[2] = counted(|| {
            uncounted(|| client.send(Command::Close));
            reads_until(&sim, &listener, "CONTROL: the client's face to go", || {
                listener.faces_up() == 0
            });
        });
    });
    if FACES_LIE_IN_THE_OPENS_MEMORY {
        assert_eq!(
            held, 0,
            "the client's face gives back what it took of the heap as it goes (seed {seed:#x})"
        );
    }
    let other = uncounted(|| sim.tcp_stand_in_dialling(host(4), to, 0xc2, second));
    let before = sim.sent_by(at);
    counts[3] = counted(|| {
        reads_until(&sim, &listener, "CONTROL: the second node's face", || {
            listener.faces_up() == 1
        });
    });
    sent[1] = sim.sent_by(at) - before;
    counts[4] = counted(|| {
        puts(
            &sim,
            &listener,
            &other,
            &heard,
            "CONTROL: the second node's puts",
        )
    });
    uncounted(|| drop((client, other)));
    (counts, sent)
}

/// What [`faces_in_turn_counted`] read, each phase by its name.
fn named(counts: [u64; 5]) -> String {
    PHASES
        .iter()
        .zip(counts)
        .map(|(phase, count)| format!("{phase}: {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A listening peer takes a client's puts and its close, and a second node's puts, with nothing of
/// the heap, and takes a peer's face with no more of it than a client's: what a face's node
/// announces itself as changes nothing of what its face holds, which lies in the memory the open
/// reserved. A face's own coming up is compared here, and held to none where the build fixes a
/// session's storage at its open (`a_face_accepted_after_the_open_takes_nothing_of_the_heap`).
/// CONTROL: each face comes up, each put is heard and the client's
/// face goes, within the counted reads, and the second client's face takes what the first's did.
/// Turned red by a put or a close that allocates, or by a peer's face that takes more than a
/// client's, which the message names by phase.
#[test]
fn a_listener_takes_a_peers_face_and_its_puts_as_a_clients() {
    each_seed(|seed| {
        let (clients, _) = faces_in_turn_counted(seed, WhatAmI::Client);
        let (peer, _) = faces_in_turn_counted(seed, WhatAmI::Peer);
        let read = format!(
            "seed {seed:#x}; a client second: {}; a peer second: {}",
            named(clients),
            named(peer)
        );
        assert_eq!(
            clients[3], clients[0],
            "CONTROL: the second client's face takes what the first's did ({read})"
        );
        for counts in [clients, peer] {
            assert_eq!(
                [counts[1], counts[2], counts[4]],
                [0; 3],
                "the puts and the close allocate nothing ({read})"
            );
        }
        assert_eq!(
            peer[3], clients[3],
            "a peer's face takes no more than a client's ({read})"
        );
    });
}

/// A listening peer takes the face of a node that dials it after its open with nothing of the
/// heap, the first face and the one after it alike, where the build fixes a session's storage at
/// its open (`SESSION_FIXED_STORAGE`, as the C library's builds do): the link the port hands
/// over, its buffers and the face lie in the memory the open reserved. A build whose links hold
/// their batches as zenoh's pipeline does (`link-pipeline`) takes those of the allocator at each
/// link, and nothing beside them ([`link_blocks`]). A build whose sessions keep their growable
/// storage holds a handshake's bytes on the heap by design, and is held to the CONTROL
/// alone, [`faces_in_turn_counted`]'s, each face comes up within its counted reads.
/// Turned red by an accept, a link or a face made of the heap, which the message names by phase.
#[test]
fn a_face_accepted_after_the_open_takes_nothing_of_the_heap() {
    each_seed(|seed| {
        let (counts, sent) = faces_in_turn_counted(seed, WhatAmI::Client);
        assert!(
            sent.iter().all(|sent| *sent > 0),
            "CONTROL: the listener answered each handshake (seed {seed:#x}; {sent:?})"
        );
        if FACES_LIE_IN_THE_OPENS_MEMORY {
            assert_eq!(
                [counts[0], counts[3]],
                sent.map(|sent| link_blocks(true, sent)),
                "a face accepted after the open allocates (seed {seed:#x}; {})",
                named(counts)
            );
        }
    });
}

/// A peer listening on a `udp/` port takes the face of a node that dials it after its open with
/// nothing of the heap, where the build fixes a session's storage at its open
/// (`SESSION_FIXED_STORAGE`): the link the port sorts out for the new source, its buffers and the
/// face lie in the memory the open reserved, but for the batches of a pipeline's link
/// ([`link_blocks`]). A build whose faces take memory of their own
/// ([`FACES_LIE_IN_THE_OPENS_MEMORY`]) is held to the CONTROL alone: the port is bound and the face
/// comes up within the counted reads.
/// Turned red by a link, a handshake or a face of the acceptor made of the heap.
#[cfg(feature = "udp-listen")]
#[test]
fn a_udp_face_accepted_after_the_open_takes_nothing_of_the_heap() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let at = SocketAddr::new(host(2), 7447);
        let listener = sim.open_ip_on(
            host(2),
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xa4),
                    ..config
                })
                .listen(vec![format!("udp/{at}")]),
        );
        assert_eq!(
            crate::tests::listened(&listener).len(),
            1,
            "CONTROL: the udp/ port is bound"
        );
        let client = uncounted(|| sim.udp_stand_in_dialling(host(3), at, 0xc3, WhatAmI::Client));
        let before = sim.sent_by(at.ip());
        let face = counted(|| {
            reads_until(&sim, &listener, "CONTROL: the client's face", || {
                listener.faces_up() == 1
            });
        });
        let sent = sim.sent_by(at.ip()) - before;
        assert!(
            sent > 0,
            "CONTROL: the listener answered the handshake (seed {seed:#x})"
        );
        uncounted(|| drop(client));
        if FACES_LIE_IN_THE_OPENS_MEMORY {
            assert_eq!(
                face,
                link_blocks(false, sent),
                "a udp/ face accepted after the open allocated {face} block(s) of the heap (seed {seed:#x})"
            );
        }
    });
}
