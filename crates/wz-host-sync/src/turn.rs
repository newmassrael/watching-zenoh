// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The turn of an owner: a value one thread at a time reaches, behind a raw lock
//! ([`crate::RawMutex`]), with a list of records other threads leave for whoever holds it
//! (`docs/design/one-owner-per-value.md` 11).
//!
//! A hold of the turn ([`Turn::hold`], [`Turn::try_hold`]) reaches the value on the thread that
//! took it until it drops; [`Turn::run`] and [`Turn::try_run`] are an operation under one hold. A
//! [`Record`] posted to a turn ([`Turn::post`]) runs on the poster's thread when the turn is free,
//! and otherwise on the thread that holds the turn, as that thread lets it go: a post never waits.
//! Every take runs the records already posted before the holder reaches the value, so the records
//! of a turn run in the order they were posted, and before any hold taken after them.
//!
//! A holder waits for a change of the value on a [`Condition`] ([`Hold::wait_while`]), the
//! monitor's wait in Mesa's form: the turn is let go for the wait and taken again after it, and
//! the condition is read again each time, so the thread that changed the value notifies with the
//! turn held or after letting it go.
//!
//! The value says what a hold does at its edges ([`Owned`]): what it marks as each take begins and
//! what it publishes before each release, records' runs included.
//!
//! A record lies in its poster's frame, pinned, and borrows what its operation needs from there;
//! its drop waits for its run, so the frame cannot leave while the record is in the list. Nothing
//! is allocated.

use core::cell::{Cell, UnsafeCell};
use core::marker::{PhantomData, PhantomPinned};
use core::ops::{Deref, DerefMut};
use core::pin::Pin;
use core::ptr::{self, addr_of, addr_of_mut, NonNull};

use crate::atomic::{fence, AtomicPtr, Ordering};
use crate::{ConstRawMutex, HostLock, RawMutex};

/// What a try of a turn another take holds comes to: nothing ran, and nothing waited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotNow;

/// What a hold of a turn does to the turn's value at its edges: each runs with the turn held, on
/// the holding thread. Both do nothing unless the value says otherwise.
pub trait Owned {
    /// As a take of the turn begins, before the records waiting run and before the holder reaches
    /// the value.
    fn taken(&mut self) {}

    /// Before each release of the turn, after the records the release runs: what is read of the
    /// value with the turn let go is written here.
    fn leaving(&mut self) {}
}

/// A condition the holder of a turn waits on for a change of the turn's value
/// ([`Hold::wait_while`]): a word the waiter marks with the turn held and sleeps on with the turn
/// let go, which a notification moves.
pub trait Condition {
    /// Mark the calling thread as waiting, the turn held: the word as the mark leaves it.
    fn waiting(&self) -> u32;

    /// Sleep while the word reads `seen`, nothing held. A wake may come without a notification.
    fn sleep(&self, seen: u32);

    /// Wake every thread that waits.
    fn notify_all(&self);
}

/// The host's condition variable as a turn's condition: the word a waiter marks and the
/// notification moves is its own.
#[cfg(any(unix, windows))]
impl Condition for crate::RawCondvar {
    fn waiting(&self) -> u32 {
        crate::RawCondvar::waiting(self)
    }

    /// In a build of one thread no other thread is left to notify, so the sleep lasts for good,
    /// as [`crate::RawCondvar::wait`]'s does.
    fn sleep(&self, seen: u32) {
        crate::sys::wait(&self.epoch, seen, None);
    }

    fn notify_all(&self) {
        crate::RawCondvar::notify_all(self);
    }
}

