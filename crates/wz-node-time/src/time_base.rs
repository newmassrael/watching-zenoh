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
//! A reading takes no lock and, while the program's time does not pass the mark, writes nothing: a
//! session reads the time many times for each message it sends, and a lock or a count taken by
//! each reading was most of its work. A reading loads the epoch the program is installed under,
//! reads the program, and loads the mark, raising it only when the program's reading passes it.
//! What keeps the program there is the holds: the program's read goes only at the last hold's
//! drop, so a reading made while a hold stands finds it, and one made after that drop returned
//! finds the epoch moved and reads nothing. A reference that reads with no hold of its own
//! ([`TimeBaseRef`]) is taken under that contract ([`TimeBaseHold::time`]), which the engine that
//! keeps the reference keeps by the order it lets go of its state in.
//!
//! ## Waiting
//!
//! A wait for a time ([`ProgramSleep`]) cannot be handed to the system, whose timers run on the
//! wall clock. A wait registers with the time base instead, and the program tells the time base
//! when its time has moved on ([`TimeBaseHold::advanced`]): each wait whose time has come is woken
//! then. A program that moves its time and says nothing wakes none. An engine that the program
//! steps reads the time at each step and needs no telling; one that waits on threads of its own
//! waits until it is told, on a waker it watches the time base with ([`TimeBaseWatch`]), which
//! each word wakes, so the engine's one wait (over its links) is ended by the word too.
//!
//! A word wakes in place. The waits and the watches lie in two lists threaded through themselves,
//! each in its owner's memory, kept where it is while it is linked: a wait polled is pinned, and a
//! watch given a waker is too. So neither takes memory of the time base, however many sessions
//! wait on it. The waits are kept in order of deadline, the earliest first, so the ones whose time
//! has come are taken from the start of their list. Each waker is woken as it is taken, with no lock
//! of the time base held, so a word takes no memory however many it wakes.
//!
//! The watches are read and written in the section a word wakes in (`WakeSection`), which a word
//! enters anyway, and the waits under the time base's lock, which a word takes only where a wait is
//! linked: the count of the waits linked and the count of the words begun are one atomic word, so
//! a word on a time base its sessions only watch, as each session stepped by the program has it,
//! takes no lock and does not read the program's time, which only a wait's deadline is compared to.
//!
//! ## Holding
//!
//! A time base is held ([`TimeBaseHold`]) by the program, by each configuration that names it, by
//! each session opened on it and by each watch of it ([`TimeBaseWatch`]), and the program's read
//! goes when the last of them does. An engine
//! whose clock is a copyable value reads it through a [`TimeBaseRef`], beside a hold it keeps for
//! as long as its session is and lets go of after the last reading of the clock. The time base
//! lies in memory the program gives, and neither it nor the last hold's going takes memory of the
//! library's. Whatever still waits on it when that hold goes ends.
//!
//! Memory given by its length ([`over_calls_at`]) is the program's again once the last hold went
//! and the program's drop was called: every reader's hold came before it, so nothing reads the time
//! base after. A [`TimeBaseStorage`] is never freed: once its time base's program was let go of it
//! may be given again for a later lease, and a reference read after the last of the holds it was
//! taken under went reads the time base as past every deadline, never another program's time.

use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::fmt;
use core::future::Future;
use core::marker::PhantomPinned;
use core::mem::MaybeUninit;
use core::pin::Pin;
use core::ptr;
use core::task::{Context, Poll, Waker};

use alloc::boxed::Box;

#[cfg(feature = "threads")]
use wz_host_sync::atomic::AtomicU32;
use wz_host_sync::atomic::{AtomicU64, AtomicUsize, Ordering};
#[cfg(feature = "threads")]
use wz_host_sync::Condvar;
use wz_host_sync::{Mutex, MutexGuard};

// A time base over the calls a C program hands a door of either C ABI.
mod program_calls;
pub use program_calls::{over_calls, over_calls_at, DropFn, NowFn};

/// What the program's time is read through.
pub trait ProgramTime: Send + Sync {
    /// The program's time, in nanoseconds since an epoch of its choosing. Called from whichever
    /// thread reads a session's clock, possibly several at once; it must not let go of the time
    /// base it reads for.
    fn now_ns(&self) -> u64;
}

/// The program's read as a time base calls it: a door's call of the C ABI as the program handed it,
/// or a Rust program's read ([`ProgramTime`]) made one. Its `-unwind` form lets a Rust program's
/// panic unwind as out of a Rust call, and a call of the plain C ABI may be made through it.
type ReadCall = unsafe extern "C-unwind" fn(context: *mut c_void) -> u64;

/// The program's drop of its context, made at the last hold's drop.
type DropCall = unsafe extern "C-unwind" fn(context: *mut c_void);

/// The program a time base reads: its context and the calls it is read and let go of by. A Rust
/// program is one too, its box the context, so a reading makes one call, the program's own.
#[derive(Clone, Copy)]
struct Program {
    context: *mut c_void,
    now_ns: ReadCall,
    drop: Option<DropCall>,
}

// SAFETY: the program may be read and let go of from any thread: a Rust program is `Send + Sync`
// (`ProgramTime`), and a door's calls carry its ABI's threading contract (`over_calls`).
unsafe impl Send for Program {}

impl Program {
    /// A Rust program, its box the context of its read and its drop.
    fn of<P: ProgramTime + 'static>(program: Box<P>) -> Self {
        unsafe extern "C-unwind" fn read<T: ProgramTime>(context: *mut c_void) -> u64 {
            // SAFETY: the context is the box `Program::of` let go of, which stands until its drop.
            unsafe { (*context.cast::<T>()).now_ns() }
        }
        unsafe extern "C-unwind" fn let_go<T>(context: *mut c_void) {
            // SAFETY: the box `Program::of` let go of, taken back once, after its last reading.
            drop(unsafe { Box::from_raw(context.cast::<T>()) });
        }
        Self {
            context: Box::into_raw(program).cast::<c_void>(),
            now_ns: read::<P>,
            drop: Some(let_go::<P>),
        }
    }
}

/// A wait or a watch as its time base links it ([`ProgramSleep`], [`TimeBaseWatch`]), in its
/// owner's memory: a wait's read and written under the time base's lock alone, but for its
/// deadline, written once as the wait is made; a watch's inside the time base's section alone
/// ([`WakeSection`]).
struct Link<K> {
    /// A wait's deadline, which its list is kept in the order of; a watch has none.
    key: K,
    /// The waker the time base wakes: some while the wait or watch is linked, none before and
    /// after.
    waker: Option<Waker>,
    /// The link after this one in its list, null at the list's end.
    next: *const UnsafeCell<Link<K>>,
}

impl<K> Link<K> {
    const fn new(key: K) -> UnsafeCell<Self> {
        UnsafeCell::new(Self {
            key,
            waker: None,
            next: ptr::null(),
        })
    }
}

/// Unlink `link` from the list `head` starts, if it is linked: its waker, to let go of after the
/// lock.
///
/// # Safety
///
/// Under the time base's lock for its list of waits, inside its section for its list of watches,
/// and `link` is of that list while it has a waker. Every link of the list stands until it unlinks
/// itself there.
unsafe fn unlink<K>(
    head: *mut *const UnsafeCell<Link<K>>,
    link: &UnsafeCell<Link<K>>,
) -> Option<Waker> {
    let this = ptr::from_ref(link);
    // SAFETY: the caller's. A link with a waker is in the list, so the walk reaches it, and it is
    // read only through `link`.
    unsafe {
        let waker = (*link.get()).waker.take()?;
        let mut at = head;
        while *at != this {
            at = &raw mut (*(**at).get()).next;
        }
        *at = (*link.get()).next;
        (*link.get()).next = ptr::null();
        Some(waker)
    }
}

/// The waits a time base links, each in its owner's memory, so none takes any of the time base's
/// however many there are.
struct Sleepers {
    /// The wait of the earliest deadline, which links the next; of two with one deadline, the one
    /// linked first comes first. Null when none is linked.
    first: *const UnsafeCell<Link<u64>>,
}

// SAFETY: a time base's waits are read and written under its lock, by whichever thread holds it,
// and a waker may be woken and let go of from any thread. No link says where the list that starts
// with it lies.
unsafe impl Send for Sleepers {}

/// The watches a time base links, each in its owner's memory, read and written inside the time
/// base's section alone ([`WakeSection`]).
struct Watches {
    /// The watch linked last, which links the one before it; null when none is linked.
    first: *const UnsafeCell<Link<()>>,
    /// The watch the word that wakes now wakes next, null once it woke the last. A wake may unlink
    /// any watch, its own among them, so the walk's place is kept here, where an unlink moves it on
    /// ([`Self::unlink`]), and not with the word.
    next: *const UnsafeCell<Link<()>>,
}

// SAFETY: a time base's watches are read and written inside its section, by the one thread in it at
// a time, and a waker may be woken and let go of from any thread. Neither pointer says where the
// list they are of lies.
unsafe impl Send for Watches {}

impl Watches {
    const fn new() -> Self {
        Self {
            first: ptr::null(),
            next: ptr::null(),
        }
    }

    /// Give the watch `link` is `waker`: linked first when it is not yet, or in place of the waker
    /// it has. The waker replaced, to let go of after the section.
    ///
    /// # Safety
    ///
    /// Inside the time base's section, and `link` is a pinned watch's (`TimeBaseWatch::watch`),
    /// which unlinks itself before it goes.
    unsafe fn link(&mut self, link: &UnsafeCell<Link<()>>, waker: Waker) -> Option<Waker> {
        // SAFETY: inside the section, where every reader and writer of a watch's link is.
        let entry = unsafe { &mut *link.get() };
        let replaced = entry.waker.replace(waker);
        if replaced.is_none() {
            entry.next = self.first;
            self.first = ptr::from_ref(link);
        }
        replaced
    }

    /// Unlink the watch `link` is, if it is linked: its waker, to let go of after the section.
    ///
    /// # Safety
    ///
    /// Inside the time base's section, and `link` is a watch's of this time base.
    unsafe fn unlink(&mut self, link: &UnsafeCell<Link<()>>) -> Option<Waker> {
        if self.next == ptr::from_ref(link) {
            // SAFETY: inside the section.
            self.next = unsafe { (*link.get()).next };
        }
        // SAFETY: inside the section; a watch with a waker is of this list (`Self::link`).
        unsafe { unlink(&raw mut self.first, link) }
    }
}

/// One word begun, as a time base counts the words in the high half of its word of the told
/// (`TimeBase::told`); the low half counts the waits linked.
const WORD: u64 = 1 << 32;

