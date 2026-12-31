// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The frames a link did not write (`LinkFacts::frames_lost_this_life`), read by the program while the
//! session's read task steps the link on a thread of its own: the read task beside the program's
//! asks is the subject, which the simulated world, stepped on the test's thread, cannot hold. The
//! two ends are the engine itself over loopback, a listener and a session that dials it, each
//! stepped by its read task; a wait is for what the step before brought about, and [`STALL`] only
//! names one that never comes. What the facts say of a link's ends is `tests::link_facts`'s.

use std::ops::Deref;
use std::time::{Duration, Instant};

use wz_capi_port::{LinkFacts, SessionDrive};
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, open_with, Engine};
use crate::{CoopConfig, EngineHold};

/// A session whose read task is running, closed when it is let go of.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }
}

impl Deref for Stepped {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.0
    }
}

impl Drop for Stepped {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
    }
}

/// How long a wait may take before the test calls the run stalled: a guard, never a verdict.
const STALL: Duration = Duration::from_secs(20);

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < deadline, "STALL: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A peer that listens on a loopback port the kernel picks and dials nothing, with the endpoint
/// it is bound to.
fn listening() -> (Stepped, String) {
    let engine = open_with(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
    );
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    (Stepped::new(engine), endpoint)
}

/// A client that dials `endpoint` as zid `id`.
fn dialling(endpoint: &str, id: u8) -> Stepped {
    Stepped::new(open_with(
        client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(id),
                ..asks
            })
            .dial(vec![endpoint.to_owned()]),
    ))
}

/// What `side` says of its one link.
fn facts(side: &Engine) -> Option<LinkFacts> {
    side.face_link_facts_at(0).map(|(_, _, facts)| facts)
}

fn synced(side: &Engine) -> bool {
    facts(side).is_some_and(|facts| facts.declarations_synced)
}

/// Each end reads its link's lost frames at every ask while its read task steps the link, none
/// lost over loopback: the count is read through what the face's wire keeps of its session, never
/// through a lend of the place the read task may hold. Turned red by a count read through that lend
/// (an ask that finds the place held reads none) or by a wire that keeps no count.
#[test]
fn each_end_reads_its_links_lost_frames_while_the_link_is_stepped() {
    let (listener, endpoint) = listening();
    let client = dialling(&endpoint, 0xc3);
    until("both ends to read their link synced", || {
        synced(&listener) && synced(&client)
    });
    for _ in 0..200 {
        for side in [&listener, &client] {
            assert_eq!(
                facts(side).map(|facts| facts.frames_lost_this_life),
                Some(Some(0)),
                "read at every ask, none lost"
            );
        }
        std::thread::sleep(Duration::from_micros(200));
    }
}
