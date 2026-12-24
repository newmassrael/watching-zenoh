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
// src/mvar.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). The counts of the waiting
// takers and putters are held for exactly the time a call waits; upstream's subtracts one when the
// value is taken or put, also by a call that never waited, and the count wraps.
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::Mutex;
use zenoh_core::zasynclock;

use crate::Condition;

#[derive(Debug)]
pub struct Mvar<T> {
    inner: Mutex<Option<T>>,
    cond_put: Condition,
    cond_take: Condition,
    wait_put: AtomicUsize,
    wait_take: AtomicUsize,
}

/// One call counted as waiting, for as long as it waits: dropped when the wait ends, and when the
/// future that waits is dropped before it does.
struct Waiting<'a>(&'a AtomicUsize);

impl<'a> Waiting<'a> {
    fn on(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Waiting(count)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl<T> Mvar<T> {
    pub fn new() -> Mvar<T> {
        Mvar {
            inner: Mutex::new(None),
            cond_put: Condition::new(),
            cond_take: Condition::new(),
            wait_put: AtomicUsize::new(0),
            wait_take: AtomicUsize::new(0),
        }
    }

    pub fn has_take_waiting(&self) -> bool {
        self.wait_take.load(Ordering::Acquire) > 0
    }

    pub fn has_put_waiting(&self) -> bool {
        self.wait_put.load(Ordering::Acquire) > 0
    }

    pub async fn try_take(&self) -> Option<T> {
        let mut guard = zasynclock!(self.inner);
        if let Some(inner) = guard.take() {
            drop(guard);
            self.cond_put.notify_one();
            return Some(inner);
        }
        None
    }

    pub async fn take(&self) -> T {
        loop {
            let mut guard = zasynclock!(self.inner);
            if let Some(inner) = guard.take() {
                drop(guard);
                self.cond_put.notify_one();
                return inner;
            }
            let _waiting = Waiting::on(&self.wait_take);
            self.cond_take.wait(guard).await;
        }
    }

    pub async fn put(&self, inner: T) {
        loop {
            let mut guard = zasynclock!(self.inner);
            if guard.is_some() {
                let _waiting = Waiting::on(&self.wait_put);
                self.cond_put.wait(guard).await;
            } else {
                *guard = Some(inner);
                drop(guard);
                self.cond_take.notify_one();
                return;
            }
        }
    }
}

impl<T> Default for Mvar<T> {
    fn default() -> Self {
        Self::new()
    }
}

// Every test runs on one thread: a call that waits is polled, or turned by a seed's order.
#[cfg(test)]
mod tests {
    use std::{cell::RefCell, pin::pin, sync::Arc, task::Poll};

    use wz_host_test_support::{
        seeds::each_seed,
        turns::{polled, turn_to_ends, Woken},
    };

    use super::Mvar;

    /// How many values each putter puts, and each taker takes.
    const EACH: usize = 16;

    async fn puts(mvar: &Mvar<(usize, usize)>, putter: usize) {
        for nth in 0..EACH {
            mvar.put((putter, nth)).await;
        }
    }

    async fn takes(mvar: &Mvar<(usize, usize)>, taken: &RefCell<Vec<(usize, usize)>>) {
        for _ in 0..EACH {
            let value = mvar.take().await;
            taken.borrow_mut().push(value);
        }
    }

    /// Two putters and two takers all end, in whatever order they run, and every value is taken
    /// once, those of one putter in their order. Turned red by a put or a take that notifies
    /// nobody.
    #[test]
    fn what_two_putters_put_two_takers_take_once_and_in_order() {
        each_seed(|seed| {
            let mvar = Mvar::new();
            let taken = RefCell::new(Vec::new());
            turn_to_ends(
                seed,
                vec![
                    Box::pin(puts(&mvar, 0)),
                    Box::pin(puts(&mvar, 1)),
                    Box::pin(takes(&mvar, &taken)),
                    Box::pin(takes(&mvar, &taken)),
                ],
            );
            assert!(!mvar.has_put_waiting() && !mvar.has_take_waiting());
            let taken = taken.into_inner();
            for putter in 0..2 {
                let of_it = taken.iter().filter(|(by, _)| *by == putter);
                let nths: Vec<usize> = of_it.map(|(_, nth)| *nth).collect();
                assert_eq!(nths, (0..EACH).collect::<Vec<_>>(), "putter {putter}");
            }
        });
    }

    /// Turned red by a count that takes in a call that waits for nothing, that ends before the
    /// wait does, or that a wait dropped before its end leaves behind.
    #[test]
    fn a_call_is_counted_as_waiting_only_while_it_waits() {
        let mvar = Mvar::new();
        let put = |value: u8| polled(pin!(mvar.put(value)), &Arc::default());
        let woken = Arc::<Woken>::default();
        // A put into an empty mvar and a take of a full one wait for nothing.
        assert!(put(1).is_ready());
        assert!(!mvar.has_put_waiting());
        assert_eq!(polled(pin!(mvar.take()), &woken), Poll::Ready(1));
        assert!(!mvar.has_take_waiting());
        // A take of an empty one waits, and is counted until the put it waited for.
        let mut take = pin!(mvar.take());
        assert!(polled(take.as_mut(), &woken).is_pending());
        assert!(mvar.has_take_waiting());
        assert!(put(2).is_ready());
        assert_eq!(woken.times(), 1);
        assert_eq!(polled(take, &woken), Poll::Ready(2));
        assert!(!mvar.has_take_waiting());
        // A put into a full one likewise, until the take.
        assert!(put(3).is_ready());
        let mut held = pin!(mvar.put(4));
        assert!(polled(held.as_mut(), &woken).is_pending());
        assert!(mvar.has_put_waiting());
        assert_eq!(polled(pin!(mvar.take()), &woken), Poll::Ready(3));
        assert_eq!(woken.times(), 2);
        assert!(polled(held, &woken).is_ready());
        assert!(!mvar.has_put_waiting());
        assert_eq!(polled(pin!(mvar.take()), &woken), Poll::Ready(4));
        // A take that is dropped while it waits is no longer counted.
        let mut dropped = Box::pin(mvar.take());
        assert!(polled(dropped.as_mut(), &woken).is_pending());
        assert!(mvar.has_take_waiting());
        drop(dropped);
        assert!(!mvar.has_take_waiting());
    }
}
