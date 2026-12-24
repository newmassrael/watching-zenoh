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

/// A wait for a get's replies inside a callback, which would wait for the turn that runs the callback,
/// is refused by name: a receive with its error, and a step of an iteration, which cannot return one,
/// with a panic that says it. CONTROL: the same get asked outside a callback is answered. Never answers
/// with a callback the engine runs outside the guard, or a receive or a step that does not ask it.
#[test]
fn a_blocking_wait_inside_a_callback_is_refused_by_name() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let _queryable = answering(&listener, "lab/d4/ask", "answer");
        assert_eq!(answers(&world, &listener, "lab/d4/ask"), ["answer"]);
        let (teller, refusals) = channel();
        let teller = Mutex::new(teller);
        let asking = crate::Session::clone(&listener);
        let subscriber = listener
            .declare_subscriber("lab/d4/put")
            .callback(move |_| {
                let ask = || asking.get("lab/d4/ask").wait().expect("asks");
                let received = ask().recv().err().map(|error| error.to_string());
                let replies = ask();
                let iterated = panicked(|| replies.iter().count());
                let owned = panicked(|| ask().into_iter().count());
                let _ = teller.lock().unwrap().send([received, iterated, owned]);
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        dialler.put("lab/d4/put", "go").wait().expect("puts");
        world.turns_to_rest();
        // It holds the session, whose close waits for its last handle.
        subscriber.undeclare().wait().expect("undeclares");
        let [refused] = <[_; 1]>::try_from(told(&refusals)).expect("the callback ran once");
        for (wait, refused) in ["a receive", "an iteration", "an owned iteration"]
            .into_iter()
            .zip(refused)
        {
            let Some(refused) = refused else {
                panic!("{wait} inside the callback was not refused");
            };
            assert!(
                refused.contains("inside a callback of the cooperative engine"),
                "{wait}: {refused}"
            );
        }
    });
}
