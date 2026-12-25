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
// what a session answers inside a call of the program's transport;
// upstream has no file of them, and none of them is upstream's.

//! A call into a session made from inside the send of its own transport, which holds what the session
//! sends with, is refused there or left for later, and waits for nothing. The sessions meet in the
//! simulated world (`crate::api::sim_world`), whose program makes the call.

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use zenoh_core::Wait;

use super::two_peers::told;
use crate::api::sim_world::World;

/// The key the peers put on.
const KEY: &str = "lab/inside/put";

/// How long the close of a session let go of may take on its own thread before the test calls the
/// run stalled: a guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// A put, a declaration and a close made from inside the session's own send are errors there, and a
/// subscriber let go of there is gone. CONTROL: the put the send carries reaches its subscriber, and
/// the session takes the same calls once it returned. Turned red, or hung, by a transport made with
/// no reader of its calling thread that takes the caller for another
/// (`AppTransport::calls_program_for`), or a close that does not ask first (`Closee::may_wait`).
#[test]
fn a_session_called_inside_its_own_transports_send_waits_for_nothing() {
    let world = World::new();
    let [listener, dialler] = world.two_peers(["", ""]);
    let heard = listener.declare_subscriber(KEY).wait().expect("declares");
    let leaving = dialler
        .declare_subscriber("lab/inside/left")
        .wait()
        .expect("declares");
    world.turns_to_rest();

    let (teller, answers) = channel();
    let session = crate::Session::clone(&dialler);
    world.calls_inside(&dialler, move || {
        drop(leaving);
        let refused = [
            session.put(KEY, "inside").wait().is_err(),
            session.declare_subscriber("lab/inside/new").wait().is_err(),
            session.close().wait().is_err(),
        ];
        teller.send((refused, session.is_closed())).expect("told");
    });
    dialler.put(KEY, "outer").wait().expect("puts");
    assert_eq!(told(&answers), [([true; 3], false)]);
    dialler.put(KEY, "after").wait().expect("CONTROL: puts");
    let _after = dialler
        .declare_subscriber("lab/inside/new")
        .wait()
        .expect("CONTROL: declares");
    world.turns_to_rest();
    let heard: Vec<String> = std::iter::from_fn(|| heard.try_recv().ok().flatten())
        .map(|sample| {
            let payload = sample.payload().try_to_string();
            payload.expect("text").into_owned()
        })
        .collect();
    assert_eq!(heard, ["outer", "after"], "CONTROL: what the sends carried");
}

/// The last instance of a session let go of inside its own transport's send closes it once the send
/// returned, and the thread that let it go waits for nothing. Turned red by a drop that closes the
/// session there, which gives up only at the close's own bound, or one that never closes it.
#[test]
fn a_session_let_go_of_inside_its_own_transports_send_closes_after_it() {
    let world = World::new();
    let [listener, dialler] = world.two_peers(["", ""]);
    // A put no peer subscribes to is not sent.
    let _heard = listener.declare_subscriber(KEY).wait().expect("declares");
    let publisher = dialler.declare_publisher(KEY).wait().expect("declares");
    world.turns_to_rest();

    let (teller, answers) = channel();
    let (hand, taken) = channel::<crate::Session>();
    world.calls_inside(&dialler, move || {
        let session = taken.recv().expect("the session is handed over");
        let left = session.downgrade();
        let at = Instant::now();
        drop(session);
        teller.send((left, at.elapsed())).expect("told");
    });
    hand.send(dialler.into_session()).expect("hands it over");
    publisher.put("last").wait().expect("puts");
    let (left, took) = answers.try_recv().expect("the call was made");
    assert!(took < Duration::from_secs(5), "waited {took:?}");
    let until = Instant::now() + STALL;
    while !left.is_closed() {
        assert!(Instant::now() < until, "STALL: the session never closed");
        std::thread::yield_now();
    }
}
