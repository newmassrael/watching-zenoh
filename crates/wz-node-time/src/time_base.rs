// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A time base the program supplies (`time-base`): the clock the timers of a session run on when
//! the program, and not the system, says what time it is.
//!
//! A session times its lease, its keep-alive, its handshake and its other deadlines by a monotonic
//! clock, which is the system's unless the program hands it one of these. A program that runs the
//! session inside a simulation (paused, or faster or slower than the wall clock) reads its own
//! time through a [`ProgramTime`], and a deadline then passes when that time passes it, however
//! long the wall clock has run. A session given none reads the system's clock, as it always has.
//!
//! ## Reading
//!
//! The program's reading is held monotonic: a reading below one already given is the one already
//! given. Every deadline is a comparison with a reading, and a clock that went back would put a
//! deadline armed later before one armed earlier.
//!
//! A reading takes no lock: a session reads the time many times for each message it sends, and a
//! lock taken by each reading was most of its work. The time base keeps one word, the epoch its
//! program is installed under and how many readings are in progress, and a reading enters by one
//! compare-and-swap of it, which finds its lease the epoch and counts the reading in at once, so no
//! retirement comes between the two. A retirement moves the epoch on, after which no reading
//! enters, waits until the readings counted in have left (a grace period, as read-copy update
//! waits one out), and only then lets the program's read go and starts the next lease's mark from
//! zero.
//!
//! ## Waiting
//!
//! A wait for a time ([`ProgramSleep`]) cannot be handed to the system, whose timers run on the
//! wall clock. A wait registers with the time base instead, and the program tells the time base
//! when its time has moved on ([`TimeBaseHold::advanced`]): each wait whose time has come is woken
//! then. A program that moves its time and says nothing wakes none. An engine that the program
//! steps reads the time at each step and needs no telling; one that waits on threads of its own
//! waits until it is told, on a waker it watches the time base with ([`TimeBaseHold::watch`]),
//! which each word wakes, so the engine's one wait (over its links) is ended by the word too.
//!
//! A word wakes in place. The waits lie in a table kept in order of deadline, the latest first, so
//! the ones whose time has come are taken from its end, earliest first; the wakers then run with no
//! lock of the time base held, at most `WAKE_BATCH` at a time from a batch on the stack of the
//! caller, so a word takes no memory however many it wakes.
//!
//! ## Room
//!
//! The waits and the watches lie in two tables of the time base. A session that takes no memory
//! once it is open sets aside, when it opens, the slots it will use ([`TimeBaseHold::reserve`]):
//! the tables grow then, and a wait or a watch made from the room it is given ([`TimeBaseRoom`])
//! lies in one of those slots and never grows them. One past the room's slots is refused and
//! counted ([`TimeBaseHold::refused`]): a refused wait ends at once, as one whose time has come
//! does, and a refused watch is not made. A wait or a watch made with no room
//! ([`TimeBaseRef::sleep_until`], [`TimeBaseHold::watch`]) grows a full table, for an engine whose
//! timers start while it runs and have no count at its open.
//!
//! ## Holding
//!
//! A time base is held ([`TimeBaseHold`]) by the program, by each configuration that names it and
//! by each session opened on it, and the program's read goes when the last of them does. An engine
//! whose clock is a copyable value reads it through a [`TimeBaseRef`], beside a hold kept for as
//! long as its session is. The time base itself is never freed: when its last hold goes it returns
//! to a pool a later one is taken from, so a reference never dangles, and a reference that
//! outlives the holds it was taken under reads the time base as past every deadline. Whatever
//! still waits on it then ends, and nothing reads another program's time through it. The pool is a
//! list threaded through the time bases, so the last hold's going takes no memory, whichever hold
//! that is.

use core::cell::UnsafeCell;
use core::fmt;
use core::future::Future;
use core::mem::MaybeUninit;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};

use alloc::boxed::Box;
use alloc::vec::Vec;

use wz_host_sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering};
#[cfg(feature = "threads")]
use wz_host_sync::Condvar;
use wz_host_sync::{Mutex, MutexGuard};

// A time base over the calls a C program hands a door of either C ABI.
mod program_calls;
pub use program_calls::{over_calls, DropFn, NowFn};

/// What the program's time is read through.
pub trait ProgramTime: Send + Sync {
    /// The program's time, in nanoseconds since an epoch of its choosing. Called from whichever
    /// thread reads a session's clock, possibly several at once; it must not let go of the time
    /// base it reads for.
    fn now_ns(&self) -> u64;
}

/// The bits of a time base's state word that count its readings in progress; the bits above them
/// are its epoch, odd while a program is installed. A lease is the odd epoch its program was
/// installed under, so the epoch wraps back to a lease of one time base after 2^47 of them.
const READING_BITS: u32 = 16;
/// One reading in progress, in the state word.
const ONE_READING: u64 = 1;
/// Every bit that counts the readings in progress, in the state word.
const READINGS: u64 = (1 << READING_BITS) - 1;
/// One step of the epoch, in the state word: an install, or a retirement.
const ONE_EPOCH: u64 = 1 << READING_BITS;

/// The epoch of a state word.
const fn epoch(state: u64) -> u64 {
    state >> READING_BITS
}

/// How many wakers a word takes from the tables at a time, to wake once it has let go of their
/// lock: the batch lies on the stack of the caller.
const WAKE_BATCH: usize = 16;

/// A wait registered for a time.
struct Sleeper {
    id: u64,
    deadline_ns: u64,
    waker: Waker,
    /// Whether it lies in a slot a room set aside ([`TimeBaseRoom`]).
    roomed: bool,
}

/// A waker each word wakes, by the id its watch removes it by ([`MoveWatch`]).
struct Watcher {
    id: u64,
    waker: Waker,
    /// Whether it lies in a slot a room set aside ([`TimeBaseRoom`]).
    roomed: bool,
}

/// The slots the rooms of a time base set aside in one of its tables, and how many of them hold
/// an entry.
#[derive(Clone, Copy)]
struct Slots {
    set_aside: usize,
    taken: usize,
}

impl Slots {
    const NONE: Self = Self {
        set_aside: 0,
        taken: 0,
    };

    /// The slots set aside that hold no entry. A room let go of while a wait of it still waits
    /// leaves more taken than set aside until that wait ends, and none free.
    fn free(self) -> usize {
        self.set_aside.saturating_sub(self.taken)
    }

    fn take(&mut self) {
        self.taken += 1;
    }

    fn give(&mut self) {
        self.taken = self.taken.saturating_sub(1);
    }
}

/// The waits and the watches a time base holds. Each table's capacity is at least its length and
/// its free slots ([`Slots::free`]) together, so an entry of a room is placed with no allocation.
struct Sleepers {
    next_id: u64,
    /// In order of deadline, the latest first; of two with one deadline, the one registered first
    /// is nearer the end, and is woken first.
    waiting: Vec<Sleeper>,
    /// In order of id, which is the order they were made in.
    watching: Vec<Watcher>,
    wait_slots: Slots,
    watch_slots: Slots,
    /// The waits and watches refused for want of a slot, under the current lease.
    refused: u64,
}

/// Why a time base gave no room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomRefused {
    /// The heap refused the growth of the tables a reservation asked for; nothing was set aside.
    NoMemory,
    /// Every slot the rooms of the time base set aside holds an entry.
    Full,
}

/// The wakers taken from the tables under their lock, to wake after it: the first `len` slots
/// hold one each, and the rest were never written, so making a batch writes nothing but its length.
struct WakeBatch {
    wakers: [MaybeUninit<Waker>; WAKE_BATCH],
    len: usize,
}

impl WakeBatch {
    const fn new() -> Self {
        Self {
            wakers: [const { MaybeUninit::uninit() }; WAKE_BATCH],
            len: 0,
        }
    }

    fn is_full(&self) -> bool {
        self.len == WAKE_BATCH
    }

    /// Keep `waker`; the caller has seen the batch is not full.
    fn push(&mut self, waker: Waker) {
        self.wakers[self.len].write(waker);
        self.len += 1;
    }

    /// The wakers kept, in the order kept, each to be read once: the batch keeps none after this,
    /// so a waker that unwinds as it runs leaves the rest to leak, never to be read again.
    fn take_kept(&mut self) -> impl Iterator<Item = Waker> + '_ {
        let len = core::mem::replace(&mut self.len, 0);
        self.wakers[..len].iter().map(|slot| {
            // SAFETY: each of the first `len` slots was written by `push`, and the length was set
            // to zero before any is read, so none is read twice.
            unsafe { slot.assume_init_read() }
        })
    }

    /// Wake every waker kept, in the order kept, and keep none.
    fn wake_all(&mut self) {
        self.take_kept().for_each(Waker::wake);
    }
}

