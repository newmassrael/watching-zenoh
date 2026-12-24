//
// Copyright (c) 2024 ZettaScale Technology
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
// src/event.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).
use std::{
    fmt,
    sync::{
        atomic::{AtomicU16, AtomicU8, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use event_listener::{Event as EventLib, EventListener, Listener};

// Error types
const WAIT_ERR_STR: &str = "No notifier available";
pub struct WaitError;

impl fmt::Display for WaitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl fmt::Debug for WaitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(WAIT_ERR_STR)
    }
}

impl std::error::Error for WaitError {}

#[repr(u8)]
pub enum WaitDeadlineError {
    Deadline,
    WaitError,
}

impl fmt::Display for WaitDeadlineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl fmt::Debug for WaitDeadlineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Deadline => f.write_str("Deadline reached"),
            Self::WaitError => f.write_str(WAIT_ERR_STR),
        }
    }
}

impl std::error::Error for WaitDeadlineError {}

#[repr(u8)]
pub enum WaitTimeoutError {
    Timeout,
    WaitError,
}

impl fmt::Display for WaitTimeoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl fmt::Debug for WaitTimeoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => f.write_str("Timeout expired"),
            Self::WaitError => f.write_str(WAIT_ERR_STR),
        }
    }
}

impl std::error::Error for WaitTimeoutError {}

const NOTIFY_ERR_STR: &str = "No waiter available";
pub struct NotifyError;

impl fmt::Display for NotifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl fmt::Debug for NotifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(NOTIFY_ERR_STR)
    }
}

impl std::error::Error for NotifyError {}

// Inner
struct EventInner {
    event: EventLib,
    flag: AtomicU8,
    notifiers: AtomicU16,
    waiters: AtomicU16,
}

const UNSET: u8 = 0;
const OK: u8 = 1;
const ERR: u8 = 1 << 1;

#[repr(u8)]
enum EventCheck {
    Unset = UNSET,
    Ok = OK,
    Err = ERR,
}

#[repr(u8)]
enum EventSet {
    Ok = OK,
    Err = ERR,
}

impl EventInner {
    fn check(&self) -> EventCheck {
        let f = self.flag.fetch_and(!OK, Ordering::SeqCst);
        if f & ERR != 0 {
            return EventCheck::Err;
        }
        if f == OK {
            return EventCheck::Ok;
        }
        EventCheck::Unset
    }

    fn set(&self) -> EventSet {
        let f = self.flag.fetch_or(OK, Ordering::SeqCst);
        if f & ERR != 0 {
            return EventSet::Err;
        }
        EventSet::Ok
    }

    fn err(&self) {
        self.flag.store(ERR, Ordering::SeqCst);
    }

    /// A listener for the next notification, or `None` where one came already.
    fn listen_unless_set(&self) -> Result<Option<EventListener>, WaitError> {
        self.listen_by(|| self.event.listen())
    }

    /// [`Self::listen_unless_set`] with the listener `listen` makes: the flag is read before it,
    /// so a notification kept is taken with no listener made, and again after it, so one that
    /// comes between the first reading and the listener, which no listener hears, is taken too.
    fn listen_by(
        &self,
        listen: impl FnOnce() -> EventListener,
    ) -> Result<Option<EventListener>, WaitError> {
        match self.check() {
            EventCheck::Ok => return Ok(None),
            EventCheck::Unset => {}
            EventCheck::Err => return Err(WaitError),
        }
        let listener = listen();
        match self.check() {
            EventCheck::Ok => Ok(None),
            EventCheck::Unset => Ok(Some(listener)),
            EventCheck::Err => Err(WaitError),
        }
    }
}

/// Creates a new lock-free event variable. Every time a [`Notifier`] calls ['Notifier::notify`], one [`Waiter`] will be waken-up.
/// If no waiter is waiting when the `notify` is called, the notification will not be lost. That means the next waiter will return
/// immediately when calling `wait`.
pub fn new() -> (Notifier, Waiter) {
    let inner = Arc::new(EventInner {
        event: EventLib::new(),
        flag: AtomicU8::new(UNSET),
        notifiers: AtomicU16::new(1),
        waiters: AtomicU16::new(1),
    });
    (Notifier(inner.clone()), Waiter(inner))
}

