// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The threads that hand out a session's deliveries now, and the callbacks each of them runs.
//!
//! A callback that steps its session again hands out nothing itself: the delivery it is inside of
//! goes on to hand out what the inner step queued, in order (`Deliveries::deliver`). A put or a
//! get of the session's own calls each subscriber or queryable it reaches at once, from inside that
//! entity's own callback too, as zenoh-pico does: a callback is called through a shared borrow and
//! is not marked here.
//!
//! It is asked on every delivery, so the case of one thread delivering, which is a read task's or a
//! program's that steps its session itself, is answered with atomics: the first thread to deliver
//! holds the owner's word ([`os::current_word`]). So is the case of a few: a thread that delivers
//! while another holds the word takes a place of its own beside it ([`PLACES`]), so a read team's
//! threads, each delivering its own messages at once, take no lock to deliver. A thread that finds
//! every place held is linked into a list under a lock, its link lying in its own frame for as long as it
//! delivers, so any number of threads deliver at once with nothing reserved for them and nothing
//! taken of the heap; the count of that list says, without its lock, whether there is anything in
//! it to look for. A set held per engine and keyed by thread is what a thread-local set keyed by
//! engine would be, without a thread-local, which an MCU kernel does not give a Rust image.
//!
//! The read task stands ([`Deliveries::stand`]): its hand-outs of a read's records, one a record
//! as zenoh-pico's `_z_trigger_subscriptions_impl` makes its calls, count no delivery in and out.
//! Its thread takes the owner's place as a hand-out begins, where it is free
//! ([`Deliveries::hand`]), and parks between them by letting it go, then reads whether a let-go is
//! owed, and pays it where no other delivery is in flight. A deferral counts the let-go owed before
//! it reads that place, and the park lets it go before it reads what is owed, every access
//! sequentially consistent: either the deferral reads the hand-out in flight and links the let-go,
//! which the park then reads owed and pays, or it reads the place free and runs the let-go itself,
//! on its own thread, no wait standing behind a read that blocks. A wait for a let-go owed lasts as long as the one call it was deferred under, as it
//! does upstream (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_undeclare_subscriber`). Every
//! let-go is taken out of the list under its lock and run with no lock held
//! (`docs/formal/deliveries/StandingDeliveries.tla`).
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
    delivering: core::sync::atomic::AtomicBool,
    /// Whether the read under way takes one unit of input, a link's batch or a datagram, and leaves
    /// what lies past it to the next ([`Self::reading_one`]). It lies here and not in the session,
    /// which it would make eight bytes larger.
    #[cfg(not(feature = "threads"))]
    single: core::sync::atomic::AtomicBool,
    /// How many of the rows the pass of the next read of one unit comes to last
    /// (`Session::pass_past`). Beside `single`, in what the pointer after them leaves free.
    #[cfg(all(not(feature = "threads"), any(feature = "listen", feature = "group")))]
    past: core::sync::atomic::AtomicU16,
    /// The let-goes deferred inside the delivery in flight, run where it returns.
    deferred: core::sync::atomic::AtomicPtr<DeferredLetGo>,
}

