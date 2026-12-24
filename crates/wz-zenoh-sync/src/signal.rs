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
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-sync 1.10.2, file
// src/signal.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).
use std::sync::{
    atomic::{AtomicBool, Ordering::*},
    Arc,
};

use tokio::sync::Semaphore;

#[derive(Debug, Clone)]
pub struct Signal {
    shared: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    semaphore: Semaphore,
    triggered: AtomicBool,
}

impl Signal {
    pub fn new() -> Self {
        Signal {
            shared: Arc::new(Inner {
                semaphore: Semaphore::new(0),
                triggered: AtomicBool::new(false),
            }),
        }
    }

    pub fn trigger(&self) {
        let result = self
            .shared
            .triggered
            .compare_exchange(false, true, AcqRel, Acquire);

        if result.is_ok() {
            // The maximum # of permits is defined in tokio doc.
            // https://docs.rs/tokio/latest/tokio/sync/struct.Semaphore.html#method.add_permits
            self.shared.semaphore.add_permits(usize::MAX >> 3);
        }
    }

    pub fn is_triggered(&self) -> bool {
        self.shared.triggered.load(Acquire)
    }

    pub async fn wait(&self) {
        if !self.is_triggered() {
            let _ = self.shared.semaphore.acquire().await;
        }
    }
}

impl Default for Signal {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;

    use wz_host_test_support::turns::{polled, Woken};

    use super::*;

    /// Every wait begun before the trigger is woken by it and ends, one begun after it waits for
    /// nothing, and a second trigger changes nothing. Turned red by a trigger that wakes one wait
    /// alone and leaves the next to that one's end, by a wait that does not see an earlier trigger,
    /// or by a second trigger that adds the permits again, which the semaphore refuses with a panic.
    #[test]
    fn a_trigger_ends_every_wait_before_and_after_it() {
        let signal = Signal::new();
        let trigger = signal.clone();
        let woken: [Arc<Woken>; 2] = Default::default();
        let mut waits = [Box::pin(signal.wait()), Box::pin(signal.wait())];
        for (wait, woken) in waits.iter_mut().zip(&woken) {
            assert!(polled(wait.as_mut(), woken).is_pending());
        }
        assert!(!signal.is_triggered());
        trigger.trigger();
        assert!(signal.is_triggered());
        assert_eq!(woken.each_ref().map(|woken| woken.times()), [1, 1]);
        for (wait, woken) in waits.iter_mut().zip(&woken) {
            assert!(polled(wait.as_mut(), woken).is_ready());
        }
        for _ in 0..2 {
            assert!(polled(pin!(signal.wait()), &Arc::default()).is_ready());
            trigger.trigger();
        }
    }
}