/// The section a time base wakes its wakers in, and reads and writes its list of watches in, one
/// thread at a time, which that thread may enter again from inside a wake. A watch's drop takes its
/// waker out of the list inside it ([`TimeBaseWatch`]): a clone taken before then is woken and let
/// go of inside the section, so the drop returns only once no other thread holds or wakes a clone
/// of that waker. The thread that
/// drops a watch from inside one of its own wakes is not waited for, which would be forever: the
/// clone it holds is the one it is waking, let go of as that wake returns.
///
/// A build without `threads` calls the time base from one thread at a time, so no other thread
/// can hold a clone, and the section is nothing.
///
/// The section is a word: a thread enters by an exchange of 0 for its number and leaves by a store
/// of 0, so a word told with no other thread in the section takes no lock for it. A thread that
/// finds another in it waits on `left`, counted in `waiting` under `parked`, and the thread that
/// leaves takes `parked` to wake it only where one is counted.
#[cfg(feature = "threads")]
struct WakeSection {
    /// The thread in the section, 0 for none, which no thread's number is.
    thread: AtomicUsize,
    /// How deep the thread in the section is: written by that thread alone.
    depth: AtomicU32,
    /// How many threads wait to enter.
    waiting: AtomicU32,
    /// What a wait to enter checks the section under, so a leave never wakes before it waits.
    parked: Mutex<()>,
    left: Condvar,
}

#[cfg(feature = "threads")]
impl WakeSection {
    const fn new() -> Self {
        Self {
            thread: AtomicUsize::new(0),
            depth: AtomicU32::new(0),
            waiting: AtomicU32::new(0),
            parked: Mutex::new(()),
            left: Condvar::new(),
        }
    }

    /// Enter the section, waiting while another thread is in it; the guard leaves it, also when a
    /// waker unwinds.
    fn enter(&self) -> InWake<'_> {
        let me = wz_host_sync::current_thread();
        // A thread that reads its own number is in the section: no other writes it.
        if self.thread.load(Ordering::Relaxed) != me
            && self
                .thread
                .compare_exchange(0, me, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
        {
            self.wait_to_enter(me);
        }
        self.depth.fetch_add(1, Ordering::Relaxed);
        InWake { section: self }
    }

