// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The turn of an owner: a value one thread at a time reaches, behind a raw lock
//! ([`crate::RawMutex`]), with a list of records other threads leave for whoever holds it
//! (`docs/design/o1-one-owner.md` 11).
//!
//! An operation handed to [`Turn::run`] or [`Turn::try_run`] runs on the thread that called it.
//! A [`Record`] posted to a turn ([`Turn::post`]) runs on the poster's thread when the turn is
//! free, and otherwise on the thread that holds the turn, as that thread lets it go: a post never
//! waits. Every take runs the records already posted before its own operation, so the records of
//! a turn run in the order they were posted, and before any operation that takes the turn after
//! them.
//!
//! A record lies in its poster's frame, pinned, and borrows what its operation needs from there;
//! its drop waits for its run, so the frame cannot leave while the record is in the list. Nothing
//! is allocated.

use core::cell::{Cell, UnsafeCell};
use core::marker::PhantomPinned;
use core::pin::Pin;
use core::ptr;
use core::sync::atomic::{fence, AtomicPtr, Ordering};

use crate::{ConstRawMutex, HostLock, RawMutex};

/// What a try of a turn another take holds comes to: nothing ran, and nothing waited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotNow;

/// A value one thread at a time reaches, behind the raw lock `R` (the build's [`HostLock`] unless
/// named), with the records posted to it while it was held.
pub struct Turn<T, R: RawMutex = HostLock> {
    raw: R,
    /// The records posted and not yet run, the newest first.
    posted: AtomicPtr<Link>,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only by the thread that holds `raw` (an operation of `run` or
// `try_run`, or a record's operation run by a take), one thread at a time by `RawMutex`'s
// contract, whose release orders one holder's writes before the next holder's reads; a record's
// operation and its answer are `Send`.
unsafe impl<T: Send, R: RawMutex + Sync> Sync for Turn<T, R> {}

impl<T> Turn<T> {
    /// `value`, behind a lock of the build's ([`HostLock`]) no thread holds.
    pub const fn new(value: T) -> Self {
        Self::const_new(<HostLock as ConstRawMutex>::INIT, value)
    }
}

impl<T, R: RawMutex> Turn<T, R> {
    /// `value`, behind `raw`, which no thread holds.
    pub const fn const_new(raw: R, value: T) -> Self {
        Self {
            raw,
            posted: AtomicPtr::new(ptr::null_mut()),
            value: UnsafeCell::new(value),
        }
    }

    /// The value, through the only reference there is.
    pub fn get_mut(&mut self) -> &mut T {
        self.value.get_mut()
    }

    /// The value, the turn let go of.
    pub fn into_inner(self) -> T {
        self.value.into_inner()
    }

    /// Take the turn, waiting while another thread holds it; run the records posted before the
    /// take, then `op` on the value, on this thread; and let the turn go, running what was posted
    /// meanwhile. A take on the thread that holds the turn waits as the raw lock's take does.
    #[inline]
    pub fn run<U>(&self, op: impl FnOnce(&mut T) -> U) -> U {
        self.raw.lock();
        let _held = Held(self);
        self.drain();
        // SAFETY: the calling thread holds `raw` until `_held` drops, after `op` returns.
        op(unsafe { &mut *self.value.get() })
    }

    /// [`Self::run`] if no thread holds the turn now, and [`NotNow`], with nothing run and nothing
    /// waited for, if one does, the calling thread included.
    #[inline]
    pub fn try_run<U>(&self, op: impl FnOnce(&mut T) -> U) -> Result<U, NotNow> {
        if !self.raw.try_lock() {
            return Err(NotNow);
        }
        let _held = Held(self);
        self.drain();
        // SAFETY: as in `run`.
        Ok(op(unsafe { &mut *self.value.get() }))
    }

    /// A record of `op` for this turn, posted nowhere yet: pin it in the caller's frame
    /// (`core::pin::pin!`) and post it ([`Self::post`]).
    pub fn record<F, V>(&self, op: F) -> Record<'_, T, R, F, V>
    where
        F: FnOnce(&mut T) -> V + Send,
        V: Send,
    {
        Record {
            posting: Posting {
                link: Link {
                    next: Cell::new(ptr::null_mut()),
                    run: run_posting::<T, F, V>,
                },
                op: Cell::new(Some(op)),
                answer: Cell::new(None),
            },
            turn: self,
            stage: Cell::new(Stage::Made),
            _pinned: PhantomPinned,
        }
    }

    /// Leave `record` for the holder of the turn, waiting for nothing: run here at once if no
    /// thread holds the turn, and otherwise by the thread that holds it, as it lets go. Its answer
    /// is read by [`Record::wait`], which waits for the run if it has not come yet.
    ///
    /// # Panics
    /// If `record` was posted before, since a record runs once, or was made by another turn.
    pub fn post<F, V>(&self, record: Pin<&Record<'_, T, R, F, V>>)
    where
        F: FnOnce(&mut T) -> V + Send,
        V: Send,
    {
        let record = record.get_ref();
        assert!(
            ptr::eq(record.turn, self),
            "a record is posted to the turn that made it"
        );
        assert!(record.stage.get() == Stage::Made, "a record is posted once");
        record.stage.set(Stage::Posted);
        // The pointer is the whole posting's, which a run reads through it, not its link's alone.
        self.push(ptr::from_ref(&record.posting).cast::<Link>().cast_mut());
        // The push before the try, against the release before the look of `let_go`: one of the
        // two sees the other's write, so the record is run by this take or by the holder's let-go.
        fence(Ordering::SeqCst);
        if self.raw.try_lock() {
            self.let_go();
            // The record was in the list this take ran: its answer is written.
            record.stage.set(Stage::Ran);
        }
    }

    /// Put the posting at `link` at the head of the list of posted records.
    fn push(&self, link: *mut Link) {
        let mut head = self.posted.load(Ordering::Relaxed);
        loop {
            // SAFETY: `link` is a pinned posting's, which no other thread reads before this push
            // publishes it.
            unsafe { (*link).next.set(head) };
            match self.posted.compare_exchange_weak(
                head,
                link,
                Ordering::Release,
                Ordering::Relaxed,
            ) {
                Ok(_) => return,
                Err(now) => head = now,
            }
        }
    }

    /// Run the records posted before now. The calling thread holds `raw`.
    #[inline]
    fn drain(&self) {
        if !self.posted.load(Ordering::Relaxed).is_null() {
            // SAFETY: the calling thread holds `raw`, and `value` is the value it keeps.
            unsafe { drain_posted(&self.posted, self.value.get().cast()) }
        }
    }

    /// Let the turn go, running what was posted while it was held. The calling thread holds `raw`.
    #[inline]
    fn let_go(&self) {
        // SAFETY: the calling thread holds `raw`, and `value` is the value it keeps.
        unsafe { let_go_posted(&self.raw, &self.posted, self.value.get().cast()) }
    }
}

/// The holder's let-go of a turn, as it leaves `run` or `try_run`, unwinding too.
struct Held<'a, T, R: RawMutex>(&'a Turn<T, R>);

impl<T, R: RawMutex> Drop for Held<'_, T, R> {
    fn drop(&mut self) {
        self.0.let_go();
    }
}

/// A posted record's place in its turn's list: the first field of its posting, so a pointer to
/// the posting is a pointer to it.
#[repr(C)]
struct Link {
    /// The record posted before this one (in the turn's list), or the one to run after it (as a
    /// take runs the list).
    next: Cell<*mut Link>,
    /// The record's run, over the value of its turn.
    run: unsafe fn(*mut Link, *mut ()),
}

/// What a take reaches of a record: its link, its operation and its answer.
#[repr(C)]
struct Posting<F, V> {
    link: Link,
    op: Cell<Option<F>>,
    answer: Cell<Option<V>>,
}

/// Where a record is: made, posted and maybe not run, or known to have run.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Made,
    Posted,
    Ran,
}

