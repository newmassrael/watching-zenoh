// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The threads that hand out a session's deliveries now, and the callbacks each of them runs.
//!
//! A callback that steps its session again hands out nothing itself: the delivery it is inside of
//! goes on to hand out what the inner step queued, in order (`Deliveries::within`). A put or a
//! get of the session's own calls each subscriber or queryable it reaches at once, from inside that
//! entity's own callback too, as zenoh-pico does: a callback is called through a shared borrow and
//! is not marked here.
//!
//! It is asked on every delivery, so the case of one thread delivering, which is a read task's or a
//! program's that steps its session itself, is answered with the owner's word alone
//! ([`os::current_word`]): the thread that finds it free takes it for its delivery. The case of a
//! few is answered with atomics too: a thread that delivers
//! while another holds the word takes a place of its own beside it ([`PLACES`]), so a read team's
//! threads, each delivering its own messages at once, take no lock to deliver. A thread that finds
//! every place held is linked into a list under a lock, its link lying in its own frame for as long as it
//! delivers, so any number of threads deliver at once with nothing reserved for them and nothing
//! taken of the heap; the count of that list says, without its lock, whether there is anything in
//! it to look for. A set held per engine and keyed by thread is what a thread-local set keyed by
//! engine would be, without a thread-local, which an MCU kernel does not give a Rust image.
//!
//! A delivery in the owner's place is counted neither in nor out, whichever thread makes it: one a
//! record, as zenoh-pico's `_z_trigger_subscriptions_impl` makes its calls. The thread takes the
//! place before its first callback, and parks after the last by letting it go, then reads whether a
//! let-go is owed, and pays it where no other delivery is in flight. A deferral counts the let-go
//! owed before it reads that place, and the park lets it go before it reads what is owed, every
//! access sequentially consistent: either the deferral reads the delivery in flight and links the
//! let-go, which the park then reads owed and pays, or it reads the place free and runs the let-go
//! itself, on its own thread, no wait standing behind a read that blocks. A delivery made beside the
//! owner is counted, and the last one out pays as the park does. A wait for a let-go owed lasts as
//! long as the calls it was deferred under, as it does upstream
//! (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_undeclare_subscriber`). Every let-go is taken
//! out of the list under its lock and run with no lock held (`docs/formal/deliveries/Deliveries.tla`).
//!
//! A build of one thread (no `threads`) has one thread to know of: whether it delivers now is one
//! flag ([`OneThreadDeliveries`]), read and written with no read-modify-write and no lock.

#[cfg(feature = "threads")]
use core::cell::Cell;
#[cfg(feature = "threads")]
use core::mem::MaybeUninit;
use core::sync::atomic::Ordering;

#[cfg(feature = "threads")]
use core::ptr::addr_of_mut;

#[cfg(feature = "threads")]
use crate::atomic::portable::AtomicUsize;
use wz_capi_port::{DeferredLetGo, EngineDeliveries};
#[cfg(feature = "threads")]
use wz_platform::os;
#[cfg(feature = "threads")]
use wz_platform::sync::Lock;

#[allow(unused_imports)]
use crate::prelude::*;

/// What the owner's word holds while no thread holds it: no thread's word is 0.
#[cfg(feature = "threads")]
const NO_THREAD: usize = 0;

/// How many threads deliver beside the owner in places of their own, asked and taken with atomics
/// alone, before a thread is linked into the list under its lock: the read team's second thread,
/// and a program's thread that steps its session beside the team. A build without a team
/// (`read-team`) has one read task, beside which a thread delivers only for a call of the
/// program's own that reaches its own entities, seldom at once: it keeps no place, and such a
/// thread is linked into the list, so no delivery site walks places no thread takes.
#[cfg(feature = "threads")]
const PLACES: usize = if cfg!(feature = "read-team") { 2 } else { 0 };

// A place's index is kept in a byte (`Entry::Place`).
#[cfg(feature = "threads")]
const _: () = assert!(PLACES <= u8::MAX as usize);

/// The delivery of a build whose every call runs on the thread that steps the session.
#[cfg(not(feature = "threads"))]
pub(super) type Deliveries = OneThreadDeliveries;

/// Whether the one thread of the engine delivers now: what [`Deliveries`] is in a build of one
/// thread. An atomic flag read and written in two steps, so the engine stays `Sync` as the type
/// of threads leaves it, with no read-modify-write and no lock.
#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
pub(super) struct OneThreadDeliveries {
    /// [`IDLE`], [`DELIVERING`] or [`DELIVERED`].
    delivering: core::sync::atomic::AtomicU8,
    /// How the read under way was asked for: [`WHOLE`], [`ONE_UNIT`] or [`STEP`]. It lies here and not
    /// in the session, which it would make eight bytes larger.
    #[cfg(not(feature = "threads"))]
    asked: core::sync::atomic::AtomicU8,
    /// How many of the rows the pass of the next read of one unit comes to last
    /// (`Session::pass_past`). Beside `asked`, in what the pointer after them leaves free.
    #[cfg(all(not(feature = "threads"), any(feature = "listen", feature = "group")))]
    past: core::sync::atomic::AtomicU16,
    /// The let-goes deferred inside the delivery in flight, run where it returns.
    deferred: core::sync::atomic::AtomicPtr<DeferredLetGo>,
}

/// No delivery is in flight, and none ended since it was last asked
/// ([`OneThreadDeliveries::take_delivered`]).
#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
const IDLE: u8 = 0;
/// A delivery is in flight.
#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
const DELIVERING: u8 = 1;
/// None is, and one ended since it was last asked.
#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
const DELIVERED: u8 = 2;

/// The read under way takes what the links hold.
#[cfg(not(feature = "threads"))]
const WHOLE: u8 = 0;
/// It takes one unit of input, a link's batch or a datagram, and leaves what lies past it to the next
/// ([`OneThreadDeliveries::reading_one`]).
#[cfg(not(feature = "threads"))]
const ONE_UNIT: u8 = 1;
/// It takes what the links hold and is a step of the program's ([`OneThreadDeliveries::stepping`]).
#[cfg(all(not(feature = "threads"), wz_replies_wait))]
const STEP: u8 = 2;