/// A value one thread at a time reaches, behind the raw lock `R` (the build's [`HostLock`] unless
/// named), with the records posted to it while it was held.
pub struct Turn<T, R: RawMutex = HostLock> {
    raw: R,
    /// The records posted and not yet run, the newest first.
    posted: AtomicPtr<Link>,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only by the thread that holds `raw` (through a hold, or by a
// record's operation run under one), one thread at a time by `RawMutex`'s contract, whose release
// orders one holder's writes before the next holder's reads; a record's operation and its answer
// are `Send`.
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

    /// The place of the value of the turn at `place`, where a maker writes it before or after the
    /// lock is made ([`Self::init_lock_at`]). Nothing is read or written.
    ///
    /// # Safety
    /// `place` is the place of a `Self`, aligned for it; none of it need be written.
    pub unsafe fn value_at(place: NonNull<Self>) -> NonNull<T> {
        // SAFETY: the caller's: the field lies inside `place`, so it is not null, and no reference
        // to anything unwritten is made.
        unsafe { NonNull::new_unchecked(UnsafeCell::raw_get(addr_of!((*place.as_ptr()).value))) }
    }

    /// The turn made in `place` but for its value: the lock, which no thread holds, and an empty
    /// list, and the place of the value handed back ([`Self::value_at`]) for the caller to write,
    /// part by part where it stays.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped; the caller writes a whole `T` at the place handed back before the
    /// turn is taken, dropped or reached by another thread. A turn over a raw lock that is not a
    /// [`ConstRawMutex`] is not moved from `place` until it is dropped there.
    pub unsafe fn init_lock_at(place: NonNull<Self>) -> NonNull<T> {
        let at = place.as_ptr();
        // SAFETY: the caller's: each field but the value is written once, in its place inside
        // `at`, which is not null.
        unsafe {
            R::init_at(NonNull::new_unchecked(addr_of_mut!((*at).raw)));
            addr_of_mut!((*at).posted).write(AtomicPtr::new(ptr::null_mut()));
            Self::value_at(place)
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
}

impl<T: Owned, R: RawMutex> Turn<T, R> {
    /// Take the turn, waiting while another thread holds it, and run the records posted before
    /// the take: the hold reaches the value until it drops, and its drop lets the turn go, running
    /// what was posted meanwhile. A take on the thread that holds the turn waits as the raw lock's
    /// take does.
    #[inline]
    pub fn hold(&self) -> Hold<'_, T, R> {
        self.raw.lock();
        self.begin()
    }

    /// [`Self::hold`] if no thread holds the turn now, and [`NotNow`], with nothing run and
    /// nothing waited for, if one does, the calling thread included.
    #[inline]
    pub fn try_hold(&self) -> Result<Hold<'_, T, R>, NotNow> {
        if self.raw.try_lock() {
            Ok(self.begin())
        } else {
            Err(NotNow)
        }
    }

    /// `op` on the value under one hold ([`Self::hold`]), on this thread.
    #[inline]
    pub fn run<U>(&self, op: impl FnOnce(&mut T) -> U) -> U {
        op(&mut self.hold())
    }

    /// `op` on the value under one hold if the turn is free now ([`Self::try_hold`]).
    #[inline]
    pub fn try_run<U>(&self, op: impl FnOnce(&mut T) -> U) -> Result<U, NotNow> {
        self.try_hold().map(|mut hold| op(&mut hold))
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
            // SAFETY: the calling thread holds `raw`, and the value is the turn's.
            unsafe { taken_of::<T>(self.value.get().cast()) };
            self.let_go();
            // The record was in the list this take ran: its answer is written.
            record.stage.set(Stage::Ran);
        }
    }

    /// The hold of a take just made: the value marked taken, then the records posted before it
    /// run. The calling thread holds `raw`.
    #[inline]
    fn begin(&self) -> Hold<'_, T, R> {
        // SAFETY: the calling thread holds `raw`, and the value is the turn's.
        unsafe { taken_of::<T>(self.value.get().cast()) };
        if !self.posted.load(Ordering::Relaxed).is_null() {
            // SAFETY: as above.
            unsafe { drain_posted(&self.posted, self.value.get().cast()) }
        }
        Hold {
            turn: self,
            _on_this_thread: PhantomData,
        }
    }

    /// Let the turn go, running what was posted while it was held. The calling thread holds `raw`.
    #[inline]
    fn let_go(&self) {
        // SAFETY: the calling thread holds `raw`, and the value is the turn's, a `T`.
        unsafe {
            let_go_posted(
                &self.raw,
                &self.posted,
                self.value.get().cast(),
                taken_of::<T>,
                leaving_of::<T>,
            )
        }
    }
}

/// A hold of a turn: the value, reached on the thread that took the turn until the hold drops,
/// which lets the turn go ([`Turn::hold`]).
#[must_use = "a hold lets the turn go as it drops"]
pub struct Hold<'a, T: Owned, R: RawMutex> {
    turn: &'a Turn<T, R>,
    /// Let go on the thread that took it, as the raw lock's release asks.
    _on_this_thread: PhantomData<*const ()>,
}