/// An operation on the value of a turn left for the turn's holder ([`Turn::post`]), in its
/// poster's frame: pinned there, and waited for by its drop if [`Self::wait`] did not wait for it
/// first. Neither its wait nor its drop is on a thread that holds the turn then: each would wait
/// on itself.
pub struct Record<'t, T, R: RawMutex, F, V> {
    posting: Posting<F, V>,
    turn: &'t Turn<T, R>,
    /// Read and written by the poster alone.
    stage: Cell<Stage>,
    _pinned: PhantomPinned,
}

impl<T, R: RawMutex, F, V> Record<'_, T, R, F, V> {
    /// Wait until the record has run and take its answer: `None` if it was never posted, or its
    /// answer was taken before. The wait is a take of the turn, which runs every record posted
    /// before it.
    pub fn wait(self: Pin<&Self>) -> Option<V> {
        let record = self.get_ref();
        record.wait_run();
        record.posting.answer.take()
    }

    fn wait_run(&self) {
        if self.stage.get() == Stage::Posted {
            self.turn.run(|_| ());
            self.stage.set(Stage::Ran);
        }
    }
}

impl<T, R: RawMutex, F, V> Drop for Record<'_, T, R, F, V> {
    fn drop(&mut self) {
        self.wait_run();
    }
}