#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
impl OneThreadDeliveries {
    pub(super) fn new() -> Self {
        Self {
            delivering: core::sync::atomic::AtomicU8::new(IDLE),
            #[cfg(not(feature = "threads"))]
            asked: core::sync::atomic::AtomicU8::new(WHOLE),
            #[cfg(all(not(feature = "threads"), any(feature = "listen", feature = "group")))]
            past: core::sync::atomic::AtomicU16::new(0),
            deferred: core::sync::atomic::AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// [`Self::new`], made in `at`, as the threads' form is made.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped.
    #[cfg(not(feature = "threads"))]
    pub(super) unsafe fn init_at(at: core::ptr::NonNull<Self>) {
        // SAFETY: the caller's.
        unsafe { at.as_ptr().write(Self::new()) };
    }

    /// Make `read`, which takes one unit of input where it is `single`. One made from a callback of
    /// another read takes nothing, and leaves that read's asking as it was.
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    pub(super) fn reading_one<R>(&self, single: bool, read: impl FnOnce() -> R) -> R {
        self.reading(if single { ONE_UNIT } else { WHOLE }, read)
    }

    /// Make `read`, a step of the program's (`Session::step_once`), whose callbacks wait for no room
    /// ([`Self::steps`]).
    #[cfg(all(not(feature = "threads"), wz_replies_wait))]
    #[inline(always)]
    pub(super) fn stepping<R>(&self, read: impl FnOnce() -> R) -> R {
        self.reading(STEP, read)
    }

    /// Make `read` as `asked` says it was asked for, the read it is made inside of left as it was.
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    fn reading<R>(&self, asked: u8, read: impl FnOnce() -> R) -> R {
        let outer = self.asked.load(Ordering::Relaxed);
        self.asked.store(asked, Ordering::Relaxed);
        let took = read();
        self.asked.store(outer, Ordering::Relaxed);
        took
    }

    /// Whether the read under way takes one unit of input ([`Self::reading_one`]).
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    pub(super) fn reads_one(&self) -> bool {
        self.asked.load(Ordering::Relaxed) == ONE_UNIT
    }

    /// Whether the read under way is a step of the program's ([`Self::stepping`]).
    #[cfg(all(not(feature = "threads"), wz_replies_wait))]
    pub(super) fn steps(&self) -> bool {
        self.asked.load(Ordering::Relaxed) == STEP
    }

    /// How many rows the next read of one unit comes to last ([`Self::leave_past`]).
    #[cfg(all(not(feature = "threads"), any(feature = "listen", feature = "group")))]
    pub(super) fn past(&self) -> usize {
        usize::from(self.past.load(Ordering::Relaxed))
    }

    /// Have the next read of one unit come to the first `rows` rows last, to none so where they are
    /// more than are counted.
    #[cfg(all(not(feature = "threads"), any(feature = "listen", feature = "group")))]
    pub(super) fn leave_past(&self, rows: usize) {
        self.past
            .store(u16::try_from(rows).unwrap_or(0), Ordering::Relaxed);
    }

    /// Let go of what `node` names once the delivery in flight has returned, or now with none in
    /// flight ([`wz_capi_port::SessionApi::defer_let_go`]).
    ///
    /// # Safety
    /// As that method's.
    pub(super) unsafe fn defer(&self, node: core::ptr::NonNull<DeferredLetGo>) {
        if self.delivering.load(Ordering::Relaxed) != DELIVERING {
            // SAFETY: the caller's; no delivery is in flight to reach it.
            unsafe { DeferredLetGo::run(node) };
            return;
        }
        // SAFETY: the caller's: the node stands until it runs.
        unsafe { node.as_ref() }.link(self.deferred.load(Ordering::Relaxed));
        self.deferred.store(node.as_ptr(), Ordering::Relaxed);
    }

    /// A let-go owed where every call runs on one thread: no wait joins it, so nothing is
    /// counted ([`Owing`]).
    #[cfg(all(not(feature = "threads"), wz_owed_let_go))]
    #[inline(always)]
    pub(super) fn owe(&self) -> Owing<'_> {
        Owing(core::marker::PhantomData)
    }

    /// Whether a let-go waits for the delivery in flight: one deferred and not yet run.
    #[cfg(all(not(feature = "threads"), wz_push_runs))]
    pub(super) fn owes(&self) -> bool {
        !self.deferred.load(Ordering::Relaxed).is_null()
    }

    /// Run `f` as a delivery, or inside the one already made, which a callback that steps its
    /// session again is.
    // One call of `f` for both, written into its caller as the threads' form is: a hand-out's loop
    // then lies in the frame that holds its calls, and one frame stands under the callback.
    #[inline(always)]
    pub(super) fn within<R>(&self, f: impl FnOnce() -> R) -> R {
        let outer = self.delivering.load(Ordering::Relaxed) != DELIVERING;
        self.delivering.store(DELIVERING, Ordering::Relaxed);
        let _delivering = outer.then(|| Delivering(self));
        f()
    }

    /// Whether a delivery ended since this was last asked: what the program was called with may have
    /// run for long.
    #[cfg(all(not(feature = "threads"), wz_keeps_between))]
    #[inline(always)]
    pub(super) fn take_delivered(&self) -> bool {
        let delivered = self.delivering.load(Ordering::Relaxed) == DELIVERED;
        if delivered {
            self.delivering.store(IDLE, Ordering::Relaxed);
        }
        delivered
    }

    /// [`Self::within`], as the threads' form names its rare deliveries apart.
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    pub(super) fn within_apart<R>(&self, f: impl FnOnce() -> R) -> R {
        self.within(f)
    }

    /// No list of other threads is kept, so none is ever taken.
    #[cfg(all(test, feature = "std", not(feature = "threads"), feature = "push"))]
    pub(super) fn others_taken(&self) -> usize {
        0
    }
}

/// The one load of [`EngineDeliveries::delivers_here`], asked as the threads' form is asked for a
/// thread's word its caller read ([`Deliveries::delivers_as`]), so the session's send path is one
/// for both: the one thread is every caller.
#[cfg(not(feature = "threads"))]
impl OneThreadDeliveries {
    #[inline(always)]
    pub(super) fn delivers_as(&self, _me: usize) -> bool {
        self.delivering.load(Ordering::Relaxed) == DELIVERING
    }
}

/// Whether the one thread delivers now: a callback of the session may run below on its stack.
#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
impl EngineDeliveries for OneThreadDeliveries {
    fn delivers_here(&self) -> bool {
        self.delivering.load(Ordering::Relaxed) == DELIVERING
    }
}

/// A let-go owed in a build of one thread, which counts nothing: held where the threads' form
/// is, so the engine's code is one for both.
#[cfg(all(not(feature = "threads"), wz_owed_let_go))]
#[must_use = "a let-go owed is paid as this drops, after what it owes for"]
pub(super) struct Owing<'a>(core::marker::PhantomData<&'a OneThreadDeliveries>);

/// The delivery of the one thread, ended as it drops, so a callback that unwinds ends it too.
#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
struct Delivering<'a>(&'a OneThreadDeliveries);

#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
impl Drop for Delivering<'_> {
    fn drop(&mut self) {
        self.0.delivering.store(DELIVERED, Ordering::Relaxed);
        let head = self
            .0
            .deferred
            .swap(core::ptr::null_mut(), Ordering::Relaxed);
        // SAFETY: each was deferred inside the delivery that ends here, and stands until it runs.
        unsafe { run_deferred(head) };
    }
}

/// Run every let-go of the list that begins at `head`, each once, its successor read before it
/// runs, as it may free the memory it lies in.
///
/// # Safety
/// Each node of the list stands until it runs and was deferred once.
unsafe fn run_deferred(mut head: *mut DeferredLetGo) -> usize {
    let mut ran: usize = 0;
    while let Some(node) = core::ptr::NonNull::new(head) {
        // SAFETY: the caller's: the node stands until it runs.
        head = unsafe { node.as_ref() }.next();
        // SAFETY: the caller's: once, now that the deliveries it was deferred under have ended.
        unsafe { DeferredLetGo::run(node) };
        ran = ran.saturating_add(1);
    }
    ran
}

/// The threads delivering for one engine.
#[cfg(feature = "threads")]
pub(super) struct Deliveries {
    /// The word of the thread that delivers with the owner's place, or [`NO_THREAD`]. Its
    /// delivery is not counted in `active`, so the place is read beside that count wherever a
    /// let-go asks whether a delivery is in flight.
    owner: AtomicUsize,
    /// The words of the threads delivering beside the owner in a place of their own, or
    /// [`NO_THREAD`] for a place free.
    places: [AtomicUsize; PLACES],
    /// How many threads `others` holds: each thread counts itself in after it is linked and out
    /// before it is taken out, so a thread in the list always reads its own count in it.
    beside: AtomicUsize,
    /// The threads delivering beside the owner.
    others: Lock<Others>,
    /// How many threads deliver beside the owner now, counted in as such a delivery begins and out
    /// as it ends: the last one out runs the let-goes deferred meanwhile, where the owner's place
    /// is free.
    active: AtomicUsize,
    /// The let-goes deferred while a delivery was in flight ([`Self::defer`]).
    deferred: Lock<Deferred>,
    /// The let-goes owed and not yet run, which a join of them waits for ([`Self::owes`]): each
    /// one deferred, counted in as its deferral begins, and each one owed ([`Self::owe`]). The
    /// end of a delivery that reads none owed takes no lock ([`Self::leave`]).
    owed: AtomicUsize,
    /// Told each time something a wait of the session's calls waits on has been let go of outside
    /// the session's lock ([`Self::wait_let_go`]): a periodic job its runner let go of, or a row
    /// of the session's tables whose last call ended, taken out and dropped.
    let_go: LetGoNotice,
    /// How often `others` was taken, which the tests of the cost of one sample count.
    #[cfg(all(test, feature = "std"))]
    others_taken: core::sync::atomic::AtomicUsize,
    /// How often `deferred` was taken, as `others_taken` counts `others`.
    #[cfg(all(test, feature = "std"))]
    deferred_taken: core::sync::atomic::AtomicUsize,
}

/// A thread delivering beside the owner: its link in [`Deliveries::others`], which lies in the
/// thread's frame of `Deliveries::within` and is taken out of the list before that frame ends.
#[cfg(feature = "threads")]
struct Beside {
    /// The thread's word, written before the link is put in the list.
    word: Cell<usize>,
    /// The next thread of the list, null for none; written only under the list's lock.
    next: Cell<*const Beside>,
}

/// The first thread of the list of those delivering beside the owner, null for none.
#[cfg(feature = "threads")]
struct Others(*const Beside);

