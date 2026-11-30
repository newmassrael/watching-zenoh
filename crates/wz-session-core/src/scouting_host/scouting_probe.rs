// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The scouting machine driven through whole windows, one after another, by the entry its host
//! pumps it through: each window is opened, answered by one Hello and closed by its timeout. The
//! rounds run in one function that is never inlined, so a profiler can charge the machine's work
//! to it and divide by the rounds. The events go in through `process_event` and
//! `process_event_with` alone, which every form of the generated machine answers.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use core::future::{Future, Pending};

use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;
use wz_runtime_core::{Runtime, RuntimeError};

use super::{
    new_scouting_engine, HelloRecord, ScoutEngine, ScoutParams, ScoutingActions,
    SCOUTING_TIMEOUT_DEFAULT_MS, SCOUTING_WHAT_DEFAULT,
};
use crate::scout_responder::{hello_datagram, ResponderIdentity};
use crate::scouting::{ScoutingEvent, ScoutingEventData, ScoutingHelloReceivedRef, ScoutingState};

/// How many windows the machine is driven through.
const ROUNDS: u32 = 100;

/// The locator the answering peer advertises.
const PEER_LOCATOR: &str = "tcp/192.0.2.7:7447";

/// A runtime whose locks are std's and that runs no task: the machine is pumped from the test's
/// own thread.
struct ProbeRuntime;

impl Runtime for ProbeRuntime {
    type JoinHandle<T>
        = Pending<Result<T, RuntimeError>>
    where
        T: Send + 'static;
    type Mutex<T>
        = std::sync::Mutex<T>
    where
        T: Send + 'static;
    type RwLock<T>
        = std::sync::RwLock<T>
    where
        T: Send + Sync + 'static;

    fn spawn<F>(&self, _fut: F) -> Self::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        unreachable!("a scouting window spawns no task")
    }

    fn with_mutex_mut<T, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U
    where
        T: Send + 'static,
    {
        f(&mut *mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    fn new_mutex<T>(value: T) -> Self::Mutex<T>
    where
        T: Send + 'static,
    {
        std::sync::Mutex::new(value)
    }

    fn new_rwlock<T>(value: T) -> Self::RwLock<T>
    where
        T: Send + Sync + 'static,
    {
        std::sync::RwLock::new(value)
    }
}

/// The machine as a host with a heap builds it.
type ProbeEngine = ScoutEngine<Arc<ScoutingActions<ProbeRuntime>>>;

/// `rounds` windows on `engine`, each opened, answered by `hello` and closed by its timeout, the
/// machine's state asserted after every event it takes and the actions' counts after every
/// window.
#[inline(never)]
fn scout_rounds(
    actions: &ScoutingActions<ProbeRuntime>,
    engine: &mut ProbeEngine,
    hello: &[u8],
    rounds: u32,
) {
    for round in 1..=rounds {
        engine.process_event(ScoutingEvent::SessionOpenRequested);
        assert_eq!(
            engine.get_current_state(),
            ScoutingState::Sending,
            "round {round}: the window opens"
        );
        let scout = ProbeRuntime::with_mutex_mut(&actions.pending_scout, |slot| slot.take());
        assert_eq!(
            scout.and_then(|frame| frame.first().map(|h| h & 0x1f)),
            Some(wire_const::S_MID_SCOUT),
            "round {round}: the window stages a Scout"
        );
        engine.process_event(ScoutingEvent::ScoutTxDone);
        assert_eq!(
            engine.get_current_state(),
            ScoutingState::AwaitingHello,
            "round {round}: the Scout went out"
        );
        // Staged as the pump stages it, so the machine's action records a decoded Hello.
        assert!(
            actions.record().stage(hello, false),
            "round {round}: the Hello decodes"
        );
        engine.process_event_with(
            ScoutingEvent::HelloReceived,
            ScoutingEventData::HelloReceived(ScoutingHelloReceivedRef { exit_on_first: 0 }),
        );
        assert_eq!(
            engine.get_current_state(),
            ScoutingState::AwaitingHello,
            "round {round}: a survey window stays open past its Hello"
        );
        engine.process_event(ScoutingEvent::ScoutTimerElapsed);
        assert_eq!(
            engine.get_current_state(),
            ScoutingState::Idle,
            "round {round}: the timeout closes the window"
        );
        let trace = actions.trace_snapshot();
        assert_eq!(
            (
                trace.scout_emit,
                trace.record_hello,
                trace.scout_timeout,
                trace.tx_failed
            ),
            (round, round, round, 0),
            "round {round}: one Scout, one Hello and one timeout a window"
        );
    }
}

/// A hundred survey windows on one machine built as a host builds it, each opened, answered by
/// one Hello and closed by its timeout: every window ends in `Idle`, and the record holds the
/// peer's Hello once a window. Turned red by a machine that leaves `AwaitingHello` on a survey
/// window's Hello, that does not close a window on its timeout, or that does not reopen from
/// `Idle`.
#[test]
fn a_hundred_windows_each_take_one_hello_and_close_on_their_timeout() {
    let actions = ScoutingActions::<ProbeRuntime>::new(ScoutParams {
        what: SCOUTING_WHAT_DEFAULT,
        zid: None,
        timeout_ms: SCOUTING_TIMEOUT_DEFAULT_MS,
        exit_on_first: false,
    });
    let mut engine = new_scouting_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    assert_eq!(engine.get_current_state(), ScoutingState::Idle);
    let peer = ResponderIdentity::try_new(
        WhatAmI::Router,
        vec![0x5A, 0x01],
        vec![String::from(PEER_LOCATOR)],
    )
    .expect("a zid a Hello holds");
    let hello = hello_datagram(&peer).expect("the peer's Hello encodes");

    scout_rounds(&actions, &mut engine, &hello, ROUNDS);

    let hellos = actions.scouted_hellos();
    assert_eq!(hellos.len(), ROUNDS as usize);
    assert!(hellos.iter().all(|h| h.locators == [PEER_LOCATOR]));
    assert_eq!(actions.discovered_locator().as_deref(), Some(PEER_LOCATOR));
}