/// Run the operation of the posting at `link` on the value at `value` and keep its answer.
///
/// # Safety
/// `link` points at a live `Posting<F, V>`, with the provenance of all of it, and `value` at the
/// value of the turn it was posted to, a `T`; the calling thread holds that turn.
unsafe fn run_posting<T, F: FnOnce(&mut T) -> V, V>(link: *mut Link, value: *mut ()) {
    // SAFETY: the caller's: the link is the posting's first field, and the value is the turn's.
    let (posting, value) = unsafe { (&*link.cast::<Posting<F, V>>(), &mut *value.cast::<T>()) };
    if let Some(op) = posting.op.take() {
        posting.answer.set(Some(op(value)));
    }
}

/// Run every record posted to a turn so far, in the order posted. Out of line, one body for every
/// turn.
///
/// # Safety
/// The calling thread holds the turn whose list `posted` is, and `value` is its value.
#[inline(never)]
unsafe fn drain_posted(posted: &AtomicPtr<Link>, value: *mut ()) {
    let mut newest = posted.swap(ptr::null_mut(), Ordering::Acquire);
    let mut oldest: *mut Link = ptr::null_mut();
    // SAFETY: each link of the list is a posted record's, which stays until a take of this turn
    // after its run returns.
    while let Some(link) = unsafe { newest.as_ref() } {
        let next = link.next.get();
        link.next.set(oldest);
        oldest = newest;
        newest = next;
    }
    // A record's operation is another thread's: one that panics here would leave that thread
    // waiting on a turn whose holder is gone.
    let unwinding = AbortOnUnwind;
    // SAFETY: as above.
    while let Some(link) = unsafe { oldest.as_ref() } {
        let next = link.next.get();
        // SAFETY: as above, and the caller holds the turn whose value `value` is.
        unsafe { (link.run)(oldest, value) };
        oldest = next;
    }
    core::mem::forget(unwinding);
}

/// Let a turn go: run what was posted, release, and look at the list again, taking the turn back
/// for what a poster left after the run. Out of line, one body for each raw lock.
///
/// # Safety
/// The calling thread holds `raw`, the turn's lock; `posted` is its list and `value` its value.
#[inline(never)]
unsafe fn let_go_posted<R: RawMutex>(raw: &R, posted: &AtomicPtr<Link>, value: *mut ()) {
    loop {
        // SAFETY: the caller's.
        unsafe {
            drain_posted(posted, value);
            raw.unlock();
        }
        // The release before the look, against the push before the try of `Turn::post`.
        fence(Ordering::SeqCst);
        if posted.load(Ordering::Relaxed).is_null() || !raw.try_lock() {
            return;
        }
    }
}

/// Fails a second time while a panic unwinds through it, which aborts.
struct AbortOnUnwind;

impl Drop for AbortOnUnwind {
    fn drop(&mut self) {
        panic!("an operation posted to a turn panicked as its holder ran it");
    }
}

#[cfg(test)]
mod tests {
    use core::pin::pin;
    use core::sync::atomic::AtomicBool;
    use std::vec::Vec;

    use super::*;
    use crate::Flag;

    /// A turn of one thread at a time over the flag.
    fn flag_turn<T>(value: T) -> Turn<T, Flag> {
        Turn::const_new(Flag::new(), value)
    }

    /// An operation runs on the thread that called `run`, on the turn's value. Turned red by a
    /// `run` that leaves its operation for another thread.
    #[test]
    fn a_take_runs_the_operation_on_the_calling_thread() {
        let turn = flag_turn(0u32);
        let here = std::thread::current().id();
        let ran_on = turn.run(|value| {
            *value += 1;
            std::thread::current().id()
        });
        assert_eq!(ran_on, here);
        assert_eq!(turn.into_inner(), 1);
    }

    /// A try of a held turn answers `NotNow` and runs nothing; a try of a free one runs. Turned
    /// red by a try that runs its operation on a held turn.
    #[test]
    fn a_try_of_a_held_turn_is_not_now_and_runs_nothing() {
        let turn = flag_turn(0u32);
        turn.run(|_| {
            assert_eq!(turn.try_run(|value| *value += 1), Err(NotNow));
        });
        assert_eq!(turn.try_run(|value| *value), Ok(0));
    }

