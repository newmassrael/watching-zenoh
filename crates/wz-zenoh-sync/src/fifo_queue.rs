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
// src/fifo_queue.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).
use tokio::sync::Mutex;
use zenoh_collections::RingBuffer;
use zenoh_core::zasynclock;

use crate::Condition;

#[derive(Debug)]
pub struct FifoQueue<T> {
    not_empty: Condition,
    not_full: Condition,
    buffer: Mutex<RingBuffer<T>>,
}

impl<T> FifoQueue<T> {
    pub fn new(capacity: usize) -> FifoQueue<T> {
        FifoQueue {
            not_empty: Condition::new(),
            not_full: Condition::new(),
            buffer: Mutex::new(RingBuffer::new(capacity)),
        }
    }

    pub fn try_push(&self, x: T) -> Option<T> {
        if let Ok(mut guard) = self.buffer.try_lock() {
            let res = guard.push(x);
            if res.is_none() {
                drop(guard);
                self.not_empty.notify_one();
            }
            return res;
        }
        Some(x)
    }

    pub async fn push(&self, x: T) {
        loop {
            let mut guard = zasynclock!(self.buffer);
            if !guard.is_full() {
                guard.push(x);
                drop(guard);
                self.not_empty.notify_one();
                return;
            }
            self.not_full.wait(guard).await;
        }
    }

    pub fn try_pull(&self) -> Option<T> {
        if let Ok(mut guard) = self.buffer.try_lock() {
            if let Some(e) = guard.pull() {
                drop(guard);
                self.not_full.notify_one();
                return Some(e);
            }
        }
        None
    }

    pub async fn pull(&self) -> T {
        loop {
            let mut guard = zasynclock!(self.buffer);
            if let Some(e) = guard.pull() {
                drop(guard);
                self.not_full.notify_one();
                return e;
            }
            self.not_empty.wait(guard).await;
        }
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

    use super::FifoQueue;

    /// Turned red by a push that drops a value or overfills the queue, by a pull that does not wake
    /// the push that waits for its room, or by a queue out of order.
    #[test]
    fn a_full_queue_holds_the_push_until_a_pull_makes_room_and_keeps_the_order() {
        let queue = FifoQueue::new(2);
        assert_eq!(queue.try_push(1), None);
        assert_eq!(queue.try_push(2), None);
        assert_eq!(
            queue.try_push(3),
            Some(3),
            "a full queue gives the value back"
        );
        let woken = Arc::<Woken>::default();
        let pull = || polled(pin!(queue.pull()), &Arc::default());
        let mut held = pin!(queue.push(3));
        assert!(polled(held.as_mut(), &woken).is_pending());
        assert_eq!(pull(), Poll::Ready(1));
        assert_eq!(woken.times(), 1);
        assert!(polled(held, &woken).is_ready());
        assert_eq!(pull(), Poll::Ready(2));
        assert_eq!(pull(), Poll::Ready(3));
        assert_eq!(queue.try_pull(), None);
    }

    /// How many values each pusher pushes, and each puller pulls.
    const EACH: usize = 16;

    async fn pushes(queue: &FifoQueue<(usize, usize)>, pusher: usize) {
        for nth in 0..EACH {
            queue.push((pusher, nth)).await;
        }
    }

    async fn pulls(queue: &FifoQueue<(usize, usize)>, pulled: &RefCell<Vec<(usize, usize)>>) {
        for _ in 0..EACH {
            let value = queue.pull().await;
            pulled.borrow_mut().push(value);
        }
    }

    /// Two pushers and two pullers all end, in whatever order they run, and every value is pulled
    /// once, those of one pusher in their order. Turned red by a push or a pull that notifies
    /// nobody.
    #[test]
    fn what_two_pushers_push_two_pullers_pull_once_and_in_order() {
        each_seed(|seed| {
            let queue = FifoQueue::new(2);
            let pulled = RefCell::new(Vec::new());
            turn_to_ends(
                seed,
                vec![
                    Box::pin(pushes(&queue, 0)),
                    Box::pin(pushes(&queue, 1)),
                    Box::pin(pulls(&queue, &pulled)),
                    Box::pin(pulls(&queue, &pulled)),
                ],
            );
            let pulled = pulled.into_inner();
            for pusher in 0..2 {
                let of_it = pulled.iter().filter(|(by, _)| *by == pusher);
                let nths: Vec<usize> = of_it.map(|(_, nth)| *nth).collect();
                assert_eq!(nths, (0..EACH).collect::<Vec<_>>(), "pusher {pusher}");
            }
        });
    }
}