/// What a wait for something let go of outside the session's lock waits on: a gate the waiter
/// asks under, and the condition it is told by.
#[cfg(feature = "threads")]
struct LetGoNotice {
    gate: os::Mutex<()>,
    told: os::Condvar,
    /// How many waits wait now: read before a let-go paid off tells them, so one that no wait
    /// waits on, a get's call, takes no lock ([`Deliveries::paid`]).
    waiting: AtomicUsize,
}

/// The first let-go deferred while a delivery was in flight, null for none.
#[cfg(feature = "threads")]
struct Deferred(*mut DeferredLetGo);

// SAFETY: the nodes are reached only under the lock that holds this head, and each stands until
// it runs ([`Deliveries::defer`]).
#[cfg(feature = "threads")]
unsafe impl Send for Deferred {}

// SAFETY: the links are reached only under the lock that holds this head, and each stands in its
// thread's frame for as long as it is linked (`Beside`), so whichever thread holds the lock reads
// and writes links that stand, one thread at a time.
#[cfg(feature = "threads")]
unsafe impl Send for Others {}

#[cfg(feature = "threads")]
impl Deliveries {
    /// The deliveries of an engine no thread delivers for yet, made in `at`, the let-go notice's
    /// lock and condition variable made where they stay: a kernel's objects are not moved once
    /// made, so neither is built by value.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The deliveries are not moved from `at` until they are dropped there.
    pub(super) unsafe fn init_at(at: core::ptr::NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            addr_of_mut!((*at).owner).write(AtomicUsize::new(NO_THREAD));
            addr_of_mut!((*at).places).write([const { AtomicUsize::new(NO_THREAD) }; PLACES]);
            addr_of_mut!((*at).beside).write(AtomicUsize::new(0));
            addr_of_mut!((*at).others).write(Lock::new(Others(core::ptr::null())));
            addr_of_mut!((*at).active).write(AtomicUsize::new(0));
            addr_of_mut!((*at).deferred).write(Lock::new(Deferred(core::ptr::null_mut())));
            addr_of_mut!((*at).owed).write(AtomicUsize::new(0));
            addr_of_mut!((*at).let_go.waiting).write(AtomicUsize::new(0));
            os::mutex_in(
                core::ptr::NonNull::new_unchecked(addr_of_mut!((*at).let_go.gate)),
                |gate| gate.write(()),
            );
            os::condvar_in(core::ptr::NonNull::new_unchecked(addr_of_mut!(
                (*at).let_go.told
            )));
            #[cfg(all(test, feature = "std"))]
            addr_of_mut!((*at).others_taken).write(core::sync::atomic::AtomicUsize::new(0));
            #[cfg(all(test, feature = "std"))]
            addr_of_mut!((*at).deferred_taken).write(core::sync::atomic::AtomicUsize::new(0));
        }
    }

    /// Deliveries made in a box of their own, for a test.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn boxed() -> alloc::boxed::Box<Self> {
        let mut place = alloc::boxed::Box::<Self>::new_uninit();
        // SAFETY: the box's place is valid and aligned for a `Self`, and stays where it is.
        unsafe { Self::init_at(core::ptr::NonNull::from(&mut *place).cast::<Self>()) };
        // SAFETY: `init_at` wrote every field.
        unsafe { place.assume_init() }
    }

    /// Run `f` as a delivery of this thread's: the hand-out of a read's record to its callbacks, a
    /// periodic job's run, whatever calls the program with no lock held. With the owner's place free
    /// the thread takes it before `f` and parks after it by letting it go, then reads what is owed:
    /// no count in or out, and no call out of line where nothing is owed. Beside another thread's in
    /// the owner's place, it is counted and holds a free place for as long as `f` runs, or, finding
    /// none, is linked into the list by a link in this frame. A thread that delivers for the engine
    /// already leaves what it would hand out to the delivery it is inside of.
    #[inline(always)]
    pub(super) fn within<R>(&self, f: impl FnOnce() -> R) -> R {
        // Written only where the thread is linked: the sites write nothing of it.
        let link = MaybeUninit::<Beside>::uninit();
        let word = os::current_word();
        let entry = (!self.take_place(word)).then(|| self.enter(word, &link));
        let _entered = Entered {
            set: self,
            entry,
            link: &link,
        };
        f()
    }

    /// [`Self::within`] of what runs rarely, a let-go or a drop and no record's hand-out: its entry
    /// and its end are one call each, where the hand-outs of the records keep both in line.
    #[inline(always)]
    pub(super) fn within_apart<R>(&self, f: impl FnOnce() -> R) -> R {
        let link = MaybeUninit::<Beside>::uninit();
        let _entered = EnteredApart {
            set: self,
            entry: self.enter_apart(&link),
            link: &link,
        };
        f()
    }

    /// The entry of [`Self::within_apart`]: `None` for the owner's place.
    #[inline(never)]
    fn enter_apart(&self, link: &MaybeUninit<Beside>) -> Option<Entry> {
        let word = os::current_word();
        (!self.take_place(word)).then(|| self.enter(word, link))
    }

    /// End the delivery `entry` entered: one in the owner's place, `None`, parked; any other left.
    #[inline(always)]
    fn end(&self, entry: Option<Entry>, link: &MaybeUninit<Beside>) {
        match entry {
            None => self.park(),
            Some(entry) => self.leave(entry, link),
        }
    }

    /// The end of [`Self::within_apart`].
    #[inline(never)]
    fn end_apart(&self, entry: Option<Entry>, link: &MaybeUninit<Beside>) {
        self.end(entry, link);
    }

    /// Take the owner's place for the thread of `word`, uncounted, before its first callback:
    /// whether it was free. A deferral that reads the place held after this links its let-go for the
    /// park to pay, and one that read it free before ran its let-go already, which the delivery then
    /// cannot reach. A thread that delivers beside the owner already may find the place free: it
    /// holds it for what it hands out inside its own delivery, whose count keeps what is deferred
    /// meanwhile.
    #[inline(always)]
    fn take_place(&self, word: usize) -> bool {
        self.owner
            .compare_exchange(NO_THREAD, word, Ordering::SeqCst, Ordering::Relaxed)
            .is_ok()
    }

    /// Park after the delivery in the owner's place: the place let go of, then what is owed read
    /// after it, as a deferral counts itself owed before it reads the place (`Self::defer`), so
    /// either this reads the let-go owed and pays it, or the deferral read the place free and ran
    /// it.
    #[inline(always)]
    fn park(&self) {
        self.owner.store(NO_THREAD, Ordering::SeqCst);
        if self.owes() {
            self.pay_owed();
        }
    }

    /// Whether no delivery is in flight: none counted in beside the owner, and the owner's place
    /// free. Read under the list of the let-goes deferred, after the reader counted what it
    /// owes or itself out.
    pub(super) fn none_in_flight(&self) -> bool {
        self.active.load(Ordering::SeqCst) == 0 && self.owner.load(Ordering::SeqCst) == NO_THREAD
    }

    /// Run the let-goes deferred where no delivery is in flight, taken out of the list under its
    /// lock and run with none held; where one is, its own end runs them. They run as a delivery of
    /// this thread's, as each may drop a callback of the program's: what it asks of the session there
    /// waits for no let-go, its own among them.
    #[cold]
    #[inline(never)]
    fn pay_owed(&self) {
        let head = self.with_deferred(|deferred| {
            if self.none_in_flight() {
                core::mem::replace(&mut deferred.0, core::ptr::null_mut())
            } else {
                core::ptr::null_mut()
            }
        });
        if head.is_null() {
            return;
        }
        self.within_apart(|| {
            // SAFETY: each was deferred while a delivery was in flight, and none that could reach it
            // is now, a delivery begun since reaching only what the tables hold still; each stands
            // until it runs.
            let ran = unsafe { run_deferred(head) };
            // Paid before this delivery ends, which reads what is owed as it does.
            self.paid(ran);
        });
    }

    /// Enter a delivery of the thread of `word`, which found the owner's place held:
    /// [`Entry::Inside`] where it delivers already; else counted in, and holding a place beside the
    /// owner, or `link` in the list, written as it is linked.
    #[cold]
    #[inline(never)]
    fn enter(&self, word: usize, link: &MaybeUninit<Beside>) -> Entry {
        if self.delivers(word) {
            return Entry::Inside;
        }
        // Counted out after a place or the link is let go of (`Self::leave`), so the deferred
        // let-goes run once this thread delivers no more.
        self.active.fetch_add(1, Ordering::SeqCst);
        for (at, place) in (0..).zip(&self.places) {
            if place
                .compare_exchange(NO_THREAD, word, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                return Entry::Place(at);
            }
        }
        self.link(word, link);
        Entry::Linked
    }

    /// Link `word` into the list by `link`, written here, which stands in its thread's frame until
    /// [`Self::unlink`] took it out.
    fn link(&self, word: usize, link: &MaybeUninit<Beside>) {
        let at = link.as_ptr();
        self.with_others(|others| {
            // SAFETY: every byte of a `Beside` lies in a `Cell`, so the place a shared borrow of the
            // caller's frame names may be written through it; nothing reads it before this write,
            // and it stands until the caller's frame ends, after the link is taken out
            // (`Entered`, `Dropping`).
            unsafe {
                at.cast_mut().write(Beside {
                    word: Cell::new(word),
                    next: Cell::new(others.0),
                });
            }
            others.0 = at;
        });
        self.beside.fetch_add(1, Ordering::AcqRel);
    }

    /// Run `f`, which drops what an undeclaration of this thread's took out of the session's tables,
    /// the thread linked meanwhile as one inside such a drop ([`Self::drops_here`]). It delivers no
    /// more for it: an undeclaration the program makes in `f` waits for the calls of its row.
    pub(super) fn dropping<R>(&self, f: impl FnOnce() -> R) -> R {
        let link = MaybeUninit::<Beside>::uninit();
        self.link(dropping_word(os::current_word()), &link);
        let _dropping = Dropping {
            set: self,
            link: &link,
        };
        f()
    }

    /// Whether this thread is inside the drop of what an undeclaration of its own took out
    /// ([`Self::dropping`]): a wait for the drops under way made there would wait for that one, and
    /// two threads each inside such a drop would wait for each other.
    pub(super) fn drops_here(&self) -> bool {
        self.beside.load(Ordering::Acquire) != 0
            && self.is_beside(dropping_word(os::current_word()))
    }

    /// Run `run` inside a delivery this thread makes with the owner's place, as another thread of the
    /// program's would beside it: the delivery is meanwhile the one of a thread that is not this one.
    #[cfg(all(
        test,
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "std",
        feature = "threads"
    ))]
    pub(super) fn beside_own<R>(&self, run: impl FnOnce() -> R) -> R {
        /// The word of no thread that runs, and of no drop of one's ([`dropping_word`]).
        const ANOTHER: usize = usize::MAX >> 1;
        let me = os::current_word();
        self.owner
            .compare_exchange(me, ANOTHER, Ordering::AcqRel, Ordering::Acquire)
            .expect("this thread delivers with the owner's place");
        let ran = run();
        self.owner.store(me, Ordering::Release);
        ran
    }

    /// Leave the delivery `entry` entered, `link` its link where it was linked: what it held let
    /// go of, then counted out; the last one out runs the let-goes deferred meanwhile, with no
    /// lock held.
    #[inline(never)]
    fn leave(&self, entry: Entry, link: &MaybeUninit<Beside>) {
        match entry {
            Entry::Inside => return,
            Entry::Place(at) => {
                if let Some(place) = self.places.get(usize::from(at)) {
                    place.store(NO_THREAD, Ordering::Release);
                }
            }
            // SAFETY: a thread linked wrote its link as it was linked (`Self::enter`).
            Entry::Linked => self.unlink(unsafe { link.assume_init_ref() }),
        }
        if self.active.fetch_sub(1, Ordering::SeqCst) != 1 {
            return;
        }
        // Read after the count went to none: a deferral counts itself owed before it reads that
        // count (`Deliveries::defer`), so one this reads as none owed runs its let-go itself.
        if self.owes() {
            self.pay_owed();
        }
    }

    /// Take `link` out of the list of those beside the owner, counted out first.
    fn unlink(&self, link: &Beside) {
        self.beside.fetch_sub(1, Ordering::AcqRel);
        let gone = core::ptr::from_ref(link);
        self.with_others(|others| {
            // Read under the lock: a thread taken out after this one in the list rewrites this
            // link's `next` under it, so a `next` read before would relink a link already gone.
            let after = link.next.get();
            if others.0 == gone {
                others.0 = after;
                return;
            }
            let mut at = others.0;
            while !at.is_null() {
                // SAFETY: a link in the list stands until its own thread takes it out, under this
                // lock (`Others`).
                let link = unsafe { &*at };
                if link.next.get() == gone {
                    link.next.set(after);
                    return;
                }
                at = link.next.get();
            }
        });
    }
    /// [`EngineDeliveries::delivers_here`] inlined, for the thread of `me`, the word its caller
    /// read: the session's send path asks it on every put with the seat (`Session::reads_here`), and
    /// a read as it begins (`Session::read_direct`), where a call out of line and a second read of
    /// the word would cost each. Every other asker, a wait or a door, calls the one body out of line.
    #[inline(always)]
    pub(super) fn delivers_as(&self, me: usize) -> bool {
        self.delivers(me)
    }

    /// Whether the calling thread, `word` its own, delivers for the engine now.
    fn delivers(&self, word: usize) -> bool {
        // Every delivery but the owner's is counted in from before it holds a place until after, so
        // its own thread reads the count above zero.
        self.owner.load(Ordering::Acquire) == word
            || (self.active.load(Ordering::Acquire) != 0 && self.is_beside(word))
    }

    /// Whether the thread of `word` delivers beside the owner: in a place, or linked in the list
    /// of those past the places.
    // Out of line, as the list's link and its unlink are: each delivery site and each read of
    // whether this thread delivers inlined the walk of the places, the list's lock and its walk.
    #[cold]
    #[inline(never)]
    fn is_beside(&self, word: usize) -> bool {
        let placed = self
            .places
            .iter()
            .any(|place| place.load(Ordering::Acquire) == word);
        if placed || self.beside.load(Ordering::Acquire) == 0 {
            return placed;
        }
        self.with_others(|others| {
            let mut at = others.0;
            while !at.is_null() {
                // SAFETY: a link in the list stands until its own thread takes it out, under this
                // lock (`Others`).
                let link = unsafe { &*at };
                if link.word.get() == word {
                    return true;
                }
                at = link.next.get();
            }
            false
        })
    }

    /// Let go of what `node` names once every delivery in flight has returned, or now with none
    /// in flight ([`wz_capi_port::SessionApi::defer_let_go`]). Read under the list's lock, none
    /// in flight (`Self::none_in_flight`) means none can still reach the node: a delivery that
    /// begins after it reaches only what its tables still hold.
    ///
    /// # Safety
    /// As that method's.
    pub(super) unsafe fn defer(&self, node: core::ptr::NonNull<DeferredLetGo>) {
        // Owed from here until it ran, counted before the deliveries in flight are read: the last
        // delivery out beside the owner, and the owner as it parks, read what is owed after they
        // went, so either one reads this and takes the list, or this reads none in flight and runs it
        // at once.
        self.owed.fetch_add(1, Ordering::SeqCst);
        let now = self.with_deferred(|deferred| {
            if self.none_in_flight() {
                return true;
            }
            // SAFETY: the caller's: the node stands until it runs.
            unsafe { node.as_ref() }.link(deferred.0);
            deferred.0 = node.as_ptr();
            false
        });
        if now {
            // As a delivery, as the end of one runs it (`Self::pay_owed`).
            self.within(|| {
                // SAFETY: the caller's; no delivery is in flight to reach it.
                unsafe { DeferredLetGo::run(node) };
                self.paid(1);
            });
        }
    }

    /// Wait, with no lock of the session held, while `held` answers `true`: asked again each time
    /// something is let go of ([`Self::tell_let_go`]). `held` is asked with this wait's gate
    /// held, which a teller takes only after the lock `held` reads under, so no telling is missed
    /// between an answer and the wait.
    pub(super) fn wait_let_go(&self, mut held: impl FnMut() -> bool) {
        // Counted in before `held` is first asked, so a let-go paid off after that reads a wait.
        self.let_go.waiting.fetch_add(1, Ordering::SeqCst);
        let mut gate = self.let_go.gate.lock();
        while held() {
            gate = self.let_go.told.wait(gate);
        }
        drop(gate);
        self.let_go.waiting.fetch_sub(1, Ordering::SeqCst);
    }

    /// Count a let-go owed until what this hands back is dropped: taken under the session's lock
    /// where a row leaves its tables with a call of it, or its drop, still to come with no lock
    /// held, and dropped after that, so a join that reads the tables after finds it owed
    /// ([`Self::owes`]).
    #[cfg(wz_owed_let_go)]
    pub(super) fn owe(&self) -> Owing<'_> {
        self.owed.fetch_add(1, Ordering::SeqCst);
        Owing(self)
    }

    /// Whether no thread delivers for the session and no let-go of it is owed, read by a thread
    /// that delivers none.
    pub(super) fn at_rest(&self) -> bool {
        self.none_in_flight() && !self.owes()
    }

    /// Whether a let-go is owed: one deferred and not yet run, or one counted by `Self::owe`
    /// and not yet paid. What a join of the session's let-goes waits on, by [`Self::wait_let_go`].
    pub(super) fn owes(&self) -> bool {
        self.owed.load(Ordering::SeqCst) != 0
    }

    /// `ran` let-goes owed have run. The waits are told once none is owed, which is all they
    /// read, and only when one waits: read after the count, as a wait counts itself in before it
    /// reads the count, so no wait misses the last one.
    fn paid(&self, ran: usize) {
        if ran == 0 {
            return;
        }
        if self.owed.fetch_sub(ran, Ordering::SeqCst) == ran
            && self.let_go.waiting.load(Ordering::SeqCst) != 0
        {
            self.tell_let_go();
        }
    }

    /// Something a wait may be waiting on has been let go of, with no lock of the session held.
    // Out of line: each place a row or a job is let go of inlined the gate's lock and the wake.
    #[inline(never)]
    pub(super) fn tell_let_go(&self) {
        let _gate = self.let_go.gate.lock();
        self.let_go.told.notify_all();
    }

    /// The let-goes deferred, held for `f`.
    fn with_deferred<R>(&self, f: impl FnOnce(&mut Deferred) -> R) -> R {
        #[cfg(all(test, feature = "std"))]
        self.deferred_taken.fetch_add(1, Ordering::Relaxed);
        self.deferred.with(f)
    }

    /// How often the list of the let-goes deferred was taken since the engine was made.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn deferred_taken(&self) -> usize {
        self.deferred_taken.load(Ordering::Relaxed)
    }

    /// The threads beside the owner, held for `f`.
    fn with_others<R>(&self, f: impl FnOnce(&mut Others) -> R) -> R {
        #[cfg(all(test, feature = "std"))]
        self.others_taken.fetch_add(1, Ordering::Relaxed);
        self.others.with(f)
    }

    /// How often the list of the threads beside the owner was taken since the engine was made.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn others_taken(&self) -> usize {
        self.others_taken.load(Ordering::Relaxed)
    }
}