impl Drop for WakeBatch {
    fn drop(&mut self) {
        self.take_kept().for_each(drop);
    }
}

/// The section a time base wakes its wakers in, one thread at a time, which that thread may enter
/// again from inside a wake. A watch's drop passes through it after taking its waker out of the
/// table ([`MoveWatch`]): a batch taken before then is woken and let go of inside the section, so
/// the drop returns only once no other thread holds or wakes a clone of that waker. The thread that
/// drops a watch from inside one of its own wakes is not waited for, which would be forever: the
/// clone it holds is the one it is waking, and its batch lets go of it before the word returns.
///
/// A build without `threads` calls the time base from one thread at a time, so no other thread
/// can hold a batch, and the section is nothing.
#[cfg(feature = "threads")]
struct WakeSection {
    state: Mutex<Waking>,
    left: Condvar,
}

/// Who is in a [`WakeSection`]: the thread (0 for none, which no thread's number is), how deep, and
/// how many threads wait to enter.
#[cfg(feature = "threads")]
struct Waking {
    thread: usize,
    depth: usize,
    waiting: usize,
}

#[cfg(feature = "threads")]
impl WakeSection {
    const fn new() -> Self {
        Self {
            state: Mutex::new(Waking {
                thread: 0,
                depth: 0,
                waiting: 0,
            }),
            left: Condvar::new(),
        }
    }

    /// Enter the section, waiting while another thread is in it; the guard leaves it, also when a
    /// waker unwinds.
    fn enter(&self) -> InWake<'_> {
        let me = wz_host_sync::current_thread();
        let mut state = locked(&self.state);
        if state.depth != 0 && state.thread != me {
            state.waiting += 1;
            while state.depth != 0 {
                state = self.left.wait(state);
            }
            state.waiting -= 1;
        }
        state.thread = me;
        state.depth += 1;
        InWake { section: self }
    }

    /// Wait until no other thread is in the section: what a batch it is waking holds is let go of.
    fn pass(&self) {
        drop(self.enter());
    }
}

/// A thread's level in a [`WakeSection`], left when this is dropped.
#[cfg(feature = "threads")]
struct InWake<'a> {
    section: &'a WakeSection,
}

#[cfg(feature = "threads")]
impl Drop for InWake<'_> {
    fn drop(&mut self) {
        let mut state = locked(&self.section.state);
        state.depth -= 1;
        if state.depth == 0 {
            state.thread = 0;
            if state.waiting != 0 {
                drop(state);
                self.section.left.notify_all();
            }
        }
    }
}

/// The section of a build without `threads` ([`WakeSection`]): one thread calls the time base at
/// a time, so there is no other to wait for.
#[cfg(not(feature = "threads"))]
struct WakeSection;

/// A level in the section of a build without `threads`, which holds nothing.
#[cfg(not(feature = "threads"))]
struct InWake;

#[cfg(not(feature = "threads"))]
impl WakeSection {
    const fn new() -> Self {
        Self
    }

    fn enter(&self) -> InWake {
        InWake
    }

    fn pass(&self) {}
}

impl Sleepers {
    const fn new() -> Self {
        Self {
            next_id: 0,
            waiting: Vec::new(),
            watching: Vec::new(),
            wait_slots: Slots::NONE,
            watch_slots: Slots::NONE,
            refused: 0,
        }
    }

    /// An id no wait or watch of the time base has had, across leases too, so a wait or a watch
    /// of an earlier lease removes nothing of a later one.
    fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        id
    }

    /// Set aside `waits` slots of waits and `watches` of watches, the tables grown to hold them;
    /// `NoMemory`, with nothing set aside, when the heap refuses.
    fn set_aside(&mut self, waits: usize, watches: usize) -> Result<(), RoomRefused> {
        let wait_slots = Slots {
            set_aside: self
                .wait_slots
                .set_aside
                .checked_add(waits)
                .ok_or(RoomRefused::NoMemory)?,
            ..self.wait_slots
        };
        let watch_slots = Slots {
            set_aside: self
                .watch_slots
                .set_aside
                .checked_add(watches)
                .ok_or(RoomRefused::NoMemory)?,
            ..self.watch_slots
        };
        self.waiting
            .try_reserve(wait_slots.free())
            .map_err(|_| RoomRefused::NoMemory)?;
        self.watching
            .try_reserve(watch_slots.free())
            .map_err(|_| RoomRefused::NoMemory)?;
        self.wait_slots = wait_slots;
        self.watch_slots = watch_slots;
        Ok(())
    }

    /// Give back slots a room set aside. The tables keep their capacity, for the next room.
    fn give_back(&mut self, waits: usize, watches: usize) {
        self.wait_slots.set_aside = self.wait_slots.set_aside.saturating_sub(waits);
        self.watch_slots.set_aside = self.watch_slots.set_aside.saturating_sub(watches);
    }

    /// Place a wait for `deadline_ns` that `waker` wakes, in a free slot when `roomed`: its id, or
    /// `None`, counted, for a room with no slot free.
    fn place_wait(&mut self, deadline_ns: u64, waker: &Waker, roomed: bool) -> Option<u64> {
        if roomed {
            if self.wait_slots.free() == 0 {
                self.refused = self.refused.saturating_add(1);
                return None;
            }
            self.wait_slots.take();
        } else {
            // Room for this wait beside every free slot, so a wait of a room is still placed with
            // no allocation however many waits of none came before it.
            self.waiting.reserve(self.wait_slots.free() + 1);
        }
        let id = self.next_id();
        let at = self
            .waiting
            .partition_point(|entry| entry.deadline_ns > deadline_ns);
        self.waiting.insert(
            at,
            Sleeper {
                id,
                deadline_ns,
                waker: waker.clone(),
                roomed,
            },
        );
        Some(id)
    }

    /// Take the wait `id` names out of its table, if the table still holds it.
    fn remove_wait(&mut self, id: u64) -> Option<Sleeper> {
        let at = self.waiting.iter().position(|entry| entry.id == id)?;
        let sleeper = self.waiting.remove(at);
        if sleeper.roomed {
            self.wait_slots.give();
        }
        Some(sleeper)
    }

    /// Take the wait of the earliest deadline out of its table.
    fn pop_wait(&mut self) -> Option<Sleeper> {
        let sleeper = self.waiting.pop()?;
        if sleeper.roomed {
            self.wait_slots.give();
        }
        Some(sleeper)
    }

    /// Place a watch that `waker` is in a free slot of a room: its id, or `None`, counted, for a
    /// room with no slot free.
    fn place_watch_in_room(&mut self, waker: Waker) -> Option<u64> {
        if self.watch_slots.free() == 0 {
            self.refused = self.refused.saturating_add(1);
            return None;
        }
        self.watch_slots.take();
        Some(self.push_watch(waker, true))
    }

    /// Place a watch that `waker` is with no room, the table grown when it is full: its id.
    fn place_watch_on_heap(&mut self, waker: Waker) -> u64 {
        // Room for this watch beside every free slot, as for a wait of no room.
        self.watching.reserve(self.watch_slots.free() + 1);
        self.push_watch(waker, false)
    }

    /// Push a watch the table has the capacity for: its id.
    fn push_watch(&mut self, waker: Waker, roomed: bool) -> u64 {
        let id = self.next_id();
        self.watching.push(Watcher { id, waker, roomed });
        id
    }

    /// Take the watch `id` names out of its table, if the table still holds it.
    fn remove_watch(&mut self, id: u64) -> Option<Watcher> {
        let at = self.watching.iter().position(|entry| entry.id == id)?;
        let watcher = self.watching.remove(at);
        if watcher.roomed {
            self.watch_slots.give();
        }
        Some(watcher)
    }

    /// Keep in `batch` the wakers of the watches made after the one `after` names (every watch
    /// for `None`), which stay, and then of the waits whose time has come by `now`, earliest first,
    /// which leave their table: whether the batch filled with some left for another.
    fn take_due(&mut self, now: u64, after: &mut Option<u64>, batch: &mut WakeBatch) -> bool {
        let from = (*after).map_or(0, |last| {
            self.watching.partition_point(|entry| entry.id <= last)
        });
        for watcher in &self.watching[from..] {
            if batch.is_full() {
                return true;
            }
            batch.push(watcher.waker.clone());
            *after = Some(watcher.id);
        }
        while self
            .waiting
            .last()
            .is_some_and(|last| last.deadline_ns <= now)
        {
            if batch.is_full() {
                return true;
            }
            if let Some(sleeper) = self.pop_wait() {
                batch.push(sleeper.waker);
            }
        }
        false
    }

    /// Take every watch out of its table, to let go of after the lock. For the end of a lease: no
    /// room remains then (each is a hold), so no slot of a watch is set aside or taken after it.
    fn let_go_of_watches(&mut self) -> Vec<Watcher> {
        self.watch_slots = Slots::NONE;
        core::mem::take(&mut self.watching)
    }
}