impl<T: Owned, R: RawMutex> Hold<'_, T, R> {
    /// Wait while `keep` holds of the value: each time it holds, the waiter is marked on `cond`,
    /// the turn let go as a drop lets it go, the thread asleep until `cond` is notified, and the
    /// turn taken again as [`Turn::hold`] takes it; then `keep` is read again. The hold handed back
    /// holds the turn, and `keep` was false of the value it reaches.
    ///
    /// Whoever changes what `keep` reads does it under the turn and then notifies `cond`. A record
    /// that the let-go of the wait runs and notifies wakes this wait at once.
    pub fn wait_while<K: Condition>(
        mut self,
        cond: &K,
        mut keep: impl FnMut(&mut T) -> bool,
    ) -> Self {
        while keep(&mut self) {
            let seen = cond.waiting();
            let turn = self.turn;
            drop(self);
            cond.sleep(seen);
            self = turn.hold();
        }
        self
    }
}

impl<T: Owned, R: RawMutex> Deref for Hold<'_, T, R> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this hold keeps the turn from its take to its drop, and the reference borrows
        // the hold, so no other thread reaches the value meanwhile.
        unsafe { &*self.turn.value.get() }
    }
}

impl<T: Owned, R: RawMutex> DerefMut for Hold<'_, T, R> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as `deref`; the hold is borrowed mutably, so no other reference it handed out is
        // live.
        unsafe { &mut *self.turn.value.get() }
    }
}

impl<T: Owned, R: RawMutex> Drop for Hold<'_, T, R> {
    #[inline]
    fn drop(&mut self) {
        self.turn.let_go();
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
pub struct Record<'t, T: Owned, R: RawMutex, F, V> {
    posting: Posting<F, V>,
    turn: &'t Turn<T, R>,
    /// Read and written by the poster alone.
    stage: Cell<Stage>,
    _pinned: PhantomPinned,
}

impl<T: Owned, R: RawMutex, F, V> Record<'_, T, R, F, V> {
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
            drop(self.turn.hold());
            self.stage.set(Stage::Ran);
        }
    }
}

impl<T: Owned, R: RawMutex, F, V> Drop for Record<'_, T, R, F, V> {
    fn drop(&mut self) {
        self.wait_run();
    }
}

/// [`Owned::taken`] of the value at `value`.
///
/// # Safety
/// `value` is the value of a turn the calling thread holds, a `T`.
unsafe fn taken_of<T: Owned>(value: *mut ()) {
    // SAFETY: the caller's.
    unsafe { (*value.cast::<T>()).taken() }
}