/// Whether this thread delivers for the engine now: a callback of the session may run below on its
/// stack, so nothing here waits for a call to end.
#[cfg(feature = "threads")]
impl EngineDeliveries for Deliveries {
    // Out of line: every wait of the session's and every door asks it, and each inlined the
    // thread's word and the reads of the places; the send path asks the inlined body.
    #[inline(never)]
    fn delivers_here(&self) -> bool {
        self.delivers(os::current_word())
    }
}

/// A let-go owed ([`Deliveries::owe`]), paid as it drops.
#[cfg(all(feature = "threads", wz_owed_let_go))]
#[must_use = "a let-go owed is paid as this drops, after what it owes for"]
pub(super) struct Owing<'a>(&'a Deliveries);

#[cfg(all(feature = "threads", wz_owed_let_go))]
impl Drop for Owing<'_> {
    fn drop(&mut self) {
        self.0.paid(1);
    }
}

/// How a thread entered its delivery ([`Deliveries::enter`]).
#[cfg(feature = "threads")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// The thread delivers already: this entry holds nothing.
    Inside,
    /// It holds the place beside the owner at this index: a byte, so an entry is one word
    /// wherever a delivery site keeps it.
    Place(u8),
    /// It is linked into the list of those beside the owner.
    Linked,
}

