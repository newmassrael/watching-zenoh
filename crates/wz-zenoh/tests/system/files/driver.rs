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
// sessions a program's own runtime drives;
// upstream has no file of them, and none of them is upstream's.

//! A session opened for a driver of the program's (`program-driver`), turned by `SessionDriver::drive`
//! on the single-threaded runtime of a thread the test makes: the reactor waits on the host's sockets,
//! which is what is read here. What a driven session does in its turns is read in the simulated world,
//! whose every session is one.

use std::sync::{mpsc, Mutex};
use std::thread;

use wz_host_test_support::stall::until;
use zenoh::Wait;

use super::{listening, matched, peer};

/// The name of the thread whose runtime runs the driver.
const DRIVER_THREAD: &str = "the-programs-runtime";

/// What a peer puts to a session opened for a driver is heard on the driver's thread alone, whether it
/// was put before the driver ran or after, and closing the session ends the drive. Turned red by an
/// open for a driver that leaves a task of the library reading the session, or by a turn whose delivery
/// is queued to the receive runtime, each heard on another thread; never answers where a close does not
/// end the run.
#[test]
fn a_session_opened_for_a_driver_is_read_by_its_driver_alone() {
    let (other, at) = listening();
    let (driven, driver) = zenoh::open(peer(&[], &[&at]))
        .for_driver()
        .wait()
        .expect("the dialling peer opens for a driver");
    let (told, heard) = mpsc::channel();
    let told = Mutex::new(told);
    let _subscriber = driven
        .declare_subscriber("lab/driven/put")
        .callback(move |sample| {
            let on = thread::current().name().map(str::to_owned);
            let put = sample.payload().try_to_string().map(String::from);
            let told = told.lock().expect("no callback panicked");
            let _ = told.send((put.expect("a text"), on));
        })
        .wait()
        .expect("declares");
    let publisher = other.declare_publisher("lab/driven/put").wait();
    let publisher = publisher.expect("declares");
    publisher.put("early").wait().expect("puts");
    let driving = thread::Builder::new()
        .name(DRIVER_THREAD.to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime");
            runtime.block_on(driver.drive());
        })
        .expect("a thread");
    matched(&publisher);
    publisher.put("late").wait().expect("puts");
    let mut last = String::new();
    while last != "late" {
        let (put, on) = until("the driven session hearing the put", || {
            heard.try_recv().ok()
        });
        assert_eq!(on.as_deref(), Some(DRIVER_THREAD), "{put} was heard there");
        last = put;
    }
    driven.close().wait().expect("closes");
    until("the drive of the closed session ending", || {
        driving.is_finished()
    });
    driving.join().expect("the drive ends well");
}