/// [`Owned::leaving`] of the value at `value`.
///
/// # Safety
/// As [`taken_of`].
unsafe fn leaving_of<T: Owned>(value: *mut ()) {
    // SAFETY: the caller's.
    unsafe { (*value.cast::<T>()).leaving() }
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

/// Let a turn go: run what was posted, publish the value (`leaving`), release, and look at the
/// list again, taking the turn back (`taken`) for what a poster left after the run. A take back
/// is only a try, so a lock its release handed to a sleeper stays the sleeper's. Out of line, one
/// body for each raw lock.
///
/// # Safety
/// The calling thread holds `raw`, the turn's lock; `posted` is its list, `value` its value, and
/// `taken` and `leaving` the value's edges ([`taken_of`], [`leaving_of`]).
#[inline(never)]
unsafe fn let_go_posted<R: RawMutex>(
    raw: &R,
    posted: &AtomicPtr<Link>,
    value: *mut (),
    taken: unsafe fn(*mut ()),
    leaving: unsafe fn(*mut ()),
) {
    loop {
        // SAFETY: the caller's.
        unsafe {
            drain_posted(posted, value);
            leaving(value);
            raw.unlock();
        }
        // The release before the look, against the push before the try of `Turn::post`.
        fence(Ordering::SeqCst);
        if posted.load(Ordering::Relaxed).is_null() || !raw.try_lock() {
            return;
        }
        // SAFETY: the try above took `raw`.
        unsafe { taken(value) };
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

    impl Owned for u32 {}
    impl Owned for usize {}
    impl Owned for Vec<u32> {}
    impl Owned for Vec<&'static str> {}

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

    /// A hold reaches the value until it drops: a try meanwhile is refused, and a record posted
    /// under it runs as it drops, before the next hold. Turned red by a hold whose drop does not
    /// let the turn go (the try after it is refused) or does not run the list.
    #[test]
    fn a_hold_keeps_the_turn_until_it_drops_and_its_drop_runs_the_list() {
        let turn = flag_turn(Vec::new());
        let record = pin!(turn.record(|value: &mut Vec<u32>| value.push(2)));
        let mut hold = turn.hold();
        hold.push(1);
        assert_eq!(
            turn.try_hold().err(),
            Some(NotNow),
            "held, a try is refused"
        );
        turn.post(record.as_ref());
        assert_eq!(hold.as_slice(), [1], "not run while held");
        drop(hold);
        let again = turn.try_hold().map(|hold| hold.clone());
        assert_eq!(again.ok(), Some(std::vec![1, 2]));
    }

    /// What the value marks at a hold's edges.
    #[derive(Default)]
    struct Edges {
        held: bool,
        takes: u32,
        leaves: u32,
        /// Whether the value was marked held when each operation reached it.
        seen: Vec<bool>,
    }

    impl Owned for Edges {
        fn taken(&mut self) {
            assert!(!self.held, "a take begins on a value let go");
            self.held = true;
            self.takes += 1;
        }

        fn leaving(&mut self) {
            self.held = false;
            self.leaves += 1;
        }
    }

    /// Every take marks the value taken before anything reaches it, and every release publishes
    /// it after the records it runs: a hold's operation, a record run by a post to a free turn and
    /// one run by its holder's let-go all see it marked, and the takes and releases pair up.
    /// Turned red by a let-go that releases without ´leaving´ (the counts part), or a take that
    /// runs the list before ´taken´ (a record sees the value unmarked).
    #[test]
    fn the_edges_bracket_every_hold_and_every_record_run() {
        let mut turn = flag_turn(Edges::default());
        {
            turn.run(|value| {
                let held = value.held;
                value.seen.push(held);
            });
            let at_once = pin!(turn.record(|value: &mut Edges| {
                let held = value.held;
                value.seen.push(held);
            }));
            turn.post(at_once.as_ref());
            let at_let_go = pin!(turn.record(|value: &mut Edges| {
                let held = value.held;
                value.seen.push(held);
            }));
            turn.run(|_| turn.post(at_let_go.as_ref()));
            let waiting = pin!(turn.record(|value: &mut Edges| {
                let held = value.held;
                value.seen.push(held);
            }));
            turn.push(ptr::from_ref(&waiting.posting).cast::<Link>().cast_mut());
            drop(turn.hold());
        }
        let edges = turn.get_mut();
        assert_eq!(edges.seen, [true; 4]);
        assert!(!edges.held, "let go at the end");
        // The fifth take is the drop of the record its holder's let-go ran: a record known only to
        // have been posted is waited for by a take.
        assert_eq!((edges.takes, edges.leaves), (5, 5));
    }

    /// A turn made in place holds the value written at the place it handed back, which is its
    /// value's place and lies inside the turn, with an empty list and its lock free. Turned red by
    /// a make that leaves the list unwritten or hands back a place outside the turn.
    #[test]
    fn a_turn_made_in_place_holds_the_value_written_at_its_place() {
        let mut place = core::mem::MaybeUninit::<Turn<u32, Flag>>::uninit();
        let at = NonNull::from(&mut place).cast::<Turn<u32, Flag>>();
        let start = at.as_ptr() as usize;
        let inside = start..start + core::mem::size_of::<Turn<u32, Flag>>();
        // SAFETY: the place is this frame's and stays there; the value is written at the place
        // handed back before the turn is reached.
        let (handed, named) = unsafe {
            let handed = Turn::init_lock_at(at);
            handed.as_ptr().write(7);
            (handed, Turn::value_at(at))
        };
        assert_eq!(handed, named, "the place handed back is the value's");
        assert!(inside.contains(&(handed.as_ptr() as usize)));
        // SAFETY: made whole above.
        let turn = unsafe { place.assume_init_ref() };
        assert_eq!(turn.try_run(|value| *value), Ok(7));
    }
}

/// The turn between threads, under every schedule of them the model checker searches.
#[cfg(all(
    test,
    any(unix, windows),
    feature = "model",
    not(feature = "one-thread")
))]
mod models {
    use core::pin::pin;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::vec::Vec;