/// One time base, never freed (see "Holding").
struct TimeBase {
    /// The epoch and the readings in progress (`READING_BITS`), in the one word a reading enters
    /// by.
    state: AtomicU64,
    /// The program's read while the epoch is odd. `install` writes it and `retire` takes it, each
    /// while no reading is in progress and none can enter; a reading in progress reads it.
    program: UnsafeCell<MaybeUninit<Box<dyn ProgramTime>>>,
    /// The highest reading given under the current lease, which a lower one is raised to.
    last_ns: AtomicU64,
    holders: AtomicUsize,
    sleepers: Mutex<Sleepers>,
    /// Where its batches are woken (see [`WakeSection`]). Entered before a batch is taken, so a
    /// batch is never held outside it.
    waking: WakeSection,
    /// Where a retirement waits out the readings in progress (see [`Drain`]).
    drain: Drain,
    /// The next time base of the pool's list while this one is in it, null at the list's end;
    /// read and written under the pool's lock alone ([`Pool`]).
    next_free: AtomicPtr<TimeBase>,
}

// SAFETY: every field but `program` is `Sync`, and the program's read is `Send + Sync`
// (`ProgramTime`). `program` is written only by `install` and taken only by `retire`, each with
// the epoch even, which no reading enters (`TimeBase::enter`), and no reading in progress: a
// retirement waits for the last to leave, and an install follows a retirement or a new time base.
// Between the two, readings on any thread share it by `&`.
unsafe impl Sync for TimeBase {}

/// A reading of a time base in progress, counted in its state word until this is dropped, also when
/// the program's read unwinds: a retirement waits for it to leave.
struct Reading<'a> {
    base: &'a TimeBase,
    lease: u64,
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        // Release: what the reading did with the program, and its raise of the mark, come before
        // the retirement that waits for it lets the program go and resets the mark.
        let before = self.base.state.fetch_sub(ONE_READING, Ordering::Release);
        if epoch(before) != self.lease && before & READINGS == ONE_READING {
            // The last reading out of a lease a retirement ended: that retirement waits for it.
            self.base.drain.last_out();
        }
    }
}

/// Where a retirement waits until the readings in progress of the lease it ended have left. The
/// last of them to leave tells it, and the readings take its lock only then, so a reading of a
/// lease that goes on takes none.
#[cfg(feature = "threads")]
struct Drain {
    lock: Mutex<()>,
    out: Condvar,
}

#[cfg(feature = "threads")]
impl Drain {
    const fn new() -> Self {
        Self {
            lock: Mutex::new(()),
            out: Condvar::new(),
        }
    }

    /// Wait while `readings_in` says a reading is in progress. It is asked under the lock the last
    /// reading out takes before it tells, so a reading that leaves after the question finds the
    /// retirement waiting, and its word is not lost.
    fn wait_out(&self, readings_in: impl Fn() -> bool) {
        let mut held = locked(&self.lock);
        while readings_in() {
            held = self.out.wait(held);
        }
    }

    /// The last reading of an ended lease has left.
    fn last_out(&self) {
        drop(locked(&self.lock));
        self.out.notify_one();
    }
}

/// Where a retirement waits of a build without `threads` ([`Drain`]): one thread calls the time
/// base at a time, so no reading is in progress as it retires but one whose program let go of the
/// time base it read for, which `ProgramTime::now_ns` forbids, and that one is waited for forever
/// rather than read after its program went.
#[cfg(not(feature = "threads"))]
struct Drain;

#[cfg(not(feature = "threads"))]
impl Drain {
    const fn new() -> Self {
        Self
    }

    fn wait_out(&self, readings_in: impl Fn() -> bool) {
        while readings_in() {
            wz_host_sync::spin_loop();
        }
    }

    fn last_out(&self) {}
}

/// The time bases no hold has, which the next one made is taken from: a list threaded through
/// them, so a return writes a link in the time base itself and takes no memory, though the hold
/// that went may be a session's that took none once it opened.
struct Pool {
    free: Option<&'static TimeBase>,
}

impl Pool {
    /// A time base no hold has: the first of the list, or one made now.
    fn take(&mut self) -> &'static TimeBase {
        let Some(base) = self.free else {
            return Box::leak(Box::new(TimeBase::new()));
        };
        self.free = base.next_free();
        base
    }

    /// Put `base`, whose last hold went, first in the list.
    fn give_back(&mut self, base: &'static TimeBase) {
        base.set_next_free(self.free);
        self.free = Some(base);
    }
}

/// The pool of every time base made.
static POOL: Mutex<Pool> = Mutex::new(Pool { free: None });

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock()
}

impl TimeBase {
    const fn new() -> Self {
        Self {
            state: AtomicU64::new(0),
            program: UnsafeCell::new(MaybeUninit::uninit()),
            last_ns: AtomicU64::new(0),
            holders: AtomicUsize::new(0),
            sleepers: Mutex::new(Sleepers::new()),
            waking: WakeSection::new(),
            drain: Drain::new(),
            next_free: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// The time base after this one in the pool's list. Under the pool's lock, which orders it
    /// after the link's write.
    fn next_free(&self) -> Option<&'static TimeBase> {
        let next = self.next_free.load(Ordering::Relaxed);
        // SAFETY: the link is null or was written by `set_next_free` from a `&'static TimeBase`,
        // and no time base is ever freed.
        unsafe { next.as_ref() }
    }

    /// Link `next` after this time base in the pool's list. Under the pool's lock.
    fn set_next_free(&self, next: Option<&'static TimeBase>) {
        let next = next.map_or(core::ptr::null_mut(), |next| {
            core::ptr::from_ref(next).cast_mut()
        });
        self.next_free.store(next, Ordering::Relaxed);
    }

    /// Install `program` under a new lease, for its first hold; the lease. The time base is new or
    /// retired: its epoch is even, so no reading is in progress and none enters, and its mark is
    /// zero.
    fn install(&self, program: Box<dyn ProgramTime>) -> u64 {
        locked(&self.sleepers).refused = 0;
        // SAFETY: no reading is in progress or enters (above), so nothing else reaches `program`,
        // and its slot holds no read: a retirement took the last one.
        unsafe { (*self.program.get()).write(program) };
        // Release: a reading that enters under the new lease reads the program written above.
        let before = self.state.fetch_add(ONE_EPOCH, Ordering::Release);
        debug_assert!(epoch(before) & 1 == 0, "a program installed over another");
        self.holders.store(1, Ordering::Release);
        epoch(before.wrapping_add(ONE_EPOCH))
    }

    /// Enter a reading under `lease`, or `None` once the lease is over.
    fn enter(&self, lease: u64) -> Option<Reading<'_>> {
        let mut seen = self.state.load(Ordering::Relaxed);
        loop {
            if epoch(seen) != lease {
                return None;
            }
            if seen & READINGS == READINGS {
                // As many readings in progress as the word counts: one leaves first.
                wz_host_sync::spin_loop();
                seen = self.state.load(Ordering::Relaxed);
                continue;
            }
            // Acquire: the program the install published with the lease.
            match self.state.compare_exchange_weak(
                seen,
                seen + ONE_READING,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Some(Reading { base: self, lease }),
                Err(now) => seen = now,
            }
        }
    }

    /// The time under `lease`: the program's reading held monotonic, or `u64::MAX` once the lease
    /// is over. One body for every reader (a session's clock, the word, a wait's poll): inlined,
    /// its entry and its raise of the mark are linked into each.
    #[inline(never)]
    fn now_ns(&self, lease: u64) -> u64 {
        let Some(_reading) = self.enter(lease) else {
            return u64::MAX;
        };
        // SAFETY: a reading in progress under its lease: the install wrote the program before it
        // published the lease, which the entry acquired, and a retirement takes it only once this
        // reading has left.
        let now = unsafe { (*self.program.get()).assume_init_ref() }.now_ns();
        // Relaxed: a read-modify-write reads the latest mark, so the readings of a lease are
        // monotonic, and the retirement resets the mark only after this reading has left, which
        // releases this raise to it.
        let last = self.last_ns.fetch_max(now, Ordering::Relaxed);
        last.max(now)
    }

