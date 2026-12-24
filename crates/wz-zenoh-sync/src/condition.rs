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
// src/condition.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).

use std::{pin::Pin, sync::MutexGuard};

use event_listener::{Event, EventListener};
use tokio::sync::MutexGuard as AsyncMutexGuard;

/// What [`Condition::waiter`] returns: a future that is ready once the condition is notified.
pub type ConditionWaiter = Pin<Box<EventListener>>;

/// This is a Condition Variable similar to that provided by POSIX.
/// As for POSIX condition variables, this assumes that a mutex is
/// properly used to coordinate behaviour. In other terms there should
/// not be race condition on [notify_one](Condition::notify_one) or
/// [notify_all](Condition::notify_all).
///
#[derive(Debug, Default)]
pub struct Condition {
    event: Event,
}

impl Condition {
    /// Creates a new condition variable with a given capacity.
    /// The capacity indicates the maximum number of tasks that
    /// may be waiting on the condition.
    pub fn new() -> Condition {
        Condition::default()
    }

    /// Waits for the condition to be notified
    #[inline]
    pub async fn wait<T>(&self, guard: AsyncMutexGuard<'_, T>) {
        // The listener is registered before the lock is let go, so a notification that follows
        // the release is not missed.
        let listener = self.event.listen();
        drop(guard);
        listener.await;
    }

    /// A waiter registered while `guard` is held, which lets the lock go: the future is ready once
    /// the condition is notified after this call.
    #[inline]
    pub fn waiter<T>(&self, guard: MutexGuard<'_, T>) -> ConditionWaiter {
        let listener = self.event.listen();
        drop(guard);
        Box::pin(listener)
    }

    /// Notifies one pending listener
    #[inline]
    pub fn notify_one(&self) {
        self.event.notify_additional_relaxed(1);
    }

    /// Notifies all pending listeners
    #[inline]
    pub fn notify_all(&self) {
        self.event.notify_additional_relaxed(usize::MAX);
    }
}

// Every test runs on one thread: a wait is polled, and what another thread would do meanwhile is
// done where it would fall.
#[cfg(test)]
mod tests {
    use std::{
        future::Future,
        pin::pin,
        sync::{Arc, Mutex},
        task::Context,
    };

    use wz_host_test_support::turns::{polled, waker_that, Woken};

    use super::Condition;

    /// A notifier that takes the lock the moment a wait lets it go, sets what is waited for and
    /// notifies, is heard by that wait. Turned red by a wait that lets the lock go before it
    /// listens, which then sleeps for good.
    #[test]
    fn a_notification_made_as_the_wait_lets_the_lock_go_is_heard() {
        let state = Arc::new(tokio::sync::Mutex::new(false));
        let condition = Arc::new(Condition::new());
        let guard = state.try_lock().expect("nobody holds the lock");
        let (set, told) = (state.clone(), condition.clone());
        let notifier = Arc::new(Mutex::new(Box::pin(async move {
            *set.lock().await = true;
            told.notify_all();
        })));
        let runs = notifier.clone();
        let handed_the_lock = waker_that(move || {
            let ended = polled(runs.lock().unwrap().as_mut(), &Arc::default());
            assert!(ended.is_ready(), "the lock is the notifier's");
        });
        let queued = notifier
            .lock()
            .unwrap()
            .as_mut()
            .poll(&mut Context::from_waker(&handed_the_lock));
        assert!(queued.is_pending(), "CONTROL: the lock is held");
        let mut wait = pin!(condition.wait(guard));
        let heard = polled(wait.as_mut(), &Arc::default());
        assert!(
            *state.try_lock().expect("the lock is free"),
            "CONTROL: the notifier ran inside the wait"
        );
        assert!(heard.is_ready());
    }

    /// One notification ends the wait of the first waiter registered, before it was ever polled,
    /// and the next wakes the second. Turned red by a waiter registered at its first poll, or by a
    /// notification that wakes both or neither.
    #[test]
    fn notify_one_wakes_the_first_waiter_and_leaves_the_second() {
        let lock = Mutex::new(());
        let condition = Condition::new();
        let mut first = condition.waiter(lock.lock().unwrap());
        let mut second = condition.waiter(lock.lock().unwrap());
        let woken = Arc::<Woken>::default();
        condition.notify_one();
        assert!(polled(first.as_mut(), &Arc::default()).is_ready());
        assert!(polled(second.as_mut(), &woken).is_pending());
        condition.notify_one();
        assert_eq!(woken.times(), 1);
        assert!(polled(second.as_mut(), &woken).is_ready());
    }

    /// Two notifications made before either waiter runs wake both. Turned red by a notification that
    /// counts a waiter notified already as its own.
    #[test]
    fn two_notifications_made_at_once_wake_two_waiters() {
        let lock = Mutex::new(());
        let condition = Condition::new();
        let mut waiters = [(); 2].map(|()| condition.waiter(lock.lock().unwrap()));
        condition.notify_one();
        condition.notify_one();
        for waiter in &mut waiters {
            assert!(polled(waiter.as_mut(), &Arc::default()).is_ready());
        }
    }

    /// Turned red by a notification that leaves a waiter asleep, or that is kept for a later one.
    #[test]
    fn notify_all_wakes_every_waiter_and_none_registered_after_it() {
        let lock = Mutex::new(());
        let condition = Condition::new();
        let waiters: Vec<_> = (0..3)
            .map(|_| condition.waiter(lock.lock().unwrap()))
            .collect();
        condition.notify_all();
        for mut waiter in waiters {
            assert!(polled(waiter.as_mut(), &Arc::default()).is_ready());
        }
        let mut late = condition.waiter(lock.lock().unwrap());
        assert!(polled(late.as_mut(), &Arc::default()).is_pending());
    }
}