    use super::Turn;
    use crate::model::{check, scope};
    use crate::{current_thread, sleep_ms, until_the_others_sleep, RawCondvar, SLEEPER, WAITERS};

    /// A record posted while another thread holds the turn does not run on the poster's thread and
    /// waits for nothing: the holder runs it as it lets go. Turned red by a post that waits for the
    /// turn, or runs the record on the poster's thread.
    #[test]
    fn a_record_posted_to_another_threads_turn_runs_on_the_holder() {
        check(|| {
            let turn = Turn::new(0u32);
            scope(|threads| {
                let holder = threads.spawn(|| {
                    turn.run(|value| {
                        sleep_ms(2);
                        *value = 1;
                    });
                    current_thread()
                });
                // The holder sleeps with the turn, and is the one thread that does.
                until_the_others_sleep();
                let ran = AtomicBool::new(false);
                let record = pin!(turn.record(|value: &mut u32| {
                    ran.store(true, Ordering::Relaxed);
                    (*value, current_thread())
                }));
                turn.post(record.as_ref());
                assert!(
                    !ran.load(Ordering::Relaxed),
                    "not run while another thread holds it"
                );
                let holder = holder.join();
                assert!(ran.load(Ordering::Relaxed), "run by the holder's let-go");
                assert_eq!(record.as_ref().wait(), Some((1, holder)));
            });
        });
    }

    /// Records posted from two threads while a third takes and lets go of the turn all run, with no
    /// take after them: a record pushed as the holder lets go is run by that let-go's second look or
    /// by the poster's try. Turned red by a let-go that does not look at the list after its release,
    /// which leaves a record that no take follows.
    #[test]
    fn a_record_pushed_as_the_holder_lets_go_is_run() {
        check(|| {
            let turn = Turn::new(0usize);
            let runs = AtomicUsize::new(0);
            let post = || {
                let done = AtomicBool::new(false);
                let record = pin!(turn.record(|value: &mut usize| {
                    *value += 1;
                    done.store(true, Ordering::Relaxed);
                }));
                turn.post(record.as_ref());
                // Every take of the turn has ended once every other thread sleeps or has ended.
                until_the_others_sleep();
                assert!(
                    done.load(Ordering::Relaxed),
                    "a posted record was left in the list"
                );
                runs.fetch_add(1, Ordering::Relaxed);
            };
            scope(|threads| {
                threads.spawn(|| turn.run(|value| *value += 1));
                threads.spawn(post);
                post();
            });
            assert_eq!(runs.load(Ordering::Relaxed), 2);
            assert_eq!(turn.run(|value| *value), 3);
        });
    }

    /// A wait returns once its record has run, with its answer, and a record dropped without a wait
    /// waits for its run, so its frame stays while it is in the list. Turned red by a wait or a drop
    /// that does not take the turn (the answer is not there yet, and the flag not raised).
    #[test]
    fn a_wait_and_a_drop_return_after_their_record_ran() {
        check(|| {
            let turn = Turn::new(0u32);
            let ran = AtomicBool::new(false);
            scope(|threads| {
                threads.spawn(|| {
                    turn.run(|value| {
                        sleep_ms(2);
                        *value = 1;
                    });
                });
                until_the_others_sleep();
                {
                    let dropped = pin!(turn.record(|value: &mut u32| {
                        *value += 1;
                        ran.store(true, Ordering::Relaxed);
                    }));
                    turn.post(dropped.as_ref());
                    assert!(
                        !ran.load(Ordering::Relaxed),
                        "CONTROL: posted to a held turn"
                    );
                }
                assert!(ran.load(Ordering::Relaxed), "the drop waited for the run");
                threads.spawn(|| turn.run(|_| sleep_ms(2)));
                until_the_others_sleep();
                let record = pin!(turn.record(|value: &mut u32| {
                    *value += 10;
                    *value
                }));
                turn.post(record.as_ref());
                assert_eq!(record.as_ref().wait(), Some(12));
            });
        });
    }