    /// Wake every watch, and every wait whose time has come by the reading under `lease`, earliest
    /// first. The wakers run with no lock of the time base's tables held, so a woken task may poll at
    /// once on another thread; they run in its wake section, so a waker must not wait for a thread
    /// that tells or unwatches the same time base.
    fn wake_due(&self, lease: u64) {
        self.wake(self.now_ns(lease));
    }

    /// Wake every watch, and every wait whose time has come by `now`, which leaves its table, a
    /// batch at a time, each batch with no lock of the time base held. One body for the word and
    /// the retirement, which wakes at the end of time.
    #[inline(never)]
    fn wake(&self, now: u64) {
        let mut after = None;
        loop {
            let more = {
                let _waking = self.waking.enter();
                // After the section's guard, so a batch a panicking waker leaves goes inside it.
                let mut batch = WakeBatch::new();
                let more = locked(&self.sleepers).take_due(now, &mut after, &mut batch);
                batch.wake_all();
                more
            };
            if !more {
                return;
            }
        }
    }

    /// Register a wait for `deadline_ns` that `waker` wakes, in a slot a room set aside when
    /// `roomed`, or give the wait `id` names this waker: the id of the wait, or `None` when the
    /// rooms have no slot free.
    fn register(
        &self,
        id: Option<u64>,
        deadline_ns: u64,
        waker: &Waker,
        roomed: bool,
    ) -> Option<u64> {
        let mut sleepers = locked(&self.sleepers);
        if let Some(id) = id {
            if let Some(entry) = sleepers.waiting.iter_mut().find(|entry| entry.id == id) {
                if !entry.waker.will_wake(waker) {
                    entry.waker = waker.clone();
                }
                return Some(id);
            }
        }
        sleepers.place_wait(deadline_ns, waker, roomed)
    }

    /// Remove the wait `id` names, if the time base still holds it; its waker goes after the lock.
    fn deregister(&self, id: u64) {
        let removed = locked(&self.sleepers).remove_wait(id);
        drop(removed);
    }

    /// Keep `waker` for every word from now on, the table grown when it is full: the id its watch
    /// removes it by.
    fn watch(&self, waker: Waker) -> u64 {
        locked(&self.sleepers).place_watch_on_heap(waker)
    }

    /// Keep `waker` for every word from now on, in a slot a room set aside: the id its watch
    /// removes it by, or `None` when the rooms have no slot free.
    fn watch_in_room(&self, waker: Waker) -> Option<u64> {
        locked(&self.sleepers).place_watch_in_room(waker)
    }

    /// Remove the watch `id` names, if the time base still holds it; its waker goes after the
    /// lock. Returns once no batch another thread took before the removal holds a clone of the
    /// waker ([`WakeSection`]).
    fn unwatch(&self, id: u64) {
        let removed = locked(&self.sleepers).remove_watch(id);
        drop(removed);
        self.waking.pass();
    }

    /// End the lease: the program's read goes, with no lock of the time base held while its own
    /// drop runs, and every wait still registered is woken to read the time base as past its
    /// deadline. A watch is woken once more and let go: the base it watched is gone, and the next
    /// program's words are not its.
    fn retire(&self) {
        // No reading enters after this; every one in progress is counted in the word it moved.
        self.state.fetch_add(ONE_EPOCH, Ordering::Relaxed);
        // Acquire: what each reading did comes before what follows its leave.
        self.drain
            .wait_out(|| self.state.load(Ordering::Acquire) & READINGS != 0);
        self.last_ns.store(0, Ordering::Relaxed);
        // SAFETY: the epoch is even and no reading is in progress, so nothing else reaches
        // `program`, which holds the read the install wrote: one retirement follows each install.
        let program = unsafe { (*self.program.get()).assume_init_read() };
        drop(program);
        self.wake(u64::MAX);
        let watching = locked(&self.sleepers).let_go_of_watches();
        drop(watching);
    }
}

/// A hold of a time base: the program's, a configuration's or a session's. A clone is another
/// hold of the same time base; the program's read goes when the last hold does.
pub struct TimeBaseHold {
    base: &'static TimeBase,
    lease: u64,
}

impl TimeBaseHold {
    /// A time base that reads `program`, and the first hold of it.
    pub fn new(program: Box<dyn ProgramTime>) -> Self {
        let base = locked(&POOL).take();
        let lease = base.install(program);
        Self { base, lease }
    }

    /// The program's time, held monotonic, in nanoseconds.
    pub fn now_ns(&self) -> u64 {
        self.base.now_ns(self.lease)
    }

    /// The program's time in wrapping 32-bit milliseconds ([`ms32_from_ns`]), for a reader
    /// that keeps its deadlines in that form.
    pub fn now_ms32(&self) -> u32 {
        ms32_from_ns(self.now_ns())
    }

    /// The time base as a copyable reference, for a clock that must be one. It reads the time
    /// base only while a hold of it remains.
    pub fn time(&self) -> TimeBaseRef {
        TimeBaseRef {
            base: self.base,
            lease: self.lease,
        }
    }

    /// The program's time has moved on: every wait whose time has come by its reading now is
    /// woken, and every watch ([`Self::watch`]).
    pub fn advanced(&self) {
        self.base.wake_due(self.lease);
    }

    /// Wake `waker` at each word that the program's time moved on ([`Self::advanced`]), and once
    /// more when the last hold goes, until the watch returned is dropped: a thread that waits for
    /// input and for the time together (an engine's read) waits on what the waker makes ready.
    ///
    /// The watch takes no slot of a room: its table grows when it is full. A session that takes no
    /// memory after its open watches from the room it set aside ([`TimeBaseRoom::watch`]).
    pub fn watch(&self, waker: Waker) -> MoveWatch {
        MoveWatch {
            base: self.base,
            id: self.base.watch(waker),
        }
    }

    /// Set aside `waits` slots for waits and `watches` for watches, for a session that takes no
    /// memory once it is open: the time base's tables grow now, and every wait and every watch made
    /// from the room returned lies in one of its slots, until the room goes and gives them back.
    /// The room is a hold of the time base as well.
    ///
    /// `RoomRefused::NoMemory`, with nothing set aside, when the heap refuses the growth.
    pub fn reserve(&self, waits: usize, watches: usize) -> Result<TimeBaseRoom, RoomRefused> {
        locked(&self.base.sleepers).set_aside(waits, watches)?;
        Ok(TimeBaseRoom {
            hold: self.clone(),
            waits,
            watches,
        })
    }

    /// How many waits and watches the rooms of the time base had no slot for since its program was
    /// installed: each refused wait ended at once, and each refused watch was not made.
    pub fn refused(&self) -> u64 {
        locked(&self.base.sleepers).refused
    }
}

/// Slots a session set aside in a time base when it opened ([`TimeBaseHold::reserve`]), which its
/// waits and watches lie in, and a hold of the time base. The slots go back when this is dropped;
/// a wait of it still waiting keeps its slot until it ends.
pub struct TimeBaseRoom {
    hold: TimeBaseHold,
    waits: usize,
    watches: usize,
}

impl TimeBaseRoom {
    /// [`TimeBaseRef::sleep_until`] in a slot of this room: a wait that, when the room has no slot
    /// free as it is first polled, ends at once and is counted ([`TimeBaseHold::refused`]).
    pub fn sleep_until(&self, deadline_ns: u64) -> ProgramSleep {
        ProgramSleep {
            time: self.hold.time(),
            deadline_ns,
            registered: None,
            roomed: true,
        }
    }

    /// [`TimeBaseHold::watch`] in a slot of this room; `RoomRefused::Full`, counted, when the room
    /// has no slot free.
    pub fn watch(&self, waker: Waker) -> Result<MoveWatch, RoomRefused> {
        let id = self
            .hold
            .base
            .watch_in_room(waker)
            .ok_or(RoomRefused::Full)?;
        Ok(MoveWatch {
            base: self.hold.base,
            id,
        })
    }
}

impl Drop for TimeBaseRoom {
    fn drop(&mut self) {
        locked(&self.hold.base.sleepers).give_back(self.waits, self.watches);
    }
}

impl fmt::Debug for TimeBaseRoom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeBaseRoom")
            .field("waits", &self.waits)
            .field("watches", &self.watches)
            .finish_non_exhaustive()
    }
}

/// A waker the time base wakes at each word of the program's ([`TimeBaseHold::watch`]), kept
/// until this is dropped. Once its drop returns, no thread holds or wakes a clone of the waker, so
/// a waker whose wake writes to a handle its owner closes after the drop never writes to it closed.
/// A drop made from inside a wake of the same time base, on the thread that wakes, returns at once.
pub struct MoveWatch {
    base: &'static TimeBase,
    id: u64,
}

