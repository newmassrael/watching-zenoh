// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tasks of a test turned on the test's one thread: a future is polled where the test says
//! and its wakes are counted, or several are turned to their ends in an order a seed decides.
//!
//! A wait that nothing ends is found by name, not by a deadline: a task is turned again only once
//! it was woken, so tasks that all wait with no wake to come fail the test there and then.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};

use crate::seeds::splitmix;

/// How many times a waiting task was woken.
#[derive(Default)]
pub struct Woken(AtomicUsize);

impl Woken {
    pub fn times(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// One poll of `wait`, whose wakes `woken` counts from here on.
pub fn polled<F: Future + ?Sized>(wait: Pin<&mut F>, woken: &Arc<Woken>) -> Poll<F::Output> {
    wait.poll(&mut Context::from_waker(&Arc::clone(woken).into()))
}

/// What a waker of [`waker_that`] does, until it did it.
struct OnWake(Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl Wake for OnWake {
    fn wake(self: Arc<Self>) {
        let act = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(act) = act {
            act();
        }
    }
}

/// A waker whose first wake does `act` inside itself: what another thread might do the moment it
/// is woken falls exactly there, between the call that wakes and what that call does next.
pub fn waker_that(act: impl FnOnce() + Send + 'static) -> Waker {
    Arc::new(OnWake(Mutex::new(Some(Box::new(act))))).into()
}

/// A task of [`turn_to_ends`].
pub type Task<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;

/// A task being turned: its place in the test's list, and how often it had been woken as it was
/// last polled, none before its first poll.
struct Turned<'a> {
    place: usize,
    task: Task<'a>,
    woken: Arc<Woken>,
    seen: Option<usize>,
}

/// Turn `tasks` to their ends, one poll at a time, each poll of a task `seed` draws from those
/// that were woken since their last. Panics where every task left waits and none was woken, naming
/// their places in the list: the wake one of them waits for was lost, or nobody makes it.
pub fn turn_to_ends(seed: u64, tasks: Vec<Task<'_>>) {
    let mut draws = seed;
    let mut left: Vec<_> = tasks
        .into_iter()
        .enumerate()
        .map(|(place, task)| Turned {
            place,
            task,
            woken: Arc::default(),
            seen: None,
        })
        .collect();
    while !left.is_empty() {
        let ready: Vec<usize> = (0..left.len())
            .filter(|&at| left[at].seen != Some(left[at].woken.times()))
            .collect();
        assert!(
            !ready.is_empty(),
            "tasks {:?} wait and no wake is to come",
            left.iter().map(|turned| turned.place).collect::<Vec<_>>()
        );
        let at = ready[(splitmix(&mut draws) % ready.len() as u64) as usize];
        let turned = &mut left[at];
        turned.seen = Some(turned.woken.times());
        if polled(turned.task.as_mut(), &turned.woken).is_ready() {
            left.remove(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;
    use std::future::poll_fn;

    use super::*;
    use crate::seeds::SEEDS;

    /// Ends at its second poll, having woken itself in the first where `wakes` says so.
    async fn waits_once(wakes: bool) {
        let mut waited = false;
        poll_fn(|cx| {
            if waited {
                return Poll::Ready(());
            }
            waited = true;
            if wakes {
                cx.waker().wake_by_ref();
            }
            Poll::Pending
        })
        .await;
    }

    /// Every task runs to its end, and the seeds of a run do not all give one order. Turned red by
    /// a turner that leaves a task out, or that turns the first ready one whatever the seed.
    #[test]
    fn every_task_ends_and_the_seed_decides_the_order() {
        let orders: BTreeSet<Vec<usize>> = SEEDS
            .iter()
            .map(|&seed| {
                let ended = RefCell::new(Vec::new());
                let task = |place| -> Task<'_> {
                    let ended = &ended;
                    Box::pin(async move {
                        waits_once(true).await;
                        ended.borrow_mut().push(place);
                    })
                };
                turn_to_ends(seed, (0..3).map(task).collect());
                let ended = ended.into_inner();
                assert_eq!(ended.iter().copied().collect::<BTreeSet<_>>().len(), 3);
                ended
            })
            .collect();
        assert!(orders.len() > 1, "{orders:?}");
    }

    /// A task that waits for a wake nobody makes ends the run, named by its place, and is not
    /// polled again meanwhile. Turned red by a turner that polls a task that was not woken, which
    /// hides the lost wake.
    #[test]
    fn a_wake_that_is_lost_is_found() {
        let polls = Cell::new(0);
        let lost = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            turn_to_ends(
                SEEDS[0],
                vec![
                    Box::pin(waits_once(true)),
                    Box::pin(async {
                        let mut wait = std::pin::pin!(waits_once(false));
                        poll_fn(|cx| {
                            polls.set(polls.get() + 1);
                            wait.as_mut().poll(cx)
                        })
                        .await;
                    }),
                ],
            );
        }))
        .expect_err("nothing wakes the second task");
        let said = lost.downcast_ref::<String>().expect("a message");
        assert!(said.starts_with("tasks [1] wait"), "{said}");
        assert_eq!(polls.get(), 1);
    }

    /// The first wake does what the waker was given, before the wake returns, and no other does.
    #[test]
    fn a_waker_acts_inside_its_first_wake() {
        let acted = Arc::new(AtomicUsize::new(0));
        let count = acted.clone();
        let waker = waker_that(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(acted.load(Ordering::SeqCst), 0);
        waker.wake_by_ref();
        assert_eq!(acted.load(Ordering::SeqCst), 1);
        waker.wake();
        assert_eq!(acted.load(Ordering::SeqCst), 1);
    }
}