/// A delivery of this thread's (`Deliveries::within`), ended as it drops, so a callback that
/// unwinds ends it too, before the frame its link lies in ends: one in the owner's place, `None`,
/// parked; any other entry left.
#[cfg(feature = "threads")]
struct Entered<'a> {
    set: &'a Deliveries,
    entry: Option<Entry>,
    link: &'a MaybeUninit<Beside>,
}

#[cfg(feature = "threads")]
impl Drop for Entered<'_> {
    fn drop(&mut self) {
        self.set.end(self.entry, self.link);
    }
}

/// [`Entered`] of a delivery whose entry and end are calls (`Deliveries::within_apart`).
#[cfg(feature = "threads")]
struct EnteredApart<'a> {
    set: &'a Deliveries,
    entry: Option<Entry>,
    link: &'a MaybeUninit<Beside>,
}

#[cfg(feature = "threads")]
impl Drop for EnteredApart<'_> {
    fn drop(&mut self) {
        self.set.end_apart(self.entry, self.link);
    }
}

/// The word a thread of `word` is linked by while it drops what an undeclaration took out
/// ([`Deliveries::dropping`]): no thread's own word, each of which is the address of an aligned
/// place or the system's small or even number of a thread, so no read of who delivers finds it.
#[cfg(feature = "threads")]
const fn dropping_word(word: usize) -> usize {
    !word
}

/// The drop of what an undeclaration of this thread's took out (`Deliveries::dropping`), its link
/// taken out as this drops, so a drop of the program's that unwinds takes it out too.
#[cfg(feature = "threads")]
struct Dropping<'a> {
    set: &'a Deliveries,
    link: &'a MaybeUninit<Beside>,
}

#[cfg(feature = "threads")]
impl Drop for Dropping<'_> {
    fn drop(&mut self) {
        // SAFETY: written as it was linked (`Deliveries::dropping`), before this was made.
        self.set.unlink(unsafe { self.link.assume_init_ref() });
    }
}

/// The scenario both forms of the deliveries answer alike.
#[cfg(all(test, feature = "std"))]
mod both_forms {
    use super::*;

    /// What a test asks of either form.
    trait Delivers {
        fn enter(&self, f: &mut dyn FnMut());
        fn here(&self) -> bool;
        /// # Safety
        /// As [`wz_capi_port::SessionApi::defer_let_go`]'s.
        unsafe fn defer_node(&self, node: core::ptr::NonNull<DeferredLetGo>);
    }

    impl Delivers for OneThreadDeliveries {
        fn enter(&self, f: &mut dyn FnMut()) {
            self.within(f);
        }

        fn here(&self) -> bool {
            self.delivers_here()
        }

        unsafe fn defer_node(&self, node: core::ptr::NonNull<DeferredLetGo>) {
            // SAFETY: the caller's.
            unsafe { self.defer(node) };
        }
    }

    #[cfg(feature = "threads")]
    impl Delivers for Deliveries {
        fn enter(&self, f: &mut dyn FnMut()) {
            self.within(f);
        }

        fn here(&self) -> bool {
            self.delivers_here()
        }

        unsafe fn defer_node(&self, node: core::ptr::NonNull<DeferredLetGo>) {
            // SAFETY: the caller's.
            unsafe { self.defer(node) };
        }
    }