/// A [`Notifier`] is used to notify and wake up one and only one [`Waiter`].
#[repr(transparent)]
pub struct Notifier(Arc<EventInner>);

impl std::fmt::Debug for Notifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Notifier").field(&"..").finish()
    }
}

impl Notifier {
    /// Notifies one pending listener
    #[inline]
    pub fn notify(&self) -> Result<(), NotifyError> {
        // Set the flag.
        match self.0.set() {
            EventSet::Ok => {
                self.0.event.notify_additional_relaxed(1);
                Ok(())
            }
            EventSet::Err => Err(NotifyError),
        }
    }
}

impl Clone for Notifier {
    fn clone(&self) -> Self {
        let n = self.0.notifiers.fetch_add(1, Ordering::SeqCst);
        // Panic on overflow
        assert!(n != 0);
        Self(self.0.clone())
    }
}

impl Drop for Notifier {
    fn drop(&mut self) {
        let n = self.0.notifiers.fetch_sub(1, Ordering::SeqCst);
        if n == 1 {
            // The last Notifier has been dropped, close the event and notify everyone
            self.0.err();
            self.0.event.notify(usize::MAX);
        }
    }
}

#[repr(transparent)]
pub struct Waiter(Arc<EventInner>);

impl std::fmt::Debug for Waiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Waiter").field(&"..").finish()
    }
}

impl Waiter {
    /// Waits for the condition to be notified
    #[inline]
    pub async fn wait_async(&self) -> Result<(), WaitError> {
        while let Some(listener) = self.0.listen_unless_set()? {
            listener.await;
        }
        Ok(())
    }

    /// Waits for the condition to be notified
    #[inline]
    pub fn wait(&self) -> Result<(), WaitError> {
        self.wait_within(|| None, heard_before)
            .map_err(|_| WaitError)
    }

    /// Waits for the condition to be notified or returns an error when the deadline is reached
    #[inline]
    pub fn wait_deadline(&self, deadline: Instant) -> Result<(), WaitDeadlineError> {
        self.wait_within(|| Some(deadline), heard_before)
    }

    /// Waits for the condition to be notified or returns an error when the timeout is expired
    #[inline]
    pub fn wait_timeout(&self, timeout: Duration) -> Result<(), WaitTimeoutError> {
        self.wait_within(|| in_time(timeout), heard_before)
            .map_err(|error| match error {
                WaitDeadlineError::Deadline => WaitTimeoutError::Timeout,
                WaitDeadlineError::WaitError => WaitTimeoutError::WaitError,
            })
    }

    /// The one body of the blocking waits. `heard` waits for the listener it is handed until the
    /// limit and says whether the listener heard a notification before it. The wait sets its
    /// `limit` once, at its first listener: upstream's wait with a timeout starts the whole of it
    /// again each time another waiter took the notification it was woken for, and lasts for as long
    /// as that goes on.
    fn wait_within<L: Copy>(
        &self,
        limit: impl FnOnce() -> L,
        heard: impl Fn(EventListener, L) -> bool,
    ) -> Result<(), WaitDeadlineError> {
        let listen = || {
            self.0
                .listen_unless_set()
                .map_err(|WaitError| WaitDeadlineError::WaitError)
        };
        let Some(mut listener) = listen()? else {
            return Ok(());
        };
        let limit = limit();
        while heard(listener, limit) {
            match listen()? {
                Some(next) => listener = next,
                None => return Ok(()),
            }
        }
        Err(WaitDeadlineError::Deadline)
    }
}

/// The instant `timeout` from now, or `None` where the clock has none so late.
fn in_time(timeout: Duration) -> Option<Instant> {
    Instant::now().checked_add(timeout)
}