    /// A holder waits with the turn let go: another thread takes it, changes the value and
    /// notifies, and the waiter comes back holding the turn and reading the change, whether the
    /// change comes before its wait, as it goes to sleep or once it sleeps. Turned red by a wait that
    /// sleeps with the turn held (the other thread never takes it), or one that sleeps past a
    /// notification given after it let the turn go, each a deadlock.
    #[test]
    fn a_waiter_lets_the_turn_go_and_wakes_holding_it_on_the_change() {
        for asleep in [true, false] {
            check(move || {
                let turn = Turn::new(0u32);
                let cond = RawCondvar::new();
                scope(|threads| {
                    let waiter =
                        threads.spawn(|| *turn.hold().wait_while(&cond, |value| *value == 0));
                    if asleep {
                        until_the_others_sleep();
                        assert_ne!(
                            cond.epoch.load(Ordering::SeqCst) & WAITERS,
                            0,
                            "the waiter marked itself"
                        );
                    }
                    turn.run(|value| *value = 5);
                    cond.notify_all();
                    assert_eq!(waiter.join(), 5);
                });
            });
        }
    }

    /// A record posted while the holder waits runs at once, the turn being free, and its
    /// notification wakes the waiter, which reads what the record wrote. Turned red by a wait that
    /// keeps the turn (the record is left for a let-go that never comes).
    #[test]
    fn a_record_posted_while_its_holder_waits_runs_and_wakes_it() {
        check(|| {
            let turn = Turn::new(0u32);
            let cond = RawCondvar::new();
            scope(|threads| {
                let waiter = threads.spawn(|| *turn.hold().wait_while(&cond, |value| *value == 0));
                until_the_others_sleep();
                let ran = AtomicBool::new(false);
                let record = pin!(turn.record(|value: &mut u32| {
                    *value = 3;
                    ran.store(true, Ordering::Relaxed);
                    cond.notify_all();
                }));
                turn.post(record.as_ref());
                assert!(ran.load(Ordering::Relaxed), "the free turn ran it");
                assert_eq!(waiter.join(), 3);
            });
        });
    }

    /// A holder that lets the turn go and takes it again and again, as a loop of puts does, with a
    /// thread asleep on the turn, comes after that thread: the release hands the turn to the
    /// sleeper and the take that follows waits behind it. Turned red by a turn whose release frees
    /// the lock with a sleeper counted, or a let-go that takes the turn back by a wait rather than a
    /// try (the puts come first).
    #[test]
    fn puts_one_after_another_do_not_take_the_turn_ahead_of_its_sleeper() {
        check(|| {
            let turn = Turn::new(Vec::<&'static str>::new());
            let hold = turn.hold();
            scope(|threads| {
                threads.spawn(|| turn.run(|value| value.push("sleeper")));
                until_the_others_sleep();
                assert!(
                    turn.raw.state.load(Ordering::SeqCst) >= SLEEPER,
                    "the sleeper counted itself on the turn"
                );
                drop(hold);
                for _ in 0..2 {
                    turn.run(|value| value.push("put"));
                }
            });
            assert_eq!(turn.run(|value| value.clone()), ["sleeper", "put", "put"]);
        });
    }
}

/// Records handed between threads, read by the interpreter alone (the `miri` lane), which runs its
/// threads one at a time by a seeded order: a record lies in its poster's frame, and a run of it
/// after that frame has gone, or beside its poster's own reach of it, is a fact of the memory the
/// model checker cannot see. Clippy compiles it too, so it is kept.
#[cfg(all(test, any(unix, windows), not(feature = "one-thread")))]
#[cfg(any(miri, clippy))]
mod interpreted {
    use core::pin::pin;
    use core::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::thread;

    use super::Turn;

    /// Records posted from two threads while a third takes and lets go of the turn: each run is of
    /// a live frame, and is there to be read when the post's thread sees it. Turned red by a drop
    /// that does not wait for the record's run.
    #[test]
    fn a_record_pushed_as_the_holder_lets_go_is_run() {
        const ROUNDS: usize = 12;
        let turn = &Turn::new(0usize);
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
                        while !done.load(Ordering::Acquire) {
                            thread::yield_now();
                        }
                    }
                });
            }
        });
        assert_eq!(turn.run(|value| *value), 3 * ROUNDS);
    }

    /// A record posted to a turn another thread holds and dropped without a wait: the frame stays
    /// until the holder has run it. Turned red by a drop that does not take the turn (the holder
    /// writes a frame that has gone).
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