    /// The let-go a test defers: one more run counted in the counter at `at`.
    unsafe fn count_run(at: *mut core::ffi::c_void) {
        // SAFETY: the test's counter, which outlives the node.
        unsafe { &*at.cast::<core::sync::atomic::AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    /// A let-go deferred from inside a callback runs where the delivery returns and not before,
    /// once; one deferred with no delivery in flight runs at once.
    fn a_let_go_deferred_inside_a_delivery_runs_after_it(set: &dyn Delivers) {
        let runs = core::sync::atomic::AtomicUsize::new(0);
        let at = core::ptr::from_ref(&runs)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        // SAFETY: `count_run` only counts, from any thread, and `runs` outlives both nodes.
        let (inside, outside) = unsafe {
            (
                DeferredLetGo::new(count_run, at),
                DeferredLetGo::new(count_run, at),
            )
        };
        set.enter(&mut || {
            // SAFETY: the node stands, unmoved, until the delivery's end runs it.
            unsafe { set.defer_node(core::ptr::NonNull::from(&inside)) };
            assert_eq!(runs.load(Ordering::SeqCst), 0, "not inside the callback");
        });
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "once, where the delivery returned"
        );
        // SAFETY: as above, run before this returns.
        unsafe { set.defer_node(core::ptr::NonNull::from(&outside)) };
        assert_eq!(
            runs.load(Ordering::SeqCst),
            2,
            "at once with no delivery in flight"
        );
    }

    #[test]
    fn the_one_thread_form_runs_a_deferred_let_go_where_the_delivery_returns() {
        a_let_go_deferred_inside_a_delivery_runs_after_it(&OneThreadDeliveries::new());
    }

    #[cfg(feature = "threads")]
    #[test]
    fn the_threads_form_runs_a_deferred_let_go_where_the_delivery_returns() {
        a_let_go_deferred_inside_a_delivery_runs_after_it(&*Deliveries::boxed());
    }

    /// A delivery is entered once on the thread: one made inside it (a callback that steps its
    /// session again) ends nothing of it, the thread is known to deliver only while it does, and
    /// one ended by a callback that unwinds is ended all the same.
    fn one_delivery_at_a_time_on_the_thread(set: &dyn Delivers) {
        assert!(!set.here(), "no delivery before the first");
        set.enter(&mut || {
            assert!(set.here(), "the thread is known to deliver");
            set.enter(&mut || assert!(set.here(), "and inside a delivery it makes there"));
            assert!(set.here(), "the inner delivery ended nothing of the outer");
        });
        assert!(!set.here(), "ended with its frame");
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            set.enter(&mut || panic!("a callback that unwinds"));
        }));
        assert!(unwound.is_err(), "CONTROL: the callback unwound");
        assert!(!set.here(), "an unwound delivery is ended too");
        set.enter(&mut || assert!(set.here(), "once it ended, the thread delivers again"));
    }

    #[test]
    fn the_one_thread_form_enters_one_delivery_at_a_time() {
        one_delivery_at_a_time_on_the_thread(&OneThreadDeliveries::new());
    }

    /// A build of one thread hands a read's record out as a delivery: the thread delivers inside
    /// it and not after. Turned red by a hand-out that enters none.
    #[cfg(not(feature = "threads"))]
    #[test]
    fn the_one_thread_form_hands_a_record_out_as_a_delivery() {
        let set = OneThreadDeliveries::new();
        set.within(|| assert!(set.delivers_here(), "inside the hand-out"));
        assert!(!set.delivers_here(), "and not after it");
    }

    #[cfg(feature = "threads")]
    #[test]
    fn the_threads_form_enters_one_delivery_at_a_time() {
        one_delivery_at_a_time_on_the_thread(&*Deliveries::boxed());
    }
}

#[cfg(all(test, feature = "std", feature = "threads"))]
mod tests {
    use super::*;
    use std::sync::Barrier;

