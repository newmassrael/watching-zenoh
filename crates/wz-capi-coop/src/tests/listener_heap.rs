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
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::redial_heap::{counted, uncounted};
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
/// of `seed`, the second node announcing itself as `second`.
fn faces_in_turn_counted(seed: u64, second: WhatAmI) -> [u64; 5] {
    let sim = Sim::new(seed);
    let at = host(2);
    let listener = sim.open_ip_on(
        at,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![format!("tcp/{at}:0")],
            ..client_config()
        },
    );
    let endpoint = listener.listening().pop().expect("one port is bound");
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
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    into.fetch_add(1, Ordering::Relaxed);
                }),
            },
        )
        .expect("the session declares the subscriber");
    let mut counts = [0; 5];
    let client = uncounted(|| sim.tcp_stand_in_dialling(host(3), to, 0xc1, WhatAmI::Client));
    counts[0] = counted(|| {
        reads_until(&sim, &listener, "CONTROL: the client's face", || {
            listener.faces_up() == 1
        });
    });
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
    let other = uncounted(|| sim.tcp_stand_in_dialling(host(4), to, 0xc2, second));
    counts[3] = counted(|| {
        reads_until(&sim, &listener, "CONTROL: the second node's face", || {
            listener.faces_up() == 1
        });
    });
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
    counts
}

/// A listening peer takes a client's face, its puts and its close, then a second node's face and
/// its puts, a client's or a peer's, with nothing of the heap: each face, its link and what it
/// puts lie in the memory the open reserved, and a face that went gives its place to the next.
/// CONTROL: each face comes up, each put is heard and the client's face goes, within the counted
/// reads. Turned red by a phase that allocates, which the message names.
#[test]
fn a_listener_takes_faces_in_turn_and_their_puts_with_nothing_allocated() {
    for (second, named) in [(WhatAmI::Client, "a client"), (WhatAmI::Peer, "a peer")] {
        each_seed(|seed| {
            let counts = faces_in_turn_counted(seed, second);
            let read: Vec<String> = PHASES
                .iter()
                .zip(counts)
                .map(|(phase, count)| format!("{phase}: {count}"))
                .collect();
            assert_eq!(
                counts,
                [0; 5],
                "the second node {named}, seed {seed:#x}: {}",
                read.join(", ")
            );
        });
    }
}