impl Drop for MoveWatch {
    fn drop(&mut self) {
        self.base.unwatch(self.id);
    }
}

impl fmt::Debug for MoveWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MoveWatch")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Clone for TimeBaseHold {
    fn clone(&self) -> Self {
        self.base.holders.fetch_add(1, Ordering::Relaxed);
        Self {
            base: self.base,
            lease: self.lease,
        }
    }
}

impl Drop for TimeBaseHold {
    fn drop(&mut self) {
        if self.base.holders.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.base.retire();
            locked(&POOL).give_back(self.base);
        }
    }
}

/// Two holds are equal when they hold the same time base under the same lease.
impl PartialEq for TimeBaseHold {
    fn eq(&self, other: &Self) -> bool {
        core::ptr::eq(self.base, other.base) && self.lease == other.lease
    }
}

impl Eq for TimeBaseHold {}

impl fmt::Debug for TimeBaseHold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeBaseHold")
            .field("lease", &self.lease)
            .finish_non_exhaustive()
    }
}

/// A copyable reference to a time base, taken from a hold ([`TimeBaseHold::time`]).
#[derive(Clone, Copy)]
pub struct TimeBaseRef {
    base: &'static TimeBase,
    lease: u64,
}

impl TimeBaseRef {
    /// The program's time, held monotonic, in nanoseconds; `u64::MAX` once no hold of the time
    /// base it was taken from remains.
    pub fn now_ns(&self) -> u64 {
        self.base.now_ns(self.lease)
    }

    /// A wait that ends when the program's time reaches `deadline_ns` and the program says so
    /// ([`TimeBaseHold::advanced`]), or at once when it has already. It takes no slot of a room:
    /// its table grows when it is full ([`TimeBaseRoom::sleep_until`] is the wait that does not).
    pub fn sleep_until(&self, deadline_ns: u64) -> ProgramSleep {
        ProgramSleep {
            time: *self,
            deadline_ns,
            registered: None,
            roomed: false,
        }
    }

    /// The program's time in wrapping 32-bit milliseconds ([`ms32_from_ns`]); `None` once no
    /// hold of the time base it was taken from remains, where [`Self::now_ns`] reads past every
    /// deadline and a wrapping reading cannot.
    pub fn now_ms32(&self) -> Option<u32> {
        match self.now_ns() {
            u64::MAX => None,
            ns => Some(ms32_from_ns(ns)),
        }
    }
}

/// A reading in nanoseconds as whole milliseconds kept in 32 bits, which wrap every 2^32 ms (about
/// 49.7 days): the form of a reader that compares its times by wrapping difference. The library
/// derives it from the time base, so such a reader and one that keeps nanoseconds judge the same
/// time alike.
pub const fn ms32_from_ns(ns: u64) -> u32 {
    (ns / 1_000_000) as u32
}

impl fmt::Debug for TimeBaseRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeBaseRef")
            .field("lease", &self.lease)
            .finish_non_exhaustive()
    }
}

/// A wait for a time of the program's ([`TimeBaseRef::sleep_until`]).
pub struct ProgramSleep {
    time: TimeBaseRef,
    deadline_ns: u64,
    /// The wait the time base holds for this one, once it has been polled and not ended.
    registered: Option<u64>,
    /// Whether it lies in a slot a room set aside ([`TimeBaseRoom::sleep_until`]).
    roomed: bool,
}

impl ProgramSleep {
    /// Whether the time has come.
    fn due(&self) -> bool {
        self.time.now_ns() >= self.deadline_ns
    }

    /// The time base lets go of this wait.
    fn forget(&mut self) {
        if let Some(id) = self.registered.take() {
            self.time.base.deregister(id);
        }
    }
}

impl Future for ProgramSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let this = self.get_mut();
        if this.due() {
            this.forget();
            return Poll::Ready(());
        }
        this.registered =
            this.time
                .base
                .register(this.registered, this.deadline_ns, cx.waker(), this.roomed);
        // A room with no slot free: the wait ends at once, and the time base counted it.
        if this.registered.is_none() {
            return Poll::Ready(());
        }
        // Read again: a program that moved its time and said so between the first reading and the
        // registration found no wait to wake, and its time is seen here.
        if this.due() {
            this.forget();
            return Poll::Ready(());
        }
        Poll::Pending
    }
}