/// Wait for `listener` until `limit`, or for as long as it takes where there is none: whether it
/// heard a notification.
fn heard_before(listener: EventListener, limit: Option<Instant>) -> bool {
    match limit {
        Some(limit) => listener.wait_deadline(limit).is_some(),
        None => {
            listener.wait();
            true
        }
    }
}

impl Clone for Waiter {
    fn clone(&self) -> Self {
        let n = self.0.waiters.fetch_add(1, Ordering::Relaxed);
        // Panic on overflow
        assert!(n != 0);
        Self(self.0.clone())
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        let n = self.0.waiters.fetch_sub(1, Ordering::SeqCst);
        if n == 1 {
            // The last Waiter has been dropped, close the event
            self.0.err();
        }
    }
}

// Every test runs on one thread: a wait that would block is given no time or is polled, and what
// another thread would do meanwhile is done where it would fall. A wait of no limit is asked last,
// once the waits given no time answered as it must, so a defect of what they share fails there and
// leaves no test asleep.
#[cfg(test)]
mod tests {
    use std::{cell::Cell, pin::pin, sync::Arc, task::Poll, time::Duration};

    use event_listener::Listener;
    use wz_host_test_support::turns::{polled, Woken};

    use super::{in_time, new, WaitDeadlineError, WaitError, WaitTimeoutError};

    /// A notification that finds no waiter is kept for the next wait, and two are kept as one.
    /// Turned red by a notification lost where nobody waits, or counted.
    #[test]
    fn a_notification_is_kept_for_the_next_wait_and_two_as_one() {
        let (notifier, waiter) = new();
        let passed = in_time(Duration::ZERO).expect("now");
        for _ in 0..2 {
            notifier.notify().unwrap();
            notifier.notify().unwrap();
            waiter.wait_timeout(Duration::ZERO).unwrap();
            assert!(matches!(
                waiter.wait_timeout(Duration::ZERO),
                Err(WaitTimeoutError::Timeout)
            ));
            notifier.notify().unwrap();
            notifier.notify().unwrap();
            waiter.wait_deadline(passed).unwrap();
            assert!(matches!(
                waiter.wait_deadline(passed),
                Err(WaitDeadlineError::Deadline)
            ));
        }
        notifier.notify().unwrap();
        waiter.wait().unwrap();
    }

    /// The limit of a wait is set once, as it begins to wait: one woken for a notification another
    /// waiter took goes on with what is left of its time. A notification kept is taken with no limit
    /// set, so with no reading of the clock. The clock here is a number the wait moves: it is woken
    /// at 6 of 10, and its time is over at 12. Turned red by a wait that sets its limit again.
    #[test]
    fn a_wait_whose_notification_another_took_keeps_its_limit() {
        let (notifier, waiter) = new();
        let other = waiter.clone();
        let (now, set) = (Cell::new(0), Cell::new(0));
        let wait = || {
            waiter.wait_within(
                || {
                    set.set(set.get() + 1);
                    now.get() + 10
                },
                |listener, limit| {
                    assert_eq!(limit, 10, "the limit of the wait that began at 0");
                    now.set(now.get() + 6);
                    if now.get() > limit {
                        return false;
                    }
                    notifier.notify().unwrap();
                    other.wait_timeout(Duration::ZERO).unwrap();
                    listener.wait_timeout(Duration::ZERO).is_some()
                },
            )
        };
        assert!(matches!(wait(), Err(WaitDeadlineError::Deadline)));
        assert_eq!((now.get(), set.get()), (12, 1));
        notifier.notify().unwrap();
        wait().unwrap();
        assert_eq!((now.get(), set.get()), (12, 1), "one kept is taken at once");
    }