    /// Enter the section another thread is in, once it has left. The count rises before the
    /// section is looked at again, and a leave stores 0 before it reads the count (both in one
    /// order of all threads), so a leave either is seen here or sees this wait and wakes it.
    #[cold]
    fn wait_to_enter(&self, me: usize) {
        let mut parked = locked(&self.parked);
        self.waiting.fetch_add(1, Ordering::SeqCst);
        while self
            .thread
            .compare_exchange(0, me, Ordering::SeqCst, Ordering::Relaxed)
            .is_err()
        {
            parked = self.left.wait(parked);
        }
        self.waiting.fetch_sub(1, Ordering::Relaxed);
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
        let section = self.section;
        if section.depth.fetch_sub(1, Ordering::Relaxed) != 1 {
            return;
        }
        // Every clone taken in the section is let go of before the next thread enters.
        section.thread.store(0, Ordering::SeqCst);
        if section.waiting.load(Ordering::SeqCst) != 0 {
            // Taken and let go of so a wait that looked at the section before the store is in
            // `left`'s wait by the time it is woken.
            drop(locked(&section.parked));
            section.left.notify_all();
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
}

impl Sleepers {
    const fn new() -> Self {
        Self { first: ptr::null() }
    }

    /// Give the wait `link` is `waker`: linked after every wait of its deadline or an earlier one
    /// when it is not yet, or in place of the waker it has when that one would wake another task.
    /// Whether it was linked now.
    ///
    /// # Safety
    ///
    /// `link` is a pinned wait's (`ProgramSleep::poll`), which unlinks itself before it goes.
    unsafe fn link_wait(&mut self, link: &UnsafeCell<Link<u64>>, waker: &Waker) -> bool {
        let entry = link.get();
        // SAFETY: under the time base's lock, which every reader and writer of a wait's link
        // holds, and every link of the list stands until it unlinks itself under it.
        unsafe {
            if let Some(held) = &mut (*entry).waker {
                if !held.will_wake(waker) {
                    held.clone_from(waker);
                }
                return false;
            }
            let deadline_ns = (*entry).key;
            let mut at = &raw mut self.first;
            while !(*at).is_null() && (*(**at).get()).key <= deadline_ns {
                at = &raw mut (*(**at).get()).next;
            }
            (*entry).waker = Some(waker.clone());
            (*entry).next = *at;
            *at = ptr::from_ref(link);
        }
        true
    }

    /// Take the wait of the earliest deadline out of the list if its time has come by `now`: its
    /// waker.
    fn take_due(&mut self, now: u64) -> Option<Waker> {
        // SAFETY: a link of the list, under the time base's lock (`unlink`); a wait's link is
        // written through its cell alone, beside the deadline its owner reads.
        unsafe {
            let first = self.first.as_ref()?.get();
            if (*first).key > now {
                return None;
            }
            self.first = (*first).next;
            (*first).next = ptr::null();
            (*first).waker.take()
        }
    }
}

/// One time base, lying in the program's storage ([`TimeBaseStorage`]), which is never freed
/// (see "Holding").
struct TimeBase {
    /// The epoch the program is installed under: odd while one is, and that value is its lease;
    /// even once the lease is retired. An install and a retirement each move it on by one.
    epoch: AtomicU64,
    /// The program's read while the epoch is odd. `install` writes it before the first hold of
    /// its lease exists, and `retire` takes it at the last hold's drop; a reading made while a
    /// hold stands reads it.
    program: UnsafeCell<MaybeUninit<Program>>,
    /// The highest reading given under the current lease, which a lower one is raised to.
    last_ns: AtomicU64,
    holders: AtomicUsize,
    sleepers: Mutex<Sleepers>,
    /// The words begun, in the high half ([`WORD`]), and the waits linked, in the low half, raised
    /// and lowered under the lock of the waits. One word, so the change of either reads the other: a
    /// wait linked after a word began reads the time that word tells, and a word begun after a wait
    /// was linked counts it and takes the lock to wake it. The words' count is read by nothing: it is
    /// what makes a word's reading of the waits a change of the word they are counted in.
    told: AtomicU64,
    /// Where its wakers are woken (see [`WakeSection`]). Entered before a watch's waker is cloned, so
    /// a clone is never held outside it.
    waking: WakeSection,
    /// The watches linked, read and written inside `waking` alone.
    watches: UnsafeCell<Watches>,
}

// SAFETY: every field but `program` and `watches` is `Sync`. `watches` is read and written inside
// the section alone (`WakeSection`), one thread at a time. The program's read may be made from any
// thread (`ProgramTime` is `Send + Sync`; a door's calls carry its ABI's threading contract).
// `program` is written by `install` before the first hold of its lease exists and taken by `retire` at the last hold's drop. Every reading of it is made while a hold stands,
// before that drop began (`TimeBaseHold::time`), and a reading made after the drop returned finds
// the epoch moved and reads nothing. Between the two, readings on any thread share it by `&`.
unsafe impl Sync for TimeBase {}

/// The bytes of the storage a time base lies in ([`TimeBaseStorage`]): one size on every target,
/// the largest a time base takes.
pub const TIME_BASE_STORAGE_BYTES: usize = 120;

/// What a time base takes of memory the program gives by its length ([`over_calls_at`]).
pub const TIME_BASE_LAYOUT: Layout = Layout::new::<TimeBase>();

/// Where a time base lies: the program's, and the program's for as long as it runs. A reference
/// may read the time base after its last hold went ("Holding"), so the storage is never freed: once
/// the program's drop ran, it may be given again, to lie a time base of a later lease in, and to
/// nothing else. It is all zero when it is first given (`Self::new`, or a C program's static).
#[repr(C)]
pub struct TimeBaseStorage {
    words: UnsafeCell<[u64; TIME_BASE_STORAGE_BYTES / 8]>,
}

// SAFETY: the storage is written only through the time base laid in it, which is `Sync`, and once,
// at its first lease, before any hold of it exists.
unsafe impl Sync for TimeBaseStorage {}

// The time base lies at the first address of its own alignment in the storage, which a C program
// may align no further than its words (four bytes on a 32-bit target): the storage holds it from
// there on.
const _: () = assert!(
    size_of::<TimeBase>() + align_of::<TimeBase>() - align_of::<TimeBaseStorage>()
        <= TIME_BASE_STORAGE_BYTES,
    "the storage does not hold a time base"
);

impl TimeBaseStorage {
    /// Storage no time base lay in yet.
    pub const fn new() -> Self {
        Self {
            words: UnsafeCell::new([0; TIME_BASE_STORAGE_BYTES / 8]),
        }
    }

    /// The time base the storage holds for a new lease: one laid in it now when none ever was, or
    /// the one whose last lease was retired; `None` while a hold of it stands.
    fn base(&'static self) -> Option<&'static TimeBase> {
        let words = self.words.get().cast::<u8>();
        let at = words
            .wrapping_add(words.align_offset(align_of::<TimeBase>()))
            .cast::<TimeBase>();
        // SAFETY: the epoch lies within the storage, at an address aligned for it (above); the
        // storage is zero when first given, and a zero word is an epoch.
        let epoch = unsafe { &*ptr::addr_of!((*at).epoch) }.load(Ordering::Acquire);
        if epoch & 1 == 1 {
            return None;
        }
        if epoch == 0 {
            // SAFETY: never laid in: no reference reads the storage, which holds a time base.
            unsafe { at.write(TimeBase::new()) };
        }
        // SAFETY: a time base lies there, for as long as the storage, which is `'static`.
        Some(unsafe { &*at })
    }
}

impl Default for TimeBaseStorage {
    fn default() -> Self {
        Self::new()
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock()
}

impl TimeBase {
    const fn new() -> Self {
        Self {
            epoch: AtomicU64::new(0),
            program: UnsafeCell::new(MaybeUninit::uninit()),
            last_ns: AtomicU64::new(0),
            holders: AtomicUsize::new(0),
            sleepers: Mutex::new(Sleepers::new()),
            told: AtomicU64::new(0),
            waking: WakeSection::new(),
            watches: UnsafeCell::new(Watches::new()),
        }
    }

    /// Install `program` under a new lease, for its first hold; the lease. The time base is new or
    /// retired: no hold of it stands, its epoch is even and its mark is zero.
    fn install(&self, program: Program) -> u64 {
        // SAFETY: no hold of the time base stands, so no reading reaches `program` (`TimeBase`'s
        // `Sync`), and its slot holds no read: a retirement took the last one.
        unsafe { (*self.program.get()).write(program) };
        // Release: a reading under the new lease that acquires it reads the program written above.
        let lease = self.epoch.fetch_add(1, Ordering::Release).wrapping_add(1);
        debug_assert!(lease & 1 == 1, "a program installed over another");
        self.holders.store(1, Ordering::Release);
        lease
    }

    /// The time under `lease`: the program's reading held monotonic, or `u64::MAX` once the lease
    /// is over. Inlined into the clock a session reads at each step, so that reading is one frame
    /// and one call, the program's; the doors' readings share `TimeBaseHold::now_ns`.
    ///
    /// # Safety
    ///
    /// A hold under `lease` stands for the whole reading, or the last one's drop returned before
    /// it began ([`TimeBaseHold::time`]).
    #[inline]
    unsafe fn now_ns(&self, lease: u64) -> u64 {
        // Acquire: the program the install published with the lease.
        if self.epoch.load(Ordering::Acquire) != lease {
            return u64::MAX;
        }
        // SAFETY: the lease is current, so a hold of it stands for the whole reading (the
        // caller's), and the program its install wrote is taken only at the last hold's drop.
        let program = unsafe { (*self.program.get()).assume_init_ref() };
        // SAFETY: the program's read, with its own context, while it stands (above).
        let now = unsafe { (program.now_ns)(program.context) };
        // The mark only rises within a lease, so a reading at or below it gives it with no write,
        // and a reading ordered after another loads a mark at least as high (coherence).
        let last = self.last_ns.load(Ordering::Relaxed);
        if now <= last {
            return last;
        }
        // Relaxed: the raise orders nothing else; the retirement that resets the mark follows the
        // last hold's drop, which every reading of the lease comes before. The exchange from the
        // mark loaded is the raise when no reading raised it since; one that lost to another's
        // raise gives the higher of the two and leaves it as the mark.
        match self
            .last_ns
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => now,
            Err(_) => self.last_ns.fetch_max(now, Ordering::Relaxed).max(now),
        }
    }

    /// Wake every watch, and every wait whose time has come by the program's reading under `lease`,
    /// which leaves its list; each with no lock of the time base held. One body for the word and the
    /// retirement, whose lease is over, so its reading is the end of time and wakes every wait.
    #[inline(never)]
    fn wake(&self, lease: u64) {
        // AcqRel: a wait linked after this reads what the program told before it, and one linked
        // before is counted in what this reads (`TimeBase::told`).
        let told = self.told.fetch_add(WORD, Ordering::AcqRel);
        let waits = told & (WORD - 1) != 0;
        // Read ahead of the section, so a program whose read takes a lock of its own is not waited
        // for in it by a thread that holds that lock and tells a word.
        let now = waits.then(|| self.now_for_waits(lease));
        let _waking = self.waking.enter();
        // SAFETY: inside the section, where every reader and writer of the watches and their links
        // is, and every watch linked stands until it unlinks itself there. Nothing of either is
        // borrowed while a waker runs, which may enter the section again and link, unlink or wake:
        // a word told from inside a wake wakes every watch this one had left, and leaves it none.
        unsafe {
            let watches = self.watches.get();
            (*watches).next = (*watches).first;
            while let Some(watch) = (*watches).next.as_ref() {
                let entry = watch.get();
                (*watches).next = (*entry).next;
                let waker = (*entry).waker.clone();
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
        }
        if let Some(now) = now {
            self.wake_due(now);
        }
    }

    /// The program's time under `lease`, for a word that found a wait linked.
    #[cold]
    #[inline(never)]
    fn now_for_waits(&self, lease: u64) -> u64 {
        // SAFETY: a word is told through a hold, which stands for the whole reading, and a
        // retirement moved the epoch past `lease`, so its reading reaches no program.
        unsafe { self.now_ns(lease) }
    }

    /// Wake every wait whose time has come by `now`, earliest first, each taken out of the list
    /// under the lock and woken after it. Inside the section, as a watch is woken.
    #[cold]
    #[inline(never)]
    fn wake_due(&self, now: u64) {
        loop {
            let due = {
                let mut sleepers = locked(&self.sleepers);
                let due = sleepers.take_due(now);
                if due.is_some() {
                    // Lowered under the lock that linked it, so the count is never below it.
                    self.told.fetch_sub(1, Ordering::Relaxed);
                }
                due
            };
            let Some(waker) = due else {
                return;
            };
            waker.wake();
        }
    }

    /// A hold more of the time base, taken from one that stands.
    fn hold_again(&self) {
        self.holders.fetch_add(1, Ordering::Relaxed);
    }

    /// Let go of a hold: the last retires the lease. Whether this was the last.
    fn let_go(&self) -> bool {
        // AcqRel: what each hold read before its drop comes before the retirement the last makes.
        if self.holders.fetch_sub(1, Ordering::AcqRel) != 1 {
            return false;
        }
        self.retire();
        true
    }

    /// End the lease, at its last hold's drop: every wait still linked is woken to read the time
    /// base as past its deadline, and then the program's read goes, with no lock of the time base
    /// held while its own drop runs. No watch is linked: each is a hold, unlinked before it lets go.
    /// The program's drop is the last of the retirement, so a program that gives the storage to a
    /// later lease once it ran finds the time base touched by this one no more.
    // Out of line: once a lease, where every drop of a hold inlined it.
    #[cold]
    #[inline(never)]
    fn retire(&self) {
        // Every reading of the lease was made before the last hold's drop, which this is; one made
        // after the drop returns finds the epoch moved and reads nothing.
        let over = self.epoch.fetch_add(1, Ordering::Relaxed);
        self.last_ns.store(0, Ordering::Relaxed);
        // SAFETY: no hold stands, so no reading reaches `program` (above), which holds the read the
        // install wrote: one retirement follows each install.
        let program = unsafe { (*self.program.get()).assume_init_read() };
        self.wake(over);
        if let Some(let_go) = program.drop {
            // SAFETY: the program's drop of its context, once, after the last reading of its lease.
            unsafe { let_go(program.context) };
        }
    }
}

/// A hold of a time base: the program's, a configuration's or a session's. A clone is another
/// hold of the same time base; the program's read goes when the last hold does.
pub struct TimeBaseHold {
    base: &'static TimeBase,
    lease: u64,
}

impl TimeBaseHold {
    /// A time base that reads `program`, lying in `storage`, and the first hold of it; `None`,
    /// `program` dropped, while a hold of the time base `storage` holds stands.
    pub fn new<P: ProgramTime + 'static>(
        storage: &'static TimeBaseStorage,
        program: Box<P>,
    ) -> Option<Self> {
        let base = storage.base()?;
        Some(Self::over(base, Program::of(program)))
    }

    /// The first hold of `base`, which no hold has, reading `program`, a Rust program's or a
    /// door's calls.
    fn over(base: &'static TimeBase, program: Program) -> Self {
        let lease = base.install(program);
        Self { base, lease }
    }

    /// The program's time, held monotonic, in nanoseconds.
    pub fn now_ns(&self) -> u64 {
        // SAFETY: this hold stands for the whole reading: it is borrowed for it.
        unsafe { self.base.now_ns(self.lease) }
    }

    /// The program's time in wrapping 32-bit milliseconds ([`ms32_from_ns`]), for a reader
    /// that keeps its deadlines in that form.
    pub fn now_ms32(&self) -> u32 {
        ms32_from_ns(self.now_ns())
    }

    /// The time base as a copyable reference, for a clock that must be one: it reads the program's
    /// time while a hold of the time base stands, and past every deadline once none does. It holds
    /// nothing itself, so its readings take no count of the holds.
    ///
    /// # Safety
    ///
    /// Every reading made through the reference, its copies and the waits made from them happens
    /// before the drop of the last hold of this time base begins: a reading on another thread is
    /// ordered with that drop by what the caller keeps (a hold of its own, a thread it joins, the
    /// engine the reading thread holds), never by the reference; each such wait is dropped before it
    /// too, as its drop leaves the time base's list. A time base in a
    /// [`TimeBaseStorage`], which is never freed, may be read after that drop returned too; one in
    /// memory given by its length ([`over_calls_at`]) may not, as the memory is the program's again.
    pub unsafe fn time(&self) -> TimeBaseRef {
        TimeBaseRef {
            base: self.base,
            lease: self.lease,
        }
    }

    /// The program's time has moved on: every wait whose time has come by its reading now is
    /// woken, and every watch ([`TimeBaseWatch`]).
    pub fn advanced(&self) {
        self.base.wake(self.lease);
    }

    /// The hold as one word, which a door's handle keeps in place of the hold: the hold is in it
    /// until [`Self::from_raw`] takes it back. The lease is not in the word: while the hold
    /// stands its time base is installed under that lease alone, so it is read back from there.
    pub fn into_raw(self) -> *mut c_void {
        let base = self.base;
        core::mem::forget(self);
        ptr::from_ref(base).cast_mut().cast()
    }

    /// The hold [`Self::into_raw`] put in `raw`, taken back.
    ///
    /// # Safety
    ///
    /// `raw` is a word [`Self::into_raw`] made, taken back once.
    pub unsafe fn from_raw(raw: *mut c_void) -> Self {
        // SAFETY: the caller's contract: a time base, held by the hold the word keeps.
        let base: &'static TimeBase = unsafe { &*raw.cast::<TimeBase>() };
        Self {
            base,
            lease: base.epoch.load(Ordering::Acquire),
        }
    }

    /// The hold the word `raw` keeps, lent: it stays in the word, so dropping the loan lets go of
    /// nothing.
    ///
    /// # Safety
    ///
    /// `raw` is a word [`Self::into_raw`] made and not yet taken back, and stays so for as long
    /// as the loan is used.
    pub unsafe fn lent(raw: *mut c_void) -> core::mem::ManuallyDrop<Self> {
        // SAFETY: the caller's contract; the loan is never dropped as a hold.
        core::mem::ManuallyDrop::new(unsafe { Self::from_raw(raw) })
    }
}

/// A watch of a time base: once given a waker ([`Self::watch`]), the time base wakes it at each
/// word that the program's time moved on ([`TimeBaseHold::advanced`]), until this is dropped. A
/// thread that waits for input and for the time together (an engine's read) waits on what the
/// waker makes ready. The watch is a hold of the time base, and the place the time base links it
/// in: its owner's memory, so a watch takes none of the time base's, however many there are.
///
/// Once its drop returns, no thread holds or wakes a clone of its waker, so a waker whose wake
/// writes to a handle its owner closes after the drop never writes to it closed. A drop made from
/// inside a wake of the same time base, on the thread that wakes, returns at once.
pub struct TimeBaseWatch {
    hold: TimeBaseHold,
    link: UnsafeCell<Link<()>>,
    /// Linked, the watch is read where it lies, so it stays there until it is dropped.
    _pinned: PhantomPinned,
}

// SAFETY: the link is read and written under its time base's lock alone, and a waker may be woken
// and let go of from any thread.
unsafe impl Send for TimeBaseWatch {}
// SAFETY: as above.
unsafe impl Sync for TimeBaseWatch {}

impl TimeBaseWatch {
    /// A watch of the time base `hold` holds, and a hold of it, which wakes nothing until it is
    /// given a waker.
    pub fn new(hold: &TimeBaseHold) -> Self {
        Self {
            hold: hold.clone(),
            link: Link::new(()),
            _pinned: PhantomPinned,
        }
    }

    /// The hold of the time base this watch keeps: what another watch of the same time base is made
    /// of ([`Self::new`]).
    pub fn hold(&self) -> &TimeBaseHold {
        &self.hold
    }

    /// Wake `waker` at each word begun from now on, in place of the waker this was given before,
    /// which no thread holds or wakes a clone of once this returns.
    pub fn watch(self: Pin<&Self>, waker: Waker) {
        let base = self.hold.base;
        // Inside the section, so a clone another thread took of the waker replaced was woken and let
        // go of before this returns.
        let replaced = {
            let _in = base.waking.enter();
            // SAFETY: inside the section; the watch is pinned, and its drop unlinks it.
            unsafe { (*base.watches.get()).link(&self.link, waker) }
        };
        drop(replaced);
    }

    /// Wake nothing from now on: the waker this was given is let go of, and no thread holds or
    /// wakes a clone of it once this returns. The hold of the time base stands, and a later waker
    /// is watched as the first was.
    pub fn stop(&self) {
        let base = self.hold.base;
        // Inside the section, as `Self::watch` replaces a waker.
        let unlinked = {
            let _in = base.waking.enter();
            // SAFETY: inside the section, and the watch is of this time base.
            unsafe { (*base.watches.get()).unlink(&self.link) }
        };
        drop(unlinked);
    }
}

impl Drop for TimeBaseWatch {
    fn drop(&mut self) {
        self.stop();
    }
}

impl fmt::Debug for TimeBaseWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeBaseWatch")
            .field("hold", &self.hold)
            .finish_non_exhaustive()
    }
}

impl Clone for TimeBaseHold {
    fn clone(&self) -> Self {
        self.base.hold_again();
        Self {
            base: self.base,
            lease: self.lease,
        }
    }
}

impl Drop for TimeBaseHold {
    fn drop(&mut self) {
        self.base.let_go();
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

/// A copyable reference to a time base, taken from a hold under the contract of
/// [`TimeBaseHold::time`], which every reading through it keeps.
#[derive(Clone, Copy)]
pub struct TimeBaseRef {
    base: &'static TimeBase,
    lease: u64,
}

impl TimeBaseRef {
    /// The program's time, held monotonic, in nanoseconds; `u64::MAX` once no hold of the time
    /// base it was taken from remains.
    #[inline]
    pub fn now_ns(&self) -> u64 {
        // SAFETY: the contract the reference was taken under (`TimeBaseHold::time`).
        unsafe { self.base.now_ns(self.lease) }
    }

    /// A wait that ends when the program's time reaches `deadline_ns` and the program says so
    /// ([`TimeBaseHold::advanced`]), or at once when it has already. It takes no memory of the
    /// time base: polled, the wait is its own place in the time base's list, so it is awaited
    /// pinned.
    pub fn sleep_until(&self, deadline_ns: u64) -> ProgramSleep {
        ProgramSleep {
            time: *self,
            link: Link::new(deadline_ns),
            linked: false,
            _pinned: PhantomPinned,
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
    /// The wait's place in the time base's list, and its deadline.
    link: UnsafeCell<Link<u64>>,
    /// Whether the wait may lie in the list: set as it links itself and cleared as it unlinks
    /// itself, so a wait that never waited ends with no lock taken. A word that takes it out of the
    /// list leaves it set.
    linked: bool,
    /// Linked, the wait is read where it lies, so it stays there until it is dropped.
    _pinned: PhantomPinned,
}

// SAFETY: the link is read and written under the time base's lock alone, but for the deadline,
// written once as the wait is made; a waker may be woken and let go of from any thread.
unsafe impl Send for ProgramSleep {}
// SAFETY: as above; a shared reference reads nothing else of the wait.
unsafe impl Sync for ProgramSleep {}

impl ProgramSleep {
    /// Whether the time has come.
    fn due(&self) -> bool {
        // SAFETY: the deadline is written as the wait is made alone; the time base writes the
        // link's other fields, through the cell, under its lock.
        let deadline_ns = unsafe { (*self.link.get()).key };
        self.time.now_ns() >= deadline_ns
    }

    /// The time base lets go of this wait; its waker goes after the lock.
    fn forget(&mut self) {
        if core::mem::take(&mut self.linked) {
            let base = self.time.base;
            let mut sleepers = locked(&base.sleepers);
            // SAFETY: under the time base's lock; a wait with a waker is of its list of waits
            // (`Sleepers::link_wait`).
            let unlinked = unsafe { unlink(&raw mut sleepers.first, &self.link) };
            if unlinked.is_some() {
                base.told.fetch_sub(1, Ordering::Relaxed);
            }
            drop(sleepers);
            drop(unlinked);
        }
    }
}

impl Future for ProgramSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        // SAFETY: nothing is moved out of the wait, which stays where it is until its drop unlinks
        // it.
        let this = unsafe { self.get_unchecked_mut() };
        if this.due() {
            this.forget();
            return Poll::Ready(());
        }
        let base = this.time.base;
        let mut sleepers = locked(&base.sleepers);
        // SAFETY: the wait is pinned, and its drop unlinks it (`Self::forget`).
        if unsafe { sleepers.link_wait(&this.link, cx.waker()) } {
            // Counted under the lock, so no word's taking of it lowers the count first, and
            // AcqRel: a word begun before reads it, or the reading below reads what that word told
            // (`TimeBase::told`).
            base.told.fetch_add(1, Ordering::AcqRel);
        }
        drop(sleepers);
        this.linked = true;
        // Read again: a program that moved its time and said so between the first reading and the
        // link found no wait to wake, and its time is seen here.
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
    use crate::test_heap::allocations;
    use core::pin::pin;
    use std::sync::{Arc, Mutex as StdMutex};
    use std::task::Wake;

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

    /// Storage of the test's own, which no other test gives.
    fn storage() -> &'static TimeBaseStorage {
        Box::leak(Box::new(TimeBaseStorage::new()))
    }

    /// A time base reading `program`, in storage of its own, and its first hold.
    fn held<P: ProgramTime + 'static>(program: Box<P>) -> TimeBaseHold {
        TimeBaseHold::new(storage(), program).expect("a storage of its own")
    }

    fn time_at(ns: u64) -> (Arc<AtomicU64>, TimeBaseHold) {
        let now = Arc::new(AtomicU64::new(ns));
        let hold = held(Box::new(SetTime(now.clone())));
        (now, hold)
    }

    /// `hold`'s reference, for a test that reads it on its own thread alone, before the last hold
    /// goes or after its drop returned.
    fn time_of(hold: &TimeBaseHold) -> TimeBaseRef {
        // SAFETY: as above.
        unsafe { hold.time() }
    }

    /// `base`'s time under `lease`, for a test that reads it on its own thread alone, while the
    /// install's hold stands or after its let-go returned.
    fn read(base: &TimeBase, lease: u64) -> u64 {
        // SAFETY: as above.
        unsafe { base.now_ns(lease) }
    }

    fn wakes() -> (Arc<Wakes>, Waker) {
        let wakes = Arc::new(Wakes(AtomicUsize::new(0)));
        let waker = Waker::from(wakes.clone());
        (wakes, waker)
    }

    fn poll(sleep: Pin<&mut ProgramSleep>, waker: &Waker) -> Poll<()> {
        sleep.poll(&mut Context::from_waker(waker))
    }

    #[test]
    fn the_time_is_the_programs_and_never_goes_back() {
        let (now, hold) = time_at(5_000);
        assert_eq!(hold.now_ns(), 5_000);
        now.store(9_000, Ordering::SeqCst);
        assert_eq!(time_of(&hold).now_ns(), 9_000);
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
        let mut sleep = pin!(time_of(&hold).sleep_until(1_000));
        assert!(poll(sleep.as_mut(), &waker).is_pending());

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
        assert!(poll(sleep.as_mut(), &waker).is_ready());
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
        let mut sleep = pin!(time_of(&hold).sleep_until(50));
        assert!(poll(sleep.as_mut(), &waker).is_ready());
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_dropped_wait_is_not_woken() {
        let (now, hold) = time_at(0);
        let (wakes, waker) = wakes();
        let mut sleep = Box::pin(time_of(&hold).sleep_until(10));
        assert!(poll(sleep.as_mut(), &waker).is_pending());
        drop(sleep);
        now.store(10, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_programs_read_goes_with_the_last_hold_and_ends_what_still_waits() {
        let drops = Arc::new(AtomicUsize::new(0));
        let hold = held(Box::new(CountsDrops(drops.clone())));
        let other = hold.clone();
        assert_eq!(hold, other);
        let time = time_of(&hold);
        let (wakes, waker) = wakes();
        let mut sleep = pin!(time.sleep_until(1_000));
        assert!(poll(sleep.as_mut(), &waker).is_pending());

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
        assert!(poll(sleep.as_mut(), &waker).is_ready());
    }

    /// A hold kept as one word is the hold it was: lent, it is equal to it and lets go of nothing;
    /// taken back, it is the last hold and its drop lets the program go. And the word takes no
    /// memory. Turned red by a lease read back other than the one the hold stands under, or by a
    /// loan whose drop lets go of the hold.
    #[test]
    fn a_hold_kept_as_one_word_is_the_hold_it_was() {
        let drops = Arc::new(AtomicUsize::new(0));
        let hold = held(Box::new(CountsDrops(drops.clone())));
        let before = allocations();
        let word = hold.clone().into_raw();
        assert_eq!(allocations(), before, "the word took memory");
        {
            // SAFETY: the word was just made and is taken back below, after the loan.
            let lent = unsafe { TimeBaseHold::lent(word) };
            assert_eq!(*lent, hold, "the loan is the hold the word keeps");
            assert_eq!(lent.now_ns(), 7);
        }
        drop(hold);
        assert_eq!(drops.load(Ordering::SeqCst), 0, "the word's hold remains");
        // SAFETY: as above, and once.
        let taken = unsafe { TimeBaseHold::from_raw(word) };
        assert_eq!(taken.now_ns(), 7);
        drop(taken);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "the word's hold was the last"
        );
    }

    /// A watch of `hold`'s time base that wakes `waker`, in a place of its own.
    fn watching(hold: &TimeBaseHold, waker: Waker) -> Pin<Box<TimeBaseWatch>> {
        let watch = Box::pin(TimeBaseWatch::new(hold));
        watch.as_ref().watch(waker);
        watch
    }

    /// A watch stopped lets go of its waker and is woken by no word, stopped again it is as it was,
    /// and given a waker once more it is woken again. Turned red by a stop that leaves the waker
    /// held or linked, or by one after which the watch takes no waker.
    #[test]
    fn a_watch_stopped_lets_go_of_its_waker_and_can_watch_again() {
        let (_now, hold) = time_at(0);
        let (woken, waker) = wakes();
        let watch = watching(&hold, waker);
        assert_eq!(Arc::strong_count(&woken), 2, "CONTROL: the watch holds it");
        watch.stop();
        watch.stop();
        assert_eq!(Arc::strong_count(&woken), 1, "the waker is let go of");
        hold.advanced();
        assert_eq!(woken.0.load(Ordering::SeqCst), 0, "a word wakes nothing");
        let (again, waker) = wakes();
        watch.as_ref().watch(waker);
        hold.advanced();
        assert_eq!(again.0.load(Ordering::SeqCst), 1, "watched again");
    }

    /// A watch is woken at each word whatever the time, until it is dropped. CONTROL: before any
    /// word, and before it is given a waker, it is not woken. Turned red by a word that wakes no
    /// watch, or a watch woken after it was dropped.
    #[test]
    fn a_watch_is_woken_at_each_word_until_it_is_dropped() {
        let (_now, hold) = time_at(0);
        let (woken, waker) = wakes();
        let watch = Box::pin(TimeBaseWatch::new(&hold));
        hold.advanced();
        watch.as_ref().watch(waker);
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
        assert_eq!(
            Arc::strong_count(&woken),
            1,
            "the dropped watch let go of its waker"
        );
    }

    #[cfg(not(feature = "model"))]
    std::thread_local! {
        static RELEASED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// The holds of the host's lock this thread let go of while `run` ran.
    #[cfg(not(feature = "model"))]
    fn holds_of(run: impl FnOnce()) -> usize {
        fn count() {
            RELEASED.with(|released| released.set(released.get() + 1));
        }
        wz_host_sync::takes::tell(Some(count));
        let before = RELEASED.with(core::cell::Cell::get);
        run();
        RELEASED.with(core::cell::Cell::get) - before
    }

    /// A word takes the lock of the waits only while a wait is linked, and wakes every watch either
    /// way: none with only a watch linked, one while a wait is, and none again once that wait was
    /// woken, or dropped before its time, which leaves the words' count whole. CONTROL: the wait
    /// linked takes the lock and is woken. Turned red by a word that takes the lock with no wait
    /// linked, a count of the waits that a wait woken or dropped leaves raised, or one lowered into
    /// the words' half, which would leave a watch unwoken by the word that reuses its number.
    #[cfg(not(feature = "model"))]
    #[test]
    fn a_word_takes_the_lock_of_the_waits_only_while_one_is_linked() {
        let (now, hold) = time_at(0);
        let (watched, watcher) = wakes();
        let _watch = watching(&hold, watcher);
        assert_eq!(holds_of(|| hold.advanced()), 0, "only a watch is linked");
        assert_eq!(watched.0.load(Ordering::SeqCst), 1, "the watch was woken");

        let (slept, sleeper) = wakes();
        let mut sleep = Box::pin(time_of(&hold).sleep_until(10));
        assert!(poll(sleep.as_mut(), &sleeper).is_pending());
        assert_eq!(holds_of(|| hold.advanced()), 1, "CONTROL: a wait is linked");
        now.store(10, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(
            slept.0.load(Ordering::SeqCst),
            1,
            "CONTROL: the wait was woken"
        );
        drop(sleep);
        assert_eq!(
            holds_of(|| hold.advanced()),
            0,
            "the wait woken left the count"
        );

        let mut sleep = Box::pin(time_of(&hold).sleep_until(20));
        assert!(poll(sleep.as_mut(), &sleeper).is_pending());
        drop(sleep);
        assert_eq!(
            holds_of(|| hold.advanced()),
            0,
            "the wait dropped left the count"
        );
        assert_eq!(
            watched.0.load(Ordering::SeqCst),
            5,
            "every word woke the watch"
        );
    }

    /// A watch is a hold of its time base: the program's read stands while the watch does, after
    /// every other hold went, and goes with it, so no watch is linked when its lease ends.
    /// CONTROL: the read stands while the program's own hold does. Turned red by a watch that
    /// holds no time base.
    #[test]
    fn a_watch_holds_its_time_base_until_it_is_dropped() {
        let drops = Arc::new(AtomicUsize::new(0));
        let hold = held(Box::new(CountsDrops(drops.clone())));
        let (_woken, waker) = wakes();
        let watch = watching(&hold, waker);
        let time = time_of(&hold);
        drop(hold);
        assert_eq!(drops.load(Ordering::SeqCst), 0, "the watch holds");
        assert_eq!(time.now_ns(), 7, "the program's time, its hold standing");
        drop(watch);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "the watch was the last hold"
        );
        assert_eq!(time.now_ns(), u64::MAX);
    }

    /// A watch given another waker wakes that one from then on, and lets go of the one it had.
    /// Turned red by a watch linked again for its second waker, which a word would wake twice, or
    /// one that keeps the first.
    #[test]
    fn a_watch_given_another_waker_wakes_that_one_alone() {
        let (_now, hold) = time_at(0);
        let (first, first_waker) = wakes();
        let watch = watching(&hold, first_waker);
        let (second, second_waker) = wakes();
        watch.as_ref().watch(second_waker);
        assert_eq!(
            Arc::strong_count(&first),
            1,
            "the first waker was let go of"
        );
        hold.advanced();
        assert_eq!(first.0.load(Ordering::SeqCst), 0);
        assert_eq!(
            second.0.load(Ordering::SeqCst),
            1,
            "the word woke the second once"
        );
    }

    /// A watch dropped between others leaves them linked: each word still wakes every watch that
    /// stands. Turned red by an unlinking that cuts the list at the watch it takes out.
    #[test]
    fn a_dropped_watch_leaves_the_others_watched() {
        let (_now, hold) = time_at(0);
        let log = Arc::new(StdMutex::new(Vec::new()));
        let logged = |name| {
            Waker::from(Arc::new(Logs {
                name,
                log: log.clone(),
            }))
        };
        let first = watching(&hold, logged(1));
        let second = watching(&hold, logged(2));
        let third = watching(&hold, logged(3));
        drop(second);
        hold.advanced();
        let mut woken = log.lock().unwrap().clone();
        woken.sort_unstable();
        assert_eq!(woken, vec![1, 3], "every watch that stands, once");
        drop((first, third));
    }

    /// However many sessions watch one time base, a watch takes no memory of it as it is linked:
    /// the third and every later watch as the first, where a table of the watches grew as each
    /// came past its capacity. Turned red by a watch that the time base places in memory of its own.
    #[test]
    fn a_third_sessions_watch_takes_no_memory_of_the_time_base() {
        const SESSIONS: usize = 9;
        let (_now, hold) = time_at(0);
        let (woken, waker) = wakes();
        let watches: Vec<Pin<Box<TimeBaseWatch>>> = (0..SESSIONS)
            .map(|_| Box::pin(TimeBaseWatch::new(&hold)))
            .collect();
        let before = allocations();
        for watch in &watches {
            watch.as_ref().watch(waker.clone());
        }
        hold.advanced();
        assert_eq!(
            allocations() - before,
            0,
            "a watch took memory as it was linked"
        );
        assert_eq!(
            woken.0.load(Ordering::SeqCst),
            SESSIONS,
            "every watch, once"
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

    /// Words take no memory, however many waits they end and watches they wake: the waits are
    /// taken from their list in place and each waker is woken as it is taken. Turned red by
    /// a word that gathers the wakers it wakes into a new vector.
    #[test]
    fn words_take_no_memory_however_many_they_wake() {
        const WAITS: u64 = 4;
        let (now, hold) = time_at(0);
        let (watched, watcher) = wakes();
        let _watch = watching(&hold, watcher);
        let (_ended, waker) = wakes();
        let mut sleeps: Vec<Pin<Box<ProgramSleep>>> = (1..=WAITS)
            .map(|at| Box::pin(time_of(&hold).sleep_until(1_000 * at)))
            .collect();
        // Warm the calls once, so what a first call makes of the thread's own is not counted.
        hold.advanced();
        let before = allocations();
        for round in 1..=100u64 {
            for sleep in &mut sleeps {
                let _ = poll(sleep.as_mut(), &waker);
            }
            now.store(round * 500, Ordering::SeqCst);
            hold.advanced();
        }
        assert_eq!(allocations() - before, 0, "a word took memory");
        assert!(
            sleeps
                .iter_mut()
                .all(|sleep| poll(sleep.as_mut(), &waker).is_ready()),
            "every wait ended"
        );
        assert_eq!(
            watched.0.load(Ordering::SeqCst),
            101,
            "each word woke the watch"
        );
    }

    /// However many sessions wait on one time base, a wait takes no memory of it as it is linked:
    /// the third and every later wait as the first, where a table of the waits grew as each came
    /// past its capacity. Turned red by a wait that the time base places in memory of its own.
    #[test]
    fn a_third_sessions_wait_takes_no_memory_of_the_time_base() {
        const SESSIONS: usize = 64;
        let (now, hold) = time_at(0);
        let (ended, waker) = wakes();
        let mut sleeps: Vec<Pin<Box<ProgramSleep>>> = (0..SESSIONS)
            .map(|_| Box::pin(time_of(&hold).sleep_until(5)))
            .collect();
        let before = allocations();
        for sleep in &mut sleeps {
            assert!(poll(sleep.as_mut(), &waker).is_pending());
        }
        assert_eq!(
            allocations() - before,
            0,
            "a wait took memory as it was linked"
        );
        now.store(5, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(ended.0.load(Ordering::SeqCst), SESSIONS, "every wait, once");
    }

    /// A wait polled again with another waker wakes that one when its time comes, once, and not
    /// the one it had. Turned red by a wait linked again for its second waker, which the word
    /// would take twice, or one that keeps the first.
    #[test]
    fn a_wait_polled_again_wakes_its_last_waker_alone() {
        let (now, hold) = time_at(0);
        let (first, first_waker) = wakes();
        let (second, second_waker) = wakes();
        let mut sleep = pin!(time_of(&hold).sleep_until(10));
        assert!(poll(sleep.as_mut(), &first_waker).is_pending());
        assert!(poll(sleep.as_mut(), &second_waker).is_pending());
        now.store(10, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(first.0.load(Ordering::SeqCst), 0);
        assert_eq!(
            second.0.load(Ordering::SeqCst),
            1,
            "the word woke the last waker once"
        );
        assert!(poll(sleep.as_mut(), &second_waker).is_ready());
    }

    /// A wait dropped between others leaves them linked: a word still ends every wait whose time
    /// has come. Turned red by an unlinking that cuts the list at the wait it takes out.
    #[test]
    fn a_dropped_wait_leaves_the_others_waiting() {
        let (now, hold) = time_at(0);
        let log = Arc::new(StdMutex::new(Vec::new()));
        let mut sleeps: Vec<(Pin<Box<ProgramSleep>>, Waker)> = (1..=3u64)
            .map(|name| {
                let waker = Waker::from(Arc::new(Logs {
                    name,
                    log: log.clone(),
                }));
                (Box::pin(time_of(&hold).sleep_until(10 * name)), waker)
            })
            .collect();
        for (sleep, waker) in &mut sleeps {
            assert!(poll(sleep.as_mut(), waker).is_pending());
        }
        drop(sleeps.remove(1));
        now.store(30, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(
            *log.lock().unwrap(),
            vec![1, 3],
            "every wait that stands, once"
        );
    }

    /// A word ends the waits whose time has come earliest first, and of two with one deadline the
    /// one registered first; a wait whose time has not come stays. Turned red by a table kept in
    /// the order the waits came, or a tie put before the waits of its deadline already there.
    #[test]
    fn a_word_ends_the_waits_earliest_deadline_first() {
        let (now, hold) = time_at(0);
        let log = Arc::new(StdMutex::new(Vec::new()));
        let mut sleeps: Vec<(Pin<Box<ProgramSleep>>, Waker)> =
            [(1, 30), (2, 10), (3, 20), (4, 10), (5, 40)]
                .into_iter()
                .map(|(name, deadline)| {
                    let waker = Waker::from(Arc::new(Logs {
                        name,
                        log: log.clone(),
                    }));
                    (Box::pin(time_of(&hold).sleep_until(deadline)), waker)
                })
                .collect();
        for (sleep, waker) in &mut sleeps {
            assert!(poll(sleep.as_mut(), waker).is_pending());
        }
        now.store(30, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(*log.lock().unwrap(), vec![2, 4, 3, 1]);
        now.store(40, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(*log.lock().unwrap(), vec![2, 4, 3, 1, 5]);
    }

    /// One word wakes every watch and ends every wait due, each once, however many there are. Turned
    /// red by a word that stops short of the last, or one that wakes a watch twice.
    #[test]
    fn a_word_wakes_every_watch_and_every_wait_due_each_once() {
        let many = 49;
        let (now, hold) = time_at(0);
        let (watched, watcher) = wakes();
        let _watches: Vec<Pin<Box<TimeBaseWatch>>> = (0..many)
            .map(|_| watching(&hold, watcher.clone()))
            .collect();
        let (ended, waker) = wakes();
        let mut sleeps: Vec<Pin<Box<ProgramSleep>>> = (0..many)
            .map(|_| Box::pin(time_of(&hold).sleep_until(5)))
            .collect();
        for sleep in &mut sleeps {
            assert!(poll(sleep.as_mut(), &waker).is_pending());
        }
        now.store(5, Ordering::SeqCst);
        hold.advanced();
        assert_eq!(watched.0.load(Ordering::SeqCst), many, "every watch, once");
        assert_eq!(ended.0.load(Ordering::SeqCst), many, "every wait due, once");
    }

    /// The program's time as the test sets it, and how often it was read.
    struct CountsReadings(Arc<[AtomicU64; 2]>);

    impl ProgramTime for CountsReadings {
        fn now_ns(&self) -> u64 {
            self.0[1].fetch_add(1, Ordering::SeqCst);
            self.0[0].load(Ordering::SeqCst)
        }
    }

    /// A word reads the program's time only while a wait is linked, whose deadline it compares: a
    /// time base its sessions only watch is told with no call of the program's read. CONTROL: with a
    /// wait linked a word reads once, and ends it at its deadline. Turned red by a word that reads
    /// whatever is linked, or by one that ends a wait by a reading older than the word.
    #[test]
    fn a_word_reads_the_programs_time_only_while_a_wait_is_linked() {
        let cells = Arc::new([AtomicU64::new(0), AtomicU64::new(0)]);
        let hold = held(Box::new(CountsReadings(cells.clone())));
        let readings = |run: &mut dyn FnMut()| {
            let before = cells[1].load(Ordering::SeqCst);
            run();
            cells[1].load(Ordering::SeqCst) - before
        };
        let (watched, watcher) = wakes();
        let _watch = watching(&hold, watcher);
        assert_eq!(readings(&mut || hold.advanced()), 0, "only a watch");
        assert_eq!(watched.0.load(Ordering::SeqCst), 1, "the watch was woken");
        let (ended, waker) = wakes();
        let mut sleep = Box::pin(time_of(&hold).sleep_until(5));
        assert!(poll(sleep.as_mut(), &waker).is_pending());
        cells[0].store(5, Ordering::SeqCst);
        assert_eq!(readings(&mut || hold.advanced()), 1, "CONTROL: a wait");
        assert_eq!(ended.0.load(Ordering::SeqCst), 1, "CONTROL: it was ended");
        assert_eq!(readings(&mut || hold.advanced()), 0, "none is linked again");
    }

    /// The read of a C program's, kept in a cell of the test's.
    unsafe extern "C" fn read_cell(context: *mut c_void) -> u64 {
        // SAFETY: the test's own cell, alive while the time base reads it.
        unsafe { (*context.cast::<AtomicU64>()).load(Ordering::SeqCst) }
    }

    /// The drop of a C program's, counted in a cell of the test's.
    unsafe extern "C" fn count_drop(context: *mut c_void) {
        // SAFETY: as above; the drop's count is the cell beside the read's.
        unsafe { (*context.cast::<AtomicU64>().add(1)).fetch_add(1, Ordering::SeqCst) };
    }

    /// A time base lies in the storage the program gives, and making it, holding it again and its
    /// last hold's going take no memory. Turned red by a time base made anywhere but the storage, or
    /// by one that takes memory of its own.
    #[test]
    fn a_time_base_lies_in_the_programs_storage_and_takes_no_memory() {
        static STORAGE: TimeBaseStorage = TimeBaseStorage::new();
        let cells = [AtomicU64::new(5), AtomicU64::new(0)];
        let context = cells.as_ptr().cast_mut().cast::<c_void>();
        let before = allocations();
        // SAFETY: the cells outlive every hold, all dropped below.
        let hold = unsafe { over_calls(&STORAGE, context, read_cell, Some(count_drop)) }
            .expect("the storage is new");
        let again = hold.clone();
        assert_eq!(again.now_ns(), 5);
        let words = STORAGE.words.get() as usize;
        let at = core::ptr::from_ref(hold.base) as usize;
        assert!(
            (words..words + TIME_BASE_STORAGE_BYTES).contains(&at),
            "the time base lies in the storage"
        );
        drop((hold, again));
        assert_eq!(allocations(), before, "the time base took memory");
        assert_eq!(
            cells[1].load(Ordering::SeqCst),
            1,
            "the last hold let the read go"
        );
    }

    /// Storage whose time base's program was let go of takes a later lease, whose time a reference
    /// of the earlier one never reads; storage a hold still has is refused, and the program refused
    /// is let go of by no one but itself. Turned red by a storage laid in afresh over a retired time
    /// base (the lease begun again), or by one given while a hold stands.
    #[test]
    fn storage_given_again_after_the_drop_holds_a_later_lease_alone() {
        let storage = storage();
        let first_cells = [AtomicU64::new(3), AtomicU64::new(0)];
        let later_cells = [AtomicU64::new(40), AtomicU64::new(0)];
        let first_context = first_cells.as_ptr().cast_mut().cast::<c_void>();
        let later_context = later_cells.as_ptr().cast_mut().cast::<c_void>();
        // SAFETY: the cells outlive every hold, all dropped below.
        let first = unsafe { over_calls(storage, first_context, read_cell, Some(count_drop)) }
            .expect("the storage is new");
        let earlier = time_of(&first);
        assert!(
            // SAFETY: as above.
            unsafe { over_calls(storage, later_context, read_cell, Some(count_drop)) }.is_none(),
            "a storage a hold still has is refused"
        );
        assert_eq!(
            later_cells[1].load(Ordering::SeqCst),
            0,
            "the refused program is its own"
        );
        drop(first);
        assert_eq!(
            first_cells[1].load(Ordering::SeqCst),
            1,
            "CONTROL: the first was let go"
        );
        // SAFETY: as above.
        let later = unsafe { over_calls(storage, later_context, read_cell, Some(count_drop)) }
            .expect("a storage whose program was let go of is given again");
        assert_eq!(later.now_ns(), 40);
        assert_eq!(
            earlier.now_ns(),
            u64::MAX,
            "the earlier lease reads past every deadline"
        );
        assert!(later.lease > 1, "the later lease follows the earlier one");
        drop(later);
        assert_eq!(later_cells[1].load(Ordering::SeqCst), 1);
    }

    /// Memory given by its length is the program's again once its drop ran: what lay in it before is
    /// not read, so a time base is made in bytes of any pattern, one retired in them among them, and
    /// nothing is written of them from the drop on, whatever watched and waited on the time base.
    /// Turned red by an epoch read out of the memory, or by a retirement that touches the time base
    /// after the program's drop.
    #[test]
    fn memory_given_by_its_length_is_read_neither_before_the_time_base_nor_after_it() {
        const UNSET: u8 = 0xA5;
        /// The memory a time base lies in, which the program's drop fills over.
        struct Given {
            at: *mut u8,
            now_ns: AtomicU64,
            drops: AtomicUsize,
        }
        unsafe extern "C" fn read_given(context: *mut c_void) -> u64 {
            // SAFETY: the test's own context, alive while the time base reads it.
            unsafe { (*context.cast::<Given>()).now_ns.load(Ordering::SeqCst) }
        }
        unsafe extern "C" fn fill_over(context: *mut c_void) {
            // SAFETY: as above; the last hold went, so the memory is the program's to write.
            unsafe {
                let given = &*context.cast::<Given>();
                given.drops.fetch_add(1, Ordering::SeqCst);
                given.at.write_bytes(UNSET, TIME_BASE_LAYOUT.size());
            }
        }
        // SAFETY: a time base's layout has a size.
        let at = unsafe { std::alloc::alloc(TIME_BASE_LAYOUT) };
        let at = core::ptr::NonNull::new(at).expect("room for a time base");
        let given = Given {
            at: at.as_ptr(),
            now_ns: AtomicU64::new(7),
            drops: AtomicUsize::new(0),
        };
        let context = ptr::from_ref(&given).cast_mut().cast::<c_void>();
        // SAFETY: memory of the layout, whose bytes are any (here and each time below).
        unsafe { at.as_ptr().write_bytes(UNSET, TIME_BASE_LAYOUT.size()) };
        for round in 1..=2 {
            // SAFETY: the memory is the test's until the program's drop, and the context outlives
            // the hold.
            let hold = unsafe { over_calls_at(at, context, read_given, Some(fill_over)) };
            assert_eq!(hold.now_ns(), 7);
            let wakes = Arc::new(Wakes(AtomicUsize::new(0)));
            {
                let watch = pin!(TimeBaseWatch::new(&hold));
                watch.as_ref().watch(Arc::clone(&wakes).into());
                let mut wait = pin!(time_of(&hold).sleep_until(8));
                let waker = Waker::from(Arc::clone(&wakes));
                let mut cx = Context::from_waker(&waker);
                assert!(wait.as_mut().poll(&mut cx).is_pending());
                hold.advanced();
                assert_eq!(wakes.0.load(Ordering::SeqCst), 1, "the watch alone is due");
            }
            assert_eq!(given.drops.load(Ordering::SeqCst), round - 1);
            drop(hold);
            assert_eq!(given.drops.load(Ordering::SeqCst), round);
            // SAFETY: the test's memory, which the program's drop wrote whole.
            let left = unsafe { core::slice::from_raw_parts(at.as_ptr(), TIME_BASE_LAYOUT.size()) };
            assert!(left.iter().all(|byte| *byte == UNSET), "round {round}");
        }
        // SAFETY: allocated above with this layout, and no time base lies in it.
        unsafe { std::alloc::dealloc(at.as_ptr(), TIME_BASE_LAYOUT) };
    }

    /// A reference of an earlier lease, read after its last hold went and the time base was taken
    /// again, reads past every deadline and not the next program's time. Turned red by a reading
    /// that does not hold its lease to the epoch.
    #[test]
    fn a_reference_of_an_earlier_lease_does_not_read_the_next_programs_time() {
        // A base of the test's own, so no other test's hold lies in it between the two leases.
        let base: &'static TimeBase = Box::leak(Box::new(TimeBase::new()));
        let first = base.install(Program::of(Box::new(SetTime(Arc::new(AtomicU64::new(3))))));
        assert_eq!(read(base, first), 3);
        assert!(base.let_go(), "the install's hold was the last");
        let second = base.install(Program::of(Box::new(SetTime(Arc::new(AtomicU64::new(40))))));
        assert_ne!(first, second);
        assert_eq!(read(base, second), 40);
        assert_eq!(read(base, first), u64::MAX);
    }

    /// A Rust program's panic in its read unwinds out of the reading, as out of a Rust call, and the
    /// time base reads after it and lets the program go once. Turned red by a read call of the
    /// plain C ABI (`ReadCall`), out of which a panic aborts.
    #[cfg(panic = "unwind")]
    #[test]
    fn a_rust_programs_panic_unwinds_out_of_its_reading() {
        /// A program whose read panics at zero, and that counts how often it was let go of.
        struct PanicsAtZero(Arc<AtomicU64>, Arc<AtomicUsize>);

        impl ProgramTime for PanicsAtZero {
            fn now_ns(&self) -> u64 {
                let now = self.0.load(Ordering::SeqCst);
                assert_ne!(now, 0, "the program's read panics at zero");
                now
            }
        }

        impl Drop for PanicsAtZero {
            fn drop(&mut self) {
                self.1.fetch_add(1, Ordering::SeqCst);
            }
        }

        let now = Arc::new(AtomicU64::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        let hold = held(Box::new(PanicsAtZero(now.clone(), drops.clone())));
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hold.now_ns()));
        assert!(
            unwound.is_err(),
            "the program's panic came out of the reading"
        );
        now.store(6, Ordering::SeqCst);
        assert_eq!(hold.now_ns(), 6, "the time base reads after the panic");
        drop(hold);
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the program went once");
    }

    /// A reading with no hold standing, made after the last hold's drop returned, reads past every
    /// deadline and does not call the program. The program is of no size and counts its reads in a
    /// static, so a reading that reached it after it went touches no memory it had. Turned red by
    /// a reading that does not hold its lease to the epoch.
    #[test]
    fn a_reading_after_the_last_holds_drop_calls_no_program_and_is_past_every_deadline() {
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
        let lease = base.install(Program::of(Box::new(Counted)));
        assert_eq!(read(base, lease), 5, "CONTROL: the program is read");
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
        assert!(base.let_go(), "the install's hold was the last");
        assert_eq!(read(base, lease), u64::MAX);
        assert_eq!(
            CALLS.load(Ordering::SeqCst),
            1,
            "a reading after the last hold's drop called the program"
        );
    }

    /// The next lease's mark starts from zero: a program installed after a retirement reads its own
    /// time though the one before had read later. Turned red by a retirement that leaves the mark.
    #[test]
    fn a_retirement_starts_the_next_leases_mark_from_zero() {
        // A base of the test's own, as above.
        let base: &'static TimeBase = Box::leak(Box::new(TimeBase::new()));
        let first = base.install(Program::of(Box::new(SetTime(Arc::new(AtomicU64::new(
            9_000,
        ))))));
        assert_eq!(read(base, first), 9_000);
        assert!(base.let_go(), "the install's hold was the last");
        let second = base.install(Program::of(Box::new(SetTime(Arc::new(AtomicU64::new(
            100,
        ))))));
        assert_eq!(
            read(base, second),
            100,
            "the next lease read the mark of the one before"
        );
    }

    /// The readings of a lease and the drops of its holds under every schedule of their threads the
    /// model checker searches (`wz_host_sync::model`). Each reading thread keeps a hold of its own
    /// for its readings, as a thread that reads a session's clock keeps the engine that holds the
    /// time base. The programs are of no size, so a reading that reached one after it went touches
    /// no memory it had, and finds it gone by its static.
    #[cfg(all(feature = "model", feature = "threads"))]
    mod interleavings {
        use super::*;
        use std::cell::Cell;
        use wz_host_sync::atomic::AtomicBool;
        use wz_host_sync::model::{check_with, switch_point, Search};
        use wz_host_sync::spawn_fn;

        /// Whether the first program went: a modelled atomic, so the reading that loads it is a
        /// point another thread may run at, inside the program's read.
        static FIRST_GONE: AtomicBool = AtomicBool::new(false);

        /// The first program's time: a modelled atomic, so a move of it is a point a reading may
        /// run at.
        static FIRST_NOW: wz_host_sync::atomic::AtomicU64 =
            wz_host_sync::atomic::AtomicU64::new(9_000);

        /// A program that reads `FIRST_NOW` and fails a run that reads it after it went.
        struct First;

        impl ProgramTime for First {
            fn now_ns(&self) -> u64 {
                assert!(
                    !FIRST_GONE.load(Ordering::SeqCst),
                    "the first program was read after it was let go"
                );
                FIRST_NOW.load(Ordering::SeqCst)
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
            FIRST_NOW.store(9_000, Ordering::SeqCst);
            let base = Arc::new(TimeBase::new());
            let lease = base.install(Program::of(Box::new(First)));
            (base, lease)
        }

        /// A thread that takes a hold of `base` from the one the caller stands on, reads it
        /// `readings` times under `lease`, each reading no earlier than the one before, and lets
        /// its hold go.
        fn reader(base: &Arc<TimeBase>, lease: u64, readings: usize) -> wz_host_sync::Thread {
            base.hold_again();
            let base = Arc::clone(base);
            spawn_fn(move || {
                let mut last = 0;
                for _ in 0..readings {
                    // SAFETY: the thread's own hold stands for the reading.
                    let now = unsafe { base.now_ns(lease) };
                    assert_ne!(now, u64::MAX, "a reading under a hold found the lease over");
                    assert!(now >= last, "a reading went back from {last} to {now}");
                    last = now;
                }
                base.let_go();
            })
            .expect("a thread of the model")
        }

        /// Two threads in the wake section one at a time, the second waiting for the first to leave:
        /// none is in it beside another, and none waits forever, under every schedule of the enter,
        /// the wait and the leave. Turned red by a leave that reads the count of waiters before it
        /// frees the section (a wait it missed is never woken, which the search finds as threads
        /// that never end), or an enter that takes the section another thread is in.
        #[test]
        fn the_wake_section_holds_one_thread_and_wakes_the_one_that_waits() {
            let runs = check_with(Search::default(), || {
                let section = Arc::new(WakeSection::new());
                let inside = Arc::new(wz_host_sync::atomic::AtomicUsize::new(0));
                let enters = || {
                    let (section, inside) = (Arc::clone(&section), Arc::clone(&inside));
                    spawn_fn(move || {
                        let _in = section.enter();
                        assert_eq!(
                            inside.fetch_add(1, Ordering::SeqCst),
                            0,
                            "two threads in the section"
                        );
                        inside.fetch_sub(1, Ordering::SeqCst);
                    })
                    .expect("a thread of the model")
                };
                [enters(), enters()]
                    .into_iter()
                    .for_each(wz_host_sync::Thread::join);
            });
            assert!(runs > 1, "the search reached one schedule only");
        }

        /// The program's read goes only at the last hold's drop, whichever thread's that is, so a
        /// reading made under a hold never finds it gone. Turned red by a hold taken for a thread
        /// that is not counted (`TimeBase::hold_again`), which lets the program go while that
        /// thread still reads.
        #[test]
        fn no_retirement_comes_while_a_hold_stands() {
            let runs = check_with(Search::default(), || {
                let (base, lease) = first_installed();
                let readers = [reader(&base, lease, 1), reader(&base, lease, 1)];
                base.let_go();
                readers.into_iter().for_each(wz_host_sync::Thread::join);
                assert!(
                    FIRST_GONE.load(Ordering::SeqCst),
                    "CONTROL: the last hold let the program go"
                );
            });
            assert!(runs > 1, "the search reached one schedule only");
        }

        /// The readings of one thread never go back while the program's time goes back and on and
        /// another thread reads and raises the mark. Turned red by a reading that gives the
        /// program's time below the mark it loaded.
        #[test]
        fn the_readings_of_a_thread_never_go_back_while_another_raises_the_mark() {
            let runs = check_with(Search::default(), || {
                let (base, lease) = first_installed();
                let readers = [reader(&base, lease, 2), reader(&base, lease, 1)];
                FIRST_NOW.store(3_000, Ordering::SeqCst);
                FIRST_NOW.store(12_000, Ordering::SeqCst);
                readers.into_iter().for_each(wz_host_sync::Thread::join);
                base.let_go();
            });
            assert!(runs > 1, "the search reached one schedule only");
        }

        thread_local! {
            /// The readings left of the calling thread's script (`Scripted`).
            static SCRIPT: Cell<&'static [u64]> = const { Cell::new(&[]) };
        }

        /// A program whose reading on each thread is the next of that thread's script.
        struct Scripted;

        impl ProgramTime for Scripted {
            fn now_ns(&self) -> u64 {
                SCRIPT.with(|script| {
                    let (now, rest) = script.get().split_first().expect("a reading of the script");
                    script.set(rest);
                    *now
                })
            }
        }

        /// A reading that lost the raise of the mark to another thread's lower reading still leaves
        /// its own as the mark, so the thread's next reading, of a program gone back below both,
        /// gives no less. Turned red by a lost raise that gives the program's time and leaves the
        /// other's mark.
        #[test]
        fn a_reading_that_loses_the_raise_to_a_lower_one_still_raises_the_mark() {
            let runs = check_with(Search::default(), || {
                let base = Arc::new(TimeBase::new());
                let lease = base.install(Program::of(Box::new(Scripted)));
                let scripted = |script: &'static [u64]| {
                    base.hold_again();
                    let base = Arc::clone(&base);
                    spawn_fn(move || {
                        SCRIPT.with(|left| left.set(script));
                        let mut last = 0;
                        for _ in 0..script.len() {
                            // SAFETY: the thread's own hold stands for the reading.
                            let now = unsafe { base.now_ns(lease) };
                            assert!(now >= last, "a reading went back from {last} to {now}");
                            last = now;
                        }
                        base.let_go();
                    })
                    .expect("a thread of the model")
                };
                let readers = [scripted(&[9_000, 1_000]), scripted(&[3_000])];
                readers.into_iter().for_each(wz_host_sync::Thread::join);
                base.let_go();
            });
            assert!(runs > 1, "the search reached one schedule only");
        }

        /// A reading of the first lease raises no mark of the next lease, whichever thread's hold
        /// is the last; once the next program is installed, a reading of the first lease made after
        /// its last hold's drop reads the end of it and not the next program. Turned red by a
        /// retirement that leaves the mark, or a reading that does not hold its lease to the epoch.
        #[test]
        fn a_reading_of_one_lease_raises_no_mark_of_the_next() {
            let runs = check_with(Search::default(), || {
                let (base, first) = first_installed();
                let reading = reader(&base, first, 1);
                base.let_go();
                reading.join();
                let second = base.install(Program::of(Box::new(Second)));
                // SAFETY: the install's hold stands; the first lease's last drop returned (joined).
                let (next, earlier) = unsafe { (base.now_ns(second), base.now_ns(first)) };
                assert_eq!(next, 100, "the next lease read the mark of the one before");
                assert_eq!(earlier, u64::MAX);
                base.let_go();
            });
            assert!(runs > 1, "the search reached one schedule only");
        }

        /// A session that reads its clock and closes on one thread while the program drops its own
        /// hold on another: the session reads under the watch of its word, a hold, and lets the
        /// watch go after its last reading, as an engine lets go of its word after every other part
        /// of its state, so whichever drop is the last, no reading finds the program gone and the
        /// program's read goes once. Turned red by a watch that holds no time base, or a session
        /// that lets its word go before it reads.
        #[test]
        fn a_session_closing_while_the_program_drops_its_hold_reads_no_program_gone() {
            let runs = check_with(Search::default(), || {
                FIRST_GONE.store(false, Ordering::SeqCst);
                FIRST_NOW.store(9_000, Ordering::SeqCst);
                let program = held(Box::new(First));
                let word = TimeBaseWatch::new(&program);
                // SAFETY: the session's thread reads the reference only while its word, a hold,
                // stands, and the test's after both drops returned.
                let clock = unsafe { program.time() };
                let session = spawn_fn(move || {
                    assert_eq!(clock.now_ns(), 9_000);
                    drop(word);
                })
                .expect("a thread of the model");
                drop(program);
                session.join();
                assert!(
                    FIRST_GONE.load(Ordering::SeqCst),
                    "the last hold let the program go"
                );
                assert_eq!(clock.now_ns(), u64::MAX, "no hold remains");
            });
            assert!(runs > 1, "the search reached one schedule only");
        }

        /// A waker that logs its wake's beginning and its end, with a point between them where
        /// another thread may run.
        struct LogsItsWake(Arc<StdMutex<Vec<&'static str>>>);

        impl Wake for LogsItsWake {
            fn wake(self: Arc<Self>) {
                self.wake_by_ref();
            }

            fn wake_by_ref(self: &Arc<Self>) {
                self.0.lock().unwrap().push("wake began");
                switch_point();
                self.0.lock().unwrap().push("wake ended");
            }
        }

        /// The schedules of a thread that lets go of a watch's waker with `let_go` beside another
        /// thread's word, by where `let_go` returned.
        struct LetGo {
            /// After a wake of the waker that ended before it.
            after_a_wake: usize,
            /// Before a wake of the waker ended, begun or not.
            before_a_wake_ended: usize,
        }

        /// How `let_go` meets the wake of another thread's word. A watch it gives back is dropped
        /// once it is counted as returned.
        fn let_go_beside_a_wake(
            let_go: impl Fn(Pin<Box<TimeBaseWatch>>) -> Option<Pin<Box<TimeBaseWatch>>>
                + Copy
                + Send
                + Sync
                + 'static,
        ) -> LetGo {
            use core::sync::atomic::AtomicUsize;
            let counts = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
            let counted = Arc::clone(&counts);
            check_with(Search::default(), move || {
                let (_now, hold) = time_at(0);
                let log = Arc::new(StdMutex::new(Vec::new()));
                let watch = watching(&hold, Waker::from(Arc::new(LogsItsWake(log.clone()))));
                let teller = hold.clone();
                let waking = spawn_fn(move || teller.advanced()).expect("a thread of the model");
                let kept = let_go(watch);
                log.lock().unwrap().push("let go returned");
                waking.join();
                drop(kept);
                let logged = log.lock().unwrap();
                let at = |what| logged.iter().position(|line| *line == what);
                let returned = at("let go returned").expect("it returned");
                if let Some(ended) = at("wake ended") {
                    counted[usize::from(returned < ended)].fetch_add(1, Ordering::Relaxed);
                }
            });
            LetGo {
                after_a_wake: counts[0].load(Ordering::Relaxed),
                before_a_wake_ended: counts[1].load(Ordering::Relaxed),
            }
        }

        /// A watch dropped while another thread's word holds a clone of its waker returns only
        /// after that wake ended: no clone outlives the drop. CONTROL: some schedule of a thread
        /// that keeps the waker returns before the wake ended. Turned red by a drop that only
        /// unlinks the waker (`TimeBaseWatch`'s drop outside the section), or a clone taken before
        /// the section is entered.
        #[test]
        fn an_unwatch_returns_after_another_threads_wake_of_its_waker_ended() {
            let kept = let_go_beside_a_wake(Some);
            assert!(kept.before_a_wake_ended > 0, "CONTROL: the waker kept");
            let dropped = let_go_beside_a_wake(|watch| {
                drop(watch);
                None
            });
            assert!(dropped.after_a_wake > 0, "CONTROL: some schedule woke it");
            assert_eq!(
                dropped.before_a_wake_ended, 0,
                "the drop returned while another thread still woke its waker"
            );
        }

        /// A watch given another waker while another thread's word holds a clone of the one it had
        /// returns only after that wake ended, as a drop does. Turned red by a watch that replaces
        /// its waker without passing the wake section.
        #[test]
        fn a_watch_given_another_waker_returns_after_another_threads_wake_of_the_last_ended() {
            let replaced = let_go_beside_a_wake(|watch| {
                watch.as_ref().watch(wakes().1);
                Some(watch)
            });
            assert!(replaced.after_a_wake > 0, "CONTROL: some schedule woke it");
            assert_eq!(
                replaced.before_a_wake_ended, 0,
                "the waker replaced was still woken by another thread"
            );
        }
    }

    /// A watch dropped from inside its own wake, on the thread that wakes it, returns at once: the
    /// drop does not wait for its own thread's wake, which it would wait for forever. The watch is
    /// woken no more after. Turned red (the word never returns) by a wake section the thread in it
    /// cannot enter again.
    #[test]
    fn a_watch_dropped_from_inside_its_own_wake_returns_at_once() {
        let (_now, hold) = time_at(0);
        let [(_first, _), (own, dropped), (_third, _)] = three_watches(&hold);
        *dropped.once.lock().unwrap() = Some(Box::new(move || drop(own)));
        hold.advanced();
        assert_eq!(dropped.woken.load(Ordering::SeqCst), 1);
        assert!(
            dropped.once.lock().unwrap().is_none(),
            "the wake dropped its watch"
        );
        hold.advanced();
        assert_eq!(
            dropped.woken.load(Ordering::SeqCst),
            1,
            "a watch dropped in its wake is woken no more"
        );
    }

    /// A waker that runs what it was given once, at its first wake, and counts its wakes.
    struct Runs {
        once: StdMutex<Option<Box<dyn FnOnce() + Send>>>,
        woken: AtomicUsize,
    }

    impl Wake for Runs {
        fn wake(self: Arc<Self>) {
            self.woken.fetch_add(1, Ordering::SeqCst);
            let once = self.once.lock().unwrap().take();
            if let Some(once) = once {
                once();
            }
        }
    }

    /// Three watches of `hold`, first to last as a word wakes them, and the waker of each, which runs
    /// nothing until its `once` is set.
    fn three_watches(hold: &TimeBaseHold) -> [(Pin<Box<TimeBaseWatch>>, Arc<Runs>); 3] {
        let mut watches = [(); 3].map(|()| {
            let runs = Arc::new(Runs {
                once: StdMutex::new(None),
                woken: AtomicUsize::new(0),
            });
            (watching(hold, Waker::from(runs.clone())), runs)
        });
        // The watch linked last is woken first.
        watches.reverse();
        watches
    }

    /// A watch dropped from inside the wake of the one before it, the next the word would wake, is
    /// not woken, and the word goes on with the one after. CONTROL: the next word wakes the two that
    /// stand. Turned red by a word that keeps its place in the list to itself, which would read the
    /// watch dropped, or by an unlink that ends the word at the watch it takes out.
    #[test]
    fn a_watch_dropped_from_inside_anothers_wake_leaves_the_word_the_rest() {
        let (_now, hold) = time_at(0);
        let [(_first, first), (second, dropped), (_third, third)] = three_watches(&hold);
        *first.once.lock().unwrap() = Some(Box::new(move || drop(second)));
        hold.advanced();
        let woken = || [&first, &dropped, &third].map(|runs| runs.woken.load(Ordering::SeqCst));
        assert_eq!(woken(), [1, 0, 1]);
        hold.advanced();
        assert_eq!(woken(), [2, 0, 2], "CONTROL: the next word");
    }

    /// A word told from inside a wake wakes every watch, and the word it was told in then has none
    /// left to wake: each watch is woken by a word at least as late as the last told. CONTROL: a word
    /// told alone wakes each once. Turned red by a word that goes on from where the inner one left
    /// the list, which would never return, or by an inner word that wakes only what the outer left.
    #[test]
    fn a_word_told_from_inside_a_wake_wakes_every_watch() {
        let (_now, hold) = time_at(0);
        let [(_first, first), (_second, second), (_third, third)] = three_watches(&hold);
        let woken = || [&first, &second, &third].map(|runs| runs.woken.load(Ordering::SeqCst));
        hold.advanced();
        assert_eq!(woken(), [1, 1, 1], "CONTROL: a word alone");
        let again = hold.clone();
        *second.once.lock().unwrap() = Some(Box::new(move || again.advanced()));
        hold.advanced();
        assert_eq!(woken(), [3, 3, 2]);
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
        let hold = held(Box::new(SetTime(now.clone())));
        let time = time_of(&hold);
        assert_eq!(hold.now_ms32(), 1_234);
        assert_eq!(time.now_ms32(), Some(1_234));
        now.store(((1u64 << 32) + 7) * 1_000_000, Ordering::SeqCst);
        assert_eq!(hold.now_ms32(), 7);
        assert_eq!(time.now_ms32(), Some(7));
        drop(hold);
        assert_eq!(time.now_ms32(), None);
    }
}