impl Drop for ProgramSleep {
    fn drop(&mut self) {
        self.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::sync::{Arc, Mutex as StdMutex};
    use std::task::Wake;

    thread_local! {
        static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    }

    /// The lib test binary's allocator: `System`'s, each allocation counted on the thread that
    /// made it, so a test reads what its own calls took and none of the tests beside it.
    struct Counting;

    // SAFETY: every call forwards to `System` unchanged; the count is a thread-local cell with no
    // destructor, which neither allocates nor unwinds.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            ALLOCATIONS.with(|n| n.set(n.get() + 1));
            // SAFETY: the caller's contract, forwarded.
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            ALLOCATIONS.with(|n| n.set(n.get() + 1));
            // SAFETY: the caller's contract, forwarded.
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            ALLOCATIONS.with(|n| n.set(n.get() + 1));
            // SAFETY: the caller's contract, forwarded.
            unsafe { System.realloc(ptr, layout, new_size) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: the caller's contract, forwarded.
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;

    /// How many allocations the calling thread has made.
    fn allocations() -> usize {
        ALLOCATIONS.with(Cell::get)
    }

    /// The program's time as the test sets it.
    struct SetTime(Arc<AtomicU64>);

    impl ProgramTime for SetTime {
        fn now_ns(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    /// A program's time that stands at seven and counts how often its read was let go of.
    struct CountsDrops(Arc<AtomicUsize>);

    impl ProgramTime for CountsDrops {
        fn now_ns(&self) -> u64 {
            7
        }
    }

    impl Drop for CountsDrops {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A waker that counts how often it was woken.
    struct Wakes(AtomicUsize);

    impl Wake for Wakes {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn time_at(ns: u64) -> (Arc<AtomicU64>, TimeBaseHold) {
        let now = Arc::new(AtomicU64::new(ns));
        let hold = TimeBaseHold::new(Box::new(SetTime(now.clone())));
        (now, hold)
    }

    fn wakes() -> (Arc<Wakes>, Waker) {
        let wakes = Arc::new(Wakes(AtomicUsize::new(0)));
        let waker = Waker::from(wakes.clone());
        (wakes, waker)
    }

    fn poll(sleep: &mut ProgramSleep, waker: &Waker) -> Poll<()> {
        Pin::new(sleep).poll(&mut Context::from_waker(waker))
    }

    #[test]
    fn the_time_is_the_programs_and_never_goes_back() {
        let (now, hold) = time_at(5_000);
        assert_eq!(hold.now_ns(), 5_000);
        now.store(9_000, Ordering::SeqCst);
        assert_eq!(hold.time().now_ns(), 9_000);
        now.store(6_000, Ordering::SeqCst);
        assert_eq!(
            hold.now_ns(),
            9_000,
            "a reading below one already given is the one given"
        );
        now.store(12_000, Ordering::SeqCst);
        assert_eq!(hold.now_ns(), 12_000);
    }

    #[test]
    fn a_wait_ends_when_the_programs_time_reaches_it_and_the_program_says_so() {
        let (now, hold) = time_at(0);
        let (wakes, waker) = wakes();
        let mut sleep = hold.time().sleep_until(1_000);
        assert!(poll(&mut sleep, &waker).is_pending());

        // Short of the deadline and told: nothing is woken.
        now.store(999, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);

        // At the deadline and not told: nothing is woken either.
        now.store(1_000, Ordering::SeqCst);
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);

        // Told: the wait is woken once, and ends.
        hold.advanced();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 1);
        assert!(poll(&mut sleep, &waker).is_ready());
        hold.advanced();
        assert_eq!(
            wakes.0.load(Ordering::SeqCst),
            1,
            "an ended wait is not held any more"
        );
    }

    #[test]
    fn a_wait_whose_time_has_already_come_ends_without_being_told() {
        let (now, hold) = time_at(0);
        let (wakes, waker) = wakes();
        now.store(50, Ordering::SeqCst);
        let mut sleep = hold.time().sleep_until(50);
        assert!(poll(&mut sleep, &waker).is_ready());
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_dropped_wait_is_not_woken() {
        let (now, hold) = time_at(0);
        let (wakes, waker) = wakes();
        let mut sleep = hold.time().sleep_until(10);
        assert!(poll(&mut sleep, &waker).is_pending());
        drop(sleep);
        now.store(10, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_programs_read_goes_with_the_last_hold_and_ends_what_still_waits() {
        let drops = Arc::new(AtomicUsize::new(0));
        let hold = TimeBaseHold::new(Box::new(CountsDrops(drops.clone())));
        let other = hold.clone();
        assert_eq!(hold, other);
        let time = hold.time();
        let (wakes, waker) = wakes();
        let mut sleep = time.sleep_until(1_000);
        assert!(poll(&mut sleep, &waker).is_pending());

        drop(hold);
        assert_eq!(drops.load(Ordering::SeqCst), 0, "a hold remains");
        assert_eq!(time.now_ns(), 7);

        drop(other);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "the last hold let the read go"
        );
        assert_eq!(
            time.now_ns(),
            u64::MAX,
            "a reference past its holds reads past every deadline"
        );
        assert_eq!(
            wakes.0.load(Ordering::SeqCst),
            1,
            "the wait still held was let go"
        );
        assert!(poll(&mut sleep, &waker).is_ready());
    }

    /// A watch is woken at each word whatever the time, until it is dropped, and once more when
    /// the last hold goes. CONTROL: before any word it is not woken. Turned red by a word that
    /// wakes no watch, a watch woken after it was dropped, or one the end of the base forgets.
    #[test]
    fn a_watch_is_woken_at_each_word_until_it_is_dropped() {
        let (_now, hold) = time_at(0);
        let (woken, waker) = wakes();
        let watch = hold.watch(waker);
        assert_eq!(woken.0.load(Ordering::SeqCst), 0, "CONTROL: no word yet");
        hold.advanced();
        hold.advanced();
        assert_eq!(
            woken.0.load(Ordering::SeqCst),
            2,
            "each word woke the watch, with no wait due"
        );
        drop(watch);
        hold.advanced();
        assert_eq!(
            woken.0.load(Ordering::SeqCst),
            2,
            "a dropped watch is woken no more"
        );

        let (kept_wakes, kept) = wakes();
        let _kept = hold.watch(kept);
        drop(hold);
        assert_eq!(
            kept_wakes.0.load(Ordering::SeqCst),
            1,
            "the last hold's going woke the watch"
        );
    }

    /// The end of a lease wakes each watch once more and lets go of it, and the next lease's room
    /// has every slot it sets aside, whatever watch of a room the last one left. A base of the
    /// test's own, so no other test's hold takes it from the pool. Turned red by a retirement that
    /// keeps the watches (their wakers held) or leaves their slots taken.
    #[test]
    fn the_end_of_a_lease_lets_go_of_its_watches_and_their_slots() {
        let base: &'static TimeBase = Box::leak(Box::new(TimeBase::new()));
        let first = base.install(Box::new(SetTime(Arc::new(AtomicU64::new(0)))));
        let (woken, waker) = wakes();
        {
            let mut sleepers = locked(&base.sleepers);
            sleepers.set_aside(0, 1).expect("the heap gives the slot");
            let placed = sleepers.place_watch_in_room(waker.clone());
            assert!(placed.is_some(), "CONTROL: the room's slot");
            // The room goes while its watch stays, as a watch that outlives its room does.
            sleepers.give_back(0, 1);
        }
        base.retire();
        assert_eq!(woken.0.load(Ordering::SeqCst), 1, "the end woke the watch");
        assert_eq!(Arc::strong_count(&woken), 2, "the end let go of the watch");

        let second = base.install(Box::new(SetTime(Arc::new(AtomicU64::new(0)))));
        assert_ne!(first, second);
        let mut sleepers = locked(&base.sleepers);
        sleepers.set_aside(0, 1).expect("the heap gives the slot");
        assert!(
            sleepers.place_watch_in_room(waker.clone()).is_some(),
            "the next lease's room has its slot"
        );
    }

    /// A waker that writes its name into a log shared by several, in the order they are woken.
    struct Logs {
        name: u64,
        log: Arc<StdMutex<Vec<u64>>>,
    }

    impl Wake for Logs {
        fn wake(self: Arc<Self>) {
            self.log.lock().unwrap().push(self.name);
        }
    }

    /// Once a room is set aside, words take no memory, however many waits they end and watches
    /// they wake: the waits are taken in place and the wakers woken from a batch on the stack.
    /// CONTROL: a wait of no room grows its table when it is full. Turned red by a word that
    /// gathers the wakers it wakes into a new vector, or a wait of a room that grows its table.
    #[test]
    fn words_take_no_memory_once_a_room_is_set_aside() {
        const WAITS: usize = 4;
        let (now, hold) = time_at(0);
        let room = hold.reserve(WAITS, 1).expect("the heap gives the room");
        let (watched, watcher) = wakes();
        let _watch = room.watch(watcher).expect("the room has its watch");
        let (_ended, waker) = wakes();
        let mut sleeps: Vec<ProgramSleep> = (1..=WAITS as u64)
            .map(|at| room.sleep_until(1_000 * at))
            .collect();
        // Warm the calls once, so what a first call makes of the thread's own is not counted.
        hold.advanced();
        let before = allocations();
        for round in 1..=100u64 {
            for sleep in &mut sleeps {
                let _ = poll(sleep, &waker);
            }
            now.store(round * 500, Ordering::SeqCst);
            hold.advanced();
        }
        assert_eq!(
            allocations() - before,
            0,
            "a word after the room took memory"
        );
        assert!(
            sleeps
                .iter_mut()
                .all(|sleep| poll(sleep, &waker).is_ready()),
            "every wait of the room ended"
        );
        assert_eq!(
            watched.0.load(Ordering::SeqCst),
            101,
            "each word woke the watch"
        );
        assert_eq!(hold.refused(), 0, "the room had a slot for each");

        // CONTROL: a wait of no room, past the capacity the table has, takes memory.
        let mut filled: Vec<ProgramSleep> =
            (0..64).map(|_| hold.time().sleep_until(u64::MAX)).collect();
        let before = allocations();
        for sleep in &mut filled {
            assert!(poll(sleep, &waker).is_pending());
        }
        assert!(
            allocations() > before,
            "CONTROL: a wait of no room grows its table"
        );
    }

    /// A room's waits and watches past its slots are refused and counted, with no memory taken: a
    /// refused wait ends at once, a refused watch is not made, and a slot given back is taken
    /// again. A reservation the heap cannot give sets nothing aside. Turned red by a wait or a
    /// watch of a full room that grows its table, or a refusal left uncounted.
    #[test]
    fn a_rooms_wait_or_watch_past_its_slots_is_refused_and_counted() {
        let (now, hold) = time_at(0);
        assert_eq!(
            hold.reserve(usize::MAX, 0).err(),
            Some(RoomRefused::NoMemory),
            "the heap cannot give a room of every slot"
        );
        let room = hold.reserve(1, 1).expect("the heap gives the room");
        let (woken, waker) = wakes();
        let first = room.watch(waker.clone()).expect("the room's one watch");
        let mut waiting = room.sleep_until(1_000);
        assert!(
            poll(&mut waiting, &waker).is_pending(),
            "the room's one wait"
        );

        let before = allocations();
        assert_eq!(room.watch(waker.clone()).err(), Some(RoomRefused::Full));
        let mut refused = room.sleep_until(1_000);
        assert!(
            poll(&mut refused, &waker).is_ready(),
            "a wait the room has no slot for ends at once"
        );
        assert_eq!(allocations() - before, 0, "a refusal took memory");
        assert_eq!(hold.refused(), 2, "both refusals are counted");

        // The slots given back are taken again.
        drop(first);
        let _again = room
            .watch(waker.clone())
            .expect("the slot the dropped watch gave back");
        now.store(1_000, Ordering::SeqCst);
        hold.advanced();
        assert!(poll(&mut waiting, &waker).is_ready());
        let mut next = room.sleep_until(2_000);
        assert!(
            poll(&mut next, &waker).is_pending(),
            "the slot the ended wait gave back"
        );
        assert_eq!(hold.refused(), 2);
        assert!(woken.0.load(Ordering::SeqCst) >= 1);
    }

    /// A word ends the waits whose time has come earliest first, and of two with one deadline the
    /// one registered first; a wait whose time has not come stays. Turned red by a table kept in
    /// the order the waits came, or a tie put before the waits of its deadline already there.
    #[test]
    fn a_word_ends_the_waits_earliest_deadline_first() {
        let (now, hold) = time_at(0);
        let log = Arc::new(StdMutex::new(Vec::new()));
        let mut sleeps: Vec<(ProgramSleep, Waker)> = [(1, 30), (2, 10), (3, 20), (4, 10), (5, 40)]
            .into_iter()
            .map(|(name, deadline)| {
                let waker = Waker::from(Arc::new(Logs {
                    name,
                    log: log.clone(),
                }));
                (hold.time().sleep_until(deadline), waker)
            })
            .collect();
        for (sleep, waker) in &mut sleeps {
            assert!(poll(sleep, waker).is_pending());
        }
        now.store(30, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(*log.lock().unwrap(), vec![2, 4, 3, 1]);
        now.store(40, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(*log.lock().unwrap(), vec![2, 4, 3, 1, 5]);
    }

    /// One word wakes every watch and ends every wait due, more than one batch holds of each, each
    /// once. Turned red by a word that stops at its first batch, or one that wakes a watch twice
    /// as it resumes.
    #[test]
    fn a_word_wakes_more_than_one_batch_each_once() {
        let many = 3 * WAKE_BATCH + 1;
        let (now, hold) = time_at(0);
        let (watched, watcher) = wakes();
        let _watches: Vec<MoveWatch> = (0..many).map(|_| hold.watch(watcher.clone())).collect();
        let (ended, waker) = wakes();
        let mut sleeps: Vec<ProgramSleep> = (0..many).map(|_| hold.time().sleep_until(5)).collect();
        for sleep in &mut sleeps {
            assert!(poll(sleep, &waker).is_pending());
        }
        now.store(5, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(watched.0.load(Ordering::SeqCst), many, "every watch, once");
        assert_eq!(ended.0.load(Ordering::SeqCst), many, "every wait due, once");
    }

    /// The last hold of a time base goes with no memory taken, however many go at once: the pool
    /// is a list through the bases. Turned red by a pool that grows as a base comes back to it.
    #[test]
    fn the_last_holds_go_back_to_the_pool_with_no_memory_taken() {
        // More bases than every other test of the binary holds, so a pool that grew as they came
        // back would grow here whatever ran before.
        const BASES: u64 = 64;
        let holds: Vec<TimeBaseHold> = (0..BASES).map(|ns| time_at(ns).1).collect();
        assert!(
            holds.iter().all(|hold| hold.now_ns() < BASES),
            "CONTROL: every hold reads its own program"
        );
        let before = allocations();
        drop(holds);
        assert_eq!(
            allocations() - before,
            0,
            "a base's return to the pool took memory"
        );
    }

    /// A base given back is the next one taken, the last given back first, and a pool with none
    /// makes one. A pool of the test's own, so no other test's hold takes from it. Turned red by a
    /// return that does not link the base in, or a take that does not unlink it.
    #[test]
    fn a_time_base_given_back_is_the_next_one_taken() {
        let mut pool = Pool { free: None };
        let first = pool.take();
        let second = pool.take();
        assert!(!core::ptr::eq(first, second), "CONTROL: two bases made");
        pool.give_back(first);
        pool.give_back(second);
        assert!(core::ptr::eq(pool.take(), second));
        assert!(core::ptr::eq(pool.take(), first));
        let made = pool.take();
        assert!(!core::ptr::eq(made, first) && !core::ptr::eq(made, second));
    }

    /// A batch dropped before its wake lets go of the wakers it kept and wakes none of them.
    /// Turned red by a batch whose drop leaves its written slots unread.
    #[test]
    fn a_batch_dropped_before_its_wake_lets_its_wakers_go() {
        let (woken, waker) = wakes();
        let mut batch = WakeBatch::new();
        batch.push(waker.clone());
        batch.push(waker.clone());
        assert_eq!(Arc::strong_count(&woken), 4, "CONTROL: the batch holds two");
        drop(batch);
        assert_eq!(Arc::strong_count(&woken), 2);
        assert_eq!(woken.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_reference_of_an_earlier_lease_does_not_read_the_next_programs_time() {
        // A base of the test's own, so no other test's hold takes it from the pool between the
        // two leases.
        let base: &'static TimeBase = Box::leak(Box::new(TimeBase::new()));
        let first = base.install(Box::new(SetTime(Arc::new(AtomicU64::new(3)))));
        assert_eq!(base.now_ns(first), 3);
        base.retire();
        let second = base.install(Box::new(SetTime(Arc::new(AtomicU64::new(40)))));
        assert_ne!(first, second);
        assert_eq!(base.now_ns(second), 40);
        assert_eq!(base.now_ns(first), u64::MAX);
    }

    /// A reading under a lease its retirement ended reads past every deadline and does not call
    /// the program. The program is of no size and counts its reads in a static, so a reading that
    /// reached it after it went touches no memory it had. Turned red by an entry that does not hold
    /// the lease to the epoch (`TimeBase::enter`).
    #[test]
    fn a_reading_after_the_retirement_calls_no_program_and_is_past_every_deadline() {
        static CALLS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
        struct Counted;
        impl ProgramTime for Counted {
            fn now_ns(&self) -> u64 {
                CALLS.fetch_add(1, Ordering::SeqCst);
                5
            }
        }
        // A base of the test's own, as above.
        let base: &'static TimeBase = Box::leak(Box::new(TimeBase::new()));
        let lease = base.install(Box::new(Counted));
        assert_eq!(base.now_ns(lease), 5, "CONTROL: the program is read");
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
        base.retire();
        assert_eq!(base.now_ns(lease), u64::MAX);
        assert_eq!(
            CALLS.load(Ordering::SeqCst),
            1,
            "a reading after the retirement called the program"
        );
    }

    /// The next lease's mark starts from zero: a program installed after a retirement reads its own
    /// time though the one before had read later. Turned red by a retirement that leaves the mark.
    #[test]
    fn a_retirement_starts_the_next_leases_mark_from_zero() {
        // A base of the test's own, as above.
        let base: &'static TimeBase = Box::leak(Box::new(TimeBase::new()));
        let first = base.install(Box::new(SetTime(Arc::new(AtomicU64::new(9_000)))));
        assert_eq!(base.now_ns(first), 9_000);
        base.retire();
        let second = base.install(Box::new(SetTime(Arc::new(AtomicU64::new(100)))));
        assert_eq!(
            base.now_ns(second),
            100,
            "the next lease read the mark of the one before"
        );
    }

    /// The readings of a lease and its retirement under every schedule of their threads the model
    /// checker searches (`wz_host_sync::model`). The programs are of no size, so a reading that
    /// reached one after it went touches no memory it had, and finds it gone by its static.
    #[cfg(all(feature = "model", feature = "threads"))]
    mod interleavings {
        use super::*;
        use wz_host_sync::atomic::AtomicBool;
        use wz_host_sync::model::{check_with, Search};
        use wz_host_sync::spawn_fn;

        /// Whether the first program went: a modelled atomic, so the reading that loads it is a
        /// point another thread may run at, inside the program's read.
        static FIRST_GONE: AtomicBool = AtomicBool::new(false);

        /// A program that stands at 9,000 and fails a run that reads it after it went.
        struct First;

        impl ProgramTime for First {
            fn now_ns(&self) -> u64 {
                assert!(
                    !FIRST_GONE.load(Ordering::SeqCst),
                    "the first program was read after it was let go"
                );
                9_000
            }
        }

        impl Drop for First {
            fn drop(&mut self) {
                FIRST_GONE.store(true, Ordering::SeqCst);
            }
        }

        /// The program of the next lease, which stands at 100.
        struct Second;

        impl ProgramTime for Second {
            fn now_ns(&self) -> u64 {
                100
            }
        }

        /// A base of the run's own with the first program installed, and its lease.
        fn first_installed() -> (Arc<TimeBase>, u64) {
            FIRST_GONE.store(false, Ordering::SeqCst);
            let base = Arc::new(TimeBase::new());
            let lease = base.install(Box::new(First));
            (base, lease)
        }

        /// A thread that reads `base` once under `lease`, and fails its run on any reading but the
        /// first program's or the end of the lease.
        fn reader(base: &Arc<TimeBase>, lease: u64) -> wz_host_sync::Thread {
            let base = Arc::clone(base);
            spawn_fn(move || {
                let now = base.now_ns(lease);
                assert!(
                    now == 9_000 || now == u64::MAX,
                    "a reading under the first lease read {now}"
                );
            })
            .expect("a thread of the model")
        }

        /// A retirement lets the program go only once every reading in progress has left, and a
        /// reading that has not entered by its epoch's move does not enter. Turned red by a
        /// retirement that does not wait for the readings (`Drain::wait_out`), or an entry that
        /// checks the epoch and counts itself in by two steps, which a retirement comes between.
        #[test]
        fn a_retirement_lets_the_program_go_only_after_the_readings_in_progress_left() {
            let runs = check_with(Search::default(), || {
                let (base, lease) = first_installed();
                let readers = [reader(&base, lease), reader(&base, lease)];
                base.retire();
                assert!(
                    FIRST_GONE.load(Ordering::SeqCst),
                    "CONTROL: the program went"
                );
                readers.into_iter().for_each(wz_host_sync::Thread::join);
            });
            assert!(runs > 1, "the search reached one schedule only");
        }

        /// A reading of the first lease that a retirement catches in progress raises no mark of the
        /// next lease, and once the next program is installed, a reading of the first lease reads
        /// the end of it and not the next program. Turned red by a retirement that resets the mark
        /// before the readings have left, or an entry that holds the lease only to the epoch's
        /// parity.
        #[test]
        fn a_reading_caught_by_a_retirement_raises_no_mark_of_the_next_lease() {
            let runs = check_with(Search::default(), || {
                let (base, first) = first_installed();
                let reading = reader(&base, first);
                base.retire();
                let second = base.install(Box::new(Second));
                assert_eq!(
                    base.now_ns(second),
                    100,
                    "the next lease's mark was raised by a reading of the one before"
                );
                reading.join();
                assert_eq!(base.now_ns(first), u64::MAX);
                base.retire();
            });
            assert!(runs > 1, "the search reached one schedule only");
        }
    }

    /// A waker that tells the test it is being woken, waits there until the test lets it go, and
    /// then logs that its wake ended.
    #[cfg(feature = "threads")]
    struct Parks {
        entered: StdMutex<std::sync::mpsc::Sender<()>>,
        go: StdMutex<std::sync::mpsc::Receiver<()>>,
        log: Arc<StdMutex<Vec<&'static str>>>,
    }

    #[cfg(feature = "threads")]
    impl Wake for Parks {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.entered.lock().unwrap().send(()).unwrap();
            self.go.lock().unwrap().recv().unwrap();
            self.log.lock().unwrap().push("wake ended");
        }
    }

    /// A watch dropped on one thread while another thread's word holds a clone of its waker, taken
    /// before the drop and not yet woken, returns only after that wake ended: no clone outlives the
    /// drop. The order is forced: the waker parks inside its wake, and is let go only once the drop
    /// has returned or waits in the wake section. Turned red by a drop that only takes the waker out
    /// of the table (`TimeBase::unwatch` without its `pass`), or a batch taken before the section is
    /// entered.
    #[cfg(feature = "threads")]
    #[test]
    fn an_unwatch_returns_after_another_threads_wake_of_its_waker_ended() {
        let (_now, hold) = time_at(0);
        let (entered, entered_rx) = std::sync::mpsc::channel();
        let (go, go_rx) = std::sync::mpsc::channel();
        let log = Arc::new(StdMutex::new(Vec::new()));
        let watch = hold.watch(Waker::from(Arc::new(Parks {
            entered: StdMutex::new(entered),
            go: StdMutex::new(go_rx),
            log: log.clone(),
        })));
        let base = hold.base;
        let teller = hold.clone();
        let waking = std::thread::spawn(move || teller.advanced());
        entered_rx.recv().unwrap();
        let returned = Arc::new(core::sync::atomic::AtomicBool::new(false));
        let unwatching = {
            let log = log.clone();
            let returned = returned.clone();
            std::thread::spawn(move || {
                drop(watch);
                log.lock().unwrap().push("unwatch returned");
                returned.store(true, Ordering::SeqCst);
            })
        };
        while !returned.load(Ordering::SeqCst) && locked(&base.waking.state).waiting == 0 {
            std::thread::yield_now();
        }
        go.send(()).unwrap();
        unwatching.join().unwrap();
        waking.join().unwrap();
        assert_eq!(
            *log.lock().unwrap(),
            vec!["wake ended", "unwatch returned"],
            "the drop returned while another thread still woke its waker"
        );
    }

    /// A waker that drops its own watch when it is woken, and counts its wakes.
    struct DropsItsWatch {
        watch: StdMutex<Option<MoveWatch>>,
        woken: AtomicUsize,
    }

    impl Wake for DropsItsWatch {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.woken.fetch_add(1, Ordering::SeqCst);
            let watch = self.watch.lock().unwrap().take();
            drop(watch);
        }
    }

    /// A watch dropped from inside its own wake, on the thread that wakes it, returns at once: the
    /// drop does not wait for its own thread's batch, which it would wait for forever. The watch is
    /// woken no more after. Turned red (the word never returns) by a wake section the thread in it
    /// cannot enter again.
    #[test]
    fn a_watch_dropped_from_inside_its_own_wake_returns_at_once() {
        let (_now, hold) = time_at(0);
        let watcher = Arc::new(DropsItsWatch {
            watch: StdMutex::new(None),
            woken: AtomicUsize::new(0),
        });
        let watch = hold.watch(Waker::from(watcher.clone()));
        *watcher.watch.lock().unwrap() = Some(watch);
        hold.advanced();
        assert_eq!(watcher.woken.load(Ordering::SeqCst), 1);
        assert!(
            watcher.watch.lock().unwrap().is_none(),
            "the wake dropped its watch"
        );
        hold.advanced();
        assert_eq!(
            watcher.woken.load(Ordering::SeqCst),
            1,
            "a watch dropped in its wake is woken no more"
        );
    }

    /// Whole milliseconds, truncated, wrapping at 2^32 of them.
    #[test]
    fn a_reading_in_ms32_is_whole_milliseconds_that_wrap() {
        assert_eq!(ms32_from_ns(0), 0);
        assert_eq!(ms32_from_ns(999_999), 0);
        assert_eq!(ms32_from_ns(1_000_000), 1);
        assert_eq!(
            ms32_from_ns(u64::from(u32::MAX) * 1_000_000 + 999_999),
            u32::MAX
        );
        assert_eq!(ms32_from_ns((1u64 << 32) * 1_000_000), 0);
        assert_eq!(ms32_from_ns(((1u64 << 32) + 5) * 1_000_000 + 999_999), 5);
    }

    /// A hold and a reference read the program's time in ms32 alike; a reference whose holds are
    /// gone reads none.
    #[test]
    fn a_time_base_reads_ms32_and_a_reference_past_its_holds_reads_none() {
        let now = Arc::new(AtomicU64::new(1_234_567_890));
        let hold = TimeBaseHold::new(Box::new(SetTime(now.clone())));
        let time = hold.time();
        assert_eq!(hold.now_ms32(), 1_234);
        assert_eq!(time.now_ms32(), Some(1_234));
        now.store(((1u64 << 32) + 7) * 1_000_000, Ordering::SeqCst);
        assert_eq!(hold.now_ms32(), 7);
        assert_eq!(time.now_ms32(), Some(7));
        drop(hold);
        assert_eq!(time.now_ms32(), None);
    }
    /// The cost of one reading of a time base, timed: one thread reading it, and four reading one
    /// time base at once. Timed only where a run has its machine alone (a measurement machine),
    /// in an optimized build: `--release -- --ignored --nocapture`. It prints the nanoseconds of a
    /// reading of each round, and asserts only that every reading was the program's.
    #[test]
    #[ignore = "a measurement: run alone on a measurement machine, --release --ignored --nocapture"]
    fn measure_the_cost_of_a_reading() {
        const READINGS: u64 = 10_000_000;
        const ROUNDS: usize = 7;
        let (_now, hold) = time_at(7);
        let time = hold.time();
        let read = || {
            (0..READINGS).fold(0u64, |sum, _| {
                sum.wrapping_add(core::hint::black_box(time).now_ns())
            })
        };
        for threads in [1usize, 4] {
            let mut picos: Vec<u128> = (0..ROUNDS)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let sums: Vec<u64> = std::thread::scope(|scope| {
                        let readers: Vec<_> = (0..threads).map(|_| scope.spawn(read)).collect();
                        readers
                            .into_iter()
                            .map(|reader| reader.join().unwrap())
                            .collect()
                    });
                    let elapsed = start.elapsed();
                    assert!(sums.iter().all(|&sum| sum == READINGS * 7));
                    elapsed.as_nanos() * 1_000 / u128::from(READINGS)
                })
                .collect();
            picos.sort_unstable();
            let shown = |p: u128| format!("{}.{:03}", p / 1_000, p % 1_000);
            std::println!(
                "time base reading: {threads} thread(s) at once, {READINGS} readings each, \
                 {ROUNDS} rounds: ns per reading (elapsed / readings of one thread) \
                 min {} median {} max {}",
                shown(picos[0]),
                shown(picos[ROUNDS / 2]),
                shown(picos[ROUNDS - 1])
            );
        }
    }
}