#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
impl OneThreadDeliveries {
    pub(super) fn new() -> Self {
        Self {
            delivering: core::sync::atomic::AtomicBool::new(false),
            #[cfg(not(feature = "threads"))]
            single: core::sync::atomic::AtomicBool::new(false),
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
        let outer = self.single.load(Ordering::Relaxed);
        self.single.store(single, Ordering::Relaxed);
        let took = read();
        self.single.store(outer, Ordering::Relaxed);
        took
    }

    /// Whether the read under way takes one unit of input ([`Self::reading_one`]).
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    pub(super) fn reads_one(&self) -> bool {
        self.single.load(Ordering::Relaxed)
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
        if !self.delivering.load(Ordering::Relaxed) {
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

    /// Run `f` as a delivery, told whether it is one: `false` inside the delivery already made,
    /// which a callback that steps its session again is.
    // One call of `f` for both answers: a hand-out's body, laid here, is then the callback's own loop.
    pub(super) fn within<R>(&self, f: impl FnOnce(bool) -> R) -> R {
        let outer = !self.delivering.load(Ordering::Relaxed);
        self.delivering.store(true, Ordering::Relaxed);
        let _delivering = outer.then(|| Delivering(self));
        f(outer)
    }

    /// Run `f`, the hand-out of a read's record, as a delivery ([`Self::within`]).
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    pub(super) fn hand<R>(&self, f: impl FnOnce() -> R) -> R {
        self.within(|_| f())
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
    #[cfg(wz_room_asks)]
    pub(super) fn delivers_as(&self, _me: usize) -> bool {
        self.delivering.load(Ordering::Relaxed)
    }
}

/// Whether the one thread delivers now: a callback of the session may run below on its stack.
#[cfg(any(not(feature = "threads"), all(test, feature = "std")))]
impl EngineDeliveries for OneThreadDeliveries {
    fn delivers_here(&self) -> bool {
        self.delivering.load(Ordering::Relaxed)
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
        self.0.delivering.store(false, Ordering::Relaxed);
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
    /// The word of the thread that delivers with the owner's place, or [`NO_THREAD`].
    owner: AtomicUsize,
    /// The word of the thread that stands ([`Self::stand`]), the read task's, or [`NO_THREAD`].
    /// Each thread reads it against its own word alone. A hand-out of that thread's holds the
    /// owner's place uncounted ([`Self::hand`]), so the owner's place is read beside `active`
    /// wherever a let-go asks whether a delivery is in flight.
    standing: AtomicUsize,
    /// The words of the threads delivering beside the owner in a place of their own, or
    /// [`NO_THREAD`] for a place free.
    places: [AtomicUsize; PLACES],
    /// How many threads `others` holds: each thread counts itself in after it is linked and out
    /// before it is taken out, so a thread in the list always reads its own count in it.
    beside: AtomicUsize,
    /// The threads delivering beside the owner.
    others: Lock<Others>,
    /// How many threads deliver now, counted in as a delivery begins and out as it ends: the last
    /// one out runs the let-goes deferred meanwhile.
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
/// thread's frame of `Deliveries::deliver` and is taken out of the list before that frame ends.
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
            addr_of_mut!((*at).standing).write(AtomicUsize::new(NO_THREAD));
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

    /// Run `f` as a delivery of this thread's, told whether it is one: `false` when this thread
    /// delivers for the engine already, which leaves what it would hand out to the delivery it is
    /// inside of. A thread that delivers beside the owner holds a free place for as long as `f`
    /// runs, or, finding none, is linked into the list by a link in this frame. The entry and the
    /// leave are out of line, so each delivery site holds two calls and not the walk of the places.
    // Built where a delivery site other than a hand-out of a read's record is.
    #[cfg(any(
        all(test, feature = "std"),
        feature = "ticker",
        feature = "advanced",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event",
        feature = "connectivity"
    ))]
    pub(super) fn within<R>(&self, f: impl FnOnce(bool) -> R) -> R {
        self.deliver(false, f)
    }

    /// Stand the calling thread until what this hands back drops: the read task's, whose
    /// hand-outs ([`Self::hand`]) then count no delivery in or out. One thread stands at a time;
    /// another, a read team's next thread, hands out as any thread does.
    pub(super) fn stand(&self) -> Stand<'_> {
        let stands = self
            .standing
            .compare_exchange(
                NO_THREAD,
                os::current_word(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .is_ok();
        Stand { set: self, stands }
    }

    /// Run `f`, the hand-out of a read's record to its callbacks, as a delivery of this thread's
    /// (`Self::within`). On the thread that stands, with the owner's place free, the hand-out takes
    /// that place before `f` and parks after it by letting it go, then reads what is owed: no count
    /// in or out, and no call out of line where nothing is owed. One inside a delivery of its own,
    /// or beside another thread's in the owner's place, is entered as any delivery is.
    #[inline(always)]
    pub(super) fn hand<R>(&self, f: impl FnOnce() -> R) -> R {
        self.deliver(true, |_| f())
    }

    /// The one body of `Self::within` and [`Self::hand`]: `stands` says whether the thread that
    /// stands may hand out uncounted, which a site that is no hand-out never asks.
    #[inline(always)]
    fn deliver<R>(&self, stands: bool, f: impl FnOnce(bool) -> R) -> R {
        // Written only where the thread is linked: the sites write nothing of it.
        let link = MaybeUninit::<Beside>::uninit();
        let entry = match stands.then(os::current_word) {
            Some(word) if word == self.standing.load(Ordering::Relaxed) && self.unpark(word) => {
                None
            }
            _ => Some(self.enter(&link)),
        };
        let _entered = Entered {
            set: self,
            entry,
            link: &link,
        };
        f(entry != Some(Entry::Inside))
    }

    /// Take the owner's place for the standing thread's hand-out, uncounted, before its first
    /// callback: whether it was free. A deferral that reads the place held after this links its
    /// let-go for the park to pay, and one that read it free before ran its let-go already, which
    /// the hand-out then cannot reach. Held already, by this thread inside a delivery of its own
    /// or by another's, it is not taken, and the hand-out is entered as any delivery is.
    #[inline(always)]
    fn unpark(&self, word: usize) -> bool {
        self.owner
            .compare_exchange(NO_THREAD, word, Ordering::SeqCst, Ordering::Relaxed)
            .is_ok()
    }

    /// Park the standing thread's hand-out: the owner's place let go of, then what is owed read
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

    /// Whether no delivery is in flight: none counted in, and the owner's place free, which the
    /// standing thread's hand-out holds uncounted (a counted delivery holds it only while it is
    /// counted). Read under the list of the let-goes deferred, after the reader counted what it
    /// owes or itself out.
    fn none_in_flight(&self) -> bool {
        self.active.load(Ordering::SeqCst) == 0 && self.owner.load(Ordering::SeqCst) == NO_THREAD
    }

    /// Run the let-goes deferred where no delivery is in flight, taken out of the list under its
    /// lock and run with none held; where one is, its own end runs them.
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
        // SAFETY: each was deferred while a delivery was in flight, and none is now: none can
        // reach it, and each stands until it runs.
        let ran = unsafe { run_deferred(head) };
        self.paid(ran);
    }

    /// Enter a delivery of this thread's: [`Entry::Inside`] where it delivers already; else
    /// counted in, and holding the owner's place, a place beside it, or `link` in the list,
    /// written as it is linked.
    #[inline(never)]
    fn enter(&self, link: &MaybeUninit<Beside>) -> Entry {
        let word = os::current_word();
        if self.delivers(word) {
            return Entry::Inside;
        }
        // Counted out after the owner's place, a place or the link is let go of
        // (`Self::leave`), so the deferred let-goes run once this thread delivers no more.
        self.active.fetch_add(1, Ordering::SeqCst);
        if self
            .owner
            .compare_exchange(NO_THREAD, word, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            return Entry::Owner;
        }
        for (at, place) in (0..).zip(&self.places) {
            if place
                .compare_exchange(NO_THREAD, word, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                return Entry::Place(at);
            }
        }
        let at = link.as_ptr();
        self.with_others(|others| {
            // SAFETY: every byte of a `Beside` lies in a `Cell`, so the place a shared borrow of the
            // caller's frame names may be written through it; nothing reads it before this write,
            // and it stands until the caller's frame ends, after the link is taken out
            // (`Entered`).
            unsafe {
                at.cast_mut().write(Beside {
                    word: Cell::new(word),
                    next: Cell::new(others.0),
                });
            }
            others.0 = at;
        });
        self.beside.fetch_add(1, Ordering::AcqRel);
        Entry::Linked
    }

    /// Leave the delivery `entry` entered, `link` its link where it was linked: what it held let
    /// go of, then counted out; the last one out runs the let-goes deferred meanwhile, with no
    /// lock held.
    #[inline(never)]
    fn leave(&self, entry: Entry, link: &MaybeUninit<Beside>) {
        match entry {
            Entry::Inside => return,
            Entry::Owner => self.owner.store(NO_THREAD, Ordering::Release),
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
    /// read: the session's send path asks it on every put with the seat (`Session::reads_here`),
    /// where a call out of line and a second read of the word would cost each put. Every other
    /// asker, a wait or a door, calls the one body out of line.
    #[inline(always)]
    #[cfg(wz_room_asks)]
    pub(super) fn delivers_as(&self, me: usize) -> bool {
        self.delivers(me)
    }

    /// Whether the calling thread, `word` its own, delivers for the engine now.
    fn delivers(&self, word: usize) -> bool {
        // Every delivery but the standing thread's, which holds the owner's place, is counted in
        // from before it holds a place until after, so its own thread reads the count above zero.
        self.owner.load(Ordering::Acquire) == word
            || (self.active.load(Ordering::Acquire) != 0
                && (self
                    .places
                    .iter()
                    .any(|place| place.load(Ordering::Acquire) == word)
                    || (self.beside.load(Ordering::Acquire) > 0 && self.is_beside(word))))
    }

    /// Whether the thread of `word` is linked in the list of those delivering beside the owner.
    // Out of line, as the list's link and its unlink are: each delivery site and each read of
    // whether this thread delivers inlined the list's lock and its walk.
    #[inline(never)]
    fn is_beside(&self, word: usize) -> bool {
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
        // delivery out, and the standing thread as it parks, read what is owed after they went,
        // so either one reads this and takes the list, or this reads none in flight and runs it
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
            // SAFETY: the caller's; no delivery is in flight to reach it.
            unsafe { DeferredLetGo::run(node) };
            self.paid(1);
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
    #[cfg(feature = "held-close")]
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
    /// It holds the owner's place.
    Owner,
    /// It holds the place beside the owner at this index: a byte, so an entry is one word
    /// wherever a delivery site keeps it.
    Place(u8),
    /// It is linked into the list of those beside the owner.
    Linked,
}

/// A delivery of this thread's (`Deliveries::deliver`), ended as it drops, so a callback that
/// unwinds ends it too, before the frame its link lies in ends: the standing thread's hand-out,
/// `None`, parked; any other entry left.
#[cfg(feature = "threads")]
struct Entered<'a> {
    set: &'a Deliveries,
    entry: Option<Entry>,
    link: &'a MaybeUninit<Beside>,
}

#[cfg(feature = "threads")]
impl Drop for Entered<'_> {
    fn drop(&mut self) {
        match self.entry {
            None => self.set.park(),
            Some(entry) => self.set.leave(entry, self.link),
        }
    }
}

/// The calling thread standing ([`Deliveries::stand`]), until this drops; nothing where another
/// thread stood already.
#[cfg(feature = "threads")]
#[must_use = "the thread stands until this drops"]
pub(super) struct Stand<'a> {
    set: &'a Deliveries,
    stands: bool,
}

#[cfg(feature = "threads")]
impl Drop for Stand<'_> {
    fn drop(&mut self) {
        // Before the thread ends, so no thread made after it with its word reads it standing.
        if self.stands {
            self.set.standing.store(NO_THREAD, Ordering::Relaxed);
        }
    }
}

/// The scenario both forms of the deliveries answer alike.
#[cfg(all(test, feature = "std"))]
mod both_forms {
    use super::*;

