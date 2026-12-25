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
// what a call inside a callback of the engine answers;
// upstream has no file of them, and none of them is upstream's.

//! A call made inside a callback of the cooperative engine that would wait for the thread the callback
//! runs on is refused by name (D4). The sessions meet in the simulated world
//! (`crate::api::sim_world`), each opened for a driver, whose turn is the thread; what the callbacks of a
//! host's receive runtime do on its threads is the host's (`tests/system/files/read_team.rs`).

use std::sync::mpsc::channel;
use std::sync::Mutex;

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::queries::{answering, answers};
use super::two_peers::told;
use crate::api::sim_world::World;

/// The message of a panic the closure `step` ends with, or `None` when it returns.
fn panicked<R>(step: impl FnOnce() -> R) -> Option<String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(step))
        .err()
        .map(|panic| panic.downcast_ref::<String>().cloned().unwrap_or_default())
}

/// A wait for a get's replies inside a callback of the one thread that turns the session, which would
/// wait for the turn that runs the callback, is refused by name: a receive with its error, whatever
/// its bound, and a step of an iteration, which cannot return one, with a panic that says it. CONTROL:
/// the same get asked outside a callback is answered. Never answers with a turn made outside the guard
/// (`InEngineTurn`), or a receive or a step that does not ask it.
#[test]
fn a_blocking_wait_inside_a_callback_is_refused_by_name() {
    use std::time::{Duration, Instant};

    use crate::handlers::RingChannel;

    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let _queryable = answering(&dialler, "lab/d4/ask", "answer");
        world.turns_to_rest();
        assert_eq!(answers(&world, &listener, "lab/d4/ask"), ["answer"]);
        let (teller, refusals) = channel();
        let teller = Mutex::new(teller);
        let asking = crate::Session::clone(&listener);
        let subscriber = listener
            .declare_subscriber("lab/d4/put")
            .callback(move |_| {
                let bound = Duration::from_secs(3_600);
                let ask = || asking.get("lab/d4/ask").wait().expect("asks");
                let ring = || {
                    let get = asking.get("lab/d4/ask").with(RingChannel::new(1));
                    get.wait().expect("asks")
                };
                let said = |error: zenoh_result::Error| error.to_string();
                let replies = ask();
                let _ = teller.lock().unwrap().send([
                    ask().recv().err().map(said),
                    ask().recv_timeout(bound).err().map(said),
                    ask().recv_deadline(Instant::now() + bound).err().map(said),
                    ring().recv().err().map(said),
                    ring().recv_timeout(bound).err().map(said),
                    ring().recv_deadline(Instant::now() + bound).err().map(said),
                    panicked(|| replies.iter().count()),
                    panicked(|| ask().into_iter().count()),
                ]);
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        dialler.put("lab/d4/put", "go").wait().expect("puts");
        world.turns_to_rest();
        // It holds the session, whose close waits for its last handle.
        subscriber.undeclare().wait().expect("undeclares");
        let [refused] = <[_; 1]>::try_from(told(&refusals)).expect("the callback ran once");
        for (wait, refused) in [
            "a receive",
            "a receive with a timeout",
            "a receive with a deadline",
            "a ring's receive",
            "a ring's receive with a timeout",
            "a ring's receive with a deadline",
            "an iteration",
            "an owned iteration",
        ]
        .into_iter()
        .zip(refused)
        {
            let Some(refused) = refused else {
                panic!("{wait} inside the callback was not refused");
            };
            assert!(
                refused.contains("would wait for the thread that runs the callback"),
                "{wait}: {refused}"
            );
        }
    });
}

/// What has arrived already is given inside a callback that may not wait: the values of a channel and
/// of a ring, the end of a channel whose senders are gone, and an iteration's steps up to that end.
/// Turned red by a refusal made before what has arrived is looked for (`wait_for`).
#[test]
fn a_receive_inside_a_callback_gives_what_has_arrived() {
    use crate::handlers::{FifoChannel, IntoHandler, RingChannel};

    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let (teller, received) = channel();
        let teller = Mutex::new(teller);
        let _subscriber = listener
            .declare_subscriber("lab/d4/put")
            .callback(move |_| {
                let [(one, first), (two, second), (three, third)] =
                    [(); 3].map(|()| FifoChannel::new(1).into_handler());
                let (into_ring, ring) = RingChannel::new(1).into_handler();
                for sender in [&one, &two, &three, &into_ring] {
                    sender.call(7);
                }
                drop((two, three));
                let _ = teller.lock().unwrap().send((
                    first.recv().ok(),
                    ring.recv().ok(),
                    second.iter().collect::<Vec<u32>>(),
                    second.recv().is_err(),
                    third.into_iter().collect::<Vec<u32>>(),
                ));
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        dialler.put("lab/d4/put", "go").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(
            told(&received),
            [(Some(7), Some(7), vec![7], true, vec![7])]
        );
    });
}