    /// A wait for something let go of waits while it is held and returns once a teller says it
    /// is gone, with no polling. Turned red by a wait that misses the telling made after its last
    /// look, or that returns while the thing is still held.
    #[test]
    fn a_wait_for_a_let_go_returns_once_told_it_is_gone() {
        let set = Deliveries::boxed();
        let held = std::sync::atomic::AtomicBool::new(true);
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| set.wait_let_go(|| held.load(Ordering::SeqCst)));
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert!(!waiter.is_finished(), "it waits while the thing is held");
            set.tell_let_go();
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert!(
                !waiter.is_finished(),
                "a telling with the thing still held is not its end"
            );
            held.store(false, Ordering::SeqCst);
            set.tell_let_go();
            waiter.join().expect("the waiter");
        });
    }

    /// A let-go deferred by one thread's delivery waits for every delivery in flight on another
    /// thread too, and runs as the last of them returns. Turned red by a list run at the end of
    /// the deferring thread's own delivery while another thread's still runs.
    #[test]
    fn a_deferred_let_go_waits_for_every_delivery_in_flight() {
        unsafe fn count(at: *mut core::ffi::c_void) {
            // SAFETY: the test's counter, which outlives the node.
            unsafe { &*at.cast::<std::sync::atomic::AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
        }
        let set = Deliveries::boxed();
        let runs = std::sync::atomic::AtomicUsize::new(0);
        let at = core::ptr::from_ref(&runs)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        // SAFETY: `count` only counts, from any thread, and `runs` outlives the node.
        let node = unsafe { DeferredLetGo::new(count, at) };
        let (entered, release) = (Barrier::new(2), Barrier::new(2));
        std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                set.within(|| {
                    entered.wait();
                    release.wait();
                });
            });
            entered.wait();
            set.within(|| {
                // SAFETY: the node stands, unmoved, until the last delivery's end runs it.
                unsafe { set.defer(core::ptr::NonNull::from(&node)) };
            });
            assert_eq!(
                runs.load(Ordering::SeqCst),
                0,
                "another thread's delivery is still in flight"
            );
            release.wait();
            other.join().expect("the other thread");
        });
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "run as the last one returned"
        );
    }

    /// A delivery that ends with nothing owed takes no lock, on one thread or on two delivering at
    /// once, each of whose deliveries may be the last out; a let-go deferred inside a delivery
    /// takes the list once to be linked and once more where the last delivery out runs it, and
    /// leaves nothing owed. Red on an end of a delivery that takes the list whatever it finds
    /// owed, one take a delivery.
    #[test]
    fn a_delivery_that_ends_with_nothing_owed_takes_no_lock() {
        unsafe fn count(at: *mut core::ffi::c_void) {
            // SAFETY: the test's counter, which outlives the node.
            unsafe { &*at.cast::<std::sync::atomic::AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
        }
        let set = Deliveries::boxed();
        for _ in 0..100 {
            set.within(|| {});
        }
        assert_eq!(set.deferred_taken(), 0, "one thread's deliveries");
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    for _ in 0..1_000 {
                        set.within(|| {});
                    }
                });
            }
        });
        assert_eq!(set.deferred_taken(), 0, "two threads' deliveries at once");
        let runs = std::sync::atomic::AtomicUsize::new(0);
        let at = core::ptr::from_ref(&runs)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        // SAFETY: `count` only counts, and `runs` outlives the node.
        let node = unsafe { DeferredLetGo::new(count, at) };
        set.within(|| {
            // SAFETY: the node stands, unmoved, until the delivery's end runs it.
            unsafe { set.defer(core::ptr::NonNull::from(&node)) };
        });
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "CONTROL: run as the delivery returned"
        );
        assert_eq!(
            set.deferred_taken(),
            2,
            "linked under the list, and taken out of it by the delivery's end"
        );
        assert!(!set.owes(), "nothing owed once it ran");
    }

    /// A let-go deferred while another thread's delivery is in flight is owed until it ran, and a
    /// wait for the let-goes owed returns once the last delivery ran it, told with no polling; a
    /// let-go owed by a guard is paid as the guard drops. Turned red by a deferred let-go not
    /// counted (the wait returns at once, before the run), or by a count paid before the run.
    #[test]
    fn a_wait_for_the_let_goes_owed_returns_after_the_deferred_one_ran() {
        unsafe fn count(at: *mut core::ffi::c_void) {
            // SAFETY: the test's counter, which outlives the node.
            unsafe { &*at.cast::<std::sync::atomic::AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
        }
        let set = Deliveries::boxed();
        let runs = std::sync::atomic::AtomicUsize::new(0);
        let at = core::ptr::from_ref(&runs)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        // SAFETY: `count` only counts, from any thread, and `runs` outlives the node.
        let node = unsafe { DeferredLetGo::new(count, at) };
        assert!(!set.owes(), "CONTROL: nothing owed at first");
        #[cfg(wz_owed_let_go)]
        {
            let owed = set.owe();
            assert!(set.owes(), "a guard owes until it drops");
            drop(owed);
            assert!(!set.owes(), "and is paid as it drops");
        }
        let (entered, release) = (Barrier::new(2), Barrier::new(2));
        std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                set.within(|| {
                    entered.wait();
                    release.wait();
                });
            });
            entered.wait();
            // SAFETY: the node stands, unmoved, until the last delivery's end runs it.
            unsafe { set.defer(core::ptr::NonNull::from(&node)) };
            assert!(set.owes(), "deferred behind the other thread's delivery");
            let waiter = scope.spawn(|| {
                set.wait_let_go(|| set.owes());
                runs.load(Ordering::SeqCst)
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(!waiter.is_finished(), "the wait waits while it is owed");
            release.wait();
            assert_eq!(
                waiter.join().expect("the waiter"),
                1,
                "the wait returned after the let-go ran"
            );
            other.join().expect("the other thread");
        });
        assert!(!set.owes(), "nothing owed once it ran");
    }

    /// A thread that delivers already enters no second delivery, which is how a callback that
    /// steps its session again leaves what it queued to the delivery it is inside of: the inner one
    /// lets go of nothing the outer holds. One thread's delivery is counted neither in nor out, on
    /// whichever thread it is made, and the list of the others is never taken.
    #[test]
    fn a_thread_that_delivers_already_enters_no_second_delivery() {
        let set = Deliveries::boxed();
        let counted_in = |set: &Deliveries| set.active.load(Ordering::SeqCst);
        set.within(|| {
            assert!(set.delivers_here(), "the first delivery is entered");
            assert_eq!(counted_in(&set), 0, "in the owner's place, uncounted");
            set.within(|| assert_eq!(counted_in(&set), 0, "the same thread enters no second"));
            assert!(set.delivers_here(), "the inner one ended nothing");
        });
        assert!(!set.delivers_here(), "ended with the outer");
        std::thread::scope(|scope| {
            let another = scope.spawn(|| {
                set.within(|| {
                    assert!(set.delivers_here(), "another thread delivers");
                    assert_eq!(counted_in(&set), 0, "uncounted as the first did");
                });
            });
            another.join().expect("the other thread");
        });
        assert_eq!(set.others_taken(), 0, "one thread at a time asked no lock");
    }

    /// A thread that delivers while another holds the owner's place delivers beside it in a place
    /// of its own, and it too enters no second delivery; once it is done its place is free again,
    /// and neither thread asked the list's lock. Turned red by a thread beside the owner that is
    /// linked into the list while a place is free.
    #[cfg(feature = "read-team")]
    #[test]
    fn a_second_thread_delivers_beside_the_first() {
        let set = Deliveries::boxed();
        set.within(|| {
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        set.within(|| {
                            assert!(set.delivers_here(), "a second thread is known to deliver");
                            set.within(|| {
                                assert_eq!(
                                    set.active.load(Ordering::SeqCst),
                                    1,
                                    "counted in once, and enters no second delivery"
                                );
                            });
                            assert!(set.delivers_here(), "which ended nothing of the first");
                        });
                        assert!(!set.delivers_here(), "and is let go of once it is done");
                    })
                    .join()
                    .expect("the second thread");
            });
        });
        set.within(|| assert!(set.delivers_here(), "the owner's place is free again"));
        assert_eq!(set.others_taken(), 0, "no thread asked the list's lock");
        assert!(
            set.places
                .iter()
                .all(|place| place.load(Ordering::Acquire) == NO_THREAD),
            "every place is free again"
        );
    }

    /// A build without a read team keeps no place beside the owner: a second thread that delivers
    /// while the owner does is linked into the list, known to deliver while it does, enters no
    /// second delivery, and is taken out once done. Turned red by `PLACES` read as the team's in a
    /// build without one, which keeps the walk of the places at every delivery site.
    #[cfg(not(feature = "read-team"))]
    #[test]
    fn without_a_team_a_second_thread_is_kept_in_the_list() {
        let set = Deliveries::boxed();
        set.within(|| {
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        set.within(|| {
                            assert!(set.delivers_here(), "a second thread is known to deliver");
                            set.within(|| {
                                assert_eq!(
                                    set.active.load(Ordering::SeqCst),
                                    1,
                                    "counted in once, and enters no second delivery"
                                );
                            });
                            assert!(set.delivers_here(), "which ended nothing of the first");
                        });
                        assert!(!set.delivers_here(), "and is let go of once it is done");
                    })
                    .join()
                    .expect("the second thread");
            });
        });
        assert!(set.others_taken() > 0, "it was kept in the list");
        assert_eq!(set.beside.load(Ordering::Acquire), 0, "and taken out of it");
    }

    /// A thread that delivers while the owner and every place beside it are held is kept in the
    /// list, known to deliver while it does and let go of once done. Turned red by a thread past
    /// the places that is not known to deliver, which would deliver its callback's step again. A
    /// build without a read team keeps no place, and its thread beside the owner is the one
    /// `without_a_team_a_second_thread_is_kept_in_the_list` reads.
    #[cfg(feature = "read-team")]
    #[test]
    fn a_thread_that_finds_every_place_held_is_kept_in_the_list() {
        let set = Deliveries::boxed();
        let (placed, done) = (Barrier::new(PLACES + 1), Barrier::new(PLACES + 1));
        set.within(|| {
            std::thread::scope(|scope| {
                for _ in 0..PLACES {
                    scope.spawn(|| {
                        set.within(|| {
                            placed.wait();
                            done.wait();
                        });
                    });
                }
                placed.wait();
                assert_eq!(set.others_taken(), 0, "CONTROL: the places took no lock");
                scope
                    .spawn(|| {
                        set.within(|| {
                            assert!(set.delivers_here(), "a thread past the places is known");
                            set.within(|| {
                                assert_eq!(
                                    set.active.load(Ordering::SeqCst),
                                    PLACES + 1,
                                    "counted in once, and enters no second delivery"
                                );
                            });
                            assert!(set.delivers_here(), "which ended nothing of the first");
                        });
                        assert!(!set.delivers_here(), "and is let go of once it is done");
                    })
                    .join()
                    .expect("the thread past the places");
                assert!(set.others_taken() > 0, "it was kept in the list");
                done.wait();
            });
        });
        assert_eq!(set.beside.load(Ordering::Acquire), 0, "and taken out of it");
    }

    /// A thread that delivers beside the owner takes nothing of the heap to be kept in the list:
    /// its link lies in its own frame.
    #[test]
    fn a_thread_delivering_beside_the_owner_allocates_nothing() {
        use crate::tests::redial_heap::counted;
        let set = Deliveries::boxed();
        let allocated = set.within(|| {
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        let mut entered = false;
                        let allocated = counted(|| {
                            entered = set.within(|| set.active.load(Ordering::SeqCst) == 1);
                        });
                        assert!(entered, "CONTROL: the thread delivered beside the owner");
                        allocated
                    })
                    .join()
                    .expect("the second thread")
            })
        });
        assert_eq!(allocated, 0, "a thread beside the owner took the heap");
    }

    /// Threads beside the owner come and go in any order: each that stands is known to deliver,
    /// one taken out of the middle of the list leaves the others linked, and once every one is
    /// gone the list is empty.
    #[test]
    fn threads_beside_the_owner_leave_in_any_order() {
        const THREADS: usize = PLACES + 3;
        const MIDDLE: usize = PLACES + 1;
        let set = Deliveries::boxed();
        // Each thread enters in its turn: the first take the places, and each after them links in
        // its turn, so the list is those threads in the reverse of their turns and the thread of
        // turn `MIDDLE` lies in the middle of it.
        let turn = AtomicUsize::new(0);
        let linked = Barrier::new(THREADS + 1);
        let middle_gone = Barrier::new(THREADS + 1);
        set.within(|| {
            std::thread::scope(|scope| {
                for at in 0..THREADS {
                    let (set, turn, linked, middle_gone) = (&set, &turn, &linked, &middle_gone);
                    scope.spawn(move || {
                        while turn.load(Ordering::Acquire) != at {
                            std::thread::yield_now();
                        }
                        if at == MIDDLE {
                            set.within(|| {
                                turn.store(at + 1, Ordering::Release);
                                linked.wait();
                            });
                            assert!(!set.delivers_here(), "a thread gone is not known");
                            middle_gone.wait();
                        } else {
                            set.within(|| {
                                turn.store(at + 1, Ordering::Release);
                                linked.wait();
                                middle_gone.wait();
                                assert!(set.delivers_here(), "a thread that stands is known");
                            });
                        }
                    });
                }
                linked.wait();
                middle_gone.wait();
            });
            assert_eq!(
                set.beside.load(Ordering::Acquire),
                0,
                "every thread was counted out"
            );
            assert!(
                set.with_others(|others| others.0.is_null()),
                "and taken out of the list"
            );
        });
    }

    /// The let-go a test of the owner's place defers: one more run counted in the counter at
    /// `at`.
    unsafe fn count_run(at: *mut core::ffi::c_void) {
        // SAFETY: the test's counter, which outlives the node.
        unsafe { &*at.cast::<std::sync::atomic::AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    /// Deliveries, a counter of runs and a let-go that counts in it, each standing for the rest
    /// of the test process, so a thread a failing test leaves waiting reaches nothing gone.
    fn standing_parts() -> (
        &'static Deliveries,
        &'static std::sync::atomic::AtomicUsize,
        &'static DeferredLetGo,
    ) {
        let set: &'static Deliveries = alloc::boxed::Box::leak(Deliveries::boxed());
        let runs: &'static std::sync::atomic::AtomicUsize = alloc::boxed::Box::leak(
            alloc::boxed::Box::new(std::sync::atomic::AtomicUsize::new(0)),
        );
        let at = core::ptr::from_ref(runs)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        // SAFETY: `count_run` only counts, from any thread, and `runs` stands for good.
        let node = alloc::boxed::Box::leak(alloc::boxed::Box::new(unsafe {
            DeferredLetGo::new(count_run, at)
        }));
        (set, runs, node)
    }

    /// A let-go deferred on another thread once a delivery parked runs at once, on the deferring
    /// thread, before its deferral returns, and a wait for what is owed then returns at once: no
    /// wait stands behind a parked read. CONTROL: deferred while the first thread is inside a
    /// delivery, it is linked and runs as that delivery ends. Turned red by a park that leaves the
    /// owner's place held (`Deliveries::park`).
    #[test]
    fn a_let_go_deferred_after_a_delivery_parked_runs_at_once_on_the_deferrer() {
        let (set, runs, node) = standing_parts();
        set.within(|| {});
        let deferrer = std::thread::spawn(move || {
            // SAFETY: the node stands for good, and is deferred once.
            unsafe { set.defer(core::ptr::NonNull::from(node)) };
            let ran = runs.load(Ordering::SeqCst);
            assert_eq!(ran, 1, "run by the deferrer, once the delivery parked");
            set.wait_let_go(|| set.owes());
            ran
        });
        assert_eq!(deferrer.join().expect("the deferrer"), 1);
        let (control, control_runs, control_node) = standing_parts();
        control.within(|| {
            std::thread::spawn(move || {
                // SAFETY: as above.
                unsafe { control.defer(core::ptr::NonNull::from(control_node)) };
            })
            .join()
            .expect("the control's deferrer");
            assert_eq!(
                control_runs.load(Ordering::SeqCst),
                0,
                "CONTROL: linked behind a delivery entered"
            );
        });
        assert_eq!(
            control_runs.load(Ordering::SeqCst),
            1,
            "CONTROL: run as it ended"
        );
    }

    /// A let-go deferred on another thread inside a delivery in the owner's place is linked, and a
    /// wait for what is owed lasts that one call: the park pays it, on the delivering thread,
    /// before the hand-out returns, and the wait returns. The order is held by the waiter's count
    /// of itself, with no sleep. Turned red by a park that reads nothing owed (`Deliveries::park`),
    /// and by a hand-out that answers the owner's place taken without taking it
    /// (`Deliveries::take_place`), which leaves the let-go run at once inside the call.
    #[test]
    fn a_wait_for_a_let_go_deferred_in_an_uncounted_delivery_lasts_that_call() {
        let (set, runs, node) = standing_parts();
        let returned: &'static std::sync::atomic::AtomicBool = alloc::boxed::Box::leak(
            alloc::boxed::Box::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let waiter = set.within(|| {
            let waiter = std::thread::spawn(move || {
                // SAFETY: the node stands for good, and is deferred once.
                unsafe { set.defer(core::ptr::NonNull::from(node)) };
                set.wait_let_go(|| set.owes());
                returned.store(true, Ordering::SeqCst);
            });
            // Counted in after its deferral and before it first asks: from here a telling
            // reaches it. One that returned at once is read as such below, not waited for.
            while set.let_go.waiting.load(Ordering::SeqCst) == 0 && !returned.load(Ordering::SeqCst)
            {
                std::thread::yield_now();
            }
            assert_eq!(runs.load(Ordering::SeqCst), 0, "linked behind the call");
            assert!(!returned.load(Ordering::SeqCst), "the wait lasts the call");
            waiter
        });
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "paid as the hand-out parked, before it returned"
        );
        waiter.join().expect("the waiter");
        assert!(returned.load(Ordering::SeqCst), "and the wait returned");
        assert!(!set.owes(), "nothing owed");
    }

    /// The last delivery out beside the owner, ending while the owner's runs, leaves the let-go it
    /// deferred to the park, which pays it. Turned red by a last delivery out that pays with the
    /// owner's in flight (`Deliveries::none_in_flight` without the owner's place).
    #[test]
    fn a_delivery_ending_beside_the_owners_leaves_its_let_go_to_the_park() {
        let (set, runs, node) = standing_parts();
        set.within(|| {
            std::thread::spawn(move || {
                set.within(|| {
                    assert_eq!(set.active.load(Ordering::SeqCst), 1, "CONTROL: counted in");
                    // SAFETY: the node stands for good, and is deferred once.
                    unsafe { set.defer(core::ptr::NonNull::from(node)) };
                });
                assert_eq!(set.active.load(Ordering::SeqCst), 0, "it was the last out");
            })
            .join()
            .expect("the other thread");
            assert_eq!(
                runs.load(Ordering::SeqCst),
                0,
                "the hand-out in flight holds it"
            );
        });
        assert_eq!(runs.load(Ordering::SeqCst), 1, "paid by the park");
        assert!(!set.owes(), "nothing owed");
    }

    /// Inside a delivery in the owner's place the thread delivers, and one it makes again there (a
    /// put of a callback's to the session's own subscribers) parks nothing: a let-go deferred after
    /// it is still held by the outer one. Turned red by a delivery that takes the owner's place
    /// again inside one in flight, by a store where it is taken by a compare-and-swap
    /// (`Deliveries::take_place`).
    #[test]
    fn a_delivery_inside_the_owners_parks_nothing() {
        let (set, runs, node) = standing_parts();
        assert!(!set.delivers_here(), "CONTROL: no delivery yet");
        set.within(|| {
            assert!(set.delivers_here(), "the thread delivers");
            set.within(|| {});
            assert!(set.delivers_here(), "the inner one parked nothing");
            std::thread::spawn(move || {
                // SAFETY: the node stands for good, and is deferred once.
                unsafe { set.defer(core::ptr::NonNull::from(node)) };
            })
            .join()
            .expect("the deferrer");
            assert_eq!(runs.load(Ordering::SeqCst), 0, "held by the outer one");
        });
        assert_eq!(runs.load(Ordering::SeqCst), 1, "paid as it parked");
        assert!(!set.delivers_here(), "parked");
    }

    /// A thread that delivers beside the owner and finds the owner's place free since, as a
    /// callback of its hands out again, takes the place for that one uncounted and parks it with
    /// its own delivery still in flight: a let-go deferred meanwhile waits for the outer one, whose
    /// end pays it. Turned red by a park that runs what is owed with a delivery counted in
    /// (`Deliveries::none_in_flight` without the count).
    #[test]
    fn a_delivery_beside_the_owner_outlives_the_one_it_makes_in_the_owners_place() {
        let (set, runs, node) = standing_parts();
        let owned: &'static Barrier =
            alloc::boxed::Box::leak(alloc::boxed::Box::new(Barrier::new(2)));
        let beside: &'static Barrier =
            alloc::boxed::Box::leak(alloc::boxed::Box::new(Barrier::new(2)));
        let owner = std::thread::spawn(move || {
            set.within(|| {
                owned.wait();
                beside.wait();
            });
        });
        owned.wait();
        set.within(|| {
            assert_eq!(
                set.active.load(Ordering::SeqCst),
                1,
                "CONTROL: counted in beside the owner"
            );
            beside.wait();
            owner.join().expect("the owner");
            set.within(|| {
                assert_eq!(
                    set.owner.load(Ordering::SeqCst),
                    os::current_word(),
                    "CONTROL: the place taken inside the outer delivery"
                );
                // SAFETY: the node stands for good, and is deferred once.
                unsafe { set.defer(core::ptr::NonNull::from(node)) };
            });
            assert!(set.delivers_here(), "the outer delivery is still in flight");
            assert_eq!(runs.load(Ordering::SeqCst), 0, "and holds the let-go");
        });
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "paid as the outer one ended"
        );
        assert!(!set.owes(), "nothing owed");
    }
}