    /// A record posted to a free turn runs at once, on the poster's thread, which is all a build
    /// of one thread posts from outside a take. Turned red by a post that leaves the record in the
    /// list without a try of the turn.
    #[test]
    fn a_record_posted_to_a_free_turn_runs_at_once() {
        let turn = flag_turn(0u32);
        let ran = AtomicBool::new(false);
        let record = pin!(turn.record(|value| {
            *value = 5;
            ran.store(true, Ordering::Relaxed);
            7
        }));
        turn.post(record.as_ref());
        assert!(
            ran.load(Ordering::Relaxed),
            "the free turn ran it at the post"
        );
        assert_eq!(record.as_ref().wait(), Some(7));
        assert_eq!(record.as_ref().wait(), None, "the answer is taken once");
        assert_eq!(turn.run(|value| *value), 5);
    }

    /// A record posted to a turn the posting thread holds runs as that thread lets it go, after
    /// the operation it was posted from. Turned red by a let-go that does not run the list.
    #[test]
    fn a_record_posted_to_a_held_turn_runs_before_its_holder_lets_go() {
        let turn = flag_turn(Vec::new());
        let record = pin!(turn.record(|value: &mut Vec<u32>| {
            value.push(2);
            9
        }));
        turn.run(|value| {
            value.push(1);
            turn.post(record.as_ref());
            assert_eq!(value.as_slice(), [1], "not run while held");
        });
        assert_eq!(turn.run(|value| value.clone()), [1, 2]);
        assert_eq!(record.as_ref().wait(), Some(9));
    }

    /// Records posted while a turn is held run in the order they were posted. Turned red by a run
    /// of the list from its head, the newest first.
    #[test]
    fn records_run_in_the_order_posted() {
        let turn = flag_turn(Vec::new());
        let first = pin!(turn.record(|value: &mut Vec<u32>| value.push(1)));
        let second = pin!(turn.record(|value: &mut Vec<u32>| value.push(2)));
        let third = pin!(turn.record(|value: &mut Vec<u32>| value.push(3)));
        turn.run(|_| {
            turn.post(first.as_ref());
            turn.post(second.as_ref());
            turn.post(third.as_ref());
        });
        assert_eq!(turn.run(|value| value.clone()), [1, 2, 3]);
    }

    /// A take runs the records already in the list before its own operation, by `run` and by
    /// `try_run` alike: the list a poster left when a third thread took the turn between the
    /// holder's let-go and the poster's try. Turned red by a take that does not run the list
    /// before its operation.
    #[test]
    fn a_take_runs_the_records_waiting_before_its_own_operation() {
        let turn = flag_turn(Vec::new());
        let by_run = pin!(turn.record(|value: &mut Vec<u32>| value.push(1)));
        turn.push(ptr::from_ref(&by_run.posting).cast::<Link>().cast_mut());
        turn.run(|value| value.push(2));
        let by_try = pin!(turn.record(|value: &mut Vec<u32>| value.push(3)));
        turn.push(ptr::from_ref(&by_try.posting).cast::<Link>().cast_mut());
        assert_eq!(turn.try_run(|value| value.push(4)), Ok(()));
        assert_eq!(turn.run(|value| value.clone()), [1, 2, 3, 4]);
    }

    /// A record runs once: a second post of it is refused. Turned red by a post that does not
    /// look at the record's stage.
    #[test]
    #[should_panic(expected = "a record is posted once")]
    fn a_record_posted_twice_is_refused() {
        let turn = flag_turn(0u32);
        let record = pin!(turn.record(|value| *value += 1));
        turn.post(record.as_ref());
        turn.post(record.as_ref());
    }

    /// A record runs on the value of the turn that made it: a post to another turn is refused.
    /// Turned red by a post that does not compare the record's turn with its own.
    #[test]
    #[should_panic(expected = "a record is posted to the turn that made it")]
    fn a_record_posted_to_another_turn_is_refused() {
        let made_by = flag_turn(0u32);
        let other = flag_turn(0u32);
        let record = pin!(made_by.record(|value| *value += 1));
        other.post(record.as_ref());
    }

    #[cfg(not(feature = "one-thread"))]
    mod threads {
        use core::pin::pin;
        use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::mpsc;
        use std::thread;
        use std::time::{Duration, Instant};

        use crate::turn::Turn;

