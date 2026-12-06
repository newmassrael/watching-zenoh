// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The application machine on a session: one subscriber for each pattern of the sidecar's rows,
//! whose callback hands each sample it is given to the switchboard
//! ([`SwitchboardRegistry::dispatch_pattern`]) and steps the machine when a row fired.
//!
//! The engine is reached through the session's own subscribers and no hook of its own, so the key
//! a row is matched against is the one the subscriber resolved, whichever alias the peer wrote it
//! with. Which engine the session runs on is the opener's choice; this module reads only the API.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use wz_session_core::reliability::Reliability;
use wz_session_core::sample_kind::SampleKind;
use wz_session_core::sink::SampleRef;
use wz_session_core::switchboard::SwitchboardRegistry;
use zenoh::pubsub::Subscriber;
use zenoh::sample::Sample;
use zenoh::{Session, Wait};

use crate::{register_bindings, Engine, SensorMonitorInjector, SensorMonitorPolicy};

/// The subscribers [`attach`] declared, and the count of the rows they fired. Dropping it
/// undeclares them.
pub struct Attached {
    subscribers: Vec<Subscriber<()>>,
    fired: Arc<AtomicUsize>,
}

impl Attached {
    /// The rows fired since the attach, every subscriber's together.
    pub fn fired(&self) -> usize {
        self.fired.load(Ordering::Acquire)
    }

    /// The patterns subscribed to, one subscriber each.
    pub fn subscribed(&self) -> Vec<String> {
        self.subscribers
            .iter()
            .map(|subscriber| subscriber.key_expr().to_string())
            .collect()
    }

    /// Undeclare every subscriber, answering the first refusal after trying each.
    pub fn undeclare(self) -> zenoh::Result<()> {
        let mut first = Ok(());
        for subscriber in self.subscribers {
            let undeclared = subscriber.undeclare().wait();
            if first.is_ok() {
                first = undeclared;
            }
        }
        first
    }
}

/// Subscribe `session` to each pattern the sidecar's rows name, handing every sample to the rows
/// of that pattern with `engine` as their injector, and stepping `engine` after a sample that
/// fired one. A pattern the session refuses ends the attach with its refusal, and the subscribers
/// declared before it are undeclared.
pub fn attach(
    session: &Session,
    engine: Arc<Mutex<Engine<SensorMonitorPolicy>>>,
) -> zenoh::Result<Attached> {
    let mut board = SwitchboardRegistry::new();
    register_bindings(&mut board);
    let board = Arc::new(board);
    let fired = Arc::new(AtomicUsize::new(0));
    let mut attached = Attached {
        subscribers: Vec::new(),
        fired: fired.clone(),
    };
    for pattern in board.patterns() {
        let pattern = pattern.to_owned();
        let callback = {
            let (board, engine, fired, pattern) = (
                board.clone(),
                engine.clone(),
                fired.clone(),
                pattern.clone(),
            );
            move |sample: Sample| {
                let fired_now = dispatch(&board, &pattern, &sample, &engine);
                fired.fetch_add(fired_now, Ordering::AcqRel);
            }
        };
        match session
            .declare_subscriber(pattern)
            .callback(callback)
            .wait()
        {
            Ok(subscriber) => attached.subscribers.push(subscriber),
            Err(refused) => {
                // The refusal is the answer; an undeclaration that fails too adds nothing to it.
                let _ = attached.undeclare();
                return Err(refused);
            }
        }
    }
    Ok(attached)
}

/// One sample through the rows of `pattern`, answering how many fired.
fn dispatch(
    board: &SwitchboardRegistry,
    pattern: &str,
    sample: &Sample,
    engine: &Mutex<Engine<SensorMonitorPolicy>>,
) -> usize {
    let payload = sample.payload().to_bytes();
    let kind = match sample.kind() {
        zenoh::sample::SampleKind::Put => SampleKind::Put,
        zenoh::sample::SampleKind::Delete => SampleKind::Del,
    };
    // No row reads how the sample was carried, and the API states it only under `unstable`.
    let sample = SampleRef::new(
        sample.key_expr().as_str(),
        &payload,
        kind,
        Reliability::Reliable,
    );
    // A callback that panicked while it held the engine left it between two whole steps.
    let mut engine = engine.lock().unwrap_or_else(PoisonError::into_inner);
    let fired = board.dispatch_pattern(
        pattern,
        &sample,
        &mut SensorMonitorInjector::new(&mut engine),
    );
    if fired > 0 {
        engine.step();
    }
    fired
}