    /// Every wait ends with an error once the last notifier is gone, a notification kept or not,
    /// and not before; a notifier whose last waiter is gone is told so. Turned red by the drop of
    /// one notifier of two that closes the event, or by a wait that does not read the close.
    #[test]
    fn a_wait_ends_once_the_last_notifier_is_gone() {
        let (notifier, waiter) = new();
        drop(notifier.clone());
        assert!(matches!(
            waiter.wait_timeout(Duration::ZERO),
            Err(WaitTimeoutError::Timeout)
        ));
        notifier.notify().unwrap();
        drop(notifier);
        assert!(matches!(
            waiter.wait_timeout(Duration::ZERO),
            Err(WaitTimeoutError::WaitError)
        ));
        assert!(matches!(
            waiter.wait_deadline(in_time(Duration::ZERO).expect("now")),
            Err(WaitDeadlineError::WaitError)
        ));
        let mut wait = pin!(waiter.wait_async());
        assert!(matches!(
            polled(wait.as_mut(), &Arc::default()),
            Poll::Ready(Err(WaitError))
        ));
        waiter.wait().unwrap_err();

        let (notifier, waiter) = new();
        drop(waiter.clone());
        notifier.notify().unwrap();
        drop(waiter);
        notifier.notify().unwrap_err();
    }

    /// What comes between a waiter's first reading of the flag and its listener is not lost: a
    /// notification is taken and a close is told, though no listener hears either. The CONTROL is a
    /// listener made with nothing between, which hears the notification after it. Turned red by a
    /// waiter that does not read the flag again once it listens, which then sleeps for good.
    #[test]
    fn what_comes_before_the_listener_is_not_lost() {
        let (notifier, waiter) = new();
        let inner = &waiter.0;
        let listener = inner.listen_unless_set().unwrap().expect("CONTROL: unset");
        notifier.notify().unwrap();
        assert!(listener.wait_timeout(Duration::ZERO).is_some(), "CONTROL");
        waiter.wait_timeout(Duration::ZERO).unwrap();

        let taken = inner.listen_by(|| {
            notifier.notify().unwrap();
            inner.event.listen()
        });
        assert!(taken.unwrap().is_none(), "the notification is taken");
        assert!(
            inner.listen_unless_set().unwrap().is_some(),
            "and taken once"
        );
        let closed = inner.listen_by(|| {
            drop(notifier);
            inner.event.listen()
        });
        assert!(closed.is_err(), "the close is told");
    }

    /// A notification wakes one of the waiters that wait, which ends its wait, the next the other,
    /// and the drop of the last notifier wakes every one with an error. Turned red by a
    /// notification that wakes nobody or everybody, or by a close that leaves a waiter asleep.
    #[test]
    fn a_notification_wakes_one_waiter_and_a_close_every_one() {
        let (notifier, first) = new();
        let second = first.clone();
        let woken: [Arc<Woken>; 2] = Default::default();
        let times = || [woken[0].times(), woken[1].times()];
        {
            let mut waits = [Box::pin(first.wait_async()), Box::pin(second.wait_async())];
            for (wait, woken) in waits.iter_mut().zip(&woken) {
                assert!(polled(wait.as_mut(), woken).is_pending());
            }
            notifier.notify().unwrap();
            assert_eq!(times().iter().sum::<usize>(), 1, "one is woken");
            let at = usize::from(times() == [0, 1]);
            assert!(matches!(
                polled(waits[at].as_mut(), &woken[at]),
                Poll::Ready(Ok(()))
            ));
            let other = 1 - at;
            assert!(polled(waits[other].as_mut(), &woken[other]).is_pending());
            notifier.notify().unwrap();
            assert_eq!(times(), [1, 1], "the next wakes the other");
            assert!(matches!(
                polled(waits[other].as_mut(), &woken[other]),
                Poll::Ready(Ok(()))
            ));
        }
        let mut waits = [Box::pin(first.wait_async()), Box::pin(second.wait_async())];
        for (wait, woken) in waits.iter_mut().zip(&woken) {
            assert!(polled(wait.as_mut(), woken).is_pending());
        }
        drop(notifier);
        assert_eq!(times(), [2, 2], "the close wakes both");
        for (wait, woken) in waits.iter_mut().zip(&woken) {
            assert!(matches!(
                polled(wait.as_mut(), woken),
                Poll::Ready(Err(WaitError))
            ));
        }
    }
}