    /// What a test asks of either form.
    trait Delivers {
        fn enter(&self, f: &mut dyn FnMut(bool));
        fn here(&self) -> bool;
        /// # Safety
        /// As [`wz_capi_port::SessionApi::defer_let_go`]'s.
        unsafe fn defer_node(&self, node: core::ptr::NonNull<DeferredLetGo>);
    }

    impl Delivers for OneThreadDeliveries {
        fn enter(&self, f: &mut dyn FnMut(bool)) {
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
        fn enter(&self, f: &mut dyn FnMut(bool)) {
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
        set.enter(&mut |_| {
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
    /// session again) is told it is none, the thread is known to deliver only while it does, and
    /// one ended by a callback that unwinds is ended all the same.
    fn one_delivery_at_a_time_on_the_thread(set: &dyn Delivers) {
        assert!(!set.here(), "no delivery before the first");
        set.enter(&mut |outer| {
            assert!(outer, "the first delivery is entered");
            assert!(set.here(), "and the thread is known to deliver");
            set.enter(&mut |inner| assert!(!inner, "the same thread enters no second"));
            assert!(
                set.here(),
                "the inner call left the outer delivery standing"
            );
        });
        assert!(!set.here(), "ended with its frame");
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            set.enter(&mut |_| panic!("a callback that unwinds"));
        }));
        assert!(unwound.is_err(), "CONTROL: the callback unwound");
        assert!(!set.here(), "an unwound delivery is ended too");
        set.enter(&mut |again| assert!(again, "once it ended, the thread delivers again"));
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
        set.hand(|| assert!(set.delivers_here(), "inside the hand-out"));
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
                set.within(|_| {
                    entered.wait();
                    release.wait();
                });
            });
            entered.wait();
            set.within(|_| {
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
            set.within(|_| {});
        }
        assert_eq!(set.deferred_taken(), 0, "one thread's deliveries");
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    for _ in 0..1_000 {
                        set.within(|_| {});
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
        set.within(|_| {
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
                set.within(|_| {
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
    /// steps its session again leaves what it queued to the delivery it is inside of; the one
    /// thread delivering is answered with atomics alone, the list of the others never taken.
    #[test]
    fn a_thread_that_delivers_already_enters_no_second_delivery() {
        let set = Deliveries::boxed();
        set.within(|outer| {
            assert!(outer, "the first delivery is entered");
            set.within(|inner| assert!(!inner, "the same thread enters no second"));
        });
        set.within(|again| assert!(again, "once it ended, the thread delivers again"));
        assert_eq!(set.others_taken(), 0, "one thread asked no lock");
    }

    /// A thread that delivers while another holds the owner's place delivers beside it in a place
    /// of its own, and it too enters no second delivery; once it is done its place is free again,
    /// and neither thread asked the list's lock. Turned red by a thread beside the owner that is
    /// linked into the list while a place is free.
    #[cfg(feature = "read-team")]
    #[test]
    fn a_second_thread_delivers_beside_the_first() {
        let set = Deliveries::boxed();
        set.within(|owner| {
            assert!(owner, "the owner's delivery");
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        set.within(|beside| {
                            assert!(beside, "a second thread delivers beside the first");
                            assert!(set.delivers_here(), "and is known to deliver");
                            set.within(|inner| assert!(!inner, "and enters no second delivery"));
                        });
                        assert!(!set.delivers_here(), "and is let go of once it is done");
                    })
                    .join()
                    .expect("the second thread");
            });
        });
        set.within(|again| assert!(again));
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
        set.within(|owner| {
            assert!(owner, "the owner's delivery");
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        set.within(|beside| {
                            assert!(beside, "a second thread delivers beside the first");
                            assert!(set.delivers_here(), "and is known to deliver");
                            set.within(|inner| assert!(!inner, "and enters no second delivery"));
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
        set.within(|owner| {
            assert!(owner, "the owner's delivery");
            std::thread::scope(|scope| {
                for _ in 0..PLACES {
                    scope.spawn(|| {
                        set.within(|beside| {
                            assert!(beside, "a thread in a place");
                            placed.wait();
                            done.wait();
                        });
                    });
                }
                placed.wait();
                assert_eq!(set.others_taken(), 0, "CONTROL: the places took no lock");
                scope
                    .spawn(|| {
                        set.within(|beside| {
                            assert!(beside, "a thread past the places delivers");
                            assert!(set.delivers_here(), "and is known to deliver");
                            set.within(|inner| assert!(!inner, "and enters no second delivery"));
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
        let allocated = set.within(|owner| {
            assert!(owner, "the owner's delivery");
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        let mut entered = false;
                        let allocated = counted(|| {
                            entered = set.within(|beside| beside);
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
        set.within(|owner| {
            assert!(owner, "the owner's delivery");
            std::thread::scope(|scope| {
                for at in 0..THREADS {
                    let (set, turn, linked, middle_gone) = (&set, &turn, &linked, &middle_gone);
                    scope.spawn(move || {
                        while turn.load(Ordering::Acquire) != at {
                            std::thread::yield_now();
                        }
                        if at == MIDDLE {
                            set.within(|beside| {
                                assert!(beside);
                                turn.store(at + 1, Ordering::Release);
                                linked.wait();
                            });
                            assert!(!set.delivers_here(), "a thread gone is not known");
                            middle_gone.wait();
                        } else {
                            set.within(|beside| {
                                assert!(beside);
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

    /// The let-go a test of the standing thread defers: one more run counted in the counter at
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

    /// A let-go deferred on another thread while the standing thread is parked runs at once, on
    /// the deferring thread, before its deferral returns, and a wait for what is owed then returns
    /// at once: no wait stands behind a parked read. CONTROL: deferred while the same thread is
    /// inside a delivery it entered, it is linked and runs as that delivery ends. Turned red by a
    /// parked thread read as in flight (`Deliveries::none_in_flight` reading `standing` where it
    /// reads `owner`).
    #[test]
    fn a_let_go_deferred_while_the_standing_thread_is_parked_runs_at_once_on_the_deferrer() {
        let (set, runs, node) = standing_parts();
        let _stands = set.stand();
        set.hand(|| {});
        let deferrer = std::thread::spawn(move || {
            // SAFETY: the node stands for good, and is deferred once.
            unsafe { set.defer(core::ptr::NonNull::from(node)) };
            let ran = runs.load(Ordering::SeqCst);
            assert_eq!(ran, 1, "run by the deferrer, across the parked thread");
            set.wait_let_go(|| set.owes());
            ran
        });
        assert_eq!(deferrer.join().expect("the deferrer"), 1);
        let (control, control_runs, control_node) = standing_parts();
        control.within(|_| {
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

    /// A let-go deferred on another thread inside the standing thread's hand-out is linked, and
    /// a wait for what is owed lasts that one call: the park pays it, on the standing thread,
    /// before the hand-out returns, and the wait returns. The order is held by the waiter's count
    /// of itself, with no sleep. Turned red by a park that reads nothing owed (`Deliveries::park`),
    /// and by a hand-out that answers the owner's place taken without taking it
    /// (`Deliveries::unpark`), which leaves the let-go run at once inside the call.
    #[test]
    fn a_wait_for_a_let_go_deferred_in_a_standing_hand_out_lasts_that_call() {
        let (set, runs, node) = standing_parts();
        let _stands = set.stand();
        let returned: &'static std::sync::atomic::AtomicBool = alloc::boxed::Box::leak(
            alloc::boxed::Box::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let waiter = set.hand(|| {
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

    /// The last delivery out on another thread, ending while the standing thread hands out, leaves
    /// the let-go it deferred to the park, which pays it. Turned red by a last delivery out that
    /// pays with the standing thread's hand-out in flight (`Deliveries::none_in_flight` without
    /// the owner's place).
    #[test]
    fn a_delivery_ending_beside_a_standing_hand_out_leaves_its_let_go_to_the_park() {
        let (set, runs, node) = standing_parts();
        let _stands = set.stand();
        set.hand(|| {
            std::thread::spawn(move || {
                set.within(|entered| {
                    assert!(entered, "CONTROL: another thread's delivery");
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

    /// Inside the standing thread's hand-out the thread delivers, a delivery it enters is none of
    /// its own, and a hand-out it makes again (a put of a callback's to the session's own
    /// subscribers) parks nothing: a let-go deferred after it is still held by the outer one.
    /// Turned red by a hand-out that takes the owner's place again inside one in flight, by a
    /// store where it is taken by a compare-and-swap (`Deliveries::unpark`).
    #[test]
    fn a_hand_out_inside_a_standing_hand_out_parks_nothing() {
        let (set, runs, node) = standing_parts();
        let _stands = set.stand();
        assert!(
            !set.delivers_here(),
            "CONTROL: parked, the thread delivers not"
        );
        set.hand(|| {
            assert!(set.delivers_here(), "the thread delivers");
            set.within(|own| assert!(!own, "and enters none of its own"));
            set.hand(|| {});
            assert!(set.delivers_here(), "the inner hand-out parked nothing");
            std::thread::spawn(move || {
                // SAFETY: the node stands for good, and is deferred once.
                unsafe { set.defer(core::ptr::NonNull::from(node)) };
            })
            .join()
            .expect("the deferrer");
            assert_eq!(runs.load(Ordering::SeqCst), 0, "held by the outer hand-out");
        });
        assert_eq!(runs.load(Ordering::SeqCst), 1, "paid as it parked");
        assert!(!set.delivers_here(), "parked again");
    }

    /// One thread stands at a time: its hand-out counts no delivery in, while a second thread's
    /// stand stands nothing and its hand-out enters a delivery as any thread's does; once the first
    /// stood down its hand-outs enter one too. Turned red by a stand that takes the place another
    /// thread holds (`Deliveries::stand`), or one left standing as it drops.
    #[test]
    fn one_thread_stands_at_a_time_and_stands_down_as_its_stand_drops() {
        let (set, _, _) = standing_parts();
        let stands = set.stand();
        set.hand(|| {
            assert_eq!(set.active.load(Ordering::SeqCst), 0, "counted in nothing");
        });
        std::thread::spawn(move || {
            let second = set.stand();
            assert!(!second.stands, "a second thread stands not");
            set.hand(|| {
                assert_eq!(set.active.load(Ordering::SeqCst), 1, "entered a delivery");
            });
        })
        .join()
        .expect("the second thread");
        set.hand(|| {
            assert_eq!(
                set.active.load(Ordering::SeqCst),
                0,
                "the first still stands"
            );
        });
        drop(stands);
        set.hand(|| {
            assert_eq!(
                set.active.load(Ordering::SeqCst),
                1,
                "stood down, entered one"
            );
        });
    }
}