        /// A record posted while another thread holds the turn does not run on the poster's
        /// thread and waits for nothing: the holder runs it as it lets go. Turned red by a post
        /// that waits for the turn, or runs the record on the poster's thread.
        #[test]
        fn a_record_posted_to_another_threads_turn_runs_on_the_holder() {
            let turn = &Turn::new(0u32);
            let (held, holding) = mpsc::channel();
            let (posted, was_posted) = mpsc::channel();
            thread::scope(|scope| {
                let holder = scope.spawn(move || {
                    turn.run(|value| {
                        held.send(()).unwrap();
                        was_posted.recv().unwrap();
                        *value = 1;
                    });
                    thread::current().id()
                });
                holding.recv().unwrap();
                let ran = AtomicBool::new(false);
                let record = pin!(turn.record(|value: &mut u32| {
                    ran.store(true, Ordering::Relaxed);
                    (*value, thread::current().id())
                }));
                turn.post(record.as_ref());
                assert!(
                    !ran.load(Ordering::Relaxed),
                    "not run while another thread holds it"
                );
                posted.send(()).unwrap();
                let holder = holder.join().unwrap();
                assert!(ran.load(Ordering::Relaxed), "run by the holder's let-go");
                assert_eq!(record.as_ref().wait(), Some((1, holder)));
            });
        }

        /// Records posted from two threads while a third takes and lets go of the turn all run,
        /// none waited for by its poster: a record pushed as the holder lets go is run by that
        /// let-go's second look or by the poster's try. Turned red by a let-go that does not look
        /// at the list after its release, which leaves a record that no take follows.
        #[test]
        fn a_record_pushed_as_the_holder_lets_go_is_run() {
            const ROUNDS: usize = if cfg!(miri) { 12 } else { 2_000 };
            let turn = &Turn::new(0usize);
            let runs = &AtomicUsize::new(0);
            thread::scope(|scope| {
                scope.spawn(move || {
                    for _ in 0..ROUNDS {
                        turn.run(|value| *value += 1);
                    }
                });
                for _ in 0..2 {
                    scope.spawn(move || {
                        for _ in 0..ROUNDS {
                            let done = AtomicBool::new(false);
                            let record = pin!(turn.record(|value: &mut usize| {
                                *value += 1;
                                done.store(true, Ordering::Release);
                            }));
                            turn.post(record.as_ref());
                            let since = Instant::now();
                            while !done.load(Ordering::Acquire) {
                                assert!(
                                    since.elapsed() < Duration::from_secs(30),
                                    "a posted record was left in the list"
                                );
                                thread::yield_now();
                            }
                            runs.fetch_add(1, Ordering::Relaxed);
                        }
                    });
                }
            });
            assert_eq!(runs.load(Ordering::Relaxed), 2 * ROUNDS);
            assert_eq!(turn.run(|value| *value), 3 * ROUNDS);
        }

        /// A wait returns once its record has run, with its answer. Turned red by a wait that
        /// does not take the turn (its answer is not there yet).
        #[test]
        fn a_wait_returns_after_its_record_ran() {
            let turn = &Turn::new(0u32);
            let (held, holding) = mpsc::channel();
            let (posted, was_posted) = mpsc::channel();
            thread::scope(|scope| {
                scope.spawn(move || {
                    turn.run(|value| {
                        held.send(()).unwrap();
                        was_posted.recv().unwrap();
                        thread::sleep(Duration::from_millis(20));
                        *value = 1;
                    });
                });
                holding.recv().unwrap();
                let record = pin!(turn.record(|value: &mut u32| {
                    *value += 10;
                    *value
                }));
                turn.post(record.as_ref());
                posted.send(()).unwrap();
                assert_eq!(record.as_ref().wait(), Some(11));
            });
        }

        /// A record dropped without a wait waits for its run, so its frame stays while it is in
        /// the list. Turned red by a drop that does not take the turn (the flag is read before the
        /// holder lets go, and the interpreter finds the holder writing a frame that has gone).
        #[test]
        fn a_dropped_wait_waits_for_its_record() {
            let turn = &Turn::new(0u32);
            let (held, holding) = mpsc::channel();
            let (posted, was_posted) = mpsc::channel();
            let ran = AtomicBool::new(false);
            thread::scope(|scope| {
                scope.spawn(move || {
                    turn.run(|_| {
                        held.send(()).unwrap();
                        was_posted.recv().unwrap();
                        thread::sleep(Duration::from_millis(20));
                    });
                });
                holding.recv().unwrap();
                {
                    let record = pin!(turn.record(|value: &mut u32| {
                        *value += 1;
                        ran.store(true, Ordering::Relaxed);
                    }));
                    turn.post(record.as_ref());
                    posted.send(()).unwrap();
                }
                assert!(ran.load(Ordering::Relaxed), "the drop waited for the run");
            });
            assert_eq!(turn.run(|value| *value), 1);
        }
    }
}
