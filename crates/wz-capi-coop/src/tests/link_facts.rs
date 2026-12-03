// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session says of each of its links beside its row (`SessionEngine::face_link_facts_at`):
//! the end that opened it, as its establishment said, whether both ends told each other their
//! declarations, and the frames it did not write. The two ends are the engine itself over loopback, a listener and a session that
//! dials it, each stepped by its read task; a wait is for what the step before brought about, and
//! [`STALL`] only names one that never comes.

use std::ops::Deref;
use std::time::{Duration, Instant};

use wz_capi_port::{LinkFacts, LinkRole, SessionDrive, SessionEngine};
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
/// it is bound to. `tune` states what a test changes.
fn listening(tune: impl FnOnce(&mut CoopConfig)) -> (Stepped, String) {
    let mut config = CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        ..client_config()
    };
    tune(&mut config);
    let engine = open_with(config);
    let endpoint = engine.listening().pop().expect("one port is bound");
    (Stepped::new(engine), endpoint)
}

/// A session that dials `endpoint` as zid `id`, a client unless `tune` says otherwise.
fn dialling(endpoint: &str, id: u8, tune: impl FnOnce(&mut CoopConfig)) -> Stepped {
    let mut config = CoopConfig {
        endpoints: vec![endpoint.to_owned()],
        zid: config_zid(id),
        ..client_config()
    };
    tune(&mut config);
    Stepped::new(open_with(config))
}

/// What `side` says of its one link.
fn facts(side: &Engine) -> Option<LinkFacts> {
    side.face_link_facts_at(0).map(|(_, _, facts)| facts)
}

fn synced(side: &Engine) -> bool {
    facts(side).is_some_and(|facts| facts.declarations_synced)
}

/// The listener reads the link it took as accepted and the client its own as dialled, each beside
/// the row the connectivity walk reads at the same cursor, and both read synced once each told the
/// other what it held: a peer and a client end their declarations with no Final. Turned red by a
/// role read from the face's place rather than the establishment, or by a sync that waits for a
/// Final the client is never sent.
#[test]
fn each_end_of_a_link_says_which_side_opened_it() {
    let (listener, endpoint) = listening(|_| {});
    let client = dialling(&endpoint, 0xc1, |_| {});
    until("both ends to read their link synced", || {
        synced(&listener) && synced(&client)
    });
    assert_eq!(
        facts(&listener).map(|facts| facts.role),
        Some(LinkRole::Accepted)
    );
    assert_eq!(
        facts(&client).map(|facts| facts.role),
        Some(LinkRole::Dialled)
    );
    assert_eq!(
        listener.face_link_facts_at(0).map(|(row, _, _)| row),
        listener.face_link_at(0).map(|(row, _)| row),
        "the facts ride beside the row the walk reads"
    );
    assert!(listener.face_link_facts_at(1).is_none(), "one link");
}

/// Each end reads its link's lost frames at every ask while its read task steps the link, none
/// lost over loopback: the count is read through what the face's wire keeps of its session, never
/// through a lend of the place the read task may hold. Turned red by a count read through that lend
/// (an ask that finds the place held reads none) or by a wire that keeps no count.
#[test]
fn each_end_reads_its_links_lost_frames_while_the_link_is_stepped() {
    let (listener, endpoint) = listening(|_| {});
    let client = dialling(&endpoint, 0xc3, |_| {});
    until("both ends to read their link synced", || {
        synced(&listener) && synced(&client)
    });
    for _ in 0..200 {
        for side in [&listener, &client] {
            assert_eq!(
                facts(side).map(|facts| facts.lost_frames),
                Some(Some(0)),
                "read at every ask, none lost"
            );
        }
        std::thread::sleep(Duration::from_micros(200));
    }
}

/// Two peers end their declarations with the `DeclareFinal` of the initial interest, so each reads
/// its link synced only once the other's arrived: a listener whose config sends none leaves the
/// dialling peer unsynced, while the listener, which the dialler sent its Final, reads synced. The
/// CONTROL is the dialler's link standing, dialled, its own replay told. Turned red by a sync that
/// reads the session's side alone between two peers.
#[test]
fn two_peers_read_their_link_synced_only_once_the_remotes_final_arrived() {
    let (listener, endpoint) = listening(|config| config.initial_interest = false);
    let peer = dialling(&endpoint, 0xc2, |config| {
        config.whatami = WhatAmI::Peer;
        config.initial_interest = true;
    });
    until("the listener to read the dialler's Final", || {
        synced(&listener)
    });
    let deadline = Instant::now() + Duration::from_millis(200);
    while Instant::now() < deadline {
        let facts = facts(&peer).expect("CONTROL: the dialler's link stands");
        assert_eq!(facts.role, LinkRole::Dialled, "CONTROL");
        assert!(
            !facts.declarations_synced,
            "the listener sent no Final, so the dialler's link is not synced"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
