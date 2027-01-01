// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Links over a transport the program supplies, on the cooperative engine.
//!
//! The transport is the engine-neutral [`AppTransport`] of `wz-session-core`. This module makes
//! the cooperative engine's link seams of it: a [`StreamSocket`] and a [`DatagramSocket`] over a
//! link's handle, a [`GroupTransport`] over a group the program joins, and [`AppLinks`], the
//! session shell's [`SessionLinks`] over all of them, so a session of this engine opens no socket of the system's when a transport is given.
//!
//! # Listening
//!
//! A listener carries nothing itself: the program accepts on it each stream, or each source that
//! sends datagrams to it, and the table holds each as a link of its own
//! (`wz_session_core::app_link_table`). A `tcp/` listener yields a stream link for each accepted
//! stream, a `udp/` one a datagram link for each accepted source, and each is the link of a
//! session run as the acceptor, as a connection taken off a socket's port is. The program has told
//! the sources apart, so a datagram link it accepted is one source's alone: each of its datagrams
//! is read as that source's, whatever the program names with it.
//!
//! # What the program does not take
//!
//! The program may take part of what it is offered or none (would-block). A stream's write offers
//! it once and answers what it took; the rest of the frame stays in the link's send ring, the one
//! place it is kept, and is written on by the next step that finds the program taking bytes
//! (`stream_link`'s `rest`). Until then the link has no room for another frame, as a socket
//! whose send buffer is full has none, so a program slower to take bytes than the session sends
//! them holds the writer back and does not end the link. On a link of a session its program
//! drives, a write from another thread than its drive thread takes nothing and leaves the frame for the drive thread's next
//! step (zext.h, THE DRIVE OF A SESSION). A sender that waits for room from outside the link's
//! loop ([`AppWaits`]) waits for the program to take bytes again, as the link does.
//!
//! # Waiting
//!
//! A wait for input, and an open the program finishes later, are made on the host by parking the
//! thread with a waker the program's calls wake (a host target, POSIX or Windows, whose locks and
//! condition variables are `wz-host-sync`'s with `std` or without). An image has no
//! thread to park: there a wait looks at the table for a bounded number of turns and returns, and
//! the engine's loop comes back to it.
//!
//! On the host a link also names its input to the thread that steps its session
//! ([`SessionDatagramLink::input_wait`](crate::session_drive::SessionDatagramLink::input_wait)),
//! which that thread waits on with the transport's waits ([`AppWaits`]) and nothing of the session
//! held, and the links of
//! [`AppLinks::waited_by_owner`] leave their waiting to it: their loop reads what is queued and
//! does not wait. A link that waits in its own loop waits a tick at a time inside the step, under
//! the session's lock, so a thread that takes the session for a call (a get, a declaration) finds
//! it held nearly always, and the read task, which takes it again at once, keeps it.

use core::cell::Cell;
use core::ffi::c_int;
use core::marker::PhantomData;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use core::ptr::{addr_of_mut, NonNull};

use wz_session_core::app_link_table::{
    AcceptRead, AppLinkKind, DatagramFacts, DatagramRead, HeldTable, LinkHandle, LinkInterest,
    OpenProgress, StreamHold, StreamRead, DATAGRAM_MAX,
};
use wz_session_core::app_transport::{
    AppTransport, RowsLease, Sent, SessionTransport, TransportHold,
};
use wz_session_core::byte_cells::ByteBuf;
use wz_session_core::group_locator::GroupLocator;
use wz_session_core::link::{LostCause, DEFAULT_LINK_MTU};

use crate::atomic::{AtomicU32, Ordering};
use crate::datagram_loss::DatagramLoss;
use crate::erased_socket::{
    ErasedSocket, HoldsSocket, OneDatagram, OneOf, OneStream, PlacedSockets,
};
use crate::group_transport::{
    GroupBuffer, GroupHalves, GroupLent, GroupOpen, GroupReceive, GroupRx, GroupSend, GroupSource,
    GroupTransport, GroupsApart, RxBytes, SplitGroup,
};
use crate::ip_link::BodyOf;
use crate::ip_stack::{IpPump, LinkPlace};
use crate::kept::{Shared, SharedClaim};
use crate::link_cells::{CellRc, CellSource, CountKind, OneTask};
use crate::link_storage::{BufferSource, LinkBuffers, RxRegion};
use crate::session_drive::{
    BodyPlace, IpLocator, KeepDial, LentRows, LinkListener, LinkProto, LinkWait, LinkWaits,
    Locator, NoWaits, PendingDial, PortOpen, SessionLinks, StackWake, WaitOn, LOOK_US,
};
use crate::session_runtime::{LinksEntropy, NoEntropy};
use crate::stream_link::{
    DialPeer, HeldInput, Opening, StreamEnds, StreamSocket, Taken, STREAM_RX_CAPACITY,
};
use crate::udp_link::{DatagramSocket, Received, UDP_RX_CAPACITY};
use wz_session_core::entropy::EntropyHolding;
use wz_session_core::transport_refusal::LinkOpenError;

/// The longest an open waits for the program to report the link up, in milliseconds: the
/// connect timeout of a zenoh-pico session, which this engine's dial is held to as a whole.
const OPEN_WAIT_MS: u64 = 10_000;

/// Why a call on a link over the program's transport failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppLinkError {
    /// The link is closed.
    Closed,
    /// The program's send failed, or took part of a datagram.
    Failed,
    /// The program could not take a datagram now; it was not sent.
    WouldBlock,
    /// A socket of this kind is opened through [`AppLinks`], never bound on its own.
    NotCarried,
    /// The link ended, for the cause the event that ended it decided, or the one the program
    /// stated (`AppLinkTable::end_cause`): what every reach that meets the end is told.
    Ended(LostCause),
}

/// Waiting on a link: parking the waiting thread until the link's wake comes (`wait_parked`),
/// or looking for a bounded number of turns on an image (`wait_turns`). The build names one of
/// them `wait`.
#[cfg(any(unix, windows))]
use wait_parked as wait;
#[cfg(not(any(unix, windows)))]
use wait_turns as wait;

/// The wait of a host: each link owns one wake, made with the link, and every wait on it hands the
/// program's calls that wake's one waker. A wait therefore allocates nothing, however often a
/// session's read waits on its link (once a turn), and every thread that waits on the link (its
/// read, a publisher waiting for room) is woken and looks again. The lock and the condition
/// variable are the host's (`wz-host-sync`), with `std` or without, which take no memory either.
/// They are the threads' (`RawLock`) in a build of one thread too: a program's thread that hands
/// the transport bytes wakes a session's wait while a call of the library stands in it
/// (`wz_session_core::app_transport`).
#[cfg(any(unix, windows))]
mod wait_parked {
    use crate::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};
    use crate::kept::Shared;
    use crate::session_drive::WakePlace;
    use core::alloc::Layout;
    use core::marker::PhantomData;
    use core::ptr::NonNull;
    use core::task::{RawWaker, RawWakerVTable, Waker};
    use core::time::Duration;

    use wz_host_sync::in_place::{Condvar, Mutex};
    use wz_host_sync::RawLock;

    /// The orders of the four accesses that keep a wake from passing a waiter by: the wake raises
    /// the count (`COUNT`) and then reads the waiters (`LOOK`); a waiter counts itself (`RAISE`)
    /// and then reads the count again (`AGAIN`). Each side is a store and then a load of the other
    /// side's location, the shape of Dekker's mutual exclusion, and only one total order of the
    /// four keeps both loads from reading the value before the other side's store (store
    /// buffering): `Release` and `Acquire` order no store before a later load of another
    /// location. With all four `SeqCst`, either the wake reads the waiter and takes the lock to
    /// notify it, or the waiter's second read finds the raised count and it does not sleep. The
    /// model checker's tests lower one of them at a time, or take the second read away
    /// (`RECHECKS`), and each finds the waiter left asleep.
    trait Orders {
        const COUNT: Ordering = Ordering::SeqCst;
        const LOOK: Ordering = Ordering::SeqCst;
        const RAISE: Ordering = Ordering::SeqCst;
        const AGAIN: Ordering = Ordering::SeqCst;
        const RECHECKS: bool = true;
    }

    /// The orders a build runs with: every one above.
    impl Orders for () {}

    /// The bit of a gate's word of waiters that says a wake beside is named
    /// ([`Waits::wake_beside`]), so a wake reads in one load whether anything waits on it.
    const BESIDE: u32 = 1 << 31;

    /// The bit of the same word that says the bell of the sends that wait was rung since a wait last
    /// took it ([`Waits::take_rung`]). It lies there as a ring is rare, so its locked instruction costs
    /// no wake, and takes no memory of its own.
    const RUNG: u32 = 1 << 30;

    /// The bit of the same word that says the close of the links' session began
    /// ([`Waits::close_began`]).
    const CLOSES: u32 = 1 << 29;

    /// The count of a link's wakes and the threads that sleep until it moves. A wake that finds no
    /// waiter counted raises the count and takes no lock; one that finds a waiter takes the lock
    /// the waiters sleep under, so a waiter between its count and its sleep has gone to sleep
    /// before the notification, and notifies them.
    struct Gate<O: Orders = ()> {
        wakes: AtomicU32,
        /// The waiters counted, in the bits below [`CLOSES`], that bit, [`RUNG`] and [`BESIDE`].
        waiting: AtomicU32,
        lock: Mutex<(), RawLock>,
        changed: Condvar<RawLock>,
        orders: PhantomData<O>,
    }

    impl<O: Orders> Gate<O> {
        fn new() -> Self {
            Self {
                wakes: AtomicU32::new(0),
                waiting: AtomicU32::new(0),
                lock: Mutex::const_new(RawLock::new(), ()),
                changed: Condvar::over(),
                orders: PhantomData,
            }
        }

        /// The count, read before a waiter looks at what it waits for: a wake after the look is
        /// a change of it, and what a wake marked before it was counted is what the look finds.
        fn seen(&self) -> u32 {
            self.wakes.load(Ordering::SeqCst)
        }

        /// Count a wake, and notify the waiters where any is counted: the word of waiters as the
        /// wake read it, whose [`BESIDE`] the caller reads.
        fn wake(&self) -> u32 {
            self.wakes.fetch_add(1, O::COUNT);
            let waiting = self.waiting.load(O::LOOK);
            if waiting & !(BESIDE | RUNG | CLOSES) != 0 {
                drop(self.lock.lock());
                self.changed.notify_all();
            }
            waiting
        }

        /// Sleep until the count is no longer `seen`, or `left` has passed when it is given.
        fn wait_past(&self, seen: u32, left: Option<Duration>) {
            let guard = self.lock.lock();
            self.waiting.fetch_add(1, O::RAISE);
            // The count read again after the waiter is counted, under the lock: a wake that read
            // no waiter was counted before this read, which then finds it.
            let mut assumed = !O::RECHECKS;
            let mut unchanged =
                |_: &mut ()| core::mem::take(&mut assumed) || self.wakes.load(O::AGAIN) == seen;
            match left {
                Some(left) => drop(self.changed.wait_timeout_while(guard, left, unchanged)),
                None => {
                    let mut guard = guard;
                    while unchanged(&mut guard) {
                        guard = self.changed.wait(guard);
                    }
                }
            }
            // A wake that still reads this waiter takes the lock and notifies nobody: a cost, not
            // a wake lost, so the order is the least.
            self.waiting.fetch_sub(1, Ordering::Relaxed);
        }

        /// Sleep until the count is no longer `seen`, for at most `within_ms`, which the host counts:
        /// whether that time ran out. It may end sooner with neither.
        fn wait_once(&self, seen: u32, within_ms: u64) -> bool {
            let guard = self.lock.lock();
            self.waiting.fetch_add(1, O::RAISE);
            // Read again once counted, as in `Self::wait_past`.
            let ran_out = self.wakes.load(O::AGAIN) == seen
                && self.changed.wait_timeout_ms(guard, within_ms).1;
            self.waiting.fetch_sub(1, Ordering::Relaxed);
            ran_out
        }

        /// Mark a wake beside named, for every wake from now on.
        fn name_beside(&self) {
            // What a wake that reads the mark wakes is read under the lock of the wake beside,
            // which the naming took and let go of before it: the mark orders nothing of its own.
            self.waiting.fetch_or(BESIDE, Ordering::Relaxed);
        }

        /// Mark the close of the links' session begun.
        fn close_began(&self) {
            // Read by the waits of the thread that closes alone: it orders nothing of another's.
            self.waiting.fetch_or(CLOSES, Ordering::Relaxed);
        }

        /// Whether it was ([`Self::close_began`]).
        fn closes(&self) -> bool {
            self.waiting.load(Ordering::Relaxed) & CLOSES != 0
        }

        /// Mark the bell rung, for the wake that follows: a waiter that finds the wake counted finds
        /// the mark.
        fn ring(&self) {
            self.waiting.fetch_or(RUNG, Ordering::Release);
        }

        /// Whether the bell was rung since the last take, which makes it quiet.
        fn take_rung(&self) -> bool {
            self.waiting.load(Ordering::Acquire) & RUNG != 0
                && self.waiting.fetch_and(!RUNG, Ordering::AcqRel) & RUNG != 0
        }
    }

    /// The count of the wakes a link has had and its waiters ([`Gate`]), the wake of another
    /// stack's that each of these wakes as well ([`Waits::wake_beside`]), the marks of the two
    /// wakes, and the datagrams the links lost since they were last asked: here as the wake is what
    /// every link of a session, and the session, hold in common. The two marks and the count lie
    /// apart: a mark in one word with them could be raised by a locked instruction alone, and the
    /// stack's is raised by every wake of it.
    struct LinkWake {
        gate: Gate,
        beside: Mutex<Option<Waker>, RawLock>,
        /// The stack's wake was woken since a wait last took it.
        woken: AtomicBool,
        /// The wake beside was written since the wait over it last ended ([`Waits::beside_waited`]).
        beside_written: AtomicBool,
        /// The datagrams lost, held at the most it counts.
        not_made: AtomicU16,
    }

    impl LinkWake {
        fn new() -> Self {
            Self {
                gate: Gate::new(),
                beside: Mutex::const_new(RawLock::new(), None),
                woken: AtomicBool::new(false),
                beside_written: AtomicBool::new(false),
                not_made: AtomicU16::new(0),
            }
        }

        /// Wake every waiter, and the wake beside these unless it was written since the wait over
        /// it last ended: what that wake is for is looked at after the wait ends, so a second
        /// write before then tells nothing new.
        ///
        /// A mark that stands says the wake beside holds a write no wait took, or is being given
        /// one, so the next wait over it ends at once: the mark is raised ahead of the write by
        /// the wake that makes both, and lowered by the wait that took the write alone
        /// (`Waits::beside_waited`). A look that makes no wait over that wake leaves both.
        /// With no waiter counted and the wake beside
        /// written or none named, no lock is taken.
        fn wake(&self) {
            if self.gate.wake() & BESIDE == 0 {
                return;
            }
            // Written whether it stands or not: one left out still publishes what its caller marked
            // before it to the wait's own write in `Waits::beside_waited`. Made before the lock, so
            // a wake that finds the wake beside written takes none.
            if self.beside_written.swap(true, Ordering::AcqRel) {
                return;
            }
            if let Some(beside) = self.beside.lock().as_ref() {
                beside.wake_by_ref();
            }
        }
    }

    /// The table of a wake's wakers: each holds a count of the wake, as `Arc`'s waker holds its
    /// value, so a waker the program keeps past the session keeps the wake and the memory it lies
    /// in. The stack's waker is a word of the same wake with [`STACK_BIT`] set, which marks the
    /// wake woken before it wakes the waiters, and the bell's one with [`BELL_BIT`] set, which marks
    /// it rung: one table, and one body of each call, for the three.
    const WAKER: RawWakerVTable =
        RawWakerVTable::new(clone_word, wake_word, wake_word_by_ref, let_go);

    /// The bit of a waker's word that makes it the stack's: clear in every wake's place, which is
    /// aligned past it.
    const STACK_BIT: usize = 1;

    /// The bit of a waker's word that makes it the bell's, clear in every wake's place as well.
    const BELL_BIT: usize = 2;

    const _: () = assert!(core::mem::align_of::<LinkWake>() > STACK_BIT | BELL_BIT);

    /// A waker of `wake`, the stack's or the bell's where `kind` is that bit and the links' where it
    /// is none, which takes the count `wake` is.
    fn waker_of(wake: Shared<LinkWake>, kind: usize) -> Waker {
        let at = Shared::into_raw(wake).as_ptr().cast_const().cast::<()>();
        let word = at.map_addr(|addr| addr | kind);
        // SAFETY: the word is a wake's place, the bits of its kind aside, with a count of it handed over,
        // which each call of the table reads as such and gives back once.
        unsafe { Waker::from_raw(RawWaker::new(word, &WAKER)) }
    }

    /// The wake a waker's word names.
    ///
    /// # Safety
    /// `word` is a word [`waker_of`] made, whose count is still held.
    unsafe fn wake_at(word: *const ()) -> NonNull<LinkWake> {
        let at = word.map_addr(|addr| addr & !(STACK_BIT | BELL_BIT));
        // SAFETY: the caller's: the word is a wake's place, which is not null, those bits cleared.
        unsafe { NonNull::new_unchecked(at.cast_mut().cast::<LinkWake>()) }
    }

    unsafe fn clone_word(word: *const ()) -> RawWaker {
        // SAFETY: the waker being cloned holds a count for this call; the count taken here is the
        // clone's, which names the same wake by the same word.
        let held = unsafe { Shared::another_of(wake_at(word)) };
        let _ = Shared::into_raw(held);
        RawWaker::new(word, &WAKER)
    }

    // Out of line, so the call that consumes its waker wakes by this one body.
    #[inline(never)]
    unsafe fn wake_word_by_ref(word: *const ()) {
        // SAFETY: the waker's count holds the wake for this call.
        let wake = unsafe { wake_at(word).as_ref() };
        // A waker is of one kind (`waker_of`), so the stack's, which every move of the session's
        // clock wakes, is not asked whether it is the bell's.
        if word.addr() & STACK_BIT != 0 {
            wake.woken.store(true, Ordering::Release);
        } else if word.addr() & BELL_BIT != 0 {
            wake.gate.ring();
        }
        wake.wake();
    }

    unsafe fn wake_word(word: *const ()) {
        // SAFETY: the waker is consumed: woken under its count, then the count given back.
        unsafe {
            wake_word_by_ref(word);
            let_go(word);
        }
    }

    unsafe fn let_go(word: *const ()) {
        // SAFETY: the waker's count, handed out by `waker_of` or `clone_word`, is taken back once.
        drop(unsafe { Shared::from_raw(wake_at(word)) });
    }

    /// The bound of a look ([`super::LOOK_US`]) as a wait counts it.
    const LOOK_MS: u64 = super::LOOK_US.div_ceil(1_000);

    /// When a wait of `timeout_ms` ends: on the session's clock when the links were given one
    /// ([`Waits::count_on`]), else on the host's monotonic clock (`wz_host_sync::monotonic_ns`),
    /// with `std` or without. A session has one source of time, so a due on a clock the program
    /// moves never reads the host's. A look is no due: its waiter bounds it because nothing
    /// announces what it looks for, so it ends on the host's clock however long the program leaves
    /// its own where it stands. Nor is one of a session that closes ([`Waits::close_began`]): the
    /// program moves its clock no more until the close it waits in returns, so the wait ends on
    /// whichever of the two clocks passes its bound first.
    struct Deadline {
        clock: Option<super::LinkClock>,
        at_ns: u64,
        /// When it ends on the host's clock as well, of a wait on the session's in its close.
        host_at_ns: Option<u64>,
    }

    impl Deadline {
        /// The end of a wait of `timeout_ms` begun now, of a session whose close began where
        /// `closes`.
        fn after_ms(clock: Option<super::LinkClock>, timeout_ms: u64, closes: bool) -> Self {
            let clock = clock.filter(|_| timeout_ms > LOOK_MS);
            let bound_ns = timeout_ms.saturating_mul(1_000_000);
            let at_ns = Self::now_ns(clock).saturating_add(bound_ns);
            let host_at_ns = (clock.is_some() && closes)
                .then(|| wz_host_sync::monotonic_ns().saturating_add(bound_ns));
            Self {
                clock,
                at_ns,
                host_at_ns,
            }
        }

        fn now_ns(clock: Option<super::LinkClock>) -> u64 {
            clock.map_or_else(wz_host_sync::monotonic_ns, |clock| {
                super::clock_now_ns(&clock)
            })
        }

        /// What is left of the wait, `None` once it has passed: on the host's clock the time
        /// left, a deadline past what the clock counts leaving the longest wait it counts; on the
        /// session's, no bound of the host's (`Some(None)`), since each move of that clock wakes
        /// the wait through the session's watch of it, which wakes the links' wake, and it reads
        /// the clock again. In the session's close the host's time left bounds that one too.
        fn left(&self) -> Option<Option<Duration>> {
            let now = Self::now_ns(self.clock);
            if now >= self.at_ns {
                return None;
            }
            let host_left = |at_ns: u64, now: u64| match at_ns.saturating_sub(now) {
                0 => None,
                left => Some(Some(Duration::from_nanos(left))),
            };
            match (self.clock, self.host_at_ns) {
                (None, _) => host_left(self.at_ns, now),
                (Some(_), None) => Some(None),
                (Some(_), Some(at_ns)) => host_left(at_ns, wz_host_sync::monotonic_ns()),
            }
        }
    }

    /// The waits of the links: the waker of their wake, made once in the place the session lends
    /// it ([`Self::lend`]), which every wait hands the program's calls; its word names the wake and
    /// its count holds it, so the waker is all the waits hold of it. A clone is a second reference
    /// to the same wake, for a wait on a link made from outside the loop that owns it. Waits that
    /// were lent no wake park on none: each wait looks once and returns, as an image's waits do.
    #[derive(Clone)]
    pub(super) struct Waits {
        waker: Option<Waker>,
        /// The session's clock every bounded wait counts on, when it is one the program moves: a
        /// copy that holds none of it, so each clone of these reads it with no count.
        clock: Option<super::LinkClock>,
    }

    impl Waits {
        /// The place a wake takes ([`Self::lend`]).
        pub(super) const LAYOUT: Layout = Shared::<LinkWake>::layout();

        /// The waits of new links, which have no wake until one is lent them.
        pub(super) const fn new() -> Self {
            Self {
                waker: None,
                clock: None,
            }
        }

        /// The waits of new links, with a wake of the heap: the waits of links no session lends a
        /// wake, as an `Arc` would make it, a heap with no room for it ending the program.
        #[cfg(test)]
        pub(super) fn heap() -> Self {
            let mut waits = Self::new();
            if waits.lend_heap().is_err() {
                alloc::alloc::handle_alloc_error(Self::LAYOUT);
            }
            waits
        }

        /// Make the wake in `place`, which the waits and each clone made of them from now on wait
        /// on. Waits that have a wake keep it, and leave the place as it was.
        ///
        /// # Safety
        /// `place.at` is aligned and valid for writes of [`Self::LAYOUT`], and used by nothing
        /// else while a count of its memory is held.
        pub(super) unsafe fn lend(&mut self, place: WakePlace) {
            if self.waker.is_none() {
                // SAFETY: the caller's.
                let wake = unsafe { Shared::placed(place.at, LinkWake::new(), &place.memory) };
                self.keep(wake);
            }
        }

        /// Make the wake of the heap, as [`Self::lend`] makes it in a place: `Err` with the bytes
        /// it takes when the heap has no room for it, the waits as they were. Waits that have a
        /// wake keep it: a second of the heap would be the same wake.
        pub(super) fn lend_heap(&mut self) -> Result<(), usize> {
            if self.waker.is_none() {
                let wake = Shared::try_boxed(LinkWake::new()).map_err(|_| Self::LAYOUT.size())?;
                self.keep(wake);
            }
            Ok(())
        }

        /// Wait on `wake` from now on.
        fn keep(&mut self, wake: Shared<LinkWake>) {
            self.waker = Some(waker_of(wake, 0));
        }

        /// The waker of the wake lent, and the wake it names.
        fn lent(&self) -> Option<(&Waker, &LinkWake)> {
            self.waker.as_ref().map(|waker| {
                // SAFETY: every waker held here is one `waker_of` made, whose count holds the wake
                // for as long as the waker is held.
                (waker, unsafe { wake_at(waker.data()).as_ref() })
            })
        }

        /// Count every bounded wait on these longer than a look ([`Deadline`]), and on each clone
        /// made of them from now on, on `clock`, the session's, whose every move wakes them
        /// through the session's watch of it.
        pub(super) fn count_on(&mut self, clock: super::LinkClock) {
            self.clock = Some(clock);
        }

        /// The session's close began: each bounded wait made from now on over this wake ends on the
        /// host's clock as well as on the session's ([`Deadline`]). Nothing where no wait counts on
        /// the session's.
        pub(super) fn close_began(&self) {
            if self.clock.is_none() {
                return;
            }
            if let Some((_, wake)) = self.lent() {
                wake.gate.close_began();
            }
        }

        /// Whether a wait of `timeout_ms` made now ends on the host's clock.
        #[cfg(test)]
        pub(super) fn ends_by_the_host(&self, timeout_ms: u64) -> bool {
            let closes = self.lent().is_some_and(|(_, wake)| wake.gate.closes());
            matches!(
                Deadline::after_ms(self.clock, timeout_ms, closes).left(),
                Some(Some(_))
            )
        }
    }

    impl Waits {
        /// The stack's wake of these: a waker of its own, made when asked, that ends a wait on
        /// them from any thread, and is taken by the wait that finds it ([`Self::take_woken`]).
        pub(super) fn stack_waker(&self) -> Option<Waker> {
            self.another(STACK_BIT)
        }

        /// The bell of these: as [`Self::stack_waker`], taken by [`Self::take_rung`] alone.
        pub(super) fn bell_waker(&self) -> Option<Waker> {
            self.another(BELL_BIT)
        }

        /// A waker of `kind` of the wake lent, with a count of its own.
        fn another(&self, kind: usize) -> Option<Waker> {
            self.waker.as_ref().map(|waker| {
                // SAFETY: the held waker's count holds the wake while this one takes its own.
                waker_of(unsafe { Shared::another_of(wake_at(waker.data())) }, kind)
            })
        }

        /// Whether the bell was rung since a wait last took it; taking it makes it quiet.
        pub(super) fn take_rung(&self) -> bool {
            self.lent().is_some_and(|(_, wake)| wake.gate.take_rung())
        }

        /// Whether the stack's wake was woken since a wait last took it; taking it makes it quiet.
        pub(super) fn take_woken(&self) -> bool {
            self.lent()
                .is_some_and(|(_, wake)| wake.woken.swap(false, Ordering::AcqRel))
        }

        /// Wait for the stack's wake, for at most `within_ms` of the host's time: `false` once that
        /// ran out with it quiet.
        pub(super) fn wait_woken(&self, within_ms: u64) -> bool {
            let Some((_, wake)) = self.lent() else {
                return true;
            };
            let seen = wake.gate.seen();
            if self.take_woken() {
                return true;
            }
            let ran_out = wake.gate.wait_once(seen, within_ms);
            // Taken however the wait ended, so the next one waits for the next wake.
            self.take_woken() || !ran_out
        }

        /// The waker every wait on these hands the program's calls.
        pub(super) fn waker(&self) -> Option<&Waker> {
            self.waker.as_ref()
        }

        /// Wake `waker` as well at every wake of these from now on, in place of any named before.
        pub(super) fn wake_beside(&self, waker: &Waker) -> bool {
            let Some((_, wake)) = self.lent() else {
                return false;
            };
            *wake.beside.lock() = Some(waker.clone());
            wake.gate.name_beside();
            true
        }

        /// The wait over the wake beside these ended, after it drained that wake where it found it
        /// written: the next wake of these writes it again. Lowered after the drain and before
        /// anything is looked at again, so a wake left out between the two marked what that look
        /// finds; lowered after the look, it would be lost.
        pub(super) fn beside_waited(&self) {
            if let Some((_, wake)) = self.lent() {
                wake.beside_written.swap(false, Ordering::AcqRel);
            }
        }

        /// Count a datagram a link of these lost.
        #[cold]
        pub(super) fn count_not_made(&self) {
            let Some((_, wake)) = self.lent() else {
                return;
            };
            let mut lost = wake.not_made.load(Ordering::Relaxed);
            // Held at the most it counts: a count that wrapped would tell of none.
            while let Some(counted) = lost.checked_add(1) {
                match wake.not_made.compare_exchange_weak(
                    lost,
                    counted,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return,
                    Err(now) => lost = now,
                }
            }
        }

        /// The datagrams lost since the last take, counted anew from here, and no more than the
        /// count holds.
        pub(super) fn take_not_made(&self) -> u32 {
            self.lent().map_or(0, |(_, wake)| {
                // A program that lost none pays a read.
                if wake.not_made.load(Ordering::Relaxed) == 0 {
                    return 0;
                }
                u32::from(wake.not_made.swap(0, Ordering::Relaxed))
            })
        }

        /// Whether the wake beside these is marked written.
        #[cfg(all(test, feature = "model", feature = "link-settings"))]
        pub(super) fn beside_marked(&self) -> bool {
            self.lent()
                .is_some_and(|(_, wake)| wake.beside_written.load(Ordering::SeqCst))
        }

        /// Wait up to `timeout_ms` while `look` answers that what it looks for is pending, handing
        /// it the waker the program's calls wake the link's waiters by. Waits lent no wake look
        /// once.
        pub(super) fn wait_while(&self, timeout_ms: u64, look: &mut dyn super::Look) {
            let Some((waker, wake)) = self.lent() else {
                let _ = look.pending(None);
                return;
            };
            // A wait of no time is a look: it makes no deadline, reads no clock and parks on
            // nothing a waker would end.
            if timeout_ms == 0 {
                let _ = look.pending(None);
                return;
            }
            let deadline = Deadline::after_ms(self.clock, timeout_ms, wake.gate.closes());
            loop {
                // The wakes counted before the look, so a wake between its answer and the wait
                // ends the wait at once.
                let seen = wake.gate.seen();
                if !look.pending(Some(waker)) {
                    return;
                }
                let Some(left) = deadline.left() else {
                    return;
                };
                wake.gate.wait_past(seen, left);
            }
        }
    }

    /// The wake's gate under the model checker: a wake and a waiter on two threads, every schedule
    /// of them up to the checker's bound and every value the memory model lets each load read; and
    /// a wake on the thread that holds the wake's locks, which a take of either leaves waiting on
    /// itself, reported as a deadlock.
    #[cfg(all(test, feature = "model"))]
    mod searches {
        extern crate std;

        use super::*;
        use alloc::sync::Arc;
        use std::sync::atomic::AtomicUsize;
        use wz_host_sync::model::{check, scope};

        /// A waker that counts the times it was woken.
        struct Count(AtomicUsize);

        impl alloc::task::Wake for Count {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }

        /// Run `wakes` while this thread holds both locks of `wake`.
        fn with_locks_held(wake: &LinkWake, wakes: impl FnOnce()) {
            let _gate = wake.gate.lock.lock();
            let _beside = wake.beside.lock();
            wakes();
        }

        /// A wake that finds no waiter counted takes no lock: five moves of the session's clock,
        /// as the session's watch of a time base wakes the stack's waker at each, the links' waker
        /// and the stack's all end while their thread holds the wake's locks, with no waker beside
        /// named, and with one named once the first wake has written it. CONTROL: the first wake
        /// writes the waker beside. Turned red by a wake that takes its waiters' lock with none
        /// counted (the test of the count in `Gate::wake`), or the lock of the waker beside once it
        /// was written (the swap ahead of it in `LinkWake::wake`).
        #[test]
        fn a_wake_with_no_waiter_counted_takes_no_lock() {
            check(|| {
                let waits = Waits::heap();
                let stack = waits.stack_waker().expect("the stack's waker");
                let (links, wake) = waits.lent().expect("a wake of the heap");
                let every = || {
                    for _ in 0..5 {
                        stack.wake_by_ref();
                    }
                    links.wake_by_ref();
                    stack.wake_by_ref();
                };
                with_locks_held(wake, every);

                let written = Arc::new(Count(AtomicUsize::new(0)));
                let writes = || written.0.load(std::sync::atomic::Ordering::SeqCst);
                assert!(waits.wake_beside(&Waker::from(Arc::clone(&written))));
                links.wake_by_ref();
                assert_eq!(
                    writes(),
                    1,
                    "CONTROL: the first wake writes the waker beside"
                );
                with_locks_held(wake, every);
                assert_eq!(writes(), 1, "written once until the wait over it ends");
            });
        }

        /// CONTROL of the one above: with a waiter counted, the wake takes the lock, which its
        /// own thread holds.
        #[test]
        #[should_panic(expected = "deadlock")]
        fn a_wake_with_a_waiter_counted_takes_the_lock() {
            check(|| {
                let waits = Waits::heap();
                let (links, wake) = waits.lent().expect("a wake of the heap");
                wake.gate.waiting.fetch_add(1, Ordering::SeqCst);
                with_locks_held(wake, || links.wake_by_ref());
            });
        }

        /// A waiter that read the count before the wake was counted sleeps past it, the wake made
        /// on a thread of its own: a wake that passes the waiter by leaves it asleep with nothing
        /// to wake it, which the checker reports as a deadlock.
        fn a_wake_ends_the_wait<O: Orders + Send + Sync + 'static>(_orders: O) {
            check(|| {
                let gate = Gate::<O>::new();
                let seen = gate.seen();
                scope(|threads| {
                    threads.spawn(|| {
                        gate.wake();
                    });
                    gate.wait_past(seen, None);
                });
            });
        }

        /// A wait for the stack's wake alone (`Waits::wait_woken`) ends at the wake with none of its
        /// time gone and takes it, in whichever order the two threads come, and one no wake ends runs
        /// out its time; neither reads the host's clock. Turned red by a wait that passes the wake
        /// by or leaves it for the next one, or one bounded by a reading of the clock.
        #[test]
        fn the_stacks_wake_ends_a_wait_for_it_with_its_time_left() {
            use wz_host_sync::model::{clock_reads, now_ns};
            check(|| {
                let waits = Waits::heap();
                let stack = waits.stack_waker().expect("the stack's waker");
                let before = now_ns();
                scope(|threads| {
                    threads.spawn(|| stack.wake_by_ref());
                    assert!(waits.wait_woken(7), "the wake ends the wait");
                });
                assert_eq!(now_ns(), before, "none of its time went by");
                while waits.wait_woken(7) {}
                assert_eq!(
                    now_ns() - before,
                    7_000_000,
                    "the quiet wake's wait ran out"
                );
                assert_eq!(clock_reads(), 0, "the host's clock is not read");
            });
        }

        struct CountRelaxed;

        impl Orders for CountRelaxed {
            const COUNT: Ordering = Ordering::Relaxed;
        }

        struct LookRelaxed;

        impl Orders for LookRelaxed {
            const LOOK: Ordering = Ordering::Relaxed;
        }

        struct RaiseRelaxed;

        impl Orders for RaiseRelaxed {
            const RAISE: Ordering = Ordering::Relaxed;
        }

        struct AgainRelaxed;

        impl Orders for AgainRelaxed {
            const AGAIN: Ordering = Ordering::Relaxed;
        }

        struct NoRecheck;

        impl Orders for NoRecheck {
            const RECHECKS: bool = false;
        }

        /// With the orders a build runs with, no schedule leaves the waiter asleep. Turned red by
        /// any of the faults the tests below make.
        #[test]
        fn no_wake_passes_a_waiter_by_in_any_schedule() {
            a_wake_ends_the_wait(());
        }

        /// The count raised `Relaxed`: the waiter's second read may miss it while the wake reads
        /// no waiter yet.
        #[test]
        #[should_panic(expected = "deadlock")]
        fn a_count_raised_relaxed_passes_a_waiter_by() {
            a_wake_ends_the_wait(CountRelaxed);
        }

        /// The waiters read `Relaxed`: the wake may miss the waiter its count came after.
        #[test]
        #[should_panic(expected = "deadlock")]
        fn waiters_read_relaxed_pass_a_waiter_by() {
            a_wake_ends_the_wait(LookRelaxed);
        }

        /// The waiter counted `Relaxed`: the wake may read no waiter after the waiter's second
        /// read missed its count.
        #[test]
        #[should_panic(expected = "deadlock")]
        fn a_waiter_counted_relaxed_is_passed_by() {
            a_wake_ends_the_wait(RaiseRelaxed);
        }

        /// The count read again `Relaxed`: the read may miss a wake that read no waiter.
        #[test]
        #[should_panic(expected = "deadlock")]
        fn a_count_read_again_relaxed_passes_a_waiter_by() {
            a_wake_ends_the_wait(AgainRelaxed);
        }

        /// No second read after the waiter is counted: a wake counted before it, which read no
        /// waiter, leaves the waiter asleep.
        #[test]
        #[should_panic(expected = "deadlock")]
        fn a_waiter_that_does_not_read_again_is_passed_by() {
            a_wake_ends_the_wait(NoRecheck);
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod wait_turns {
    use core::task::Waker;

    use crate::atomic::{AtomicU32, Ordering};
    use crate::kept::Shared;

    /// How many times a wait looks at the table before it returns to the engine's loop.
    const TURNS: u32 = 1 << 12;

    /// The waits of the links on an image, which has no thread to park: no wake, and the datagrams
    /// the links lost since they were last asked, in the place the session lends a wake.
    #[derive(Clone)]
    pub(super) struct Waits {
        not_made: Option<Shared<AtomicU32>>,
    }

    impl Waits {
        /// The waits of new links, which count nothing until a place is lent them.
        pub(super) const fn new() -> Self {
            Self { not_made: None }
        }

        /// The place the count takes ([`Self::lend`]).
        pub(super) const LAYOUT: core::alloc::Layout = Shared::<AtomicU32>::layout();

        /// The waits of new links, with a count of the heap.
        #[cfg(test)]
        pub(super) fn heap() -> Self {
            let mut waits = Self::new();
            if waits.lend_heap().is_err() {
                alloc::alloc::handle_alloc_error(Self::LAYOUT);
            }
            waits
        }

        /// Make the count in `place`. Waits that have one keep it, and leave the place as it was.
        ///
        /// # Safety
        /// `place.at` is aligned and valid for writes of [`Self::LAYOUT`], and used by nothing
        /// else while a count of its memory is held.
        pub(super) unsafe fn lend(&mut self, place: crate::session_drive::WakePlace) {
            if self.not_made.is_none() {
                // SAFETY: the caller's.
                let count = unsafe { Shared::placed(place.at, AtomicU32::new(0), &place.memory) };
                self.not_made = Some(count);
            }
        }

        /// Make the count of the heap, as [`Self::lend`] makes it in a place: `Err` with the bytes
        /// it takes when the heap has no room for it.
        pub(super) fn lend_heap(&mut self) -> Result<(), usize> {
            if self.not_made.is_none() {
                let count =
                    Shared::try_boxed(AtomicU32::new(0)).map_err(|_| Self::LAYOUT.size())?;
                self.not_made = Some(count);
            }
            Ok(())
        }

        /// Count a datagram a link of these lost.
        #[cold]
        pub(super) fn count_not_made(&self) {
            if let Some(not_made) = self.not_made.as_ref() {
                not_made.fetch_add(1, Ordering::Relaxed);
            }
        }

        /// The datagrams lost since the last take, counted anew from here.
        pub(super) fn take_not_made(&self) -> u32 {
            self.not_made
                .as_ref()
                .map_or(0, |not_made| not_made.swap(0, Ordering::Relaxed))
        }

        /// Nothing to count: an image's wait is bounded by its turns, never by a clock.
        pub(super) fn count_on(&mut self, _clock: super::LinkClock) {}

        /// No wake: an image's wait looks and returns, and has no thread for one to wake.
        pub(super) fn stack_waker(&self) -> Option<Waker> {
            None
        }

        /// Never woken: an image makes no wake.
        pub(super) fn take_woken(&self) -> bool {
            false
        }

        /// No bell, as no wake.
        pub(super) fn bell_waker(&self) -> Option<Waker> {
            None
        }

        /// Never rung: an image makes no bell.
        pub(super) fn take_rung(&self) -> bool {
            false
        }

        /// Ended at once: an image has no thread that waits for a wake, and makes none.
        pub(super) fn wait_woken(&self, _within_ms: u64) -> bool {
            true
        }

        /// None: an image's wait hands the program's calls no waker.
        pub(super) fn waker(&self) -> Option<&Waker> {
            None
        }

        /// No wake to chain another to: an image's wait looks and returns.
        pub(super) fn wake_beside(&self, _waker: &Waker) -> bool {
            false
        }

        /// Nothing chained, so nothing to lower.
        pub(super) fn beside_waited(&self) {}

        /// An image's waits end by their turns, on no clock.
        pub(super) fn close_began(&self) {}

        /// Look while what `look` looks for is pending, for a bounded number of turns whatever the
        /// clock: an image's loop comes back, and an open's own deadline on the session's clock is
        /// the engine's.
        pub(super) fn wait_while(&self, _timeout_ms: u64, look: &mut dyn super::Look) {
            for _ in 0..TURNS {
                if !look.pending(None) {
                    return;
                }
                core::hint::spin_loop();
            }
        }
    }
}

/// What a wait on the links looks for ([`wait::Waits::wait_while`]). A trait and not a closure
/// behind its table: a closure's table carries a second copy of its body, the call that takes it.
trait Look {
    /// Whether what is looked for has still not come, `waker` kept for when it does.
    fn pending(&mut self, waker: Option<&core::task::Waker>) -> bool;
}

#[cfg(test)]
impl<F: FnMut(Option<&core::task::Waker>) -> bool> Look for F {
    fn pending(&mut self, waker: Option<&core::task::Waker>) -> bool {
        self(waker)
    }
}

/// A clock of a session's that the program moves (a time base it supplies), which the bounded
/// waits of its links over the program's transport count on ([`AppLinks::counted_on`]): an open
/// waited for is given up when the program says its time passed the bound, and not when the wall
/// clock's does.
///
/// A copy that holds none of the time base: the session's state lets go of its links before its hold
/// of the time base, whose memory is the program's again once the last hold went, so no link reads
/// the time after it. Each move of the
/// time wakes the links' waits through the session's one watch of it, which wakes their wake, so
/// no open of the links (a dial again, a group joined again) takes memory or a watch of its own.
#[cfg(any(feature = "time-base", test))]
pub type LinkClock = wz_node_time::time_base::TimeBaseRef;

/// What [`LinkClock`] is in a build without `time-base`: no program moves the clock, so the type
/// has no value and the links' waits count on the wall clock.
#[cfg(not(any(feature = "time-base", test)))]
#[derive(Clone, Copy)]
pub enum LinkClock {}

/// The session's clock now, in nanoseconds.
#[cfg(all(any(unix, windows), any(feature = "time-base", test)))]
fn clock_now_ns(clock: &LinkClock) -> u64 {
    clock.now_ns()
}

/// No reading: a build without `time-base` has no clock of the program's.
#[cfg(all(any(unix, windows), not(any(feature = "time-base", test))))]
fn clock_now_ns(clock: &LinkClock) -> u64 {
    match *clock {}
}

/// An end no locator named: the near end of a dialled link, which the program's stack chooses,
/// and a locator's whose address is none.
const UNNAMED: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);

/// The socket address a locator names, or [`UNNAMED`] when it names none.
fn socket_of(locator: &str) -> SocketAddr {
    use wz_session_core::locator_grammar::split_once_byte;
    let address = split_once_byte(locator, b'#').map_or(locator, |(address, _)| address);
    let address = split_once_byte(address, b'/').map_or(address, |(_, address)| address);
    wz_session_core::address_text::read_socket_addr(address.as_bytes()).unwrap_or(UNNAMED)
}

/// The locator of `endpoint` as the program is handed it for a link of `kind`: the endpoint's own
/// text before its metadata and its config, as the session keeps it, so naming a link to the
/// program writes no text. A text past its kind's bound (`AppLinkKind::longest_locator`), which
/// the transport hands no program, and the empty one of a link no endpoint names, name no link
/// this engine can open over it, a refusal a retry would meet again.
fn handed_text(kind: AppLinkKind, endpoint: &str) -> Result<&str, LinkOpenError> {
    handed_within(kind.longest_locator(), endpoint)
}

/// [`handed_text`] against `bound` bytes.
fn handed_within(bound: usize, endpoint: &str) -> Result<&str, LinkOpenError> {
    let locator = wz_session_core::locator_grammar::endpoint_locator(endpoint);
    (1..=bound)
        .contains(&locator.len())
        .then_some(locator)
        .ok_or(LinkOpenError::Unsupported)
}

/// Ask the program to open a link of `kind` for `locator`, held to the session's queue bound,
/// with no wait for its answer: the link, under way until the program reports it up
/// ([`Held::open_answer`]), and let go of when it drops. Every open of the links begins so: one
/// that waits ([`Held::opened`]) and a dial begun (`AppLinks::begin_initiator_for`).
fn begin_link(
    session: &SessionTransport,
    waits: &AppWaits,
    kind: AppLinkKind,
    locator: &str,
) -> Result<Held, LinkOpenError> {
    // A session that lent the table its rows has a link in each: the link is refused as one a
    // stack has no buffer left for, and asked again once one of them closes.
    let handle = session.begin_open(kind, locator)?;
    Ok(Held {
        transport: session.transport.clone(),
        handle,
        // The transport's one wake, so the open's wait and every wait after it, on this link or
        // on several of the transport's at once, hand the table the same waker.
        waits: waits.wake.clone(),
    })
}

/// [`begin_link`] for the link of `kind` `endpoint` names, named to the program by the endpoint's
/// own locator ([`handed_text`]).
#[inline(never)]
fn begin_endpoint(
    session: &SessionTransport,
    waits: &AppWaits,
    kind: AppLinkKind,
    endpoint: &str,
) -> Result<Held, LinkOpenError> {
    begin_link(session, waits, kind, handed_text(kind, endpoint)?)
}

/// What the program is asked for at `at`: a link of the kind `stream` for a `tcp/` locator and of
/// `datagram` for a `udp/` one; a `tls/` one, and one of no IP link, is not carried.
fn kind_at(
    at: Locator,
    stream: AppLinkKind,
    datagram: AppLinkKind,
) -> Result<(IpLocator, AppLinkKind), LinkOpenError> {
    let ip = at.as_ip().ok_or(LinkOpenError::Unsupported)?;
    match ip.proto {
        LinkProto::Tcp => Ok((ip, stream)),
        LinkProto::Udp => Ok((ip, datagram)),
        LinkProto::Tls => Err(LinkOpenError::Unsupported),
    }
}

/// A port of the program's transport: its link, and whether its open was under way when its
/// listen returned ([`Held::opened`]).
struct Port {
    held: Held,
    /// Whether the port's open is asked of the program at the session's steps: kept under way by
    /// its listen; a port whose listen waited for it listens from the start.
    under_way: bool,
}

impl Port {
    /// The next link the program accepted on the port, held with the port's own wake, and the
    /// address of the locator the program named for its remote end.
    #[inline(never)]
    fn accept(&self) -> Result<Option<(Held, SocketAddr)>, LinkOpenError> {
        let held = &self.held;
        let next = held.transport.with(|table| {
            table.next_accepted(held.handle, None, |handle, remote| {
                (handle, socket_of(remote))
            })
        });
        match next {
            AcceptRead::Accepted((handle, peer)) => {
                let held = Held::accepted(&held.transport, &held.waits, handle);
                Ok(Some((held, peer)))
            }
            AcceptRead::Empty => Ok(None),
            AcceptRead::End => Err(LinkOpenError::Unsupported),
        }
    }

    /// Where the port's open stands, for its listener ([`LinkListener::opening`]), which asks
    /// until it listens.
    fn opening(&self) -> PortOpen {
        match Self::answer(&self.held, self.under_way) {
            None => PortOpen::UnderWay,
            Some(Ok(())) => PortOpen::Listening,
            Some(Err(refused)) => PortOpen::Refused(refused),
        }
    }

    /// Where the open of the port `held` stands, kept under way by its open when `under_way`:
    /// `None` until the program said how it went, and up at once for a port whose open waited.
    fn answer(held: &Held, under_way: bool) -> Option<Result<(), LinkOpenError>> {
        if !under_way {
            return Some(Ok(()));
        }
        held.open_answer()
    }
}

/// One link of the program's transport as this engine's seams hold it: released when it drops.
struct Held {
    transport: TransportHold,
    handle: LinkHandle,
    /// The transport's wake ([`AppWaits`]), which every wait on the link hands the program's
    /// calls.
    waits: wait::Waits,
}

impl Held {
    /// Wait until the program says the link is up, for [`OPEN_WAIT_MS`] of the session's clock:
    /// what every open of the links that does not return before its answer ends with, a dial's, a
    /// port's and a group's. Not up in time, or refused, the link is let go of as it drops.
    ///
    /// The program of a session it drives says it on the drive thread alone, after this call, so
    /// there nothing is waited for and the open is kept under way: a port's listener, or the group's
    /// receive, answers where it stands at the session's steps ([`Port::answer`]), as a dial begun
    /// is asked (`PendingAppLink`).
    #[inline(never)]
    fn opened(self) -> Result<Port, LinkOpenError> {
        let looks = self.transport.waits_are_looks(self.handle);
        if !looks {
            let _ = until(
                &self.transport,
                self.handle,
                &self.waits,
                OPEN_WAIT_MS,
                Awaited::Opened,
            );
        }
        let under_way = match self.open_answer() {
            Some(answer) => {
                answer?;
                false
            }
            None if looks => true,
            None => return Err(LinkOpenError::Refused),
        };
        Ok(Port {
            held: self,
            under_way,
        })
    }

    /// Where the program's open of the link stands, asked with no wait: `None` while it is under
    /// way, `Ok` once the program reported the link up, and the refusal once the link closed
    /// before it was up.
    fn open_answer(&self) -> Option<Result<(), LinkOpenError>> {
        match self
            .transport
            .with(|table| table.poll_open(self.handle, None))
        {
            OpenProgress::Opening => None,
            OpenProgress::Open => Some(Ok(())),
            OpenProgress::Closed => Some(Err(LinkOpenError::Refused)),
        }
    }

    /// Whether what the calling thread sends waits for the program's next step
    /// ([`AppTransport::left_to_step`]).
    fn left_to_step(&self, stepped: bool) -> Option<bool> {
        self.transport.left_to_step(self.handle, stepped)
    }

    /// Whether the program still carries the link: neither closing nor closed.
    fn carries(&self) -> bool {
        self.transport
            .with(|table| table.state(self.handle))
            .is_some_and(|state| {
                !matches!(
                    state,
                    wz_session_core::app_link::AppLinkState::Closing
                        | wz_session_core::app_link::AppLinkState::Closed
                        | wz_session_core::app_link::AppLinkState::Withdrawing
                        | wz_session_core::app_link::AppLinkState::Refused
                )
            })
    }

    /// A link the program opened on its own (a stream or a source it accepted on a listener),
    /// held with the wake of the transport it came on, `waits` (its listener's).
    fn accepted(transport: &TransportHold, waits: &wait::Waits, handle: LinkHandle) -> Self {
        Self {
            transport: transport.clone(),
            handle,
            waits: waits.clone(),
        }
    }

    /// Offer the program `bytes` once, as far as it takes them now: how many it took, 0 when it
    /// would block (or the link is not writable yet).
    /// Off the drive thread of a session the program drives it is not called and nothing of the
    /// link is marked: it took nothing, and the drive thread's next step writes the frame on.
    fn send_once(&self, bytes: &[u8]) -> Result<usize, AppLinkError> {
        if bytes.is_empty() {
            return Ok(0);
        }
        self.taken(self.transport.send_once(self.handle, bytes))
    }

    /// What a send that came to `sent` took, or the error the link's end makes of it.
    // In line: two words of the answer a link's write makes each frame.
    #[inline(always)]
    fn taken(&self, sent: Sent) -> Result<usize, AppLinkError> {
        match sent {
            Sent::Took(taken) => Ok(taken),
            Sent::NotNow | Sent::Behind | Sent::Within | Sent::NotHere => Ok(0),
            Sent::Closed => Err(self.ended(AppLinkError::Closed)),
            Sent::Failed => Err(self.ended(AppLinkError::Failed)),
        }
    }

    /// Offer the program one datagram, whole or not at all, as [`Self::send_once`] does, the `waker`
    /// woken as the link takes a send again where it does not now. A datagram offered from a thread
    /// that may not call the program is not sent and is counted for the link's session
    /// ([`LinkWaits::take_sends_not_made`]), never dropped unseen.
    fn offer_datagram(&self, datagram: &[u8], waker: Option<&core::task::Waker>) -> Sent {
        if datagram.is_empty() {
            return Sent::Took(0);
        }
        let sent = self.transport.send_by(self.handle, datagram, waker);
        if sent == Sent::NotHere {
            self.waits.count_not_made();
        }
        sent
    }

    /// Offer the program one datagram, waiting for nothing: how many bytes of it went, all or
    /// none where the program answers as it must.
    fn send_datagram(&self, datagram: &[u8]) -> Result<usize, AppLinkError> {
        self.taken(self.offer_datagram(datagram, None))
    }

    /// [`Self::send_datagram`], answered as a datagram socket's send is ([`whole`]): one the
    /// program cannot take now is dropped, as a socket whose buffer is full drops it.
    fn send_whole(&self, datagram: &[u8]) -> Result<(), AppLinkError> {
        whole(datagram, self.send_datagram(datagram)?)
    }

    /// [`Self::send_whole`] of a link that keeps the datagram the program did not take: one offered
    /// from a thread that may not call the program is not counted, the drive thread's next step
    /// offering it.
    fn send_kept(&self, datagram: &[u8]) -> Result<(), AppLinkError> {
        whole(datagram, self.send_once(datagram)?)
    }

    /// [`Self::send_whole`] by a sender that waits, for up to `wait_us` in all: until the program
    /// has room for the datagram, and for its turn behind another thread's call out on the link.
    /// Dropped once the time ran out. Ended while it waits, the link answers the next offer with its
    /// end.
    fn send_held(&self, datagram: &[u8], wait_us: u32) -> Result<(), AppLinkError> {
        let mut sent = self.offer_datagram(datagram, None);
        if Turn::may_come(sent) {
            sent = self.send_in_turn(datagram, wait_us);
        }
        whole(datagram, self.taken(sent)?)
    }

    /// Offer `datagram` again as each call another thread has out on the link returns and as the
    /// program has room, for up to `wait_us` in all: what the last offer came to. The time is
    /// bounded because a program may never say that it has room, and because two threads, each
    /// inside a call on the link the other sends on, would wait for one another for ever.
    #[cold]
    #[inline(never)]
    fn send_in_turn(&self, datagram: &[u8], wait_us: u32) -> Sent {
        let mut turn = Turn {
            held: self,
            datagram,
            sent: Sent::Behind,
        };
        let wait_ms = u64::from(wait_us).div_ceil(1_000);
        self.waits
            .wait_while(looked(&self.transport, self.handle, wait_ms), &mut turn);
        turn.sent
    }

    /// Wait up to `timeout_us` until the program takes bytes again: the link is open and its last
    /// send was not answered with a would-block since the program said it is writable. Whether it
    /// does, and what the wait took, which keeps no clock: all of it where no room came.
    fn room_within(&self, timeout_us: u64) -> (bool, u64) {
        let room = self.wait_for(timeout_us.div_ceil(1_000), Awaited::Writable);
        (room, if room { 0 } else { timeout_us })
    }

    /// Wait up to `timeout_ms` for input.
    fn wait_readable(&self, timeout_ms: c_int) {
        let timeout_ms = u64::try_from(timeout_ms).unwrap_or(0);
        let _ = until(
            &self.transport,
            self.handle,
            &self.waits,
            timeout_ms,
            Awaited::Input,
        );
    }

    /// Whether a read of the link may answer now: the program queued input the link has not read,
    /// or ended it, which the read after the last of that input reports. Told by the row's mark
    /// with no hold of the table, which raises it in the hold that brings the link something and
    /// lowers it in the read that leaves it nothing; a mark raised by the open's answer or by room
    /// alone costs one read, which lowers it.
    fn holds_input(&self) -> bool {
        self.transport.marked(self.handle)
    }

    /// Wait up to `timeout_ms` for `awaited`: whether it came.
    fn wait_for(&self, timeout_ms: u64, awaited: Awaited) -> bool {
        until(
            &self.transport,
            self.handle,
            &self.waits,
            timeout_ms,
            awaited,
        )
    }

    /// The error a call fails with on a link the program's transport no longer carries: the cause
    /// the table holds for the link's end (`AppLinkTable::end_cause`), so a send that meets the
    /// end tells what a read that meets it tells; `otherwise` for a link the session closed
    /// itself, whose end names no cause.
    fn ended(&self, otherwise: AppLinkError) -> AppLinkError {
        self.transport
            .with(|table| table.end_cause(self.handle))
            .map_or(otherwise, AppLinkError::Ended)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.transport.release(self.handle);
    }
}

/// A datagram socket's answer to a send of `datagram` the program took `taken` bytes of: a
/// datagram goes whole or not at all.
fn whole(datagram: &[u8], taken: usize) -> Result<(), AppLinkError> {
    match taken {
        taken if taken == datagram.len() => Ok(()),
        0 => Err(AppLinkError::WouldBlock),
        _ => Err(AppLinkError::Failed),
    }
}

/// A datagram offered each time it may be its sender's turn on the link, or the program may have
/// room for it ([`Held::send_in_turn`]).
struct Turn<'a> {
    held: &'a Held,
    datagram: &'a [u8],
    /// What the last offer came to.
    sent: Sent,
}

impl Turn<'_> {
    /// Whether an offer that came to `sent` may be taken as it is made again.
    fn may_come(sent: Sent) -> bool {
        matches!(sent, Sent::Behind | Sent::NotNow)
    }
}

impl Look for Turn<'_> {
    fn pending(&mut self, waker: Option<&core::task::Waker>) -> bool {
        self.sent = self.held.offer_datagram(self.datagram, waker);
        Self::may_come(self.sent)
    }
}

/// The longest a wait for a program event on `handle` may take: `timeout_ms`, or none for a link of
/// a session the program drives ([`AppTransport::waits_are_looks`]), which hands its events in on the
/// drive thread alone, after the call that would wait for them: the wait is a look.
fn looked(transport: &AppTransport, handle: LinkHandle, timeout_ms: u64) -> u64 {
    if timeout_ms == 0 || transport.waits_are_looks(handle) {
        0
    } else {
        timeout_ms
    }
}

/// What a wait on one link waits for.
#[derive(Clone, Copy)]
enum Awaited {
    /// The program's answer to the link's open: up, or closed before it was.
    Opened,
    /// Something the link's next read finds: bytes, a datagram, a link accepted or the end.
    Input,
    /// The program takes bytes again: the link open and not blocked, with no call out on it, or
    /// ended, which the send that follows reports.
    Writable,
}

/// A look for what one link is waited on for ([`until`]).
struct LinkLook<'a> {
    transport: &'a AppTransport,
    handle: LinkHandle,
    awaited: Awaited,
    /// Whether it came, at the last look.
    came: bool,
}

impl Look for LinkLook<'_> {
    fn pending(&mut self, waker: Option<&core::task::Waker>) -> bool {
        let (handle, awaited) = (self.handle, self.awaited);
        self.came = self.transport.with(|table| match awaited {
            Awaited::Opened => table.poll_open(handle, waker) != OpenProgress::Opening,
            Awaited::Input => table.poll_readable(handle, waker),
            Awaited::Writable => table.poll_writable(handle, waker),
        });
        !self.came
    }
}

/// Wait up to `timeout_ms` for `awaited` on `handle`: whether it came. Every wait on one link is
/// this one, its own loop's and one from outside.
#[inline(never)]
fn until(
    transport: &AppTransport,
    handle: LinkHandle,
    waits: &wait::Waits,
    timeout_ms: u64,
    awaited: Awaited,
) -> bool {
    let mut look = LinkLook {
        transport,
        handle,
        awaited,
        came: false,
    };
    waits.wait_while(looked(transport, handle, timeout_ms), &mut look);
    look.came
}

/// The waits of the links of one program's transport ([`LinkWaits`]): the transport, and its one
/// wake, made with the stack and shared by every link it opens. Every wait on any of its links,
/// the link's own loop's and a waiter's from outside over several of them, hands the table the
/// same waker, so the one waker the table keeps for a side of a link is never another waiter's
/// and the program's call that brings the side wakes them all; each looks again under its lock.
#[derive(Clone)]
pub struct AppWaits {
    transport: TransportHold,
    wake: wait::Waits,
    /// The program drives the session the links are of, so a wait on any of them, or on the wake
    /// alone, is a look ([`looked`]).
    looks: bool,
}

/// Move the entries of `on` that `is_ready` answers for to its front, each asked once: how many
/// they are.
#[inline(never)]
fn to_front(on: &[Cell<LinkWait>], is_ready: &mut dyn FnMut(LinkWait) -> bool) -> usize {
    let mut ready = 0usize;
    for entry in on {
        if is_ready(entry.get()) {
            if let Some(front) = on.get(ready) {
                entry.swap(front);
            }
            ready = ready.saturating_add(1);
        }
    }
    ready
}

impl AppWaits {
    /// The waits of the links of `transport`, with a wake of their own: the waits a test makes
    /// of links no session lends a wake.
    #[cfg(test)]
    fn new(transport: TransportHold) -> Self {
        Self {
            transport,
            wake: wait::Waits::heap(),
            looks: false,
        }
    }

    /// The waits of the links `session` opens, whose wake the session lends them at its open
    /// (`SessionLinks::lend_wake`): until then each wait looks once.
    fn unwoken(session: &SessionTransport) -> Self {
        Self {
            transport: session.transport.clone(),
            wake: wait::Waits::new(),
            looks: session.drive != 0,
        }
    }

    /// Whether `wait`'s link may have what it waits for, told by its mark with no lock: what waits
    /// for input alone, whose mark stands until a read leaves the link with none
    /// (`AppTransport::marked`), or on the stack's wake. Entries of another stack's are never ready
    /// here ([`Self::ready`]).
    fn marked(&self, wait: LinkWait) -> bool {
        match wait.on {
            WaitOn::AppLink(handle) => self.transport.marked(handle),
            WaitOn::Wake(which) => self.taken(which),
            WaitOn::Socket(_) | WaitOn::Event(_) => false,
        }
    }

    /// Whether the wake `which` names, the session's or its sends' bell, was woken: taken by the wait
    /// that asks, which leaves the other as it is.
    fn taken(&self, which: usize) -> bool {
        if which == BELL {
            self.wake.take_rung()
        } else {
            self.wake.take_woken()
        }
    }

    /// The bound of a wait over `on` in the transport's milliseconds: `None` for an empty `on`,
    /// which waits for nothing. An entry another stack names bounds it at a look ([`LOOK_US`]).
    /// What the drive thread owes the program is made by the step the wait is made in, which
    /// begins by making it.
    fn bound(&self, on: &[LinkWait], timeout_us: u64) -> Option<u64> {
        if on.is_empty() {
            return None;
        }
        let foreign = on
            .iter()
            .any(|wait| matches!(wait.on, WaitOn::Socket(_) | WaitOn::Event(_)));
        let timeout_us = if foreign {
            timeout_us.min(LOOK_US)
        } else {
            timeout_us
        };
        // The transport's wait counts milliseconds: rounded up, so it never ends short of the due.
        Some(if self.looks {
            0
        } else {
            timeout_us.div_ceil(1_000)
        })
    }

    /// Whether `wait` already has what it waits for, keeping `waker` for each side it asks when it
    /// has not: input, room when it asks for it, or a link whose handle names none any more. A
    /// handle of another stack's is never ready here; [`LinkWaits::wait`] bounds the wait at a
    /// look for it. Asked in the hold of the transport's `table` that asks every entry of a look.
    fn ready(
        &self,
        table: &mut HeldTable<'_>,
        wait: LinkWait,
        waker: Option<&core::task::Waker>,
    ) -> bool {
        let handle = match wait.on {
            WaitOn::AppLink(handle) => handle,
            WaitOn::Wake(which) => return self.taken(which),
            // A socket or an event is not this transport's: [`LinkWaits::wait`] bounds the wait at
            // a look.
            WaitOn::Socket(_) | WaitOn::Event(_) => return false,
        };
        let interest = LinkInterest {
            input: wait.input,
            room: wait.room,
        };
        table.wait_link(handle, interest, waker)
    }
}

/// A look for which of several waits of the transport's are ready: each look moves those ready to
/// the front of `on`, `ready` of them, so the wait's last look leaves its answers there. The
/// entries are the caller's, seen through cells.
///
/// The entries are told by the marks of their links ([`AppWaits::marked`]) with no lock, and asked
/// of the table ([`AppWaits::ready`]), in one hold, only where a mark does not tell (an entry waits
/// for room, which no mark stands for) or where the wait goes on to park, which keeps its waker
/// there. Whether every entry is told is read before any is: the look at the
/// wake takes it, and one taken by a look the table's then answers would be lost.
///
/// No wake is lost between the two: the program's call raises the mark and takes the waker kept
/// in one hold of the table, and the table's look keeps the waker in another. A call before that
/// hold is found by it, whatever the marks said a moment earlier; one after it finds the waker.
struct Found<'a> {
    waits: &'a AppWaits,
    on: &'a [Cell<LinkWait>],
    ready: usize,
}

impl Look for Found<'_> {
    fn pending(&mut self, waker: Option<&core::task::Waker>) -> bool {
        let (waits, on) = (self.waits, self.on);
        self.ready = 0;
        if on.iter().all(|entry| !entry.get().room) {
            self.ready = to_front(on, &mut |wait| waits.marked(wait));
            if waker.is_none() {
                return self.ready == 0;
            }
        }
        if self.ready == 0 {
            self.ready = waits
                .transport
                .with(|table| to_front(on, &mut |wait| waits.ready(table, wait, waker)));
        }
        self.ready == 0
    }
}

/// A look for any of several waits of the transport's being ready ([`AppWaits::ready`]).
struct AnyReady<'a> {
    waits: &'a AppWaits,
    on: &'a [LinkWait],
}

impl Look for AnyReady<'_> {
    fn pending(&mut self, waker: Option<&core::task::Waker>) -> bool {
        // `any` stops at the first that is ready, whose wait then ends: only a wait that goes on
        // needs every waker kept, and it has asked every entry.
        let (waits, on) = (self.waits, self.on);
        !waits
            .transport
            .with(|table| on.iter().any(|wait| waits.ready(table, *wait, waker)))
    }
}

/// What a wait names the session's wake by, and what it names its sends' bell by.
const WAKE: usize = 0;
const BELL: usize = 1;

impl LinkWaits for AppWaits {
    type Wake = StackWake;

    // A wait is made by a step, which begins by making what a thread that may not call the
    // program left due (the drive thread's step), so the wait owes the program nothing first.
    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        if let Some(timeout_ms) = self.bound(on, timeout_us) {
            self.wake
                .wait_while(timeout_ms, &mut AnyReady { waits: self, on });
        }
    }

    // The entries the wait's own looks found ready, each link asked once a look and its last
    // look's answers kept: the step then reads only those, and asks only those ports for a
    // connection. A socket or an event is not this transport's, so the wait cannot tell it ready,
    // and it is answered ready, as a stack that cannot tell answers every entry.
    fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        let Some(timeout_ms) = self.bound(on, timeout_us) else {
            return 0;
        };
        let mut found = Found {
            waits: self,
            on: Cell::from_mut(on).as_slice_of_cells(),
            ready: 0,
        };
        self.wake.wait_while(timeout_ms, &mut found);
        let Found { on, mut ready, .. } = found;
        for entry in on {
            if matches!(entry.get().on, WaitOn::Socket(_) | WaitOn::Event(_)) {
                if let Some(front) = on.get(ready) {
                    entry.swap(front);
                }
                ready = ready.saturating_add(1);
            }
        }
        ready
    }

    // The room a sender outside the link's loop waits for is the room the link's own write waits
    // for (`Awaited::Writable`): the program takes bytes again.
    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        let WaitOn::AppLink(handle) = on else {
            return true;
        };
        until(
            &self.transport,
            handle,
            &self.wake,
            timeout_us.div_ceil(1_000),
            Awaited::Writable,
        )
    }

    const TELLS: bool = true;

    // The link's mark, which its input, a link accepted on it, the answer to its open and its end
    // raise and only a read that leaves it with none lowers (`AppTransport::marked`).
    fn mark_of(&self, on: WaitOn) -> Option<u32> {
        match on {
            WaitOn::AppLink(handle) => Some(self.transport.mark_of(handle)),
            WaitOn::Wake(_) | WaitOn::Socket(_) | WaitOn::Event(_) => None,
        }
    }

    fn marks(&self) -> u32 {
        self.transport.marks()
    }

    fn calls_program_for(&self, calls_at: wz_session_core::app_link_table::CallsAt) -> bool {
        self.transport.calls_program_for(calls_at)
    }

    // A call is counted in a hold of the transport's table.
    fn between_calls(
        &self,
        write: &mut dyn FnMut(&wz_session_core::app_link_table::CallsStill<'_>),
    ) {
        self.transport.with(|table| write(&table.calls_still()));
    }

    fn take_sends_not_made(&self) -> u32 {
        self.wake.take_not_made()
    }

    // On the wake alone and the host's time, however the session's clock stands.
    fn wait_wake(&self, _wake: WaitOn, within_us: u64) -> bool {
        self.wake.wait_woken(within_us.div_ceil(1_000))
    }

    // The transport's one wake, which a wait beside it takes when it finds it woken. An image
    // has no thread to park, and no wake to give.
    fn wake(&self) -> Result<Option<StackWake>, crate::session_drive::WakeRefused> {
        let waker = self.wake.stack_waker();
        Ok(waker.map(|waker| StackWake {
            on: WaitOn::Wake(WAKE),
            waker,
        }))
    }

    // A mark of its own on the transport's one wake, as every wait on its links parks there: the
    // sends that wait beside the session's reader take no wake of the reader's.
    fn bell(&self) -> Result<Option<StackWake>, crate::session_drive::WakeRefused> {
        let waker = self.wake.bell_waker();
        Ok(waker.map(|waker| StackWake {
            on: WaitOn::Wake(BELL),
            waker,
        }))
    }

    // The program's word that a link takes bytes again wakes every wait on it. An image parks no
    // wait, and one of a session the program drives is a look.
    fn parks_for_room(&self, on: WaitOn, _apart: bool) -> bool {
        cfg!(any(unix, windows)) && !self.looks && matches!(on, WaitOn::AppLink(_))
    }

    // Every wait on the transport's links hands the table the one waker of the transport's wake,
    // so the program's call that brings a link input or room wakes `waker` through it.
    fn wake_beside(&self, waker: &core::task::Waker) -> bool {
        self.wake.wake_beside(waker)
    }

    fn beside_waited(&self) {
        self.wake.beside_waited();
    }

    fn close_began(&self) {
        self.wake.close_began();
    }

    // Asked as a wait is (`LinkWaits::wait`): each link asked that has nothing keeps the
    // transport's waker.
    fn any_ready(&self, on: &[LinkWait]) -> bool {
        let waker = self.wake.waker();
        self.transport.with(|table| {
            on.iter()
                .filter(|wait| matches!(wait.on, WaitOn::AppLink(_)))
                .any(|wait| self.ready(table, *wait, waker))
        })
    }
}

/// A byte stream over the program's transport: this engine's [`StreamSocket`] over a link.
pub struct AppStreamSocket {
    held: Held,
    local: SocketAddr,
    peer: SocketAddr,
}

impl StreamSocket for AppStreamSocket {
    type Error = AppLinkError;
    type Carried = crate::erased_socket::Present;

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: self.local,
            peer: self.peer,
        }
    }

    /// A link that ended ends with the cause its end was told as; any other failure has no number.
    fn lost_cause_of(error: &AppLinkError) -> LostCause {
        match *error {
            AppLinkError::Ended(cause) => cause,
            _ => LostCause::OsError(0),
        }
    }

    // What the program takes now, and 0 when it takes nothing: the link keeps the rest of the
    // frame in its send ring and writes it on once the program takes bytes again
    // (`stream_link`'s `rest`). The write never waits.
    const WRITES_NOW: bool = true;

    fn write(&self, bytes: &[u8]) -> Result<usize, AppLinkError> {
        self.held.send_once(bytes)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        self.held.wait_readable(timeout_ms);
    }

    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        self.held.room_within(timeout_us)
    }

    fn left_to_step(&self, stepped: bool) -> Option<bool> {
        self.held.left_to_step(stepped)
    }

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, AppLinkError> {
        let handle = self.held.handle;
        // The read, its end and the links it read down that the program refused are one hold. The
        // end's cause is looked up only for a read that met the end, so a read finds the link once.
        let (read, end, drained) = self.held.transport.with(|table| {
            let read = table.read_stream(handle, buf, None);
            let end = match read {
                StreamRead::End => table.end_cause(handle),
                StreamRead::Bytes(_) | StreamRead::Empty => None,
            };
            (read, end, table.take_drained())
        });
        self.held.transport.perform(handle, drained);
        match (read, end) {
            (StreamRead::Bytes(n), _) => Ok(Some(n)),
            (StreamRead::Empty, _) => Ok(None),
            // The session's own close is the stream's own end, read as a socket's is.
            (StreamRead::End, None) => Ok(Some(0)),
            // An end the program's stack told is a failure with the cause it was told as, which
            // owes the peer nothing over a link that takes no more bytes.
            (StreamRead::End, Some(cause)) => Err(AppLinkError::Ended(cause)),
        }
    }

    // The link reads what the program handed in where its queue holds it, while the program hands in
    // more behind it (`HeldTable::hold_stream`).
    fn holds_its_input(&self) -> bool {
        let handle = self.held.handle;
        self.held
            .transport
            .with(|table| table.reads_in_place(handle))
    }

    fn hold_input(
        &self,
        _right: crate::read_right::ReadRight<'_>,
    ) -> Result<Option<HeldInput>, AppLinkError> {
        let handle = self.held.handle;
        let (hold, end) = self.held.transport.with(|table| {
            let hold = table.hold_stream(handle, None);
            let end = match hold {
                StreamHold::End => table.end_cause(handle),
                StreamHold::Bytes { .. } | StreamHold::Empty => None,
            };
            (hold, end)
        });
        let run = match (hold, end) {
            (StreamHold::Bytes { at, len }, _) => NonNull::slice_from_raw_parts(at, len),
            (StreamHold::Empty, _) => return Ok(None),
            // As `Self::try_read_by` answers the ends.
            (StreamHold::End, None) => NonNull::slice_from_raw_parts(NonNull::dangling(), 0),
            (StreamHold::End, Some(cause)) => return Err(AppLinkError::Ended(cause)),
        };
        // SAFETY: the run is the session's until it lets go of it (`StreamHold::Bytes`), which is
        // `Self::let_go_input`, its bytes written by the program; the table keeps the row and its
        // storage for as long, and the transport this holds keeps the table.
        Ok(Some(unsafe { HeldInput::over(run) }))
    }

    fn let_go_input(&self, read: usize) -> bool {
        let handle = self.held.handle;
        let (due, more) = self
            .held
            .transport
            .with(|table| table.let_go_stream(handle, read));
        self.held.transport.perform(handle, due);
        more
    }

    fn shutdown(&self) {
        self.held.transport.release(self.held.handle);
    }

    fn holds_unread(&self) -> bool {
        self.held.holds_input()
    }

    // A host parks the owner's thread until the program's calls wake it; an image has no thread to
    // park, and its link waits in its loop.
    #[cfg(any(unix, windows))]
    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.handle))
    }
}

/// A dial of [`AppLinks`] ([`SessionLinks::begin_initiator_for`]): a link the program was asked to
/// open and has not reported up.
pub struct AppDial<N: CountKind = OneTask, P: PlacedSockets = AppSockets>(PendingAppLink<N, P>);

/// A link of [`AppLinks`] as its session's pump reads it: a reference that counts nothing on the
/// link its session's sink owns, the type of a host's links that hold their sockets in the place
/// `P` ([`IpPump`]), so a session over either stack, or both, reads and sends through one type.
pub type AppPump<N, P = AppSockets> = IpPump<N, P>;

/// The link over the program's `held`, placed through `place` and written in `into`: a stream's
/// for a `tcp/` end and a datagram link's for a `udp/` one, whose peer is `to`. Accepted on the
/// listener at `on`, the end its side names, or dialled when there is none. One body for a dial, a
/// dial answered later and a listener's accept.
#[inline(never)]
fn placed<N: CountKind, P: PlacedSockets>(
    place: &LinkPlace<N>,
    held: Held,
    to: IpLocator,
    on: Option<SocketAddr>,
    (rx, tx): LinkBuffers<N>,
    into: &mut dyn BodyPlace<BodyOf<N, P>>,
) -> Result<(), LinkOpenError>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    let peer = to.at;
    let over = if matches!(to.proto, LinkProto::Udp) {
        let socket = AppDatagramSocket {
            held,
            peer,
            reads_sources: on.is_none(),
        };
        Opening::datagram(socket, Some(peer))?.holding()
    } else {
        Opening::stream(AppStreamSocket {
            held,
            local: on.unwrap_or(UNNAMED),
            peer,
        })?
    };
    place.link(over, rx, tx, into)
}

impl<N: CountKind, P: PlacedSockets> PendingDial<BodyOf<N, P>, N> for AppDial<N, P>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    fn poll_in(
        &mut self,
        into: &mut dyn BodyPlace<BodyOf<N, P>>,
    ) -> Option<Result<(), LinkOpenError>> {
        self.0.poll_in(into)
    }

    fn link_cells(&self) -> N::Cells {
        self.0.link_cells()
    }

    fn answer_wait(&self) -> Option<LinkWait> {
        self.0.answer_wait()
    }

    const NAMES_ANSWER: bool = true;
}

/// A link the program was asked to open and has not reported up ([`AppLinks`]'s begun dial):
/// asked without waiting whether it is up. Dropped before it is, it releases the link, which the
/// program is told to close.
struct PendingAppLink<N: CountKind, P> {
    /// The link and the buffers it takes once up, until it answered.
    asked: Option<(Held, LinkBuffers<N>)>,
    to: IpLocator,
    /// Where the link is placed once it is up, as its links' are.
    place: LinkPlace<N>,
    /// The place the link holds its socket in, as its links' do.
    sockets: PhantomData<fn() -> P>,
}

impl<N: CountKind, P: PlacedSockets> PendingDial<BodyOf<N, P>, N> for PendingAppLink<N, P>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    fn poll_in(
        &mut self,
        into: &mut dyn BodyPlace<BodyOf<N, P>>,
    ) -> Option<Result<(), LinkOpenError>> {
        let answer = self.asked.as_ref()?.0.open_answer()?;
        let (held, buffers) = self.asked.take()?;
        // Refused by the program, or closed before it was up: as a waiting open that ends so, the
        // link and its buffers let go of.
        Some(answer.and_then(|()| placed(&self.place, held, self.to, None, buffers, into)))
    }

    fn link_cells(&self) -> N::Cells {
        self.place.cells
    }

    // The program's report that the link is up or refused wakes what waits on the link's room
    // (`HeldTable::poll_writable` keeps the opener's waker while it opens).
    fn answer_wait(&self) -> Option<LinkWait> {
        Some(LinkWait::room(WaitOn::AppLink(
            self.asked.as_ref()?.0.handle,
        )))
    }

    const NAMES_ANSWER: bool = true;
}

/// A datagram link over the program's transport: this engine's [`DatagramSocket`] over a link. Its
/// send answers at once: a datagram the program has no room for is refused, and the link over the
/// socket keeps it and offers it again (`Opening::holding`).
pub struct AppDatagramSocket {
    held: Held,
    /// Where each datagram is said to come from when the program names no source.
    peer: SocketAddr,
    /// Whether the source the program names with a datagram is read. A link the session dialled
    /// reads it; a source the program accepted on a listener is one link alone, so each of its
    /// datagrams is `peer`'s whatever the program names.
    reads_sources: bool,
}

impl AppDatagramSocket {
    /// Take the next datagram into `buf`: its length and source, told cut where it was longer than
    /// `buf`.
    fn take(&self, buf: &mut [u8]) -> Result<Option<Received>, AppLinkError> {
        let handle = self.held.handle;
        let (read, drained) = self.held.transport.with(|table| {
            let read = table.read_datagram(handle, None, |datagram| {
                let source = match datagram.source() {
                    Some(named) if self.reads_sources => socket_of(named),
                    _ => self.peer,
                };
                let room = buf.len();
                datagram.copy_to(buf);
                Received::copied(datagram.len(), room, source)
            });
            (read, table.take_drained())
        });
        self.held.transport.perform(handle, drained);
        match read {
            DatagramRead::Datagram(taken) => Ok(Some(taken)),
            DatagramRead::Empty => Ok(None),
            // The end of the link, with the cause its end was told as.
            DatagramRead::End => Err(self.held.ended(AppLinkError::Closed)),
        }
    }
}

impl DatagramSocket for AppDatagramSocket {
    type Error = AppLinkError;
    type Carried = crate::erased_socket::Present;

    /// A receive or a send that found the link's end ends the link, as a stream's does: with the
    /// cause the end was told as, else as the peer's close. A send that failed while the link
    /// carries on ends nothing.
    fn lost_cause_of(error: &AppLinkError) -> Option<LostCause> {
        match *error {
            AppLinkError::Ended(cause) => Some(cause),
            AppLinkError::Closed => Some(LostCause::PeerClosed),
            _ => None,
        }
    }

    /// A datagram the program does not take now found no room, which a link that keeps such a
    /// datagram offers again and any other loses; a closed or failed link is the writer's end.
    fn lost_datagram(error: &AppLinkError) -> Option<DatagramLoss> {
        matches!(error, AppLinkError::WouldBlock).then_some(DatagramLoss::NoRoom)
    }

    // Its links are a stack of [`AppLinks`], whose waits are the transport's ([`AppWaits`]), made
    // with the stack; no stack of the platform's sockets is made of it, which is what these are.
    type Waits = NoWaits;

    type Net = ();

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, AppLinkError> {
        Err(AppLinkError::NotCarried)
    }

    fn local(&self) -> SocketAddr {
        UNNAMED
    }

    fn send_to(&self, _to: SocketAddr, bytes: &[u8]) -> Result<(), AppLinkError> {
        self.held.send_kept(bytes)
    }

    fn left_to_step(&self, stepped: bool) -> Option<bool> {
        self.held.left_to_step(stepped)
    }

    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        self.held.room_within(timeout_us)
    }

    fn send_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.handle))
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        self.held.wait_readable(timeout_ms);
    }

    fn times_out(&self) -> bool {
        false
    }

    fn recv_waiting_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, AppLinkError> {
        self.take(buf)
    }

    fn try_recv_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, AppLinkError> {
        self.take(buf)
    }

    fn holds_datagram(&self) -> bool {
        self.held.holds_input()
    }

    #[cfg(any(unix, windows))]
    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.handle))
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// A group the program joins over its transport: this engine's [`GroupTransport`]. Leaving the
/// group is closing the link, once both its halves let go of it: the half that sends and the half
/// that receives hold the link apart, so a send made while a datagram the receive lent is read (a
/// reply its reader answers) reaches the program. `L` is the buffer its session lends, which its
/// receive half holds (`GroupRx`).
pub struct AppGroupTransport<L: RxBytes = ByteBuf> {
    held: Option<Shared<Held>>,
    /// The buffer its receive half holds.
    rx: PhantomData<fn() -> L>,
}

/// The half of an [`AppGroupTransport`] that receives.
pub struct AppGroupReceive<L: RxBytes = ByteBuf> {
    held: Option<Shared<Held>>,
    /// Whether the join was kept under way by its open ([`Held::opened`]): asked of the program
    /// until it said how it went.
    under_way: bool,
    /// What each datagram the program hands in is copied into, and kept until the next receive so
    /// that a datagram asked to be kept is lent again whole: a buffer the session lent, as long
    /// as the group's batch, or one of the transport's own, room for the widest datagram, both
    /// taken when the group is joined.
    rx: GroupRx<alloc::vec::Vec<u8>, L>,
    /// How many bytes of `rx` the datagram the last receive lent holds.
    len: usize,
    /// The source of the datagram in `rx`, `None` while it holds none.
    lent_from: Option<SocketAddr>,
    /// Whether the next receive lends `rx` again ([`GroupTransport::keep`]).
    kept: bool,
    /// How many datagrams the program handed in that were longer than the buffer the session
    /// lent, each dropped whole rather than read cut: a member that sends batches longer than
    /// this node's group batch. A buffer of the half's own holds the widest datagram, and drops
    /// none.
    oversized: u64,
}

impl<L: RxBytes> AppGroupTransport<L> {
    /// Join the group `locator` names (a `udp/` locator with `#iface=`) over `transport`, the
    /// group's link held to the session's queue bound and waited on with `waits`, its two halves
    /// made apart, receiving into what the session gave the group (`SessionLinks::lend_groups`): a
    /// buffer it lent, or one of the group's own of the length it sized or of the widest datagram.
    /// What the heap refuses of it, its buffer or the halves' hold of the link, is
    /// [`LinkOpenError::NoMemory`], before the program is asked.
    pub fn join(
        transport: &SessionTransport,
        waits: &AppWaits,
        locator: &str,
        rx: GroupBuffer<L>,
    ) -> Result<GroupHalves<Self>, LinkOpenError> {
        let rx = GroupRx::of_heap(rx, DATAGRAM_MAX).ok_or(LinkOpenError::NoMemory)?;
        // A join of a session the program drives, answered later, is kept under way, and no session
        // is seated on the group until its receive says it joined (`GroupReceive::opening`).
        let claim = SharedClaim::try_new().ok_or(LinkOpenError::NoMemory)?;
        let Port { held, under_way } =
            begin_link(transport, waits, AppLinkKind::Group, locator)?.opened()?;
        // SAFETY: the place is the claim's own, written here, once.
        let held = unsafe {
            claim.value().write(held);
            claim.written()
        };
        Ok(GroupHalves {
            transport: Self {
                held: Some(held.clone()),
                rx: PhantomData,
            },
            receive: AppGroupReceive {
                held: Some(held),
                under_way,
                rx,
                len: 0,
                lent_from: None,
                kept: false,
                oversized: 0,
            },
        })
    }
}

impl<L: RxBytes> AppGroupReceive<L> {
    /// Lend the next datagram to `f`: the one kept, or the program's next, copied into `rx`
    /// first, so the link is not held while `f` runs.
    #[inline(never)]
    fn receive(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        // A datagram kept is lent again before the program's next one is read.
        if core::mem::take(&mut self.kept) {
            if let Some(source) = self.lent_from {
                f(
                    self.rx.as_slice().get(..self.len).unwrap_or_default(),
                    source,
                );
                return true;
            }
        }
        let Some(held) = &self.held else {
            return false;
        };
        loop {
            let rx = &mut self.rx;
            let (read, drained) = held.transport.with(|table| {
                let read = table.read_datagram(held.handle, None, |datagram| {
                    let buf = rx.as_mut_slice();
                    // A datagram the buffer cannot hold whole is not read cut.
                    let copied = (datagram.len() <= buf.len()).then(|| datagram.copy_to(buf));
                    // The table holds a group's datagrams only with their source.
                    let source = datagram.source().map_or(UNNAMED, socket_of);
                    (copied, source)
                });
                (read, table.take_drained())
            });
            held.transport.perform(held.handle, drained);
            match read {
                DatagramRead::Datagram((Some(len), source)) => {
                    self.len = len;
                    self.lent_from = Some(source);
                    f(self.rx.as_slice().get(..len).unwrap_or_default(), source);
                    return true;
                }
                // Dropped and counted, and the next datagram is read in its place.
                DatagramRead::Datagram((None, _)) => {
                    self.oversized = self.oversized.saturating_add(1);
                }
                DatagramRead::Empty | DatagramRead::End => return false,
            }
        }
    }

    /// Receive nothing more, and let go of the link.
    fn leave(&mut self) {
        self.held = None;
        self.lent_from = None;
        self.kept = false;
    }
}

impl<L: RxBytes> GroupTransport for AppGroupTransport<L> {
    fn open(&mut self) -> bool {
        self.held.as_ref().is_some_and(|held| {
            held.transport
                .with(|table| table.state(held.handle))
                .is_some_and(|state| {
                    matches!(
                        state,
                        wz_session_core::app_link::AppLinkState::Open
                            | wz_session_core::app_link::AppLinkState::Blocked
                    )
                })
        })
    }

    fn close(&mut self) {
        // Dropping the link closes it on the program, which is the leave.
        self.held = None;
    }

    fn service(&self) {}

    fn carrier_up(&self) -> bool {
        self.held.as_deref().is_some_and(Held::carries)
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        // Best-effort, as a multicast send is: what the program cannot take now is not sent.
        if let Some(held) = &self.held {
            let _ = held.send_datagram(datagram);
        }
    }

    // The program's would-block is the group socket's full buffer: the datagram was not sent,
    // and the link takes no more until the program says it is writable. A datagram goes whole
    // or not at all, so one the program took part of is lost.
    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        let Some(held) = &self.held else {
            return GroupSend::Failed;
        };
        match held.send_datagram(datagram) {
            Ok(taken) if taken == datagram.len() => GroupSend::Sent,
            Ok(0) => GroupSend::Full,
            Err(_) if !held.carries() => GroupSend::Lost,
            Ok(_) | Err(_) => GroupSend::Failed,
        }
    }

    // The table's writable answer for the link; a group that was left answers at once, and the
    // send that follows fails.
    fn wait_for_room(&self, timeout_us: u64) -> bool {
        match &self.held {
            Some(held) => held.wait_for(timeout_us.div_ceil(1_000), Awaited::Writable),
            None => true,
        }
    }

    // The link's handle, by which the table answers its room; a group that was left gives none.
    fn room_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.as_ref()?.handle))
    }

    // The half that receives reads the group ([`AppGroupReceive`]).
    fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        false
    }
}

/// The socket a group the program joined sends by: what the group's one datagram link is over
/// ([`SessionLinks::group_link_in`]). It reads nothing, as the group's receive half does.
pub struct AppGroupSocket {
    held: Shared<Held>,
    /// Whether the link keeps a datagram the program had no room for, and waits for the room
    /// itself: the socket then holds no send. Of a session the program drives it always does, as a
    /// link to one peer does: a thread that may not call the program was told that the link took
    /// what it sent, and the program's next step sends it.
    holds: bool,
    /// How long the next send may wait, in microseconds, as its sender said when it asked for
    /// room: behind another thread's call on the link and for the program to take its datagram, both
    /// in that one time. 0 for one that waits for neither, as a send nobody asked room for (a JOIN, a
    /// keep-alive) does not.
    waits_us: AtomicU32,
}

impl AppGroupSocket {
    /// The socket of `held`, whose link keeps what the program refuses where `holds` or where the
    /// program drives the session.
    fn new(held: Shared<Held>, holds: bool) -> Self {
        let holds = holds || held.transport.waits_are_looks(held.handle);
        Self {
            held,
            holds,
            waits_us: AtomicU32::new(0),
        }
    }

    /// Have the next send wait as [`Self::waits_us`] says, for `wait_us`, where a send of the
    /// socket may wait at all: whether it will. A link that keeps what the program refuses waits
    /// itself.
    fn next_waits(&self, wait_us: u64) -> bool {
        let wait_us = if self.holds {
            0
        } else {
            u32::try_from(wait_us).unwrap_or(u32::MAX)
        };
        self.waits_us.store(wait_us, Ordering::Relaxed);
        wait_us != 0
    }
}

impl DatagramSocket for AppGroupSocket {
    type Error = AppLinkError;
    type Carried = crate::erased_socket::Present;
    type Waits = NoWaits;
    type Net = ();

    fn lost_cause_of(error: &AppLinkError) -> Option<LostCause> {
        AppDatagramSocket::lost_cause_of(error)
    }

    fn lost_datagram(error: &AppLinkError) -> Option<DatagramLoss> {
        AppDatagramSocket::lost_datagram(error)
    }

    // A group's socket is made by its join.
    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, AppLinkError> {
        Err(AppLinkError::NotCarried)
    }

    fn local(&self) -> SocketAddr {
        UNNAMED
    }

    // The program refuses a datagram rather than hold its sender, so a sender's wait is asked for
    // here, before its datagram.
    const ROOM_IS_ASKED: bool = true;

    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        if self.next_waits(timeout_us) {
            return (true, 0);
        }
        self.held.room_within(timeout_us)
    }

    fn send_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.handle))
    }

    fn send_to(&self, _to: SocketAddr, bytes: &[u8]) -> Result<(), AppLinkError> {
        if self.holds {
            return self.held.send_kept(bytes);
        }
        match self.waits_us.swap(0, Ordering::Relaxed) {
            0 => self.held.send_whole(bytes),
            wait_us => self.held.send_held(bytes, wait_us),
        }
    }

    fn left_to_step(&self, stepped: bool) -> Option<bool> {
        self.held.left_to_step(stepped)
    }

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn times_out(&self) -> bool {
        false
    }

    fn recv_waiting_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, AppLinkError> {
        Ok(None)
    }

    fn try_recv_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, AppLinkError> {
        Ok(None)
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

impl<L: RxBytes> SplitGroup for AppGroupTransport<L> {
    type Receive = AppGroupReceive<L>;
}

impl<L: RxBytes> GroupReceive for AppGroupReceive<L> {
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        self.receive(f)
    }

    // The link the half holds is the group's, so the half reads its carrier as the transport does:
    // a group that was left has none.
    fn carrier_up(&self) -> bool {
        self.held.as_deref().is_some_and(Held::carries)
    }

    // The datagram the table handed over is the half's until the next receive.
    fn keeps_input(&self) -> bool {
        true
    }

    fn keep(&mut self) {
        self.kept = self.lent_from.is_some();
    }

    // A lent buffer is the session's, which holds what it reads there until it asks for the next
    // datagram; a buffer of the half's own is lent for the call, as the trait provides.
    fn lends_until_next_receive(&self) -> bool {
        self.rx.is_lent()
    }

    // The link's handle, by which the table answers its input from outside the group's loop; a
    // group that was left gives none.
    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.as_ref()?.handle))
    }

    // A half that let go of the group's link joins nothing.
    fn opening(&self) -> GroupOpen {
        let Some(held) = self.held.as_deref() else {
            return GroupOpen::Refused;
        };
        match Port::answer(held, self.under_way) {
            None => GroupOpen::UnderWay,
            Some(Ok(())) => GroupOpen::Joined,
            Some(Err(_)) => GroupOpen::Refused,
        }
    }

    fn close(&mut self) {
        self.leave();
    }
}

/// How [`AppLinks::make_in`] sets the links it makes: what the builders of [`AppLinks`] set one
/// by one.
pub struct AppMaking {
    /// The length of each datagram link's receive buffer ([`AppLinks::with_rx_capacity`]).
    pub rx_capacity: usize,
    /// Whether the links' owner waits for their input ([`AppLinks::waited_by_owner`]).
    pub owner_waits: bool,
    /// The session's clock every bounded wait of the links counts on ([`AppLinks::counted_on`]);
    /// `None` for the wall clock.
    pub clock: Option<LinkClock>,
}

/// The session shell's links over the program's transport: a `tcp/` dial and listen open
/// streams through the program, a `udp/` dial a datagram link, a `udp/` listen a datagram
/// listener and a `udp/` listen naming an interface a group the program joins, and nothing is a
/// socket of the system's. A `tls/` locator is not carried. Each link is held to the queue bound
/// of the session the links are made for. `N` is how the sessions they serve count the handles on
/// a link. Each link is held by its session's sink as its one owner, and read by its pump through
/// a reference that counts nothing ([`AppPump`]).
///
/// `P` is the place every link holds its socket in ([`crate::erased_socket`]): the links' own two
/// sockets' ([`AppSockets`]) until the composer of these links and a host's beside them, whose
/// drivers share one body, states one place for all ([`AppLinks::placed_in`]).
pub struct AppLinks<N: CountKind = OneTask, P = AppSockets, E = NoEntropy> {
    transport: SessionTransport,
    /// The waits of the transport, made with the links: every link they open shares its wake.
    waits: AppWaits,
    datagram_rx: usize,
    /// Where every link's buffers are taken ([`SessionLinks::lend_buffers`]): the tables of the
    /// session the links serve when it lent some, where every link claims its buffers and none
    /// allocates; the link's own otherwise, or always where the kind's buffers are the heap's.
    lent: N::Buffers,
    /// Where every link is placed ([`SessionLinks::lend_cells`]) and how it is set where it lies
    /// ([`Self::waited_by_owner`]), as a host's links are ([`LinkPlace`]).
    place: LinkPlace<N>,
    /// Where the buffers of the groups the links join come from, each group's receive buffer and
    /// its link's ring, as the session gave it ([`SessionLinks::lend_groups`]): tables it lent, or
    /// the lengths of each group's own; a group of links given none has the transport's own buffer.
    group_rx: N::Groups,
    /// The place the links hold their sockets in, and the entropy source the sessions over them
    /// draw from ([`LinksEntropy`]).
    sockets: PhantomData<fn() -> (P, E)>,
    /// The session's lend of rows to the transport's table ([`SessionLinks::lend_program_queues`]),
    /// given back as the links are dropped, and a count of the memory the rows lie in after them.
    rows: Option<RowsLease>,
}

/// The place of the sockets of [`AppLinks`]: the longest and most aligned of its stream, its
/// datagram socket and the socket a joined group sends by ([`OneOf`]), which is all its links
/// hold.
pub type AppSockets = OneOf<
    OneStream<AppStreamSocket>,
    OneOf<OneDatagram<AppDatagramSocket>, OneDatagram<AppGroupSocket>>,
>;

impl AppLinks {
    /// Links over `transport`, as the session whose bound it carries opens them.
    pub fn new(transport: SessionTransport) -> Self {
        let waits = AppWaits::unwoken(&transport);
        Self {
            transport,
            waits,
            datagram_rx: UDP_RX_CAPACITY,
            lent: None,
            place: LinkPlace::default(),
            group_rx: None,
            sockets: PhantomData,
            rows: None,
        }
    }
}

impl<N: CountKind, P, E> AppLinks<N, P, E> {
    /// The same links, for sessions that count the handles on a link as `M` does: asked before a
    /// session is opened over them, which is when it lends them its cells.
    pub fn counted_by<M: CountKind>(self) -> AppLinks<M, P, E> {
        debug_assert!(
            self.place.cells.table().is_none()
                && self.lent.tables().is_none()
                && !self.group_rx.lends(),
            "cells and buffers are lent after the links are made"
        );
        AppLinks {
            transport: self.transport,
            waits: self.waits,
            datagram_rx: self.datagram_rx,
            lent: Default::default(),
            place: self.place.counted_by(),
            group_rx: Default::default(),
            sockets: PhantomData,
            rows: self.rows,
        }
    }

    /// The same links, holding their sockets in the place `Q` a composer states for these links and
    /// others beside them, so the drivers of all are one body
    /// ([`IpLinks::placed_in`](crate::ip_stack::IpLinks::placed_in) states the same of a host's).
    /// A place that does not hold both sockets of these links is refused at compile time.
    pub fn placed_in<Q: PlacedSockets>(self) -> AppLinks<N, Q, E> {
        const {
            assert!(
                ErasedSocket::<Q>::fits::<AppSockets>(),
                "the place holds both sockets of the program's links"
            );
        }
        AppLinks {
            transport: self.transport,
            waits: self.waits,
            datagram_rx: self.datagram_rx,
            lent: self.lent,
            place: self.place,
            group_rx: self.group_rx,
            sockets: PhantomData,
            rows: self.rows,
        }
    }

    /// The same links, whose sessions draw from a source of `F` ([`LinksEntropy`]): the source
    /// of the platform the program runs on, which the engine over them sizes the source's place
    /// by and is handed a value of when it opens a session.
    #[must_use]
    pub fn drawing<F: EntropyHolding + Send + 'static>(self) -> AppLinks<N, P, F> {
        AppLinks {
            transport: self.transport,
            waits: self.waits,
            datagram_rx: self.datagram_rx,
            lent: self.lent,
            place: self.place,
            group_rx: self.group_rx,
            sockets: PhantomData,
            rows: self.rows,
        }
    }

    /// Make links over `transport` where they lie, at `at`, set as `making` says: the links
    /// [`AppLinks::new`] then [`Self::counted_by`], [`Self::placed_in`],
    /// [`Self::with_rx_capacity`], [`Self::waited_by_owner`] and [`Self::counted_on`] make,
    /// each field written once where it stays, so the links are never a value on the stack of what
    /// makes them, however many groups' ports they hold room for. A place that does not hold both
    /// sockets of these links is refused at compile time.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it.
    pub unsafe fn make_in(at: NonNull<Self>, transport: SessionTransport, making: AppMaking)
    where
        P: PlacedSockets,
    {
        const {
            assert!(
                ErasedSocket::<P>::fits::<AppSockets>(),
                "the place holds both sockets of the program's links"
            );
        }
        let AppMaking {
            rx_capacity,
            owner_waits,
            clock,
        } = making;
        let mut waits = AppWaits::unwoken(&transport);
        if let Some(clock) = clock {
            waits.wake.count_on(clock);
        }
        // Every field named, so a field added to the links and not written here does not compile.
        let _every_field = |links: &Self| {
            let Self {
                transport: _,
                waits: _,
                datagram_rx: _,
                lent: _,
                place: _,
                group_rx: _,
                sockets: _,
                rows: _,
            } = links;
        };
        let place = LinkPlace {
            owner_waits,
            ..LinkPlace::default()
        };
        let at = at.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it.
        unsafe {
            addr_of_mut!((*at).transport).write(transport);
            addr_of_mut!((*at).waits).write(waits);
            addr_of_mut!((*at).datagram_rx).write(rx_capacity.clamp(1, DEFAULT_LINK_MTU));
            addr_of_mut!((*at).lent).write(Default::default());
            addr_of_mut!((*at).place).write(place);
            addr_of_mut!((*at).group_rx).write(Default::default());
            addr_of_mut!((*at).sockets).write(PhantomData);
            addr_of_mut!((*at).rows).write(None);
        }
    }

    /// Links whose owner waits for their input, as
    /// [`IpLinks::waited_by_owner`](crate::ip_stack::IpLinks::waited_by_owner) opens a host's:
    /// what steps a session behind a lock and waits for its links outside the lock. On a host
    /// each link's loop then reads what is queued and does not wait, and the program's calls wake
    /// the owner's wait; an image's links give no such wait and still wait in their loop.
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.place.owner_waits = true;
        self
    }

    /// Links whose datagram links receive into buffers of `bytes` each, as
    /// [`IpLinks::with_rx_capacity`](crate::ip_stack::IpLinks::with_rx_capacity) states it.
    #[must_use]
    pub fn with_rx_capacity(mut self, bytes: usize) -> Self {
        self.datagram_rx = bytes.clamp(1, DEFAULT_LINK_MTU);
        self
    }

    /// Links whose every bounded wait longer than a look ([`LOOK_US`]), an open's for the program to
    /// report a link up for its `OPEN_WAIT_MS` among them, counts on `clock` and reads no other: the
    /// clock of a session timed by a time base the program supplies, in place of the wall clock.
    #[must_use]
    pub fn counted_on(mut self, clock: LinkClock) -> Self {
        self.waits.wake.count_on(clock);
        self
    }

    /// The receive buffer of a link of these that speaks `proto`.
    fn rx_of(&self, proto: LinkProto) -> usize {
        match proto {
            LinkProto::Udp => self.datagram_rx,
            LinkProto::Tcp | LinkProto::Tls => STREAM_RX_CAPACITY,
        }
    }
}

impl<N: CountKind, P: PlacedSockets, E> AppLinks<N, P, E> {
    /// Make the listener of `port`, which the program opened at `at`, and hand it to `keep`.
    #[inline(never)]
    fn keep_port(
        &self,
        port: Port,
        at: IpLocator,
        keep: impl FnOnce(AppListener<N, P>) -> Result<(), LinkOpenError>,
    ) -> Result<(), LinkOpenError> {
        keep(AppListener {
            port,
            at,
            rx: self.rx_of(at.proto),
            lent: self.lent,
            place: self.place,
            sockets: PhantomData,
        })
    }

    /// Ask the program for the link a dial of `endpoint` opens, `to` being what the endpoint's
    /// text reads as, its buffers claimed first, so a session whose tables are full asks it for
    /// none; they go back with an open that ends refused. The dial is made here once, where `keep`
    /// keeps it: its caller's frame, which the program's open is under, holds no part of it.
    #[inline(never)]
    fn begin(
        &self,
        to: Locator,
        endpoint: &str,
        keep: impl KeepDial<AppDial<N, P>>,
    ) -> Result<(), LinkOpenError> {
        let (to, kind) = kind_at(to, AppLinkKind::StreamDial, AppLinkKind::Datagram)?;
        let buffers = self.lent.buffers(self.rx_of(to.proto), 0, 0)?;
        let held = begin_endpoint(&self.transport, &self.waits, kind, endpoint)?;
        keep.keep(AppDial(PendingAppLink {
            asked: Some((held, buffers)),
            to,
            place: self.place,
            sockets: PhantomData,
        }));
        Ok(())
    }
}

/// The source the sessions over these links draw from, the one [`AppLinks::drawing`] named.
impl<N: CountKind, P, E: EntropyHolding + Send + 'static> LinksEntropy for AppLinks<N, P, E> {
    type Source = E;
}

impl<N: CountKind, P: PlacedSockets, E> SessionLinks<N> for AppLinks<N, P, E>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    type Body = BodyOf<N, P>;

    type Pump = AppPump<N, P>;

    type Dial = AppDial<N, P>;

    // A group the program joins over its transport, held as this engine's own type.
    type Group = AppGroupTransport<GroupLent<N>>;

    // A port the program listens on, held by value in the row the session keeps it in.
    type Listener = AppListener<N, P>;

    type Waits = AppWaits;

    // The program's datagram socket holds no sender (`AppDatagramSocket::hold_for` is the
    // provided one).
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = <AppDatagramSocket as DatagramSocket>::HOLDS;

    // Nor does the program's group transport (`AppGroupTransport`'s `hold_for` is the provided
    // one).
    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = false;

    fn waits(&self) -> AppWaits {
        self.waits.clone()
    }

    // Every stream link these links open from now on, and every one a listener opened after this
    // takes, carries it.
    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        self.place.reads_through = through;
    }

    fn open_acceptor_in(
        &self,
        _port: u16,
        _: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        // A datagram port that takes whoever sends first is a socket of the system's; the
        // program's transport accepts streams and datagram sources on listeners
        // (`open_listener_for`).
        Err(LinkOpenError::Unsupported)
    }

    fn open_initiator_in(
        &self,
        _to: Locator,
        _: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        // The program is named a link by its endpoint's text, which an address alone is not
        // (`begin_initiator_for`).
        Err(LinkOpenError::Unsupported)
    }

    fn link_cells(&self) -> N::Cells {
        self.place.cells
    }

    /// The program is asked for the link and the dial returned before it reports the link up
    /// (`PendingAppLink`), so an open the program finishes late does not hold whoever holds the
    /// session: the engine asks between its steps and gives the open up at its own open deadline,
    /// on the session's clock, in place of the `OPEN_WAIT_MS` a waiting open is held to. The place
    /// is not written: the link is placed once the program reports it up ([`PendingDial::poll_in`]).
    /// The program is handed the endpoint's own text (`handed_text`), as zenoh-pico's open takes
    /// its locator's text and reads the address out of it (`vendor/zenoh-pico/src/link/link.c` @
    /// `z_result_t _z_open_link(_z_link_t *zl, const _z_string_t *locator, const _z_config_t *session_cfg) {`):
    /// these links resolve no name, so `to` is the address that text names. One that states a
    /// buffer of its stream or a NIC is refused, as the program's transport applies neither.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        _: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        crate::session_drive::refuse_unread_endpoint(peer.endpoint())?;
        debug_assert!(
            matches!(
                crate::locator_text::read_dial_address(
                    wz_session_core::locator_grammar::endpoint_locator(peer.endpoint())
                ),
                Ok(crate::locator_text::DialTarget::At(at)) if at == to
            ) || peer.endpoint().is_empty(),
            "a dial of these links begins at the address its endpoint names"
        );
        self.begin(to, peer.endpoint(), keep)
    }

    // The program is asked for a port by the endpoint's own text, as it is for a dial.
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<AppListener<N, P>, LinkOpenError> {
        crate::session_drive::listener_of(|keep| self.listen_in(at, endpoint, row, keep))
    }

    // The listener is made and kept once the program's own open returned, in a frame of its own: no
    // room of it lies under the program's code.
    fn listen_in(
        &self,
        at: Locator,
        endpoint: &str,
        _row: Option<usize>,
        keep: impl FnOnce(AppListener<N, P>) -> Result<(), LinkOpenError>,
    ) -> Result<(), LinkOpenError> {
        crate::stream_link::refuse_stated_options(endpoint)?;
        let (at, kind) = kind_at(at, AppLinkKind::StreamListen, AppLinkKind::DatagramListen)?;
        let port = begin_endpoint(&self.transport, &self.waits, kind, endpoint)?.opened()?;
        self.keep_port(port, at, keep)
    }

    /// The group the program joins for `endpoint`: a `udp/` listen locator naming an interface,
    /// which is what the table opens as a group. Any other endpoint is no group the program's
    /// transport carries, and is refused before the program is asked.
    // The room of the program's table for every row the session takes, taken once at its open:
    // none of the heap where the session lent the rows themselves.
    fn count_rows(&mut self, links: usize, ports: usize) {
        if self.rows.is_none() {
            self.transport.count_rows(links, ports);
        }
    }

    /// Every link opened from now on, and every one a listener opened after this takes, claims its
    /// buffers from `tables`, and its row of the program's transport is taken now, one for each
    /// link the tables hold.
    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.lent = tables;
    }

    // The program's transport keeps a row of queues for each link, the one stack that does.
    const PROGRAM_QUEUES: bool = true;

    /// Every link opened from now on, its stream dial's among them, and every one the program
    /// accepts on a listener, takes a row of `queues` in the transport's table and none of the
    /// heap; the rows go back as the links are dropped.
    fn lend_program_queues(&mut self, queues: LentRows) {
        // The rows a lend before took go back first: the table holds one lend of the session's.
        self.rows = None;
        self.transport.rows = None;
        self.rows = self.transport.lend_rows(queues);
    }

    // The links' one wake, which every link they open and every waiter on them waits on.
    const WAKE_LAYOUT: core::alloc::Layout = wait::Waits::LAYOUT;

    unsafe fn lend_wake(&mut self, place: crate::session_drive::WakePlace) -> Result<(), usize> {
        // SAFETY: the caller's, which is the waits' own.
        unsafe { self.waits.wake.lend(place) };
        Ok(())
    }

    unsafe fn lend_word(&mut self, word: NonNull<wz_session_core::app_link_table::LinkCallsWord>) {
        // SAFETY: the caller's: each link these open is released as it is dropped (`Held`).
        unsafe { self.transport.lend_word(word) };
    }

    fn lend_heap_wake(&mut self) -> Result<(), usize> {
        self.waits.wake.lend_heap()
    }

    /// The cell of these links, a datagram link's and a stream link's alike: the body both are.
    const LINK_CELL_BYTES: usize = CellRc::<BodyOf<N, P>>::cell_bytes();

    // Each link is written whole in its holder's place: none claims a cell beside it.
    const LINKS_TAKE_CELLS: bool = false;

    /// Every link opened from now on, and every one a listener opened after this takes, is placed
    /// through `cells`.
    fn lend_cells(&mut self, cells: N::Cells) {
        self.place.cells = cells;
    }

    /// Every group the links join from now on takes its receive buffer through `groups`.
    fn lend_groups(&mut self, groups: N::Groups) {
        self.group_rx = groups;
    }

    // The table hands each group link the datagrams sent to its group alone where the program
    // hands each group datagram's destination (`HeldTable::received_meta`), and those of its
    // interface alone where it hands that as well.
    fn groups_apart(&self) -> GroupsApart {
        let facts = self.transport.transport.datagram_facts();
        if !facts.contains(DatagramFacts::DESTINATION) {
            GroupsApart::ByNothing
        } else if facts.contains(DatagramFacts::INTERFACE) {
            GroupsApart::ByInterface
        } else {
            GroupsApart::ByAddress
        }
    }

    // A group the program joins names the interface it is joined on, as a listen on a group's
    // address that names none is a datagram listen (`kind_for_locator`).
    fn open_group(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<GroupHalves<AppGroupTransport<GroupLent<N>>>, LinkOpenError> {
        let Some(udp) = group.udp().filter(|udp| udp.iface().is_some()) else {
            return Err(LinkOpenError::Unsupported);
        };
        // The program's stack owns the group's sockets: a loopback the session states of the
        // group is a choice no call of the transport carries, so the group is not joined without it.
        if options.loopback.is_some() {
            return Err(LinkOpenError::Unsupported);
        }
        let first = joined.port_of(self.groups_apart())?.is_none();
        // A session that lent a table of group buffers gives the group one of them, and a group
        // that finds every one held is not joined; one that sized them has the group make its own
        // of that length; given none, the group makes its own of the widest datagram.
        let rx = self.group_rx.buffer()?;
        let halves = AppGroupTransport::join(&self.transport, &self.waits, endpoint, rx)?;
        // The port as named: one the program gives a group named on port 0 is not told here.
        if first {
            joined.keep(udp.group().port());
        }
        Ok(halves)
    }

    // The group's send half as a dial's datagram link is held, waiting for the program's room as one
    // does. It claims no receive buffer: the group's datagrams are read by its receive half.
    fn group_link_in(
        &self,
        sender: Self::Group,
        holds: bool,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        let held = sender.held.ok_or(LinkOpenError::Unsupported)?;
        let tx = self.lent.group_ring(&self.group_rx)?;
        let socket = AppGroupSocket::new(held, holds);
        let holds = socket.holds;
        let over = Opening::shared_datagram(socket, Some(UNNAMED))?;
        let over = over.of_group(holds);
        let over = if holds { over.holding() } else { over };
        self.place.link(over, RxRegion::absent(), tx, place)
    }
}

/// A port [`AppLinks`] listens on, a `tcp/` or a `udp/` one as its locator named: one type for
/// both, so the session holds it by value in the row it keeps the port in and a port listened on
/// after the open takes nothing of the heap. Each stream the program accepts on a `tcp/` one is a
/// link, and each source it tells apart on a `udp/` one a datagram link.
pub struct AppListener<N: CountKind, P> {
    port: Port,
    at: IpLocator,
    /// The length of the receive buffer each accepted link reads into.
    rx: usize,
    /// Where each accepted link's buffers are taken, as its links' are ([`AppLinks`]).
    lent: N::Buffers,
    /// Where each accepted link is placed, as its links' are.
    place: LinkPlace<N>,
    /// The place each accepted link holds its socket in, as its links' do.
    sockets: PhantomData<fn() -> P>,
}

impl<N: CountKind, P: PlacedSockets> LinkListener<BodyOf<N, P>, N> for AppListener<N, P>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    fn local(&self) -> Locator {
        Locator::Ip(self.at)
    }

    fn accept_in(&self, place: &mut dyn BodyPlace<BodyOf<N, P>>) -> Taken {
        // The program told a datagram source apart from the others, so the link's remote end is
        // known from the start, as a dialled link's is; the session over it still runs as the
        // acceptor.
        let (held, peer) = match self.port.accept() {
            Ok(Some(taken)) => taken,
            Ok(None) => return Taken::Nothing,
            Err(refused) => return Taken::of(refused),
        };
        // Claimed once the link is taken, as an IP listener claims: one the session's tables
        // have no buffers left for is let go of, not left waiting.
        let buffers = match self.lent.buffers(self.rx, 0, 0) {
            Ok(buffers) => buffers,
            Err(refused) => return Taken::of(refused),
        };
        let to = IpLocator {
            proto: self.at.proto,
            at: peer,
        };
        Taken::written(placed(
            &self.place,
            held,
            to,
            Some(self.at.at),
            buffers,
            place,
        ))
    }

    fn link_cells(&self) -> N::Cells {
        self.place.cells
    }

    // Ready when the program has accepted a link on the listener, which wakes it.
    #[cfg(any(unix, windows))]
    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.port.held.handle))
    }

    // The program's accept raises the port's mark, which a step's look reads on a transport
    // bound to the drive thread as a wait reads it on any other (`AppWaits::marked`).
    fn asked_when_ready(&self) -> bool {
        true
    }

    fn opening(&self) -> PortOpen {
        self.port.opening()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    #[cfg(feature = "app-link-lend")]
    use crate::session_drive::WalkedBy;
    use crate::session_drive::{HeldDial, LinkBody, OpenedLink, WakePlace};
    use alloc::boxed::Box;
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use wz_session_core::app_link_table::InboundRefusal;

    /// The program is handed an endpoint's own locator, as the session keeps it and without its
    /// metadata and its config, and one longer than the bound, or none at all, names no link, a
    /// refusal no retry changes. The CONTROL is each locator against a bound of its own length.
    /// Turned red by a bound read a byte short (the control refused) or not read at all (the short
    /// bound accepted), a locator handed with what follows it, or one written anew from the
    /// address it reads as (the second, whose zeros a writer would leave out).
    #[test]
    fn a_locator_past_the_bound_names_no_link_for_good() {
        for locator in [
            "tcp/[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff]:65535",
            "udp/[2001:0db8::0001]:7447",
        ] {
            for tail in ["", "?rel=1", "#tout=5", "?rel=1#tout=5"] {
                let endpoint = alloc::format!("{locator}{tail}");
                assert_eq!(
                    handed_within(locator.len(), &endpoint),
                    Ok(locator),
                    "CONTROL: {endpoint} within its locator's length"
                );
                assert_eq!(
                    handed_within(locator.len() - 1, &endpoint),
                    Err(LinkOpenError::Unsupported),
                    "{endpoint} a byte past the bound"
                );
            }
        }
        assert_eq!(
            handed_text(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447"),
            Ok("tcp/192.0.2.1:7447")
        );
        assert_eq!(
            handed_text(AppLinkKind::StreamDial, DialPeer::NONE.endpoint()),
            Err(LinkOpenError::Unsupported),
            "an address no endpoint names"
        );
    }

    /// A dial and a listen of the links hand the program the endpoint's text and not one written
    /// of the address: a dial of an address alone, a buffer of its stream and a NIC, none of which
    /// the program is told, are refused and the program asked for nothing. Turned red by a link
    /// opened with a key of its endpoint left unapplied, or a text written anew.
    #[test]
    fn the_program_is_asked_for_a_link_by_the_endpoints_own_text() {
        use alloc::string::ToString;
        let (script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let v6 = SocketAddr::from(([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1], 7447));
        let written = "tcp/[2001:0db8::0001]:7447";
        assert_ne!(Locator::tcp(v6).to_string(), written, "CONTROL");
        let dial = |to: Locator, endpoint: &str| {
            HeldDial::begin(&links.link_cells(), |keep, place| {
                links.begin_initiator_for(to, DialPeer::of(endpoint), keep, place)
            })
        };
        let _dial = dial(Locator::tcp(v6), &alloc::format!("{written}#tout=5")).expect("a dial");
        let _port = links
            .open_listener_for(Locator::tcp(v6), written, None)
            .expect("a port");
        let asked = || {
            let opens = script.opens.lock().unwrap();
            opens
                .iter()
                .map(|(_, kind, text)| (*kind, text.clone()))
                .collect::<Vec<_>>()
        };
        let both = [
            (AppLinkKind::StreamDial, String::from(written)),
            (AppLinkKind::StreamListen, String::from(written)),
        ];
        assert_eq!(asked(), both);
        assert!(matches!(
            dial(Locator::udp(PEER), "udp/192.0.2.9:7447#iface=lo"),
            Err(LinkOpenError::Unsupported)
        ));
        #[cfg(feature = "link-socket-place")]
        for key in ["iface=lo", "bind=192.0.2.1:0", "dscp=8"] {
            let placed = alloc::format!("tcp/192.0.2.9:7447#{key}");
            assert!(matches!(
                dial(Locator::tcp(PEER), &placed),
                Err(LinkOpenError::Unsupported)
            ));
            assert!(matches!(
                links.open_listener_for(Locator::tcp(PEER), &placed, None),
                Err(LinkOpenError::Unsupported)
            ));
        }
        #[cfg(feature = "stream-socket-buffers")]
        {
            let sized = "tcp/192.0.2.9:7447#so_rcvbuf=4096";
            assert!(matches!(
                dial(Locator::tcp(PEER), sized),
                Err(LinkOpenError::Unsupported)
            ));
            assert!(matches!(
                links.open_listener_for(Locator::tcp(PEER), sized, None),
                Err(LinkOpenError::Unsupported)
            ));
        }
        assert!(matches!(
            SessionLinks::open_initiator(&links, Locator::tcp(PEER)),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(matches!(
            SessionLinks::begin_initiator(&links, Locator::tcp(PEER)),
            Err(LinkOpenError::Unsupported)
        ));
        assert_eq!(asked(), both, "nothing refused was asked for");
    }

    /// The group `endpoint` names, read as the transport reads it before it asks the links.
    fn group_of(endpoint: &str) -> GroupLocator {
        wz_session_core::group_locator::parse_group_locator(
            endpoint,
            wz_session_core::group_locator::PairRule::OF_THE_BUILD,
        )
        .expect("a group endpoint")
    }

    use alloc::string::String;
    use alloc::vec;
    use std::sync::Mutex;
    use wz_session_core::app_link_table::{AppLinkTable, ProgramEvent, ProgramOpen, ProgramSend};
    use wz_session_core::app_transport::AppPort;

    #[derive(Default)]
    struct Script {
        opens: Mutex<Vec<(LinkHandle, AppLinkKind, String)>>,
        sent: Mutex<Vec<u8>>,
        closes: Mutex<Vec<LinkHandle>>,
        answers: Mutex<Vec<ProgramSend>>,
        /// What every open is answered; up when none is set.
        open_answer: Mutex<Option<ProgramOpen>>,
    }

    struct Port(Arc<Script>);

    /// `f`'s answer, the program's own memory given whatever a test refuses the library.
    fn of_the_program<R>(f: impl FnOnce() -> R) -> R {
        #[cfg(not(feature = "session-slot"))]
        return crate::table_tests::given(f);
        #[cfg(feature = "session-slot")]
        f()
    }

    impl AppPort for Port {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            of_the_program(|| {
                let asked = (link, kind, String::from(locator));
                self.0.opens.lock().unwrap().push(asked);
            });
            self.0
                .open_answer
                .lock()
                .unwrap()
                .unwrap_or(ProgramOpen::Up)
        }

        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            let mut answers = self.0.answers.lock().unwrap();
            let answer = if answers.is_empty() {
                ProgramSend::Wrote(bytes.len())
            } else {
                answers.remove(0)
            };
            if let ProgramSend::Wrote(n) = answer {
                self.0
                    .sent
                    .lock()
                    .unwrap()
                    .extend_from_slice(&bytes[..n.min(bytes.len())]);
            }
            answer
        }

        fn close(&self, link: LinkHandle) {
            of_the_program(|| self.0.closes.lock().unwrap().push(link));
        }
    }

    fn transport() -> (Arc<Script>, TransportHold) {
        let script = Arc::new(Script::default());
        let transport =
            AppTransport::over_port(AppLinkTable::new(), Port(Arc::clone(&script)), None);
        (script, transport)
    }

    /// `transport` as a session whose links queue at most `bound` bytes opens links over it.
    fn session(transport: &TransportHold, bound: usize) -> SessionTransport {
        SessionTransport {
            transport: transport.clone(),
            queue: wz_session_core::limit_binding::Quota::at_most(bound),
            rows: None,
            calls_at: wz_session_core::app_link_table::CallsAt::NOBODY,
            drive: 0,
        }
    }

    /// [`session`] of one the program drives on the calling thread.
    fn driven(transport: &TransportHold, bound: usize) -> SessionTransport {
        session(transport, bound).driven_on(transport.caller())
    }

    impl super::Port {
        /// The link of a dial waited for as a port's open is: one still under way is refused, as one
        /// not up in time is.
        fn up(self) -> Result<Held, LinkOpenError> {
            if self.under_way {
                return Err(LinkOpenError::Refused);
            }
            Ok(self.held)
        }
    }

    /// A dial of the links under test, begun and held.
    type BegunDial<N, P> = HeldDial<AppDial<N, P>, BodyOf<N, P>, N>;

    // The endpoint of an address, dialled and listened on by its text: what the tests that ask for
    // a link at an address open, in place of the trait's forms of the same names, which hand the
    // program no text.
    impl<N: CountKind, P: PlacedSockets, E> AppLinks<N, P, E>
    where
        N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
    {
        fn begin_initiator(&self, to: Locator) -> Result<BegunDial<N, P>, LinkOpenError> {
            let text = alloc::format!("{to}");
            HeldDial::begin(&self.link_cells(), |keep, place| {
                self.begin_initiator_for(to, DialPeer::of(&text), keep, place)
            })
        }

        /// A dial waited for as a port's open is.
        fn open_initiator(
            &self,
            to: Locator,
        ) -> Result<OpenedLink<AppPump<N, P>, N>, LinkOpenError> {
            BodyOf::<N, P>::made(&self.link_cells(), |place| {
                let mut dial = None;
                self.begin(to, &alloc::format!("{to}"), |begun| dial = Some(begun))?;
                let Some(AppDial(PendingAppLink {
                    asked: Some((held, buffers)),
                    to: ip,
                    ..
                })) = dial
                else {
                    panic!("the program's links make no link in the call that asks for it");
                };
                placed(&self.place, held.opened()?.up()?, ip, None, buffers, place)
            })
        }

        fn open_listener(&self, at: Locator) -> Result<AppListener<N, P>, LinkOpenError> {
            self.open_listener_for(at, &alloc::format!("{at}"), None)
        }
    }

    impl AppLinks {
        /// The links with a wake of the heap: what the links a test drives with no session park on.
        fn woken(mut self) -> Self {
            assert_eq!(self.lend_heap_wake(), Ok(()));
            self
        }
    }

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9)), 7447);

    /// The program's link of `kind` to `to`, waited for as the links' own waiting dial waits.
    fn link_up(
        transport: &SessionTransport,
        waits: &AppWaits,
        kind: AppLinkKind,
        to: Locator,
    ) -> Result<Held, LinkOpenError> {
        let text = alloc::format!("{to}");
        begin_endpoint(transport, waits, kind, &text)?
            .opened()?
            .up()
    }

    impl AppStreamSocket {
        /// A stream to `to`, as the links make the socket of one they dial.
        fn dial(
            transport: &SessionTransport,
            waits: &AppWaits,
            to: SocketAddr,
        ) -> Result<Self, LinkOpenError> {
            Ok(Self {
                held: link_up(transport, waits, AppLinkKind::StreamDial, Locator::tcp(to))?,
                local: UNNAMED,
                peer: to,
            })
        }
    }

    impl AppDatagramSocket {
        /// A datagram link to `to`, as the links make the socket of one they dial.
        fn dial(
            transport: &SessionTransport,
            waits: &AppWaits,
            to: SocketAddr,
        ) -> Result<Self, LinkOpenError> {
            Ok(Self {
                held: link_up(transport, waits, AppLinkKind::Datagram, Locator::udp(to))?,
                peer: to,
                reads_sources: true,
            })
        }
    }

    /// A group joined over `transport`, its halves receiving into a buffer of their own.
    fn joined(transport: &SessionTransport, waits: &AppWaits) -> GroupHalves<AppGroupTransport> {
        AppGroupTransport::join(
            transport,
            waits,
            "udp/239.7.7.7:7447#iface=lan7",
            GroupBuffer::Unsized,
        )
        .expect("joined")
    }

    /// Each allocation of a group's join refused alone: the group is joined, or the join is out of
    /// memory, and a link the program was asked for is closed on it. The CONTROL is the join whose
    /// every allocation is given. Turned red by a memory of the join asked for with no answer, which
    /// ends the program.
    #[cfg(not(feature = "session-slot"))]
    #[test]
    fn a_join_is_whole_or_refused_as_the_heaps_at_each_allocation_refused_alone() {
        let mut given = 0;
        loop {
            let (script, transport) = transport();
            let session = session(&transport, 64);
            let waits = AppWaits::new(transport.clone());
            let (joined, reached) = crate::table_tests::refused_at(given, || {
                AppGroupTransport::<ByteBuf>::join(
                    &session,
                    &waits,
                    "udp/239.7.7.7:7447#iface=lan7",
                    GroupBuffer::Unsized,
                )
                .map(drop)
            });
            let asked = script.opens.lock().unwrap().len();
            assert_eq!(
                script.closes.lock().unwrap().len(),
                asked,
                "allocation {given}"
            );
            if !reached {
                assert_eq!((joined, asked), (Ok(()), 1), "CONTROL: every one given");
                break;
            }
            assert_eq!(joined, Err(LinkOpenError::NoMemory), "allocation {given}");
            assert_eq!(
                asked, 0,
                "allocation {given}: refused before the program is asked"
            );
            given += 1;
        }
        assert!(
            given >= 4,
            "the buffer, the hold, the row and its texts: {given}"
        );
    }

    #[test]
    fn a_dial_opens_a_stream_through_the_program_named_by_its_locator() {
        let (script, transport) = transport();
        let stream = AppStreamSocket::dial(
            &session(&transport, 64),
            &AppWaits::new(transport.clone()),
            PEER,
        )
        .expect("the program answers up");
        assert_eq!(
            script.opens.lock().unwrap()[0],
            (
                stream.held.handle,
                AppLinkKind::StreamDial,
                String::from("tcp/192.0.2.9:7447")
            )
        );
        assert!(
            matches!(stream.ends(), StreamEnds::Ip { proto: LinkProto::Tcp, peer, .. } if peer == PEER)
        );
        drop(stream);
        assert_eq!(
            script.closes.lock().unwrap().len(),
            1,
            "dropping the socket closes it"
        );
    }

    /// A stream's write offers the program the bytes once and answers what it took, 0 when it
    /// would block, and keeps nothing of its own: a turn of the link's loop offers nothing, so the
    /// link's ring is the one place the rest is kept. The program's would-block is no room, from
    /// the link's loop and from outside it alike, until it says it is writable. The CONTROL is
    /// the write taken whole once it is. Turned red by a write that answers bytes it kept for the
    /// program, a read that offers them, and a room that reads past the program's would-block.
    #[test]
    fn a_write_answers_what_the_program_took_and_the_socket_keeps_nothing() {
        let (script, transport) = transport();
        *script.answers.lock().unwrap() = vec![ProgramSend::Wrote(2), ProgramSend::WouldBlock];
        let waits = AppWaits::new(transport.clone());
        let mut stream = AppStreamSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
        let handle = stream.held.handle;
        let outside = WaitOn::AppLink(handle);
        const { assert!(<AppStreamSocket as StreamSocket>::WRITES_NOW) };
        assert_eq!(stream.write(b"abcdef"), Ok(2), "what the program took");
        assert_eq!(
            stream.write(b"cdef"),
            Ok(0),
            "a program that would block takes nothing"
        );
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"ab");
        assert_eq!(
            stream.wait_writable(0),
            (false, 0),
            "no room while it would block"
        );
        assert!(!waits.wait_room(outside, 0), "nor from outside");
        transport.event(handle, ProgramEvent::Writable).unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(stream.try_read(&mut buf), Ok(None));
        assert_eq!(
            script.sent.lock().unwrap().as_slice(),
            b"ab",
            "the socket keeps no byte to offer on its own"
        );
        assert_eq!(stream.wait_writable(0), (true, 0), "room once writable");
        assert!(waits.wait_room(outside, 0), "and from outside");
        assert_eq!(stream.write(b"cdef"), Ok(4), "CONTROL: taken whole");
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcdef");
    }

    #[test]
    fn a_stream_reads_what_the_program_hands_in_and_ends_when_it_closes() {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        let (_script, transport) = transport();
        let mut stream = AppStreamSocket::dial(
            &session(&transport, 64),
            &AppWaits::new(transport.clone()),
            PEER,
        )
        .unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(stream.try_read(&mut buf), Ok(None));
        transport.received(stream.held.handle, b"hi", None).unwrap();
        assert_eq!(stream.try_read(&mut buf), Ok(Some(2)));
        assert_eq!(&buf[..2], b"hi");
        transport
            .event(stream.held.handle, ProgramEvent::Closed)
            .unwrap();
        assert_eq!(
            stream.try_read(&mut buf),
            Err(AppLinkError::Ended(LostCause::Stated(LinkCause::new(
                LinkCauseKind::ClosedByPeer,
                0
            )))),
            "the end of the stream, as the program's stack told it"
        );
    }

    /// A stream the program failed with a cause reads its bytes, then ends with the cause as its
    /// error, which the link's loss is told as; an error with no cause is a failure with no
    /// number. Turned red by an end read as the peer's close although a cause was said.
    #[test]
    fn a_stream_the_program_failed_ends_with_the_cause_it_said() {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        let (_script, transport) = transport();
        let mut stream = AppStreamSocket::dial(
            &session(&transport, 64),
            &AppWaits::new(transport.clone()),
            PEER,
        )
        .unwrap();
        let handle = stream.held.handle;
        let cause = LinkCause::new(LinkCauseKind::Reset, 104);
        transport.received(handle, b"hi", None).unwrap();
        transport
            .with(|table| table.state_cause(handle, cause))
            .unwrap();
        transport.event(handle, ProgramEvent::Closed).unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(stream.try_read(&mut buf), Ok(Some(2)), "the bytes first");
        let end = stream.try_read(&mut buf);
        assert_eq!(end, Err(AppLinkError::Ended(LostCause::Stated(cause))));
        assert_eq!(
            AppStreamSocket::lost_cause_of(&AppLinkError::Ended(LostCause::Stated(cause))),
            LostCause::Stated(cause)
        );
        assert_eq!(
            AppStreamSocket::lost_cause_of(&AppLinkError::Failed),
            LostCause::OsError(0)
        );
    }

    /// How a stream ends in this test: by the program's close, a send it answers closed or
    /// failed, or a failure it states with its cause.
    #[derive(Clone, Copy, Debug)]
    enum StreamEnd {
        Close,
        Send(ProgramSend),
        Failed(wz_session_core::link::LinkCause),
    }

    /// What the stream link's loss is told as when its write meets the end: the write's error,
    /// read as `StreamFlow` reads a failed write.
    fn told_by_write(stream: &AppStreamSocket) -> LostCause {
        let error = stream.write(b"late").expect_err("the link has ended");
        AppStreamSocket::lost_cause_of(&error)
    }

    /// What the stream link's loss is told as when its read meets the end, read as
    /// `StreamFlow`'s receive reads it: the stream's own end as the peer's close, an error by
    /// its cause.
    fn told_by_read(stream: &mut AppStreamSocket) -> LostCause {
        let mut buf = [0u8; 8];
        match stream.try_read(&mut buf) {
            Ok(Some(0)) => LostCause::PeerClosed,
            Err(error) => AppStreamSocket::lost_cause_of(&error),
            other => panic!("the link has ended, read {other:?}"),
        }
    }

    /// Each reach of a stream that meets its end tells the cause the event that ended the link
    /// decided, whichever reach meets it first: the program's close and a send it answered closed
    /// of the peer's close's kind, a send it failed as a failure with no number, each told as its
    /// stack's statement, a failure it stated as
    /// its cause, each with the write first and with the read first. The write first after the
    /// program's close is the order a session's link lost the peer's close in. Turned red by a
    /// write that tells its own failure in place of the end's cause (`Held::ended` not reached),
    /// or a read that tells the peer's close of an end that was not one.
    #[test]
    fn each_reach_of_a_stream_tells_the_cause_its_end_was_decided_by() {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        let reset = LinkCause::new(LinkCauseKind::Reset, 104);
        let peers = LostCause::Stated(LinkCause::new(LinkCauseKind::ClosedByPeer, 0));
        let unnumbered = LostCause::Stated(LinkCause::new(LinkCauseKind::Other, 0));
        for (end, told) in [
            (StreamEnd::Close, peers),
            (StreamEnd::Send(ProgramSend::Closed), peers),
            (StreamEnd::Send(ProgramSend::Failed), unnumbered),
            (StreamEnd::Failed(reset), LostCause::Stated(reset)),
        ] {
            for write_first in [true, false] {
                let (script, transport) = transport();
                let mut stream = AppStreamSocket::dial(
                    &session(&transport, 64),
                    &AppWaits::new(transport.clone()),
                    PEER,
                )
                .unwrap();
                let handle = stream.held.handle;
                let order = if write_first {
                    "write first"
                } else {
                    "read first"
                };
                match end {
                    StreamEnd::Close => transport.event(handle, ProgramEvent::Closed).unwrap(),
                    StreamEnd::Failed(cause) => transport.closed(handle, Some(cause)).unwrap(),
                    // The send the program answers is the reach that meets the end first.
                    StreamEnd::Send(answer) => {
                        *script.answers.lock().unwrap() = vec![answer];
                        assert_eq!(
                            told_by_write(&stream),
                            told,
                            "{end:?}: the send it answered"
                        );
                    }
                }
                let (first, second) = if write_first {
                    (told_by_write(&stream), told_by_read(&mut stream))
                } else {
                    (told_by_read(&mut stream), told_by_write(&stream))
                };
                assert_eq!(first, told, "{end:?}, {order}: the first reach");
                assert_eq!(second, told, "{end:?}, {order}: the second reach");
            }
        }
    }

    /// The program is asked to close a link once where the session lets it go, up or still being
    /// opened, and never where the program told the link's end first: by its close, by a failure
    /// it stated, by a send it answered closed or failed, or by refusing the open. What the
    /// program holds for such a link it frees itself, so a close that came for one would free it
    /// twice. A link the program ends while the session is already letting it go is closed once.
    /// The CONTROL is the link let go of while it carries. Turned red by a link's end that asks
    /// for the close whoever told it, or by one told during the close that takes the close back.
    #[test]
    fn the_program_closes_a_link_once_and_never_one_whose_end_it_told_first() {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        let dial = |transport: &TransportHold| {
            AppStreamSocket::dial(
                &session(transport, 64),
                &AppWaits::new(transport.clone()),
                PEER,
            )
        };
        for end in [
            StreamEnd::Close,
            StreamEnd::Send(ProgramSend::Closed),
            StreamEnd::Send(ProgramSend::Failed),
            StreamEnd::Failed(LinkCause::new(LinkCauseKind::Reset, 104)),
        ] {
            let (script, transport) = transport();
            let stream = dial(&transport).unwrap();
            let handle = stream.held.handle;
            match end {
                StreamEnd::Close => transport.event(handle, ProgramEvent::Closed).unwrap(),
                StreamEnd::Failed(cause) => transport.closed(handle, Some(cause)).unwrap(),
                StreamEnd::Send(answer) => {
                    *script.answers.lock().unwrap() = vec![answer];
                    let _ = told_by_write(&stream);
                }
            }
            drop(stream);
            assert!(
                script.closes.lock().unwrap().is_empty(),
                "{end:?}: the program told the end first"
            );
        }

        let (script, refusing) = transport();
        *script.open_answer.lock().unwrap() = Some(ProgramOpen::Refused);
        assert!(dial(&refusing).is_err());
        assert_eq!(
            script.opens.lock().unwrap().len(),
            1,
            "the program was asked"
        );
        assert!(
            script.closes.lock().unwrap().is_empty(),
            "the program refused the open"
        );

        let (script, carrying) = transport();
        let stream = dial(&carrying).unwrap();
        let handle = stream.held.handle;
        drop(stream);
        assert_eq!(
            script.closes.lock().unwrap().as_slice(),
            [handle],
            "CONTROL: a link let go of while it carries"
        );

        let (script, pending) = transport();
        *script.open_answer.lock().unwrap() = Some(ProgramOpen::Pending);
        let begun = AppLinks::new(session(&pending, 64))
            .woken()
            .begin_initiator(Locator::tcp(PEER))
            .expect("the program is asked");
        let opening = script.opens.lock().unwrap()[0].0;
        drop(begun);
        assert_eq!(
            script.closes.lock().unwrap().as_slice(),
            [opening],
            "a link let go of while its open is under way"
        );

        let (script, crossing) = transport();
        let stream = dial(&crossing).unwrap();
        let handle = stream.held.handle;
        let let_go = crossing.with(|table| table.release(handle));
        crossing.event(handle, ProgramEvent::Closed).unwrap();
        crossing.perform(handle, let_go);
        drop(stream);
        assert_eq!(
            script.closes.lock().unwrap().as_slice(),
            [handle],
            "a link whose end crosses the session's close"
        );
    }

    /// The socket's send takes a datagram whole or refuses it whole, and is made of no program
    /// that said it would block until it says it is writable.
    #[test]
    fn a_datagram_goes_whole_or_is_refused() {
        let (script, transport) = transport();
        let mut socket = AppDatagramSocket::dial(
            &session(&transport, 64),
            &AppWaits::new(transport.clone()),
            PEER,
        )
        .unwrap();
        socket.send_to(PEER, b"whole").unwrap();
        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock, ProgramSend::Wrote(1)];
        assert_eq!(
            socket.send_to(PEER, b"later"),
            Err(AppLinkError::WouldBlock)
        );
        // Blocked until the program says writable: nothing is offered meanwhile.
        assert_eq!(socket.send_to(PEER, b"wait"), Err(AppLinkError::WouldBlock));
        transport
            .event(socket.held.handle, ProgramEvent::Writable)
            .unwrap();
        assert_eq!(socket.send_to(PEER, b"cut"), Err(AppLinkError::Failed));
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"wholec");
        transport
            .received(socket.held.handle, b"in", Some("udp/192.0.2.10:7000"))
            .unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(
            socket.try_recv(&mut buf),
            Ok(Some(Received::whole(
                2,
                SocketAddr::from(([192, 0, 2, 10], 7000))
            )))
        );
        assert_eq!(socket.try_recv(&mut buf), Ok(None));
    }

    /// A datagram the program does not take now found no room, which is not its writer's end; a
    /// send on a link the program closed is. Turned red by a `lost_datagram` that reads every
    /// refused send alike.
    #[test]
    fn a_datagram_the_program_does_not_take_now_ends_nothing() {
        let (script, transport) = transport();
        let socket = AppDatagramSocket::dial(
            &session(&transport, 64),
            &AppWaits::new(transport.clone()),
            PEER,
        )
        .unwrap();
        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        let blocked = socket
            .send_to(PEER, b"later")
            .expect_err("the program would block");
        assert_eq!(
            AppDatagramSocket::lost_datagram(&blocked),
            Some(DatagramLoss::NoRoom),
            "{blocked:?}"
        );
        transport
            .event(socket.held.handle, ProgramEvent::Closed)
            .unwrap();
        let closed = socket
            .send_to(PEER, b"gone")
            .expect_err("the program closed the link");
        assert_eq!(
            AppDatagramSocket::lost_datagram(&closed),
            None,
            "{closed:?}"
        );
    }

    /// The program answers a datagram that it would block: the link keeps it, answers its sender
    /// that it was sent, has no room for the next, and calls the program for nothing until it says
    /// it is writable; told the time then, it sends the same bytes, once. Meanwhile it says it owes
    /// its stack a write, so its reader waits for its room, and asks for no time. Turned red by a
    /// link that loses what the program refuses (`Opening::holding`), that asks for the tick
    /// (`paced_due_us`), or that says nothing of what it keeps (`TxHold::note_for_room`).
    #[test]
    fn a_datagram_link_sends_the_same_bytes_once_the_program_has_room() {
        use wz_session_core::link::{BoxedLinkDriver, LinkRoom, LinkSendOutcome, RoomWait};
        use wz_session_core::reliability::Reliability;
        let (script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let udp = links
            .open_initiator(Locator::udp(PEER))
            .expect("a datagram link");
        let handle = port_of(&script, AppLinkKind::Datagram);
        let link = &**udp.sink();
        let owes = || {
            use crate::session_drive::SessionDatagramLink as _;
            let pump = udp.pump();
            (pump.owes_write(), pump.owes_write_if_free())
        };
        let sent = || script.sent.lock().unwrap().clone();
        let room = || {
            let wait = RoomWait::Drop { wait_us: 0 };
            link.wait_for_room(wz_session_core::qos::Priority::Data, wait)
                .room
        };
        link.pace_to(1_000);
        assert_eq!(room(), LinkRoom::Free, "CONTROL: nothing kept yet");
        assert_eq!(owes(), (false, Some(false)), "CONTROL: nothing owed yet");
        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        assert_eq!(
            link.send_blocking(b"kept", Reliability::BestEffort),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            link.paced_due_us(),
            Some(wz_session_core::due_word::NO_DUE),
            "its room is what it waits for"
        );
        assert_eq!(owes(), (true, Some(true)));
        assert_eq!(room(), LinkRoom::Congested);
        link.pace_to(5_000);
        assert!(sent().is_empty(), "the program did not say it is writable");
        transport.event(handle, ProgramEvent::Writable).unwrap();
        link.pace_to(6_000);
        assert_eq!(sent(), b"kept");
        assert_eq!(link.paced_due_us(), None, "nothing kept");
        assert_eq!(owes(), (false, Some(false)));
        assert_eq!(room(), LinkRoom::Free);
        link.pace_to(9_000);
        assert_eq!(sent(), b"kept", "once");
    }

    /// A datagram link the program ends reads what it queued, then ends: with the cause the
    /// program said, else as its stack's statement of the peer's close's kind, which is what the
    /// link's loss is told as. Turned
    /// red by an end read with no cause although one was said, or a send failure read as an end.
    #[test]
    fn a_datagram_link_the_program_ends_ends_with_the_cause_it_said() {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        let (_script, transport) = transport();
        let cause = LinkCause::new(LinkCauseKind::Unreachable, 113);
        for stated in [Some(cause), None] {
            let mut socket = AppDatagramSocket::dial(
                &session(&transport, 64),
                &AppWaits::new(transport.clone()),
                PEER,
            )
            .unwrap();
            let handle = socket.held.handle;
            transport.received(handle, b"in", None).unwrap();
            if let Some(cause) = stated {
                transport
                    .with(|table| table.state_cause(handle, cause))
                    .unwrap();
            }
            transport.event(handle, ProgramEvent::Closed).unwrap();
            let mut buf = [0u8; 8];
            assert_eq!(
                socket.try_recv(&mut buf),
                Ok(Some(Received::whole(2, PEER))),
                "queued first"
            );
            let end = socket.try_recv(&mut buf).expect_err("the link's end");
            let told =
                LostCause::Stated(stated.unwrap_or(LinkCause::new(LinkCauseKind::ClosedByPeer, 0)));
            assert_eq!(AppDatagramSocket::lost_cause_of(&end), Some(told));
        }
        assert_eq!(
            AppDatagramSocket::lost_cause_of(&AppLinkError::WouldBlock),
            None,
            "a send that could not go ends nothing"
        );
    }

    /// A send refused on a link the program closed loses the group's link, and one refused on a
    /// link it still carries (the CONTROL) loses the datagram alone. Turned red by a send that
    /// answers every refusal as the datagram's loss.
    #[test]
    fn a_group_send_the_program_refuses_loses_the_link_once_it_closed_it() {
        let (script, transport) = transport();
        let GroupHalves {
            transport: mut group,
            ..
        } = joined(&session(&transport, 64), &AppWaits::new(transport.clone()));
        let handle = group.held.as_ref().unwrap().handle;
        *script.answers.lock().unwrap() = vec![ProgramSend::Wrote(1)];
        assert_eq!(group.try_send_to_group(b"part"), GroupSend::Failed);
        assert!(group.carrier_up(), "CONTROL: the program carries the link");
        transport.event(handle, ProgramEvent::Closed).unwrap();
        assert_eq!(group.try_send_to_group(b"late"), GroupSend::Lost);
        assert!(!group.carrier_up(), "the link is lost");
    }

    #[test]
    fn a_group_is_joined_read_by_member_and_left_on_close() {
        let (script, transport) = transport();
        let GroupHalves {
            transport: mut group,
            receive: mut half,
        } = joined(&session(&transport, 64), &AppWaits::new(transport.clone()));
        assert!(group.open());
        assert!(group.carrier_up());
        let handle = group.held.as_ref().unwrap().handle;
        group.send_to_group(b"join");
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"join");
        transport
            .received(handle, b"member", Some("udp/198.51.100.20:7447"))
            .unwrap();
        let mut seen = Vec::new();
        assert!(half.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        assert_eq!(
            seen,
            [(
                b"member".to_vec(),
                SocketAddr::from(([198, 51, 100, 20], 7447))
            )]
        );
        assert!(!half.recv_with(&mut |_, _| {}));
        half.close();
        group.close();
        assert_eq!(
            script.closes.lock().unwrap().as_slice(),
            [handle],
            "the leave"
        );
        assert!(!group.open(), "a group left is not opened again");
    }

    /// A datagram the group asks to keep is lent again, whole and from its member, before the
    /// program's next one; one not kept is not, and a group that was left keeps nothing.
    #[test]
    fn a_kept_group_datagram_is_lent_again_before_the_next() {
        let (_script, transport) = transport();
        let GroupHalves {
            transport: mut group,
            receive: mut half,
        } = joined(&session(&transport, 64), &AppWaits::new(transport.clone()));
        assert!(half.keeps_input());
        let handle = group.held.as_ref().unwrap().handle;
        for bytes in [b"one".as_slice(), b"two".as_slice()] {
            transport
                .received(handle, bytes, Some("udp/198.51.100.20:7447"))
                .unwrap();
        }
        let member = SocketAddr::from(([198, 51, 100, 20], 7447));
        let mut seen = Vec::new();
        assert!(half.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        half.keep();
        assert!(half.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        assert!(half.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        assert_eq!(
            seen,
            [
                (b"one".to_vec(), member),
                (b"one".to_vec(), member),
                (b"two".to_vec(), member)
            ],
            "the kept datagram once more, then the next, and the next is not lent twice"
        );
        assert!(!half.recv_with(&mut |_, _| {}));
        half.keep();
        half.close();
        group.close();
        assert!(
            !half.recv_with(&mut |_, _| {}),
            "a group that was left lends nothing it kept"
        );
    }

    /// The two halves of a group hold its link apart: a datagram sent while the receive half lends
    /// one (a reply its reader answers) reaches the program, the receive half reads what the
    /// transport does not, and the link is closed once both halves left it. The CONTROL is the
    /// transport's own receive, which finds nothing. Turned red by a receive that holds the link
    /// while it lends, a join that leaves the transport receiving, or a leave of one half that
    /// closes the link under the other.
    #[test]
    fn a_datagram_sent_inside_the_split_receive_reaches_the_program() {
        let (script, transport) = transport();
        let GroupHalves {
            transport: mut group,
            receive: mut half,
        } = joined(&session(&transport, 64), &AppWaits::new(transport.clone()));
        let handle = group.held.as_ref().unwrap().handle;
        transport
            .received(handle, b"ask", Some("udp/198.51.100.20:7447"))
            .unwrap();
        let mut answered = None;
        assert!(half.recv_with(&mut |bytes, _| {
            assert_eq!(bytes, b"ask");
            answered = Some(group.try_send_to_group(b"reply"));
        }));
        assert_eq!(answered, Some(GroupSend::Sent));
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"reply");
        assert!(
            !group.recv_with(&mut |_, _| {}),
            "CONTROL: the sending half reads nothing"
        );
        group.close();
        assert!(
            script.closes.lock().unwrap().is_empty(),
            "the receive half still holds the link"
        );
        half.close();
        assert_eq!(
            script.closes.lock().unwrap().as_slice(),
            [handle],
            "the leave"
        );
    }

    /// A group's datagram the program cannot take now is full and not sent, and the link has no
    /// room until the program says it is writable, whether the group's loop asks or a thread
    /// outside it does; one the program took part of is lost, and a group that was left fails its
    /// send and has room at once.
    #[test]
    fn a_group_datagram_the_program_cannot_take_is_full_until_it_is_writable() {
        let (script, transport) = transport();
        let waits = AppWaits::new(transport.clone());
        let GroupHalves {
            transport: mut group,
            receive: mut half,
        } = joined(&session(&transport, 64), &waits);
        let handle = group.held.as_ref().unwrap().handle;
        let outside = group.room_wait().expect("a wait from outside the loop");
        assert_eq!(group.try_send_to_group(b"sent"), GroupSend::Sent);
        assert!(
            group.wait_for_room(0),
            "CONTROL: a link that took the datagram"
        );

        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        assert_eq!(group.try_send_to_group(b"full"), GroupSend::Full);
        assert!(
            !group.wait_for_room(0),
            "no room until the program is writable"
        );
        assert!(!waits.wait_room(outside, 0), "nor asked from outside");
        assert_eq!(
            group.try_send_to_group(b"held"),
            GroupSend::Full,
            "nothing is offered meanwhile"
        );
        transport.event(handle, ProgramEvent::Writable).unwrap();
        assert!(group.wait_for_room(0));
        assert!(waits.wait_room(outside, 0));

        *script.answers.lock().unwrap() = vec![ProgramSend::Wrote(1)];
        assert_eq!(group.try_send_to_group(b"part"), GroupSend::Failed);
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"sentp");

        half.close();
        group.close();
        assert_eq!(group.try_send_to_group(b"left"), GroupSend::Failed);
        assert!(group.wait_for_room(0));
        assert!(
            waits.wait_room(outside, 0),
            "a wait made after the leave answers at once"
        );
    }

    /// The socket a group's link sends by refuses at once a datagram the program has no room for
    /// where its sender asked for no wait, or asked for one before the send before it. One whose
    /// link keeps what is refused waits in the ask alone, for as long as it was given. One whose
    /// sender waits is refused once the time it was given ran out, the program silent. Turned red by
    /// a send that waits for a sender who may not, a wait asked once that holds for the send
    /// after it, or a send that goes on with its wait past the time (`Held::send_held`). The wait itself is
    /// `searches::a_groups_socket_waits_in_its_send_until_the_program_takes_the_datagram`.
    #[test]
    fn a_groups_socket_refuses_at_once_a_sender_that_may_not_wait() {
        let (script, transport) = transport();
        let held = || {
            joined(&session(&transport, 64), &AppWaits::new(transport.clone()))
                .transport
                .held
                .expect("the joined link")
        };
        let blocked = || *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        let socket = AppGroupSocket::new(held(), false);

        assert_eq!(socket.wait_to_send(1), (true, 0), "the send is the wait");
        assert_eq!(socket.send_to(UNNAMED, b"waited"), Ok(()));

        blocked();
        assert_eq!(
            socket.send_to(UNNAMED, b"unasked"),
            Err(AppLinkError::WouldBlock),
            "the wait asked before was the send's before"
        );
        assert_eq!(socket.wait_to_send(0), (false, 0));
        assert_eq!(
            socket.send_to(UNNAMED, b"at once"),
            Err(AppLinkError::WouldBlock)
        );
        assert_eq!(
            socket.wait_to_send(2_000),
            (true, 0),
            "the send is the wait"
        );
        assert_eq!(
            socket.send_to(UNNAMED, b"spent"),
            Err(AppLinkError::WouldBlock),
            "its wait ran out"
        );
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"waited");

        let socket = AppGroupSocket::new(held(), true);
        blocked();
        assert_eq!(socket.wait_to_send(2_000), (true, 0), "room to begin with");
        assert_eq!(
            socket.send_to(UNNAMED, b"kept"),
            Err(AppLinkError::WouldBlock)
        );
        assert_eq!(socket.wait_to_send(2_000), (false, 2_000));
        transport
            .event(socket.held.handle, ProgramEvent::Writable)
            .unwrap();
        assert_eq!(socket.wait_to_send(0), (true, 0));
        assert_eq!(
            AppGroupSocket::lost_datagram(&AppLinkError::WouldBlock),
            Some(DatagramLoss::NoRoom),
            "what the link keeps where it holds"
        );
    }

    /// A joined group's send half is a datagram link of the stack, one that was left is none, and
    /// the link goes to the program as the group's own datagrams do. Turned red by a link made
    /// over a group already left, or one whose batch is a stream's.
    #[test]
    fn a_joined_group_is_sent_by_a_datagram_link_of_the_stack() {
        use crate::session_drive::LinkBody as Body;
        type Made = <AppLinks as SessionLinks>::Body;
        let (script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let halves = || joined(&session(&transport, 64), &links.waits());
        let link = <Made as Body<OneTask>>::made(&links.link_cells(), |place| {
            links.group_link_in(halves().transport, false, place)
        })
        .expect("a link");
        let driver = &**link.sink();
        assert!(!wz_session_core::link::BoxedLinkDriver::batch_length_prefixed(driver));
        #[cfg(feature = "group")]
        assert!(
            wz_session_core::link::BoxedLinkDriver::link_rx_capacity(driver)
                >= wz_session_core::link::BoxedLinkDriver::link_mtu(driver),
            "a link that reads nothing bounds no batch by what it reads"
        );
        let sent = wz_session_core::link::BoxedLinkDriver::send_blocking(
            driver,
            b"member",
            wz_session_core::reliability::Reliability::BestEffort,
        );
        assert_eq!(sent, wz_session_core::link::LinkSendOutcome::Sent);
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"member");

        let mut left = halves().transport;
        GroupTransport::close(&mut left);
        let refused = <Made as Body<OneTask>>::made(&links.link_cells(), |place| {
            links.group_link_in(left, false, place)
        });
        assert_eq!(refused.err(), Some(LinkOpenError::Unsupported));
    }

    #[test]
    fn the_links_open_a_stream_and_a_datagram_link_and_refuse_tls() {
        let (_script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let tcp = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        assert!(wz_session_core::link::BoxedLinkDriver::batch_length_prefixed(&**tcp.sink()));
        let udp = links
            .open_initiator(Locator::udp(PEER))
            .expect("a datagram link");
        assert!(!wz_session_core::link::BoxedLinkDriver::batch_length_prefixed(&**udp.sink()));
        assert!(matches!(
            links.open_initiator(Locator::tls(PEER)),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(matches!(
            links.open_acceptor(7447),
            Err(LinkOpenError::Unsupported)
        ));
    }

    /// A program whose opens stay under way until the test reports them, recording each open and
    /// each close as [`Script`] does.
    struct Deferred(Arc<Script>);

    impl AppPort for Deferred {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            self.0
                .opens
                .lock()
                .unwrap()
                .push((link, kind, String::from(locator)));
            ProgramOpen::Pending
        }

        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            ProgramSend::Wrote(bytes.len())
        }

        fn close(&self, link: LinkHandle) {
            self.0.closes.lock().unwrap().push(link);
        }
    }

    fn deferred() -> (Arc<Script>, TransportHold) {
        let script = Arc::new(Script::default());
        let transport =
            AppTransport::over_port(AppLinkTable::new(), Deferred(Arc::clone(&script)), None);
        (script, transport)
    }

    /// A begun dial asks the program for its link and waits for nothing: asked while the program
    /// has not reported the link up it answers nothing, however often, and once the program
    /// reports it up it answers the link, once.
    #[test]
    fn a_begun_dial_waits_for_no_open_and_is_made_once_the_program_reports_it_up() {
        let (script, transport) = deferred();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let mut pending = links
            .begin_initiator(Locator::tcp(PEER))
            .expect("the program is asked");
        let (handle, kind, locator) = script.opens.lock().unwrap()[0].clone();
        assert_eq!(
            (kind, locator.as_str()),
            (AppLinkKind::StreamDial, "tcp/192.0.2.9:7447")
        );
        for _ in 0..3 {
            assert!(pending.poll().is_none(), "not reported up yet");
        }
        transport.event(handle, ProgramEvent::Connected).unwrap();
        let opened = pending
            .poll()
            .expect("the dial answered")
            .expect("the link is up");
        assert!(wz_session_core::link::BoxedLinkDriver::batch_length_prefixed(&**opened.sink()));
        assert!(pending.poll().is_none(), "a dial answers once");
        assert!(script.closes.lock().unwrap().is_empty());
    }

    /// A begun dial names its answer to a wait (`PendingDial::answer_wait`): the room of its link,
    /// which the program's report brings, up or refused, and whose wait the report wakes, so a
    /// reader on a clock the program moves is woken by the report rather than by a look of that
    /// clock. Once answered the dial names nothing. The CONTROL is the wait before the report,
    /// which finds nothing and is not woken. Turned red by a dial that names no entry, and by one
    /// whose entry the report leaves unready or unwoken.
    #[test]
    fn a_begun_dial_names_its_answer_to_a_wait() {
        struct Count(std::sync::atomic::AtomicUsize);

        impl alloc::task::Wake for Count {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }

        let (script, transport) = deferred();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let waits = AppWaits::new(transport.clone());
        let mut made = links
            .begin_initiator(Locator::tcp(PEER))
            .expect("the program is asked");
        let mut refused = links
            .begin_initiator(Locator::tcp(PEER))
            .expect("the program is asked");
        let (first, second) = {
            let opens = script.opens.lock().unwrap();
            (opens[0].0, opens[1].0)
        };
        let names = |held: &HeldDial<_, _>| held.pending().and_then(PendingDial::answer_wait);
        let answer = |link| Some(LinkWait::room(WaitOn::AppLink(link)));
        assert_eq!(names(&made), answer(first));
        assert_eq!(names(&refused), answer(second));
        fn names_answer<L: SessionLinks>(_: &L) -> bool {
            <L::Dial as PendingDial<L::Body>>::NAMES_ANSWER
        }
        assert!(
            names_answer(&links),
            "the program's dials say they name their answers, so a read gathers them"
        );
        let woken = Arc::new(Count(std::sync::atomic::AtomicUsize::new(0)));
        let waker = core::task::Waker::from(Arc::clone(&woken));
        let answer = |handle| LinkWait::room(WaitOn::AppLink(handle));
        let wakes = || woken.0.load(std::sync::atomic::Ordering::SeqCst);
        let ready = |wait, waker| transport.with(|table| waits.ready(table, wait, waker));
        assert!(
            !ready(answer(first), Some(&waker)) && !ready(answer(second), Some(&waker)),
            "CONTROL: nothing answered before the program's word"
        );
        assert_eq!(
            wakes(),
            0,
            "CONTROL: nothing woken before the program's word"
        );
        transport.event(first, ProgramEvent::Connected).unwrap();
        assert!(wakes() >= 1, "the word that the link is up wakes the wait");
        assert!(ready(answer(first), None), "up: its answer is ready");
        assert!(!ready(answer(second), Some(&waker)));
        let before = wakes();
        transport.event(second, ProgramEvent::Closed).unwrap();
        assert!(
            wakes() > before,
            "the word that the link is refused wakes the wait"
        );
        assert!(ready(answer(second), None), "refused: its answer is ready");
        assert!(matches!(made.poll(), Some(Ok(_))));
        assert!(matches!(refused.poll(), Some(Err(LinkOpenError::Refused))));
        assert_eq!(names(&made), None, "an answered dial names nothing");
        assert_eq!(names(&refused), None, "an answered dial names nothing");
    }

    /// A dial the program reported up and then said is gone before the session asked it is made
    /// all the same, its link ended by the peer's close, as a socket's connect that succeeded is
    /// whose peer closed at once: the session then meets that end in its handshake, however late
    /// it asks. The CONTROL is a dial the program said is gone before it came up, refused. Turned
    /// red by a dial's answer that depends on when the session asks it, which a session that asks
    /// late reads as a dial the other end did not take.
    #[test]
    fn a_dial_that_came_up_and_ended_before_it_was_asked_is_made() {
        let (script, transport) = deferred();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let mut late = links
            .begin_initiator(Locator::tcp(PEER))
            .expect("the program is asked");
        let handle = script.opens.lock().unwrap()[0].0;
        transport.event(handle, ProgramEvent::Connected).unwrap();
        transport.event(handle, ProgramEvent::Closed).unwrap();
        let made = late.poll().expect("the dial answered");
        assert!(made.is_ok(), "the dial came up before it ended");
        assert!(late.poll().is_none(), "a dial answers once");
        assert_eq!(
            transport.with(|table| table.end_cause(handle)),
            Some(LostCause::Stated(wz_session_core::link::LinkCause::new(
                wz_session_core::link::LinkCauseKind::ClosedByPeer,
                0
            ))),
            "its link ended by the peer's close, as the program's stack told it"
        );

        let mut refused = links
            .begin_initiator(Locator::tcp(PEER))
            .expect("the program is asked");
        let never_up = script.opens.lock().unwrap()[1].0;
        transport.event(never_up, ProgramEvent::Closed).unwrap();
        assert!(
            matches!(refused.poll(), Some(Err(LinkOpenError::Refused))),
            "CONTROL"
        );
    }

    /// A begun datagram dial the program closes before it is up is refused; one the session gives
    /// up while it is under way is released, and the program is told to close it; a `tls/` dial
    /// is not the program's to open.
    #[test]
    fn a_begun_dial_the_program_closes_is_refused_and_one_given_up_is_closed() {
        let (script, transport) = deferred();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let mut refused = links
            .begin_initiator(Locator::udp(PEER))
            .expect("the program is asked");
        let (first, kind, _) = script.opens.lock().unwrap()[0].clone();
        assert_eq!(kind, AppLinkKind::Datagram);
        transport.event(first, ProgramEvent::Closed).unwrap();
        assert!(matches!(refused.poll(), Some(Err(LinkOpenError::Refused))));

        let given_up = links
            .begin_initiator(Locator::tcp(PEER))
            .expect("the program is asked");
        let second = script.opens.lock().unwrap()[1].0;
        drop(given_up);
        assert!(
            script.closes.lock().unwrap().contains(&second),
            "the program is told to close the link the session gave up"
        );

        assert!(matches!(
            links.begin_initiator(Locator::tls(PEER)),
            Err(LinkOpenError::Unsupported)
        ));
        assert_eq!(
            script.opens.lock().unwrap().len(),
            2,
            "a tls/ dial asks the program for nothing"
        );
    }

    #[test]
    fn a_listener_hands_out_the_streams_the_program_accepts() {
        let (_script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let listener = links.open_listener(Locator::tcp(PEER)).expect("listening");
        assert!(matches!(listener.accepted(), Ok(None)));
        let listening = listener.port.held.handle;
        transport
            .accepted(listening, "tcp/198.51.100.3:50000")
            .unwrap();
        assert!(matches!(listener.accepted(), Ok(Some(_))));
    }

    /// The handle the program was asked to open as a datagram listener, and the locator it was
    /// asked for.
    fn datagram_listener_of(script: &Script) -> (LinkHandle, String) {
        script
            .opens
            .lock()
            .unwrap()
            .iter()
            .find(|(_, kind, _)| *kind == AppLinkKind::DatagramListen)
            .map(|(handle, _, locator)| (*handle, locator.clone()))
            .expect("the program was asked to listen for datagrams")
    }

    #[test]
    fn a_datagram_listener_hands_out_each_source_the_program_accepts_as_a_datagram_link() {
        let (script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let listener = links
            .open_listener(Locator::udp(PEER))
            .expect("a udp/ listen is carried");
        assert_eq!(listener.local(), Locator::udp(PEER));
        let (listening, locator) = datagram_listener_of(&script);
        assert_eq!(locator, "udp/192.0.2.9:7447");
        assert!(matches!(listener.accepted(), Ok(None)), "no source yet");
        transport
            .accepted(listening, "udp/198.51.100.3:50000")
            .expect("a datagram listener accepts");
        let opened = listener
            .accepted()
            .expect("the listener stands")
            .expect("the accepted source is a link");
        assert!(
            !wz_session_core::link::BoxedLinkDriver::batch_length_prefixed(&**opened.sink()),
            "an accepted source carries datagrams, each a batch"
        );
        assert!(
            matches!(listener.accepted(), Ok(None)),
            "one link per source"
        );
        // A listener the program closed is broken for good, and the engine lets it go.
        transport.event(listening, ProgramEvent::Closed).unwrap();
        assert!(matches!(
            listener.accepted(),
            Err(LinkOpenError::Unsupported)
        ));
    }

    /// The remote end a locator names, read past its protocol and before its config, whose value
    /// may hold a `/` of its own; one that names no address is [`UNNAMED`]. Turned red by a cut at
    /// the config's `/` or by a text with neither part refused.
    #[test]
    fn a_locators_address_lies_between_its_protocol_and_its_config() {
        let at = SocketAddr::from(([198, 51, 100, 3], 7447));
        for text in [
            "tcp/198.51.100.3:7447",
            "udp/198.51.100.3:7447#iface=a/b",
            "198.51.100.3:7447#iface=a/b",
            "198.51.100.3:7447",
        ] {
            assert_eq!(socket_of(text), at, "{text}");
        }
        for text in ["", "tcp/", "tcp/host:7447", "#198.51.100.3:7447"] {
            assert_eq!(socket_of(text), UNNAMED, "{text}");
        }
    }

    /// A listener of the program's, of either kind, is asked for a link once a wait found the
    /// program's accept, in a session the program drives too: the accept the program hands in
    /// between steps raises the port's mark, which the next step's look reads. Turned red by a
    /// listener asked at every step of such a session (`AppListener::asked_when_ready` false
    /// there).
    #[test]
    fn a_listener_is_asked_when_ready_whoever_drives_its_session() {
        let (_script, transport) = bindable();
        for (session, by) in [
            (session(&transport, 64), "the library"),
            (driven(&transport, 64), "the program"),
        ] {
            let links = AppLinks::new(session).woken();
            let stream = links.open_listener(Locator::tcp(PEER)).expect("listening");
            let datagram = links
                .open_listener(Locator::udp(PEER))
                .expect("a udp/ listen is carried");
            assert!(
                stream.asked_when_ready(),
                "a stream listener, driven by {by}"
            );
            assert!(
                datagram.asked_when_ready(),
                "a datagram listener, driven by {by}"
            );
        }
    }

    #[test]
    fn an_accepted_source_reads_every_datagram_as_its_own() {
        let (script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let _listener = links.open_listener(Locator::udp(PEER)).unwrap();
        let (listening, _) = datagram_listener_of(&script);
        transport
            .accepted(listening, "udp/198.51.100.3:50000")
            .unwrap();
        let AcceptRead::Accepted((handle, peer)) = transport.with(|table| {
            table.next_accepted(listening, None, |handle, remote| {
                (handle, socket_of(remote))
            })
        }) else {
            panic!("the accepted source waits on the listener");
        };
        let held = Held::accepted(&transport, &wait::Waits::heap(), handle);
        let mut socket = AppDatagramSocket {
            held,
            peer,
            reads_sources: false,
        };
        // The program names another source, and then none: both are the accepted source's.
        transport
            .received(handle, b"one", Some("udp/203.0.113.7:9"))
            .unwrap();
        transport.received(handle, b"two", None).unwrap();
        let source = SocketAddr::from(([198, 51, 100, 3], 50000));
        let mut buf = [0u8; 8];
        assert_eq!(
            socket.try_recv(&mut buf),
            Ok(Some(Received::whole(3, source)))
        );
        assert_eq!(
            socket.try_recv(&mut buf),
            Ok(Some(Received::whole(3, source)))
        );
        assert_eq!(socket.try_recv(&mut buf), Ok(None));
        // A dialled link reads the source the program names.
        let mut dialled = AppDatagramSocket::dial(
            &session(&transport, 64),
            &AppWaits::new(transport.clone()),
            PEER,
        )
        .unwrap();
        transport
            .received(dialled.held.handle, b"in", Some("udp/203.0.113.7:9"))
            .unwrap();
        assert_eq!(
            dialled.try_recv(&mut buf),
            Ok(Some(Received::whole(
                2,
                SocketAddr::from(([203, 0, 113, 7], 9))
            )))
        );
    }

    /// A wait that tells which entries are ready moves to the front the link whose input is there
    /// and a socket another stack names, which it cannot tell, and leaves a quiet link behind, so
    /// the step reads only what has something. The CONTROL is the same wait before any input: the
    /// socket alone. Turned red by an answer of every entry ready, the trait's own body.
    #[test]
    fn a_wait_that_tells_ready_moves_only_the_links_with_input_to_the_front() {
        let (_script, transport) = transport();
        let waits = AppWaits::new(transport.clone());
        let quiet = joined(&session(&transport, 64), &waits).receive;
        let fed = joined(&session(&transport, 64), &waits).receive;
        let (quiet, fed) = (
            quiet.held.as_ref().unwrap().handle,
            fed.held.as_ref().unwrap().handle,
        );
        // A link joined is marked by its answer until a read finds it empty, as every row is.
        for handle in [quiet, fed] {
            let _ = transport.with(|table| table.read_datagram(handle, None, |_| ()));
        }
        let input = |handle| LinkWait::input(WaitOn::AppLink(handle));
        let socket = LinkWait::input(WaitOn::Socket(3));
        let mut on = [input(quiet), input(fed), socket];
        assert_eq!(waits.wait_ready(&mut on, 0), 1, "CONTROL: the socket alone");
        assert_eq!(on[0], socket);
        transport
            .received(fed, b"ten bytes!", Some("udp/198.51.100.20:7447"))
            .unwrap();
        let mut on = [input(quiet), input(fed), socket];
        assert_eq!(waits.wait_ready(&mut on, 0), 2);
        assert!(on[..2].contains(&input(fed)) && on[..2].contains(&socket));
        assert_eq!(on[2], input(quiet), "the quiet link is left behind");
    }

    /// A wait over several links ends on the input of any of them, the last one asked included,
    /// as the question whether any is ready answers. The CONTROL is the same question before any
    /// input. Turned red by a look that stops short of the last entry (`AnyReady`,
    /// `LinkWaits::any_ready`).
    #[test]
    fn a_wait_over_several_links_ends_on_the_input_of_the_last() {
        let (_script, transport) = transport();
        let waits = AppWaits::new(transport.clone());
        let quiet = joined(&session(&transport, 64), &waits).receive;
        let fed = joined(&session(&transport, 64), &waits).receive;
        let (quiet, fed) = (
            quiet.held.as_ref().unwrap().handle,
            fed.held.as_ref().unwrap().handle,
        );
        let input = |handle| LinkWait::input(WaitOn::AppLink(handle));
        let on = [input(quiet), input(fed)];
        assert!(!waits.any_ready(&on), "CONTROL: nothing came");
        transport
            .received(fed, b"in", Some("udp/198.51.100.20:7447"))
            .unwrap();
        assert!(waits.any_ready(&on), "the last link's input");
        let mut look = AnyReady {
            waits: &waits,
            on: &on,
        };
        assert!(!look.pending(None), "the wait's look ends on it");
    }

    /// A group joined over a buffer the session lent reads each datagram into it, where it lies
    /// until the next receive, drops and counts one longer than the buffer instead of reading it
    /// cut, reads the next in its place, and holds the buffer until it is dropped, which gives it
    /// back. The CONTROL is a group over its own buffer, which holds the longer datagram whole.
    #[test]
    fn a_group_over_a_lent_buffer_reads_into_it_and_drops_what_it_cannot_hold() {
        use wz_session_core::byte_cells::{ByteCells, ByteSource};

        static CELLS: ByteCells<8, 1> = ByteCells::new();
        let member = SocketAddr::from(([198, 51, 100, 20], 7447));
        let (_script, transport) = transport();
        let waits = AppWaits::new(transport.clone());
        let join = |rx| {
            AppGroupTransport::join(
                &session(&transport, 64),
                &waits,
                "udp/239.7.7.7:7447#iface=lan7",
                rx,
            )
            .expect("joined")
            .receive
        };

        let mut own = join(GroupBuffer::Unsized);
        let handle = own.held.as_ref().unwrap().handle;
        transport
            .received(handle, b"ten bytes!", Some("udp/198.51.100.20:7447"))
            .unwrap();
        let mut seen = Vec::new();
        assert!(own.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        assert_eq!(
            seen,
            [(b"ten bytes!".to_vec(), member)],
            "CONTROL: held whole"
        );
        assert_eq!(own.oversized, 0);
        assert!(!own.lends_until_next_receive());
        own.close();

        let buf = CELLS.claim().expect("the cell");
        let base = buf.raw().0 as usize;
        let mut lent = join(GroupBuffer::Lent(buf));
        assert!(lent.lends_until_next_receive());
        let handle = lent.held.as_ref().unwrap().handle;
        for bytes in [b"ten bytes!".as_slice(), b"member".as_slice()] {
            transport
                .received(handle, bytes, Some("udp/198.51.100.20:7447"))
                .unwrap();
        }
        let mut seen = Vec::new();
        assert!(lent.recv_with(&mut |bytes, src| {
            seen.push((bytes.to_vec(), src, bytes.as_ptr() as usize))
        }));
        assert_eq!(
            seen,
            [(b"member".to_vec(), member, base)],
            "the longer datagram is not read cut; the next is read where the buffer lies"
        );
        assert_eq!(lent.oversized, 1, "the dropped datagram is counted");
        assert!(!lent.recv_with(&mut |_, _| {}));
        lent.close();
        assert_eq!(
            CELLS.in_use(),
            1,
            "a closed half holds its buffer until dropped"
        );
        drop(lent);
        assert_eq!(CELLS.in_use(), 0, "the table has its buffer again");
    }

    /// Links lent a table of group buffers give each group they join one of them, and refuse a
    /// group past the table as exhausted before the program is asked; the buffer a left group
    /// gives back is the table's again.
    #[test]
    fn links_lent_group_buffers_give_each_group_one() {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        const GROUP: &str = "udp/239.7.7.7:7447#iface=lan7";

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let group_len = 48;
        let bytes = 2 * Arena::byte_cells_bytes(group_len, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every buffer claimed from it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let groups = arena
            .lend_byte_cells(group_len, 1)
            .expect("the group table");
        let rings = arena
            .lend_byte_cells(group_len, 1)
            .expect("the groups' rings");

        let (script, transport) = transport();
        let mut links = AppLinks::new(session(&transport, 64)).woken();
        links.lend_groups(Some((groups, rings)));
        let group = group_of(GROUP);
        let mut first = links
            .open_group(
                GROUP,
                &group,
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("a group in the table's buffer");
        assert!(first.receive.lends_until_next_receive());
        assert_eq!(groups.in_use(), 1, "the group took the table's buffer");
        assert!(
            matches!(
                links.open_group(
                    GROUP,
                    &group,
                    crate::group_transport::GroupOptions::default(),
                    &crate::group_transport::JoinedGroup::read(
                        None,
                        &core::cell::Cell::new(None),
                        []
                    )
                ),
                Err(LinkOpenError::Exhausted)
            ),
            "a second group finds the table held"
        );
        assert_eq!(
            script.opens.lock().unwrap().len(),
            1,
            "the refused group never reached the program"
        );
        first.transport.close();
        first.receive.close();
        assert_eq!(
            groups.in_use(),
            1,
            "a closed group holds its buffer until dropped"
        );
        drop(first);
        assert_eq!(groups.in_use(), 0, "the table has its buffer again");
    }

    /// Links tell groups apart where their transport states each group datagram's destination:
    /// a group on another group's port is joined then and refused without; one group on two
    /// interfaces takes the interface too, and a group on a port of its own is joined either way.
    /// Turned red by a fact not read, or one group on two interfaces left to its destination.
    #[test]
    fn the_links_tell_groups_apart_by_the_facts_their_transport_states() {
        use crate::group_transport::GroupOptions;
        const FIRST: &str = "udp/239.7.7.1:7447#iface=lan7";
        let join = |facts: u32, second: &str| {
            let (_script, transport) = transport();
            let facts = DatagramFacts::from_bits(facts).expect("facts this build reads");
            transport.with(|table| table.state_datagram_facts(facts));
            let links = AppLinks::new(session(&transport, 64)).woken();
            let apart = links.groups_apart();
            let (first, other) = (group_of(FIRST), group_of(second));
            let first_port = core::cell::Cell::new(None);
            let _first = links
                .open_group(
                    FIRST,
                    &first,
                    GroupOptions::default(),
                    &crate::group_transport::JoinedGroup::read(first.udp(), &first_port, []),
                )
                .expect("the first group");
            let kept = first_port
                .get()
                .map(|port| (first.udp().expect("a UDP group"), port));
            let second = links
                .open_group(
                    second,
                    &other,
                    GroupOptions::default(),
                    &crate::group_transport::JoinedGroup::read(
                        other.udp(),
                        &core::cell::Cell::new(None),
                        kept,
                    ),
                )
                .map(drop);
            (apart, second)
        };
        let beside = "udp/239.7.7.2:7447#iface=lan7";
        let other_iface = "udp/239.7.7.1:7447#iface=lan8";
        let own_port = "udp/239.7.7.3:7448#iface=lan7";
        let shared = Err(LinkOpenError::GroupPortShared);
        assert_eq!(join(0, beside), (GroupsApart::ByNothing, shared));
        assert_eq!(join(1, beside), (GroupsApart::ByAddress, Ok(())));
        assert_eq!(
            join(1, other_iface),
            (GroupsApart::ByAddress, shared),
            "the interface is not told"
        );
        assert_eq!(join(3, other_iface), (GroupsApart::ByInterface, Ok(())));
        assert_eq!(
            join(0, own_port),
            (GroupsApart::ByNothing, Ok(())),
            "CONTROL: a port of its own"
        );
    }

    #[test]
    fn the_links_join_a_group_through_the_program_and_refuse_what_names_none() {
        let (script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64)).woken();
        // A group that names no interface is a datagram listen on the group's address, not a
        // group the program joins: refused, with nothing asked of the program.
        let unpinned = "udp/239.7.7.7:7447";
        assert!(matches!(
            links.open_group(
                unpinned,
                &group_of(unpinned),
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), [])
            ),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(script.opens.lock().unwrap().is_empty());
        let pinned = "udp/239.7.7.7:7447#iface=lan7";
        // A loopback stated of the group is a choice no call of the program's transport carries:
        // refused, with nothing asked of the program.
        let stated = crate::group_transport::GroupOptions {
            loopback: Some(wz_session_core::policy::MulticastLoopback::Off),
        };
        assert!(matches!(
            links.open_group(
                pinned,
                &group_of(pinned),
                stated,
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), [])
            ),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(script.opens.lock().unwrap().is_empty());
        let GroupHalves {
            transport: mut group,
            receive: mut reads,
        } = links
            .open_group(
                pinned,
                &group_of(pinned),
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("a group the program joins");
        let (handle, kind, locator) = script.opens.lock().unwrap()[0].clone();
        assert_eq!(
            (kind, locator.as_str()),
            (AppLinkKind::Group, "udp/239.7.7.7:7447#iface=lan7"),
            "the program is asked to join the group the endpoint names"
        );
        // The transport is the group's: taken as the session's link, sent to, read by
        // member, left.
        assert!(group.open());
        assert!(group.carrier_up());
        group.send_to_group(b"beacon");
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"beacon");
        transport
            .received(handle, b"member", Some("udp/198.51.100.20:7447"))
            .unwrap();
        let mut seen = Vec::new();
        assert!(reads.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        assert_eq!(
            seen,
            [(
                b"member".to_vec(),
                SocketAddr::from(([198, 51, 100, 20], 7447))
            )]
        );
        group.close();
        reads.close();
        assert_eq!(
            script.closes.lock().unwrap().as_slice(),
            [handle],
            "the leave"
        );
    }

    /// A program whose opens stay under way: it never reports a link up.
    #[cfg(any(unix, windows))]
    struct Unanswered;

    #[cfg(any(unix, windows))]
    impl AppPort for Unanswered {
        fn open(&self, _link: LinkHandle, _kind: AppLinkKind, _locator: &str) -> ProgramOpen {
            ProgramOpen::Pending
        }

        fn send(&self, _link: LinkHandle, _bytes: &[u8]) -> ProgramSend {
            ProgramSend::WouldBlock
        }

        fn close(&self, _link: LinkHandle) {}
    }

    /// The program's time of a session's time base, which only the test moves, counting how often
    /// it is read.
    #[cfg(any(unix, windows))]
    #[derive(Default)]
    struct UntilTime {
        now_ns: std::sync::atomic::AtomicU64,
        reads: std::sync::atomic::AtomicUsize,
    }

    #[cfg(any(unix, windows))]
    struct ReadUntil(Arc<UntilTime>);

    #[cfg(any(unix, windows))]
    impl wz_node_time::time_base::ProgramTime for ReadUntil {
        fn now_ns(&self) -> u64 {
            self.0
                .reads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.0.now_ns.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    /// A session's clock that the test moves: a time base of a storage of its own over the test's
    /// time, and the session's hold of it.
    #[cfg(any(unix, windows))]
    struct Until {
        time: Arc<UntilTime>,
        hold: wz_node_time::time_base::TimeBaseHold,
    }

    #[cfg(any(unix, windows))]
    impl Until {
        fn new() -> Self {
            let time = Arc::new(UntilTime::default());
            let storage = Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new()));
            let hold = wz_node_time::time_base::TimeBaseHold::new(
                storage,
                Box::new(ReadUntil(Arc::clone(&time))),
            )
            .expect("a storage of its own holds no time base");
            Self { time, hold }
        }

        /// The clock the links count on, as a session over the time base hands it them.
        fn clock(&self) -> LinkClock {
            // SAFETY: the test's hold stands while every link and wait it makes reads the clock:
            // each is dropped before it, or reads it on a thread joined before it goes.
            unsafe { self.hold.time() }
        }

        /// The session's watch of its time base, waking `waker` at each word that the time moved,
        /// as an engine's is armed with its links' wake.
        fn watched_by(
            &self,
            waker: core::task::Waker,
        ) -> core::pin::Pin<Box<wz_node_time::time_base::TimeBaseWatch>> {
            let watch = Box::pin(wz_node_time::time_base::TimeBaseWatch::new(&self.hold));
            watch.as_ref().watch(waker);
            watch
        }

        /// The test's clock reads `ns` from now on, and the program says it moved.
        fn move_to(&self, ns: u64) {
            self.time
                .now_ns
                .store(ns, std::sync::atomic::Ordering::SeqCst);
            self.wake_moves();
        }

        /// The program says its time moved, the time left where it stands.
        fn wake_moves(&self) {
            self.hold.advanced();
        }

        /// The test's clock passes every bound a wait was given or will be.
        fn pass(&self) {
            self.move_to(u64::MAX);
        }

        /// What `act` answered, and whether the clock was read in it. How often is the code's to
        /// choose: a word of the program that the time moved reads it or not as something waits.
        fn read_in<T>(&self, act: impl FnOnce() -> T) -> (T, bool) {
            let reads = || self.time.reads.load(std::sync::atomic::Ordering::SeqCst);
            let before = reads();
            let answered = act();
            (answered, reads() != before)
        }
    }

    /// A wait of no time on links counted on the session's clock is a look: what it waits for is
    /// asked once and no clock is read, the session's or the host's. Turned red by a look that
    /// makes a deadline (the early return in `wait_parked::Waits::wait_while` taken away).
    #[cfg(any(unix, windows))]
    #[test]
    fn a_look_reads_no_clock() {
        let until = Until::new();
        let mut waits = wait::Waits::heap();
        waits.count_on(until.clock());
        let mut asked = 0;
        let ((), read) = until.read_in(|| {
            waits.wait_while(0, &mut |_: Option<&core::task::Waker>| {
                asked += 1;
                true
            });
        });
        assert_eq!(asked, 1, "a look asks once");
        assert!(!read, "a look reads no clock");
    }

    /// A bounded wait on links counted on the session's clock ends when that clock passes its
    /// bound, however few of the host's moments went by: the session's clock passes a minute at
    /// the wait's first look, and the wait ends there. Every later look wakes the wait again, so a
    /// wait that goes on past its bound looks again at once, and the test counts the looks rather
    /// than reading a clock of its own. Turned red by a wait bounded on the host's clock
    /// (`Deadline::now_ns` reading `wz_host_sync::monotonic_ns` whatever the clock), which looks
    /// on past the session's bound.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_wait_on_the_sessions_clock_ends_when_that_clock_passes_its_bound() {
        const BOUND_MS: u64 = 60_000;
        // The looks after which a wait still going has missed its bound.
        const STALL: usize = 64;
        let until = Until::new();
        let mut waits = wait::Waits::heap();
        waits.count_on(until.clock());
        let _watch = until.watched_by(waits.stack_waker().expect("the stack's waker"));
        let mut looks = 0;
        waits.wait_while(BOUND_MS, &mut |_: Option<&core::task::Waker>| {
            looks += 1;
            if looks == 1 {
                until.move_to((BOUND_MS + 1).saturating_mul(1_000_000));
            } else {
                until.wake_moves();
            }
            looks < STALL
        });
        assert_eq!(
            looks, 1,
            "the wait ended at the look in which the session's clock passed its bound"
        );
    }

    /// A bounded wait on links counted on the session's clock is not ended while that clock
    /// stands still, whatever wakes it: woken again and again with the clock unmoved, it looks
    /// each time until what it waits for comes. The wakes are the program's words, which the
    /// session's watch of its time base, armed with the links' wake as an engine arms it, carries
    /// to the wait. Turned red by a wake that ends the wait with the clock short of its bound
    /// (`Deadline::left` answering none), and stuck by a word the watch does not carry to it. That
    /// the bound is the session's clock's is the test's above.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_wait_on_the_sessions_clock_standing_still_ends_only_on_what_it_waits_for() {
        const WAKES: usize = 16;
        // A due of the session's, past a look, which ends on the host's time.
        const BOUND_MS: u64 = 60_000;
        let until = Until::new();
        let mut waits = wait::Waits::heap();
        waits.count_on(until.clock());
        let _watch = until.watched_by(waits.stack_waker().expect("the stack's waker"));
        let mut looks = 0;
        waits.wait_while(BOUND_MS, &mut |_: Option<&core::task::Waker>| {
            looks += 1;
            // A word that moves no clock.
            until.wake_moves();
            looks <= WAKES
        });
        assert_eq!(
            looks,
            WAKES + 1,
            "every wake was looked at, and only what came ended the wait"
        );
    }

    /// A bounded wait on links counted on the session's clock ends on the host's as well once the
    /// session's close began, whose program moves that clock no more until the close returns, and on
    /// the session's still where that one passes first. The CONTROLs are the same wait before the
    /// close, which the host's time does not end, and a look, which it ends then too. Turned red by a
    /// close that leaves the waits' clock alone (`Deadline::after_ms`), or by one that takes it away
    /// (`Deadline::left`).
    #[cfg(any(unix, windows))]
    #[test]
    fn a_wait_of_a_session_that_closes_ends_on_the_hosts_clock_as_well() {
        const BOUND_MS: u64 = 60_000;
        // The looks after which a wait still going has missed its bound.
        const STALL: usize = 64;
        let until = Until::new();
        let mut waits = wait::Waits::heap();
        waits.count_on(until.clock());
        let _watch = until.watched_by(waits.stack_waker().expect("the stack's waker"));
        assert!(waits.ends_by_the_host(1), "CONTROL: a look");
        assert!(!waits.ends_by_the_host(BOUND_MS), "CONTROL: no close yet");
        waits.close_began();
        assert!(waits.ends_by_the_host(BOUND_MS), "the clock stands");
        let mut looks = 0;
        waits.wait_while(BOUND_MS, &mut |_: Option<&core::task::Waker>| {
            looks += 1;
            if looks == 1 {
                until.move_to((BOUND_MS + 1).saturating_mul(1_000_000));
            } else {
                until.wake_moves();
            }
            looks < STALL
        });
        assert_eq!(looks, 1, "the session's clock passed the bound");
    }

    /// Every bounded open of one session's links, its dials of either kind and its listens, made
    /// again and again as a session dials again, counts on the one clock the session gave its
    /// links, a copy that holds none of the time base: each open reads that clock for its bound,
    /// and a session's hold of the time base is all that holds it. Turned red by an open that
    /// counts on the host's clock, which would wait out its bound and read no other.
    #[cfg(any(unix, windows))]
    #[test]
    fn every_bounded_open_counts_on_the_one_clock_of_its_links() {
        const ROUNDS: usize = 3;
        let transport = AppTransport::over_port(AppLinkTable::new(), Unanswered, None);
        let until = Until::new();
        // The clock has passed every bound already, so each open is given up at once.
        until.pass();
        let links = AppLinks::new(session(&transport, 64))
            .woken()
            .counted_on(until.clock());
        for round in 0..ROUNDS {
            // Refused, as none is ever reported up, and on the clock's word.
            assert_eq!(
                until.read_in(|| links.open_initiator(Locator::udp(PEER)).is_err()),
                (true, true),
                "round {round}: a datagram dial"
            );
            assert_eq!(
                until.read_in(|| links.open_initiator(Locator::tcp(PEER)).is_err()),
                (true, true),
                "round {round}: a stream dial"
            );
            assert_eq!(
                until.read_in(|| links.open_listener(Locator::udp(PEER)).is_err()),
                (true, true),
                "round {round}: a listen"
            );
        }
    }

    /// The waits a link keeps of its links outlive them and the session's hold of the time base, as
    /// a link still held when its session closes does: a wait on them gives up at once, reading the
    /// time past every bound, and the program, gone with the last hold, is not read again. The
    /// clock is a copy keyed by the lease of that hold, and reads the time base where the program's
    /// storage keeps it, which outlives every session; under the interpreter's lane a reading of
    /// anything let go of fails the run. Turned red by a clock read whatever its lease (the
    /// program read after it went), and stuck by a wait that counts on a clock the gone time holds.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_links_waits_past_the_sessions_hold_of_its_time_give_up_at_once() {
        let transport = AppTransport::over_port(AppLinkTable::new(), Unanswered, None);
        let until = Until::new();
        let links = AppLinks::new(session(&transport, 64))
            .woken()
            .counted_on(until.clock());
        // The clone each link the links open keeps (`begin_link`).
        let kept = links.waits.clone();
        drop(links);
        let Until { time, hold } = until;
        let ordering = std::sync::atomic::Ordering::SeqCst;
        let read = time.reads.load(ordering);
        drop(hold);
        assert_eq!(
            Arc::strong_count(&time),
            1,
            "CONTROL: the program went with the session's last hold"
        );
        assert!(
            AppDatagramSocket::dial(&session(&transport, 64), &kept, PEER).is_err(),
            "a dial on the waits left is refused"
        );
        assert_eq!(
            time.reads.load(ordering),
            read,
            "nothing read the program after it went"
        );
    }

    /// Links made where they lie are set as the builders set them: the receive buffer cut to a
    /// link's MTU, the owner waiting, and every bounded open counting on the clock they were given.
    /// The CONTROL makes the same links by the builders. Turned red by a field
    /// `AppLinks::make_in` leaves at the default the builders do not.
    #[cfg(any(unix, windows))]
    #[test]
    fn links_made_where_they_lie_are_set_as_the_builders_set_them() {
        let transport = AppTransport::over_port(AppLinkTable::new(), Unanswered, None);
        let until = Until::new();
        until.pass();
        let built = AppLinks::new(session(&transport, 64))
            .woken()
            .with_rx_capacity(usize::MAX)
            .waited_by_owner()
            .counted_on(until.clock());
        let mut place = core::mem::MaybeUninit::<AppLinks>::uninit();
        // SAFETY: the place is an `AppLinks`'s, aligned for it, and read once made.
        let mut made = unsafe {
            <AppLinks>::make_in(
                NonNull::from(&mut place).cast(),
                session(&transport, 64),
                AppMaking {
                    rx_capacity: usize::MAX,
                    owner_waits: true,
                    clock: Some(until.clock()),
                },
            );
            place.assume_init()
        };
        // The wake a session lends links made where they lie at its open.
        assert_eq!(made.lend_heap_wake(), Ok(()));
        assert_eq!(made.datagram_rx, DEFAULT_LINK_MTU);
        assert_eq!(made.datagram_rx, built.datagram_rx);
        assert!(made.place.owner_waits && built.place.owner_waits);
        assert_eq!(
            until.read_in(|| made.open_initiator(Locator::tcp(PEER)).is_err()),
            (true, true),
            "a stream dial past its bound on the clock is refused"
        );
        assert_eq!(
            until.read_in(|| made.open_initiator(Locator::udp(PEER)).is_err()),
            (true, true),
            "a datagram dial past its bound on the clock is refused"
        );
    }

    /// Links made where they lie with nothing asked are the links `AppLinks::new` makes: a
    /// receive buffer of at least one byte, waited on in their loop, bounded by the wall clock.
    /// Turned red by a making that sets what was not asked.
    #[cfg(any(unix, windows))]
    #[test]
    fn links_made_where_they_lie_with_nothing_asked_are_the_new_ones() {
        let transport = AppTransport::over_port(AppLinkTable::new(), Unanswered, None);
        let fresh = AppLinks::new(session(&transport, 64)).woken();
        let mut place = core::mem::MaybeUninit::<AppLinks>::uninit();
        // SAFETY: the place is an `AppLinks`'s, aligned for it, and read once made.
        let made = unsafe {
            <AppLinks>::make_in(
                NonNull::from(&mut place).cast(),
                session(&transport, 64),
                AppMaking {
                    rx_capacity: 0,
                    owner_waits: false,
                    clock: None,
                },
            );
            place.assume_init()
        };
        assert_eq!(made.datagram_rx, 1, "a buffer is at least one byte");
        assert!(!made.place.owner_waits && !fresh.place.owner_waits);
    }

    /// The count of the memory a test lends a wake in: how many holders it has, read by the last
    /// run of none (the memory is the test's).
    #[cfg(any(unix, windows))]
    unsafe fn memory_kept(_memory: NonNull<crate::kept::Kept>) {}

    /// Links made where they lie park on no wake until the session lends them one, and a wake lent
    /// at a place of the session's image lies there, its wakers and the waits each holding a count
    /// of the image's memory: a waker the program keeps past the links keeps the memory, and the
    /// last one gives it back. Turned red by links made with a wake of their own (the heap's,
    /// `AppWaits::new`), by a lent wake made elsewhere than its place, or by a waker that holds no
    /// count of it.
    /// The links' wakes write the waker beside them once until the wait over it ends
    /// (`LinkWaits::beside_waited`), and once more after it; the stack's waker writes it the same
    /// way. Turned red by a wake that writes the waker beside at every wake, or by a mark the end of
    /// the wait leaves up, after which nothing writes it.
    #[cfg(any(unix, windows))]
    #[test]
    fn the_waker_beside_the_links_is_written_once_until_a_wait_ends() {
        struct Count(std::sync::atomic::AtomicUsize);

        impl alloc::task::Wake for Count {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }

        let transport = AppTransport::over_port(AppLinkTable::new(), Unanswered, None);
        let waits = AppWaits::new(transport);
        let written = Arc::new(Count(std::sync::atomic::AtomicUsize::new(0)));
        assert!(waits.wake_beside(&core::task::Waker::from(Arc::clone(&written))));
        let writes = || written.0.load(std::sync::atomic::Ordering::SeqCst);
        let links = waits.wake.waker().expect("the waits' wake").clone();
        let stack = LinkWaits::wake(&waits).ok().flatten();
        let stack = stack.expect("the stack's wake").waker;
        links.wake_by_ref();
        links.wake_by_ref();
        stack.wake_by_ref();
        assert_eq!(writes(), 1, "once until a wait ends");
        waits.beside_waited();
        stack.wake_by_ref();
        links.wake_by_ref();
        assert_eq!(writes(), 2, "once more after it");
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn links_made_where_they_lie_wait_on_the_wake_the_session_lends() {
        let transport = AppTransport::over_port(AppLinkTable::new(), Unanswered, None);
        let mut place = core::mem::MaybeUninit::<AppLinks>::uninit();
        // SAFETY: the place is an `AppLinks`'s, aligned for it, and read once made.
        let mut made = unsafe {
            <AppLinks>::make_in(
                NonNull::from(&mut place).cast(),
                session(&transport, 64),
                AppMaking {
                    rx_capacity: 0,
                    owner_waits: false,
                    clock: None,
                },
            );
            place.assume_init()
        };
        assert!(made.waits.wake.waker().is_none(), "no wake before the lend");
        assert!(made.waits.wake.stack_waker().is_none());
        let memory = NonNull::from(Box::leak(Box::new(crate::kept::Kept::new(memory_kept))));
        // SAFETY: the count of one holder made just above is the test's, handed over once.
        let hold = unsafe { crate::kept::KeptHold::of(memory) };
        let holders = || {
            // SAFETY: the test leaks the memory's count, so its place stands.
            unsafe { memory.as_ref() }.holders()
        };
        let mut room = core::mem::MaybeUninit::<[u64; 32]>::uninit();
        const { assert!(wait::Waits::LAYOUT.size() <= core::mem::size_of::<[u64; 32]>()) };
        const { assert!(wait::Waits::LAYOUT.align() <= core::mem::align_of::<[u64; 32]>()) };
        let at = NonNull::from(&mut room).cast::<u8>();
        // SAFETY: the room is aligned and large enough for the wake, the test's alone, and stands
        // past every holder of the wake, dropped below before it.
        let lent = unsafe {
            made.lend_wake(WakePlace {
                at,
                memory: hold.clone(),
            })
        };
        assert_eq!(lent, Ok(()));
        let waker = made.waits.wake.waker().expect("the lent wake").clone();
        let range = at.as_ptr() as usize..at.as_ptr() as usize + wait::Waits::LAYOUT.size();
        assert!(
            range.contains(&(waker.data() as usize)),
            "the wake lies in its place"
        );
        assert_eq!(holders(), 2, "the wake holds a count of the memory");
        let stack = made.waits.wake.stack_waker().expect("the stack's waker");
        assert!(!made.waits.wake.take_woken());
        stack.wake_by_ref();
        assert!(made.waits.wake.take_woken(), "the stack's waker marks it");
        waker.wake_by_ref();
        assert!(
            !made.waits.wake.take_woken(),
            "the links' waker marks nothing"
        );
        let again = stack.clone();
        drop(stack);
        again.wake();
        assert!(
            made.waits.wake.take_woken(),
            "a clone of the stack's is the stack's"
        );
        assert_eq!(
            holders(),
            2,
            "the wakers count the wake, which counts the memory once"
        );
        drop(made);
        assert_eq!(holders(), 2, "a waker kept past the links keeps the wake");
        waker.wake();
        assert_eq!(holders(), 1, "the last waker gives the memory's count back");
        drop(hold);
    }

    /// Storage a test lends a session's rows in, aligned as an arena's span.
    #[cfg(any(unix, windows))]
    #[repr(C, align(16))]
    struct RowRoom([u8; 16]);

    /// Zero storage for `rows` rows of queues held to `queue`, and its lend, keeping a count of a
    /// memory of the test's: the storage stands while the caller keeps it, past every table lent it.
    #[cfg(any(unix, windows))]
    fn lent_rows(
        rows: usize,
        queue: wz_session_core::limit_binding::Quota,
    ) -> (Vec<RowRoom>, LentRows) {
        use wz_session_core::app_link_table::{LentQueues, QueueRows};
        const { assert!(core::mem::align_of::<RowRoom>() >= wz_session_core::bounded::ARENA_ALIGN) };
        let links = QueueRows::of(rows, 0, queue);
        let bytes = LentQueues::bytes(links).expect("within the address space");
        let mut room: Vec<RowRoom> = (0..bytes.div_ceil(16).max(1))
            .map(|_| RowRoom([0; 16]))
            .collect();
        let memory = NonNull::from(Box::leak(Box::new(crate::kept::Kept::new(memory_kept))));
        // SAFETY: the count of one holder made just above is the test's, handed over once.
        let hold = unsafe { crate::kept::KeptHold::of(memory) };
        let at = NonNull::from(room.as_mut_slice()).cast::<u8>();
        // SAFETY: the storage is aligned as an arena's, of the bytes the lend reaches, zero, and
        // kept by the caller past every table it is lent to; its heap block does not move with it.
        let lent = unsafe { LentQueues::over(at, links).kept_by(hold) };
        (room, lent)
    }

    /// Links whose session lent the transport `rows` rows, their waits, and the port they listen on,
    /// read empty: what a look tells by the rows' marks.
    #[cfg(any(unix, windows))]
    fn listening(
        transport: &TransportHold,
        lent: LentRows,
    ) -> (AppLinks, AppWaits, AppListener<OneTask, AppSockets>) {
        let mut links = AppLinks::new(session(transport, 64)).woken();
        links.lend_program_queues(lent);
        let waits = links.waits();
        let listener = links.open_listener(Locator::tcp(PEER)).expect("listening");
        assert!(matches!(listener.port.accept(), Ok(None)));
        (links, waits, listener)
    }

    /// A look of the session's waits tells its links by their marks in the transport's word,
    /// whichever rows they lie in: the rows it lent, more rows than the word has bits, or the
    /// heap's. It takes the table in no look that finds one or none: a port with no link accepted
    /// is not ready, one with a link is at every look until it is taken, and neither look reads
    /// the transport. An entry that waits for room asks the table, and is told the same. Turned
    /// red by a link marked in a word of its run (`Rows::find_marked`), or a look that takes the
    /// transport where the marks tell (`Found::pending`).
    #[cfg(any(unix, windows))]
    #[test]
    fn a_look_is_told_by_the_marks_of_the_links_and_takes_no_lock() {
        let queue = wz_session_core::limit_binding::Quota::at_most(64);
        for rows in [2, 33, 0] {
            let (_room, lent) = lent_rows(rows, queue);
            let (_script, transport) = transport();
            let (_links, waits, listener) = listening(&transport, lent);
            let on = LinkWait::input(WaitOn::AppLink(listener.port.held.handle));
            // Made inside a hold of the table where the marks tell: a look that took it would wait
            // on itself.
            let look = |wait: LinkWait| {
                if wait.room {
                    waits.wait_ready(&mut [wait], 0)
                } else {
                    transport.with(|_| waits.wait_ready(&mut [wait], 0))
                }
            };
            assert_eq!(look(on), 0, "CONTROL: none accepted");
            transport
                .accepted(listener.port.held.handle, "tcp/198.51.100.3:50000")
                .expect("accepted");
            assert_eq!(
                (look(on), look(on)),
                (1, 1),
                "{rows} rows: until it is taken"
            );
            assert_eq!(look(LinkWait { room: true, ..on }), 1, "asked of the table");
            assert!(matches!(listener.port.accept(), Ok(Some(_))));
            assert_eq!(look(on), 0, "taken");
        }
    }

    /// The links open each link held by its session's sink, the one owner, and read by its pump
    /// through a reference on that very link: a dialled stream and datagram link, and a begun dial
    /// once the program reports it up. Turned red by links that hand a counted handle on, or a
    /// pump that reads another link than its sink holds.
    #[test]
    fn links_made_owned_hold_each_link_by_its_sink() {
        use crate::link_cells::{CellOwner, CellRef};
        use crate::session_drive::SessionDatagramLink;

        let (_script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64)).woken();
        let stream = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let datagram = links
            .open_initiator(Locator::udp(PEER))
            .expect("a datagram link");
        let mut begun = links
            .begin_initiator(Locator::tcp(PEER))
            .expect("the program is asked");
        let up = begun
            .poll()
            .expect("the program answered up at once")
            .expect("the link is up");
        for opened in [stream, datagram, up] {
            let sink: &CellOwner<_> = opened.sink();
            // SAFETY: the copy is read while the opened link, which holds its sink, lives.
            let read: CellRef<_> = unsafe { opened.pump().reference() };
            assert!(
                core::ptr::addr_eq(core::ptr::from_ref(&**sink), CellRef::as_ptr(&read)),
                "the pump reads the link its sink owns"
            );
            assert!(!opened.pump().recv_with(&mut |_| {}));
        }
    }

    std::thread_local! {
        static MARK: u8 = const { 0 };
        /// The word the calling thread is read as in place of its own, 0 for its own: another
        /// thread's, with no thread started.
        static POSING: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// The calling thread's word: the address of its own mark, which no other running thread
    /// shares, and never 0; or the word it poses as.
    fn this_thread() -> usize {
        match POSING.with(core::cell::Cell::get) {
            0 => MARK.with(|mark| core::ptr::from_ref(mark) as usize),
            word => word,
        }
    }

    /// A transport over `Port` that can carry sessions the program drives.
    fn bindable() -> (Arc<Script>, TransportHold) {
        let script = Arc::new(Script::default());
        let transport = AppTransport::over_port(
            AppLinkTable::new(),
            Port(Arc::clone(&script)),
            Some(this_thread),
        );
        (script, transport)
    }

    /// A stream dialled over `transport` from the calling thread.
    fn dialled(transport: &TransportHold) -> AppStreamSocket {
        dialled_by(&session(transport, 64))
    }

    /// A stream `session` dialled from the calling thread.
    fn dialled_by(session: &SessionTransport) -> AppStreamSocket {
        AppStreamSocket::dial(session, &AppWaits::new(session.transport.clone()), PEER)
            .expect("the program answers up")
    }

    /// A stream tells whether it may hold input by its mark, with no hold of the table: the
    /// program's answer that the link is up marks it, the read that finds nothing lowers it, bytes
    /// that come mark it again and the read that takes them lowers it. Turned red by the table asked
    /// in place of the mark (`Held::holds_input`), which answers the link just up as holding
    /// nothing, or by a mark a read leaves standing.
    #[test]
    fn a_stream_tells_what_it_holds_by_its_row_s_mark() {
        let (_script, transport) = bindable();
        let mut stream = dialled(&transport);
        assert!(stream.holds_unread(), "the answer that it is up marks it");
        let mut buf = [0u8; 8];
        assert!(
            matches!(stream.try_read(&mut buf), Ok(None)),
            "nothing to read"
        );
        assert!(
            !stream.holds_unread(),
            "the read that found nothing lowered it"
        );
        transport
            .received(stream.held.handle, b"abc", None)
            .expect("taken");
        assert!(stream.holds_unread(), "the bytes marked it");
        assert!(matches!(stream.try_read(&mut buf), Ok(Some(3))));
        assert!(!stream.holds_unread(), "the read that took them lowered it");
    }

    /// The program's stack on a stream of the links, receiving into the places lent of it.
    #[cfg(feature = "app-link-lend")]
    struct Stack {
        transport: TransportHold,
        link: LinkHandle,
        place: Option<wz_session_core::app_link_table::LentPlace>,
    }

    #[cfg(feature = "app-link-lend")]
    impl Stack {
        /// The stack of the stream `script` was asked to open, its first place lent.
        fn of(script: &Script, transport: &TransportHold) -> Self {
            let link = port_of(script, AppLinkKind::StreamDial);
            let place = transport.lend_place(link).ok();
            Self {
                transport: transport.clone(),
                link,
                place,
            }
        }

        /// Receive as much of `bytes` as the place lent holds, and take the next: how many.
        fn receive(&mut self, bytes: &[u8]) -> usize {
            let Some(place) = self.place.take() else {
                return 0;
            };
            let n = bytes.len().min(place.len);
            // SAFETY: the place is lent to this stack for `place.len` bytes.
            unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), place.at.as_ptr(), n) };
            let next = self.transport.commit_place(self.link, place.loan, n);
            self.place = next.expect("out").expect("taken");
            n
        }

        /// Ask for a place again, as the program does once it is told `drained`.
        fn drained(&mut self) {
            if self.place.is_none() {
                self.place = self.transport.lend_place(self.link).ok();
            }
        }
    }

    /// `batch` behind its length, as a stream carries it.
    fn framed(batch: &[u8]) -> Vec<u8> {
        let mut wire = u16::try_from(batch.len()).unwrap().to_le_bytes().to_vec();
        wire.extend_from_slice(batch);
        wire
    }

    /// A batch the program handed in is lent to the session where the link's queue holds it, and
    /// stays as it was while the callback hands the next in, which is read after it. Turned red by
    /// a read into the link's buffer, and by a queue let go of before the callback returned.
    #[test]
    fn a_batch_handed_in_is_read_where_the_queue_holds_it() {
        use crate::session_drive::SessionDatagramLink as _;
        let (script, transport) = bindable();
        let links = AppLinks::new(session(&transport, 32));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let handle = port_of(&script, AppLinkKind::StreamDial);
        transport
            .received(handle, &framed(b"first"), None)
            .expect("taken");
        let StreamHold::Bytes { at, .. } = transport.with(|table| table.hold_stream(handle, None))
        else {
            panic!("bytes lie there");
        };
        // SAFETY: two bytes into the run, within it.
        let written = unsafe { at.as_ptr().add(2) }.cast_const();
        assert!(link.pump().recv_with(&mut |batch| {
            assert_eq!(batch.as_ptr(), written);
            transport
                .received(handle, &framed(b"second"), None)
                .expect("room behind it");
            assert_eq!(batch, b"first");
        }));
        assert!(link.pump().holds_input());
        let mut next = Vec::new();
        assert!(link
            .pump()
            .recv_with(&mut |batch| next.extend_from_slice(batch)));
        assert_eq!(next, b"second");
        assert!(!link.pump().holds_input());
    }

    /// Batches handed in without a pause are read in order, each whole, and the only ones copied
    /// are those the end of the queue's storage cuts. Turned red by a batch lost or read twice
    /// at the cut, by a buffer that reads on past the batch it was given (`StreamFlow::room_end`),
    /// and by a program told full and never told it drained.
    #[test]
    fn only_a_batch_cut_at_the_queues_end_is_copied() {
        use crate::session_drive::SessionDatagramLink as _;
        const BOUND: usize = 1024;
        const BATCH: usize = 98;
        const BATCHES: usize = 500;
        let (script, transport) = bindable();
        let links = AppLinks::new(session(&transport, BOUND));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let handle = port_of(&script, AppLinkKind::StreamDial);
        let batch_of = |n: usize| -> Vec<u8> { (0..BATCH).map(|i| (n * 7 + i) as u8).collect() };
        let (mut sent, mut read, mut copied, mut turns) = (0usize, 0usize, 0usize, 0usize);
        let mut block = None;
        while read < BATCHES {
            turns += 1;
            assert!(turns < BATCHES * 10, "stands still after {read}");
            // The queue is never read empty, so its front stays where the last read left it.
            while sent < BATCHES
                && transport
                    .received(handle, &framed(&batch_of(sent)), None)
                    .is_ok()
            {
                sent += 1;
            }
            let from = *block.get_or_insert_with(|| {
                match transport.with(|table| table.hold_stream(handle, None)) {
                    StreamHold::Bytes { at, .. } => at.as_ptr() as usize,
                    other => panic!("{other:?}"),
                }
            });
            assert!(link.pump().recv_with(&mut |batch| {
                assert_eq!(batch, batch_of(read), "batch {read}");
                if !(from..from + BOUND).contains(&(batch.as_ptr() as usize)) {
                    copied += 1;
                }
                read += 1;
            }));
        }
        assert!(!link.pump().holds_input(), "read to the last byte");
        let unit = BATCH + 2;
        let ends = (1..)
            .map(|n| n * BOUND)
            .take_while(|end| *end < BATCHES * unit);
        let cut = ends.filter(|end| end % unit != 0).count();
        assert_eq!(cut, 47, "CONTROL: the storage's ends that lie in a batch");
        assert_eq!(copied, cut);
    }

    /// A batch the program's stack received into a lent place is lent to the session where it was
    /// written, and its place is the stack's again once the receive returned: no byte is copied and
    /// one message at a time takes one commit. Turned red by a read into the link's buffer, and by
    /// a place let go of at the next receive (`StreamFlow::receive`'s end).
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_batch_in_a_lent_place_is_read_where_the_stack_wrote_it() {
        use crate::session_drive::SessionDatagramLink as _;
        let (script, transport) = bindable();
        let links = AppLinks::new(session(&transport, 64));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let mut stack = Stack::of(&script, &transport);
        let mut places = Vec::new();
        for n in 0..6u8 {
            let at = stack.place.expect("a place is free at every commit").at;
            places.push(at.as_ptr() as usize);
            stack.receive(&framed(&[n; 9]));
            let mut lent = None;
            assert!(link
                .pump()
                .recv_with(&mut |batch| lent = Some((batch.as_ptr(), batch.to_vec()))));
            // SAFETY: two bytes into the place, within it.
            let written = unsafe { at.as_ptr().add(2) }.cast_const();
            assert_eq!(lent, Some((written, vec![n; 9])));
            assert!(!link.pump().recv_with(&mut |_| panic!("one was sent")));
        }
        let first = places[0];
        assert_eq!(places[..5], [0, 11, 22, 33, 44].map(|at| first + at));
        assert_eq!(places[5], first, "nine bytes behind are no quarter of 64");
    }

    /// A session done with a batch is told what its stack handed in while it read it, and hands on;
    /// what comes in once none was left is the next receive's to find. Turned red by a table that
    /// answers the let go of a link as it stood before the hold (`HeldTable::let_go_stream`), by a
    /// socket that drops the answer (`AppStreamSocket::let_go_input`), and by a let go that leaves
    /// the mark down over what came in behind it.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_session_done_with_a_batch_is_told_what_came_in_meanwhile() {
        use crate::session_drive::SessionDatagramLink as _;
        let (script, transport) = bindable();
        let links = AppLinks::new(session(&transport, 256));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let mut stack = Stack::of(&script, &transport);
        stack.receive(&framed(&[1; 9]));
        let first = link.pump().next_unit().expect("a batch came in");
        stack.receive(&framed(&[2; 9]));
        let second = link
            .pump()
            .unit_after(first, WalkedBy::READER)
            .expect("the second is held");
        // SAFETY: the link stands, and the unit is over below.
        assert_eq!(unsafe { second.bytes() }, [2; 9]);
        assert_eq!(
            link.pump().unit_after(second, WalkedBy::READER).err(),
            Some(false)
        );
        assert!(!link.pump().holds_input());
        stack.receive(&framed(&[3; 9]));
        assert!(link.pump().holds_input(), "marked behind the let go");
        let third = link.pump().next_unit().expect("the third came in");
        // SAFETY: as above.
        assert_eq!(unsafe { third.bytes() }, [3; 9]);
        link.pump()
            .unit_over(third, crate::session_drive::AfterUnit::Passed);
    }

    /// Receives that fill the queue to its storage's end, as a peer that never pauses makes them,
    /// are read in order, each batch whole, and the only batches copied are those cut at that end.
    /// Turned red by a batch lost or read twice at a cut, by a buffer that reads on past the batch
    /// it was given (`StreamFlow::room_end`), whose batches are then all copied, and by a program
    /// told full and never told it drained.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn receives_that_fill_the_queue_copy_only_the_batch_cut_at_its_end() {
        use crate::session_drive::SessionDatagramLink as _;
        const BOUND: usize = 1024;
        const BATCH: usize = 98;
        const BATCHES: usize = 500;
        let (script, transport) = bindable();
        let links = AppLinks::new(session(&transport, BOUND));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let mut stack = Stack::of(&script, &transport);
        let block = stack.place.unwrap().at.as_ptr() as usize;
        let batch_of = |n: usize| -> Vec<u8> { (0..BATCH).map(|i| (n * 7 + i) as u8).collect() };
        let wire: Vec<u8> = (0..BATCHES).flat_map(|n| framed(&batch_of(n))).collect();
        let (mut sent, mut read, mut copied, mut turns) = (0usize, 0usize, 0usize, 0usize);
        while read < BATCHES {
            turns += 1;
            assert!(turns < BATCHES * 10, "stands still after {read}");
            stack.drained();
            sent += stack.receive(&wire[sent..]);
            let mut next = link.pump().next_unit();
            while let Some(unit) = next {
                // SAFETY: the link stands, and the unit is over below.
                let batch = unsafe { unit.bytes() };
                assert_eq!(batch, batch_of(read), "batch {read}");
                if !(block..block + BOUND).contains(&(batch.as_ptr() as usize)) {
                    copied += 1;
                }
                read += 1;
                next = match link.pump().unit_after(unit, WalkedBy::READER) {
                    Ok(unit) => Some(unit),
                    Err(more) => {
                        assert_eq!(more, link.pump().holds_input(), "after {read}");
                        None
                    }
                };
            }
        }
        assert_eq!(sent, wire.len());
        assert!(!link.pump().holds_input(), "read to the last byte");
        let ends = (1..).map(|n| n * BOUND).take_while(|end| *end < wire.len());
        let cut = ends.filter(|end| end % (BATCH + 2) != 0).count();
        assert_eq!(cut, 47, "CONTROL: the storage's ends that lie in a batch");
        assert_eq!(copied, cut);
    }

    /// Receives of any length, each batch read as the stack goes on with the next, are read in
    /// order wherever a run lent or the storage ends. Turned red by a run lent over bytes held, by
    /// a rest passed over that is read, and by a batch cut between two runs that is lost.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn receives_cut_anywhere_are_read_in_order_while_the_stack_goes_on() {
        use crate::session_drive::SessionDatagramLink as _;
        const BATCHES: usize = 400;
        let (script, transport) = bindable();
        let links = AppLinks::new(session(&transport, 256));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let mut stack = Stack::of(&script, &transport);
        let batch_of =
            |n: usize| -> Vec<u8> { (0..n % 53 + 1).map(|i| (n * 7 + i) as u8).collect() };
        let wire: Vec<u8> = (0..BATCHES).flat_map(|n| framed(&batch_of(n))).collect();
        let (mut sent, mut read, mut turns, mut full) = (0usize, 0usize, 0usize, 0usize);
        while read < BATCHES {
            turns += 1;
            assert!(turns < BATCHES * 10, "stands still after {read}");
            stack.drained();
            let to = wire.len().min(sent + turns * 31 % 97 + 1);
            sent += stack.receive(&wire[sent..to]);
            full += usize::from(stack.place.is_none());
            link.pump().recv_with(&mut |batch| {
                assert_eq!(batch, batch_of(read), "batch {read}");
                read += 1;
            });
        }
        assert_eq!(sent, wire.len());
        assert!(!link.pump().holds_input(), "read to the last byte");
        assert!(full > 0, "CONTROL: the stack found none free");
    }

    /// A batch longer than the queue arrives over as many receives as it takes and is read whole
    /// from the link's buffer. Turned red by a cut part that holds its place while the rest finds
    /// none, which stands still.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_batch_longer_than_the_queue_is_collected_in_the_links_buffer() {
        use crate::session_drive::SessionDatagramLink as _;
        let (script, transport) = bindable();
        let links = AppLinks::new(session(&transport, 7));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let mut stack = Stack::of(&script, &transport);
        let batch: Vec<u8> = (0..100).collect();
        let mut wire = framed(&batch);
        wire.extend_from_slice(&framed(b"next"));
        let (mut sent, mut got) = (0usize, Vec::new());
        for _ in 0..wire.len() {
            stack.drained();
            sent += stack.receive(&wire[sent..]);
            link.pump().recv_with(&mut |unit| got.push(unit.to_vec()));
        }
        assert_eq!(got, [batch, b"next".to_vec()]);
    }

    /// A batch the session keeps lies where it was written, its place taken, and is lent again
    /// from there. Turned red by a place let go of under a kept batch, which the stack writes over.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_kept_batch_keeps_its_place() {
        use crate::session_drive::{AfterUnit, SessionDatagramLink as _};
        let (script, transport) = bindable();
        let links = AppLinks::new(session(&transport, 16));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let mut stack = Stack::of(&script, &transport);
        stack.receive(&framed(b"abcdef"));
        let mut lent = Vec::new();
        let unit = link.pump().next_unit().expect("a whole batch");
        // SAFETY: the link stands, and the unit is over below.
        lent.push(unsafe { unit.bytes() }.as_ptr());
        assert!(link.pump().unit_over(unit, AfterUnit::Keep));
        assert_eq!(stack.receive(&framed(b"ghijkl")), 8, "behind it");
        assert!(stack.place.is_none(), "none is free");
        assert!(link.pump().holds_input());
        assert!(link.pump().recv_with(&mut |unit| {
            assert_eq!(unit, b"abcdef");
            lent.push(unit.as_ptr());
        }));
        assert_eq!(lent[0], lent[1], "where it lay");
        stack.drained();
        assert!(stack.place.is_some(), "free once it was read");
    }

    /// The program's end is told once what lay in the places was read. Turned red by an end met
    /// before the bytes, or by a hold that finds nothing for a link that ended.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn what_lies_in_a_place_is_read_before_the_links_end() {
        use crate::session_drive::SessionDatagramLink as _;
        let (script, transport) = bindable();
        let links = AppLinks::new(session(&transport, 64));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        let mut stack = Stack::of(&script, &transport);
        stack.receive(&framed(b"last"));
        let _ = transport.event(stack.link, ProgramEvent::Closed);
        let mut got = Vec::new();
        assert!(link
            .pump()
            .recv_with(&mut |unit| got.extend_from_slice(unit)));
        assert_eq!(got, b"last");
        assert_eq!(link.pump().lost(), None);
        assert!(!link.pump().recv_with(&mut |_| panic!("nothing more")));
        assert!(link.pump().lost().is_some());
    }

    /// The stack's waits mark a link while bytes wait on it, and no more once a read took them; and
    /// name no bit for what is no link of the transport's. The CONTROL is the read that takes the
    /// bytes. Turned red by a bit that is not the link's own, or one named for another stack's entry,
    /// whose input a step would then never look for.
    #[test]
    fn the_waits_mark_a_link_while_its_bytes_wait() {
        let (_script, transport) = bindable();
        let (mut stream, waits) = (dialled(&transport), AppWaits::new(transport.clone()));
        let on = WaitOn::AppLink(stream.held.handle);
        let mut buf = [0u8; 8];
        assert!(matches!(stream.try_read(&mut buf), Ok(None)));
        let bit = waits.mark_of(on).expect("the transport's link");
        assert_eq!(waits.marks() & bit, 0, "a read left it so");
        transport
            .received(stream.held.handle, b"abc", None)
            .expect("taken");
        assert_ne!(waits.marks() & bit, 0, "bytes wait on it");
        assert!(matches!(stream.try_read(&mut buf), Ok(Some(3))), "CONTROL");
        assert_eq!(waits.marks() & bit, 0, "the read took them");
        for other in [WaitOn::Socket(3), WaitOn::Event(3), WaitOn::Wake(0)] {
            assert_eq!(waits.mark_of(other), None, "{other:?}");
        }
    }

    /// A frame a link of a session the program drives is handed on another thread than its drive
    /// thread is handed over and offered to no program: the program is not called, and the frame is owed in
    /// the link's send ring, the one place it is kept. The drive thread's next turn of the link
    /// writes it, whole and once. The CONTROL is the turn on the other thread, which writes
    /// nothing. Turned red by a turn that does not write on what the ring owes
    /// (`StreamFlow::service` without its writes of what is owed), and by a socket that keeps
    /// the frame somewhere of its own.
    #[test]
    fn a_frame_left_off_the_drive_thread_is_written_by_the_drive_threads_turn() {
        use crate::session_drive::SessionDatagramLink as _;
        use wz_session_core::link::{BoxedLinkDriver as _, LinkSendOutcome};
        use wz_session_core::reliability::Reliability;
        let (script, transport) = bindable();
        let links = AppLinks::new(driven(&transport, 64));
        let link = links.open_initiator(Locator::tcp(PEER)).expect("a stream");
        // A word no thread's mark is: the test's thread is another than the drive thread while it
        // poses as it.
        POSING.with(|posing| posing.set(usize::MAX));
        assert_eq!(
            link.pump().send_blocking(b"frame", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "handed over: the frame is the link's"
        );
        link.pump().service();
        assert!(
            script.sent.lock().unwrap().is_empty(),
            "CONTROL: nothing is offered off the drive thread"
        );
        POSING.with(|posing| posing.set(0));
        link.pump().service();
        let sent = script.sent.lock().unwrap().clone();
        assert_eq!(
            sent.len(),
            b"frame".len() + 2,
            "the frame and its length, once: {sent:?}"
        );
        assert!(sent.ends_with(b"frame"), "{sent:?}");
        link.pump().service();
        assert_eq!(
            script.sent.lock().unwrap().len(),
            sent.len(),
            "nothing written twice"
        );
    }

    /// The build's bound of a program's link carries whole the widest unit its own batches let a
    /// peer send at once: a group's datagram of one whole multicast batch, handed in by one call
    /// and read back whole. The CONTROL is the same at a bound short of it, zenoh-pico's own of
    /// one 2,048-byte batch and its length where that is short of it, else one byte short: the
    /// datagram is refused whole. Turned red by a build whose bound is under the batch.
    #[test]
    fn the_builds_bound_carries_a_whole_batch_a_group_hands_in() {
        use wz_session_core::caps::{APP_LINK_QUEUE_BYTES, PICO_MULTICAST_BATCH_BYTES};
        const PICO_OWN_BOUND: usize = 2050;
        const MEMBER: &str = "udp/198.51.100.20:7447";
        let datagram = vec![0x5a_u8; PICO_MULTICAST_BATCH_BYTES];
        let short_of = |unit: usize| PICO_OWN_BOUND.min(unit - 1);

        let group_reads_whole = |bound: usize| -> bool {
            let (_script, transport) = transport();
            let mut group = joined(
                &session(&transport, bound),
                &AppWaits::new(transport.clone()),
            )
            .receive;
            let handle = group.held.as_ref().unwrap().handle;
            let taken = match transport.received(handle, &datagram, Some(MEMBER)) {
                Ok(_) => true,
                Err(InboundRefusal::TooLarge) => false,
                Err(other) => panic!("a datagram of one batch is refused otherwise: {other:?}"),
            };
            let mut seen = Vec::new();
            while group.recv_with(&mut |bytes, _| seen.push(bytes.len())) {}
            group.close();
            assert_eq!(seen.len(), usize::from(taken), "what is taken is read once");
            taken && seen == [datagram.len()]
        };

        assert!(
            group_reads_whole(APP_LINK_QUEUE_BYTES),
            "a group's datagram of one whole batch ({PICO_MULTICAST_BATCH_BYTES} bytes) is taken \
             at the build's bound ({APP_LINK_QUEUE_BYTES})"
        );
        assert!(
            !group_reads_whole(short_of(datagram.len())),
            "CONTROL: under the batch the datagram is refused whole"
        );
    }

    /// A wait of a session the program drives is a look: the program may hand its events in on the
    /// drive thread alone, after the call that would wait. A link the program blocked, with nothing
    /// to read, answers each wait at once, however long the wait asked: a wait would end only after
    /// ten minutes, failing the run.
    #[test]
    fn the_waits_of_a_bound_transport_are_looks() {
        const LONG_MS: u64 = 600_000;
        let (script, transport) = bindable();
        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        let session = driven(&transport, 64);
        let mut stream = dialled_by(&session);
        // The answer that the link is up marks it as one to read, and a marked one ends a wait.
        assert!(matches!(stream.try_read(&mut [0u8; 8]), Ok(None)));
        assert_eq!(stream.write(b"abc"), Ok(0));
        assert_eq!(
            transport.with(|table| table.state(stream.held.handle)),
            Some(wz_session_core::app_link::AppLinkState::Blocked),
            "CONTROL: the program blocked the link"
        );
        assert!(!stream.held.wait_for(LONG_MS, Awaited::Writable));
        stream.held.wait_readable(c_int::MAX);
        let mut waits = AppWaits::unwoken(&session);
        waits.wake = wait::Waits::heap();
        let on = WaitOn::AppLink(stream.held.handle);
        assert!(!waits.wait_room(on, LONG_MS * 1_000));
        let mut asked = [LinkWait::input(on)];
        assert_eq!(waits.wait_ready(&mut asked, LONG_MS * 1_000), 0);
    }

    /// The handle the program was asked to open for a port of `kind`.
    fn port_of(script: &Script, kind: AppLinkKind) -> LinkHandle {
        script
            .opens
            .lock()
            .unwrap()
            .iter()
            .find(|(_, asked, _)| *asked == kind)
            .map(|(handle, _, _)| *handle)
            .expect("the program was asked to open the port")
    }

    /// The port of each kind the links of a session driven on the test's thread open, its
    /// program answering the open as under way: the listen returns the port under way, a
    /// connection is asked of it only once it listens, and its listener answers where it stands
    /// at each ask, listening once the program reports it up and refused once it reports it
    /// closed. The CONTROL is the same port on a program that answers up at once, which listens
    /// from its listen. Turned red by an open of a driven session refused while it is under way
    /// (`Held::opened`), and by a listener whose `opening`
    /// answers listening whatever the program said (`Port::opening`).
    #[test]
    fn a_port_of_a_bound_transport_is_kept_under_way_until_the_program_reports_it() {
        for (at, kind) in [
            (Locator::tcp(PEER), AppLinkKind::StreamListen),
            (Locator::udp(PEER), AppLinkKind::DatagramListen),
        ] {
            let (script, transport) = bindable();
            let links = AppLinks::new(driven(&transport, 64)).woken();
            let up = links.open_listener(at).expect("CONTROL: a port up at once");
            assert_eq!(up.opening(), PortOpen::Listening, "CONTROL: {kind:?}");
            drop(up);

            for (report, then) in [
                (ProgramEvent::Connected, PortOpen::Listening),
                (
                    ProgramEvent::Closed,
                    PortOpen::Refused(LinkOpenError::Refused),
                ),
            ] {
                script.opens.lock().unwrap().clear();
                *script.open_answer.lock().unwrap() = Some(ProgramOpen::Pending);
                let listener = links
                    .open_listener(at)
                    .expect("a port under way is not refused");
                assert_eq!(listener.opening(), PortOpen::UnderWay, "{kind:?}");
                let port = port_of(&script, kind);
                transport.event(port, report).unwrap();
                assert_eq!(listener.opening(), then, "{kind:?} after {report:?}");
            }
        }
    }

    /// A port of a session the program drives that the program refuses at once is refused by its
    /// listen, as a port of any transport is. Turned red by a port kept under way whatever the
    /// program answered.
    #[test]
    fn a_port_of_a_bound_transport_the_program_refuses_at_once_is_refused() {
        let (script, transport) = bindable();
        *script.open_answer.lock().unwrap() = Some(ProgramOpen::Refused);
        let links = AppLinks::new(driven(&transport, 64)).woken();
        for at in [Locator::tcp(PEER), Locator::udp(PEER)] {
            assert!(matches!(
                links.open_listener(at),
                Err(LinkOpenError::Refused)
            ));
        }
    }

    /// A port's listener is handed to its keeper once the program opened the port: one the program
    /// refuses reaches no keeper, and one its keeper refuses is closed on the program, its refusal
    /// the listen's answer. The CONTROL is a port kept, which the program is not told to close.
    /// Turned red by a keeper asked before the program answered, or by a refused listener left
    /// open.
    #[test]
    fn a_port_is_handed_to_its_keeper_once_the_program_opened_it() {
        for at in [Locator::tcp(PEER), Locator::udp(PEER)] {
            let endpoint = alloc::format!("{at}");
            let (script, transport) = transport();
            let links = AppLinks::new(session(&transport, 64)).woken();
            let mut kept = None;
            let answer = links.listen_in(at, &endpoint, None, |listener| {
                kept = Some(listener);
                Ok(())
            });
            assert_eq!(answer, Ok(()), "CONTROL: {at}");
            assert!(kept.is_some(), "CONTROL: {at}");
            assert!(script.closes.lock().unwrap().is_empty(), "CONTROL: {at}");

            let refused = links.listen_in(at, &endpoint, None, |_| Err(LinkOpenError::Exhausted));
            assert_eq!(refused, Err(LinkOpenError::Exhausted), "{at}");
            assert_eq!(script.closes.lock().unwrap().len(), 1, "{at}");

            *script.open_answer.lock().unwrap() = Some(ProgramOpen::Refused);
            let mut asked = false;
            let refused = links.listen_in(at, &endpoint, None, |_| {
                asked = true;
                Ok(())
            });
            assert_eq!(refused, Err(LinkOpenError::Refused), "{at}");
            assert!(!asked, "a refused port reaches no keeper: {at}");
        }
    }

    /// A stream port kept under way hands out the streams the program accepts on it once it
    /// listens, as a port up at once does. Turned red by a listener that reads its port from
    /// another link than the one its listen opened.
    #[test]
    fn a_port_reported_up_late_hands_out_the_streams_the_program_accepts() {
        let (script, transport) = bindable();
        *script.open_answer.lock().unwrap() = Some(ProgramOpen::Pending);
        let links = AppLinks::new(driven(&transport, 64)).woken();
        let listener = links.open_listener(Locator::tcp(PEER)).expect("under way");
        let port = port_of(&script, AppLinkKind::StreamListen);
        transport.event(port, ProgramEvent::Connected).unwrap();
        assert_eq!(listener.opening(), PortOpen::Listening);
        assert!(matches!(listener.accepted(), Ok(None)), "CONTROL: none yet");
        transport.accepted(port, "tcp/198.51.100.3:50000").unwrap();
        assert!(matches!(listener.accepted(), Ok(Some(_))));
    }

    /// A group a session driven on the test's thread joined, its program answering the join
    /// as under way: the join returns the group, which is not open and whose receive answers
    /// under way until the program reports it, joined once it reports it up and refused once it
    /// reports it closed. The CONTROL is the same join of a session the library drives, which
    /// waits for the program's answer and so is joined from its join. Turned red by an open of a
    /// driven session refused while it is under way (`Held::opened`), by a join that drops
    /// `under_way`, and by a receive whose `opening` answers joined whatever the program said.
    #[test]
    fn a_group_join_of_a_bound_transport_is_kept_under_way_until_the_program_reports_it() {
        let endpoint = "udp/239.7.7.7:7447#iface=lan7";
        let (_, unbound) = transport();
        let joined = AppLinks::new(session(&unbound, 64))
            .woken()
            .open_group(
                endpoint,
                &group_of(endpoint),
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("CONTROL: a group joined at once");
        assert_eq!(joined.receive.opening(), GroupOpen::Joined, "CONTROL");

        let (script, transport) = bindable();
        let links = AppLinks::new(driven(&transport, 64)).woken();
        for (report, then, open) in [
            (ProgramEvent::Connected, GroupOpen::Joined, true),
            (ProgramEvent::Closed, GroupOpen::Refused, false),
        ] {
            script.opens.lock().unwrap().clear();
            *script.open_answer.lock().unwrap() = Some(ProgramOpen::Pending);
            let GroupHalves {
                transport: mut group,
                receive,
            } = links
                .open_group(
                    endpoint,
                    &group_of(endpoint),
                    crate::group_transport::GroupOptions::default(),
                    &crate::group_transport::JoinedGroup::read(
                        None,
                        &core::cell::Cell::new(None),
                        [],
                    ),
                )
                .expect("a join under way is not refused");
            assert_eq!(receive.opening(), GroupOpen::UnderWay, "{report:?}");
            assert!(!group.open(), "a group under way is not open");
            transport
                .event(port_of(&script, AppLinkKind::Group), report)
                .unwrap();
            assert_eq!(receive.opening(), then, "after {report:?}");
            assert_eq!(group.open(), open, "after {report:?}");
        }
    }

    /// The transport's waits and a thread beside the one that drives it, every schedule of them run
    /// by the model checker, on its clock.
    #[cfg(feature = "model")]
    mod searches {
        use super::*;
        use crate::atomic::{AtomicBool, Ordering};
        use wz_host_sync::model::{check, now_ns, scope};

        /// How long `f` takes on the run's clock, which moves only when no thread can run.
        fn spent_ms(f: impl FnOnce()) -> u64 {
            let from = now_ns();
            f();
            now_ns().saturating_sub(from) / 1_000_000
        }

        /// A write the program would block takes nothing, and the link lives, blocked: the link's
        /// ring keeps the frame and its writer waits for the program to take bytes again, as over a
        /// socket whose send buffer is full. `write_all` then writes every byte in order once the
        /// program is writable again. Turned red by a write that fails on a would-block, which
        /// ended a session over the program's transport whenever its peer read more slowly than it
        /// sent, and by a wait for room that the program's writable does not end.
        #[test]
        fn a_write_the_program_would_block_takes_nothing_and_the_rest_waits_for_writable() {
            check(|| {
                let (script, transport) = transport();
                *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
                let stream = AppStreamSocket::dial(
                    &session(&transport, 4),
                    &AppWaits::new(transport.clone()),
                    PEER,
                )
                .unwrap();
                let handle = stream.held.handle;
                assert_eq!(stream.write(b"abcd"), Ok(0), "nothing taken, not a failure");
                assert_eq!(
                    transport.with(|table| table.state(handle)),
                    Some(wz_session_core::app_link::AppLinkState::Blocked),
                    "the link lives, blocked"
                );
                let written = scope(|threads| {
                    let writer = threads.spawn(|| stream.write_all(b"abcdefgh"));
                    transport.event(handle, ProgramEvent::Writable).unwrap();
                    writer.join()
                });
                assert_eq!(written, Ok(()));
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcdefgh");
            });
        }

        /// The socket a group's link sends by, on a program that has no room: a sender that may wait
        /// waits in its send until the program takes the datagram, and one whose link ends
        /// meanwhile is answered the end. Turned red by a send that gives up before the program is
        /// writable, or that waits on past the link's end.
        #[test]
        fn a_groups_socket_waits_in_its_send_until_the_program_takes_the_datagram() {
            for ends in [false, true] {
                check(move || {
                    let (script, transport) = transport();
                    let waits = AppWaits::new(transport.clone());
                    let group = joined(&session(&transport, 64), &waits).transport;
                    let socket = AppGroupSocket::new(group.held.expect("the joined link"), false);
                    let handle = socket.held.handle;
                    *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
                    assert_eq!(
                        socket.send_to(UNNAMED, b"unasked"),
                        Err(AppLinkError::WouldBlock),
                        "the link is blocked from here on"
                    );
                    assert_eq!(socket.wait_to_send(1), (true, 0), "the send is the wait");
                    let sent = scope(|threads| {
                        let sender = threads.spawn(|| socket.send_to(UNNAMED, b"waited"));
                        let event = if ends {
                            ProgramEvent::Closed
                        } else {
                            ProgramEvent::Writable
                        };
                        transport.event(handle, event).unwrap();
                        sender.join()
                    });
                    if ends {
                        let ended = sent.expect_err("the end");
                        assert!(AppGroupSocket::lost_cause_of(&ended).is_some(), "{ended:?}");
                        assert!(script.sent.lock().unwrap().is_empty());
                    } else {
                        assert_eq!(sent, Ok(()));
                        assert_eq!(script.sent.lock().unwrap().as_slice(), b"waited");
                    }
                });
            }
        }

        /// The socket a group's link sends by, while another thread's call is out on the link: a
        /// sender that may wait is let through as that call returns, woken by its end and no timer;
        /// one whose wait runs out first is refused, after that long and no longer; and one that
        /// asked for no wait, or that nobody asked for (a JOIN), is refused at once. Turned red by a
        /// send answered as one the program has no room for, which waits for a writable that never
        /// comes, by a wait with no bound, or by a send lost while its sender may still wait.
        #[test]
        fn a_groups_socket_waits_its_turn_behind_another_threads_call_for_its_senders_wait() {
            const WAIT_US: u64 = 5_000;
            for (asked_us, ends) in [
                (Some(WAIT_US), true),
                (Some(WAIT_US), false),
                (Some(0), false),
                (None, false),
            ] {
                check(move || {
                    let (script, transport) = bindable();
                    let waits = AppWaits::new(transport.clone());
                    let group = joined(&session(&transport, 64), &waits).transport;
                    let socket = AppGroupSocket::new(group.held.expect("the joined link"), false);
                    let handle = socket.held.handle;
                    let gate = transport.with(|table| table.begin_send(handle, None));
                    let wz_session_core::app_link_table::SendGate::Go(out) = gate else {
                        panic!("a joined group takes a send");
                    };
                    let refused = Err(AppLinkError::WouldBlock);
                    if !ends {
                        let waited_ms = if asked_us == Some(WAIT_US) { 5 } else { 0 };
                        let mut sent = Ok(());
                        let spent = spent_ms(|| {
                            if let Some(asked_us) = asked_us {
                                let _ = socket.wait_to_send(asked_us);
                            }
                            sent = socket.send_to(UNNAMED, b"late");
                        });
                        assert_eq!(sent, refused, "asked {asked_us:?}");
                        assert_eq!(spent, waited_ms, "asked {asked_us:?}");
                        assert!(script.sent.lock().unwrap().is_empty());
                        return;
                    }
                    let mut sent = refused;
                    let spent = spent_ms(|| {
                        sent = scope(|threads| {
                            let sender = threads.spawn(|| {
                                assert_eq!(socket.wait_to_send(WAIT_US), (true, 0));
                                socket.send_to(UNNAMED, b"turn")
                            });
                            let (_, due) = transport
                                .with(|table| table.send_answered(out, 1, ProgramSend::Wrote(1)));
                            transport.perform(handle, due);
                            sender.join()
                        });
                    });
                    assert_eq!(sent, Ok(()));
                    assert_eq!(spent, 0, "woken by the call's end, not a timer");
                    assert_eq!(script.sent.lock().unwrap().as_slice(), b"turn");
                });
            }
        }

        /// A group's wait for input, made from outside the group's loop: it is waited out while nothing is queued, returns once the program
        /// hands in a datagram from another thread, and returns at once while one is queued and once
        /// the group was left. A group that was left gives no wait.
        #[test]
        fn a_groups_wait_for_input_returns_when_the_program_hands_in_a_datagram() {
            check(|| {
                let (_script, transport) = transport();
                let waits = AppWaits::new(transport.clone());
                let mut group = joined(&session(&transport, 64), &waits).receive;
                let handle = group.held.as_ref().unwrap().handle;
                let ready = [LinkWait::input(
                    group.input_wait().expect("a wait from outside the loop"),
                )];
                assert_eq!(
                    spent_ms(|| waits.wait(&ready, 50_000)),
                    50,
                    "nothing queued: the wait is waited out"
                );

                scope(|threads| {
                    threads.spawn(|| {
                        transport
                            .received(handle, b"member", Some("udp/198.51.100.20:7447"))
                            .unwrap();
                    });
                    assert_eq!(
                        spent_ms(|| waits.wait(&ready, 10_000_000)),
                        0,
                        "woken by the datagram, not the end of the wait"
                    );
                });
                assert_eq!(
                    spent_ms(|| waits.wait(&ready, 10_000_000)),
                    0,
                    "a datagram is queued"
                );

                group.close();
                assert!(group.input_wait().is_none(), "a group left gives no wait");
                assert_eq!(
                    spent_ms(|| waits.wait(&ready, 10_000_000)),
                    0,
                    "a wait made after the leave answers at once"
                );
            });
        }

        /// A wait that reads its link's mark lowered and then parks is ended by the link the program
        /// accepts meanwhile, in every schedule: before the wait's look at the table, which finds
        /// it, or after it, when the waker that look kept ends the park. Turned red by a wait that
        /// parks on the marks alone (`Found::pending` asking the table only without a waker).
        #[test]
        fn a_wait_that_read_no_mark_is_ended_by_what_comes_before_it_parks() {
            check(|| {
                let queue = wz_session_core::limit_binding::Quota::at_most(64);
                let (_room, lent) = lent_rows(2, queue);
                let (_script, transport) = transport();
                let (_links, waits, listener) = listening(&transport, lent);
                let port = listener.port.held.handle;
                let mut on = [LinkWait::input(WaitOn::AppLink(port))];
                assert_eq!(waits.wait_ready(&mut on, 0), 0, "CONTROL: no mark");
                scope(|threads| {
                    threads.spawn(|| {
                        transport
                            .accepted(port, "tcp/198.51.100.3:50000")
                            .expect("accepted");
                    });
                    assert_eq!(
                        spent_ms(|| assert_eq!(waits.wait_ready(&mut on, 10_000_000), 1)),
                        0,
                        "ended by the link, not the end of the wait"
                    );
                });
            });
        }

        /// An open bounded by the session's clock is given up when that clock passes the bound, long
        /// before the host's clock reaches the bound's length; while it has not, the open is still
        /// waiting, in every schedule of the two. The program's word reaches the open's wait
        /// through the session's watch of its time base, armed with the links' wake as an engine
        /// arms it.
        /// Turned red by an open bounded on the host's clock, or one that ends while the session's
        /// stands still.
        #[test]
        fn an_open_bounded_on_the_sessions_clock_is_given_up_when_that_clock_passes() {
            check(|| {
                let transport = AppTransport::over_port(AppLinkTable::new(), Unanswered, None);
                let until = Until::new();
                let ended = AtomicBool::new(false);
                scope(|threads| {
                    // The flag, the clock and the transport are read after the spawn as well, so
                    // they are lent, not moved.
                    let opening = threads.spawn(|| {
                        let mut refused = false;
                        let mut waits = AppWaits::new(transport.clone());
                        waits.wake.count_on(until.clock());
                        let _watch =
                            until.watched_by(waits.wake.stack_waker().expect("the stack's waker"));
                        let took = spent_ms(|| {
                            refused =
                                AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER)
                                    .is_err();
                        });
                        ended.store(true, Ordering::SeqCst);
                        (refused, took)
                    });
                    assert!(
                        !ended.load(Ordering::SeqCst),
                        "the open ended while the session's clock stood still"
                    );
                    until.pass();
                    let (refused, took) = opening.join();
                    assert!(refused, "an open the program never reported up is refused");
                    assert!(
                        took < OPEN_WAIT_MS,
                        "the open waited out the host clock's bound, not the session clock's ({took} ms)"
                    );
                });
            });
        }

        /// A group's join and a datagram listen of links bounded on the session's clock wait on that
        /// clock as a dial does: still waiting while it stands still, given up once it passes the
        /// bound, long before the host's clock reaches the bound's length.
        #[test]
        fn a_group_join_and_a_datagram_listen_are_bounded_on_the_sessions_clock() {
            for listen in [false, true] {
                check(move || {
                    let transport = AppTransport::over_port(AppLinkTable::new(), Unanswered, None);
                    let until = Until::new();
                    // The links stay on the thread that opens them, as a session's links stay behind
                    // its engine's lock: the buffers a session lends them are not `Send`. The clock is
                    // moved from another thread, as a program's time base moves it, and its word
                    // reaches the links' waits through the session's watch of it.
                    let links = AppLinks::new(session(&transport, 64))
                        .woken()
                        .counted_on(until.clock());
                    let _watch = until
                        .watched_by(links.waits.wake.stack_waker().expect("the stack's waker"));
                    let ended = AtomicBool::new(false);
                    scope(|threads| {
                        let clock = threads.spawn(|| {
                            let ended_early = ended.load(Ordering::SeqCst);
                            until.pass();
                            ended_early
                        });
                        let mut refused = false;
                        let took = spent_ms(|| {
                            refused = if listen {
                                links.open_listener(Locator::udp(PEER)).is_err()
                            } else {
                                links
                                    .open_group(
                                        "udp/239.7.7.7:7447#iface=lan7",
                                        &group_of("udp/239.7.7.7:7447#iface=lan7"),
                                        crate::group_transport::GroupOptions::default(),
                                        &crate::group_transport::JoinedGroup::read(
                                            None,
                                            &core::cell::Cell::new(None),
                                            [],
                                        ),
                                    )
                                    .is_err()
                            };
                        });
                        ended.store(true, Ordering::SeqCst);
                        assert!(
                            !clock.join(),
                            "listen={listen}: the open ended while the session's clock stood still"
                        );
                        assert!(
                            refused,
                            "listen={listen}: an open never reported up is refused"
                        );
                        assert!(
                            took < OPEN_WAIT_MS,
                            "listen={listen}: the open waited out the host clock's bound ({took} ms)"
                        );
                    });
                });
            }
        }

        /// One wake of a link's waits ends every wait on the link, its read's and a publisher's for
        /// room alike: the waits share the one wake the link was opened with, and the waker the table
        /// holds is that wake's, whichever wait handed it over.
        #[test]
        fn one_wake_of_a_link_ends_every_wait_on_it() {
            check(|| {
                use core::task::Waker;

                let waits = wait::Waits::heap();
                let ready = AtomicBool::new(false);
                let held: wz_host_sync::Mutex<Option<Waker>> = wz_host_sync::Mutex::new(None);
                let waited = spent_ms(|| {
                    scope(|threads| {
                        let wait_on_link = || {
                            waits.wait_while(10_000, &mut |waker: Option<&Waker>| {
                                if let Some(waker) = waker {
                                    *held.lock() = Some(waker.clone());
                                }
                                !ready.load(Ordering::SeqCst)
                            });
                        };
                        // The read's wait and a publisher's wait for room, on two threads.
                        threads.spawn(wait_on_link);
                        threads.spawn(wait_on_link);
                        ready.store(true, Ordering::SeqCst);
                        let waker = held.lock().take();
                        if let Some(waker) = waker {
                            waker.wake();
                        }
                    });
                });
                assert_eq!(waited, 0, "a wait on the link outlived the wake");
            });
        }

        /// The owner's wait on a stream link: waited out while nothing is queued, ended by bytes the
        /// program hands in from another thread, at once while bytes are queued; and, asked for
        /// room as well, waited out while the program would block and ended at once once it says
        /// the link is writable again.
        #[test]
        fn a_streams_wait_for_its_owner_ends_on_input_and_on_room_the_program_gives() {
            check(|| {
                let (script, transport) = transport();
                let waits = AppWaits::new(transport.clone());
                let mut stream =
                    AppStreamSocket::dial(&session(&transport, 64), &waits.clone(), PEER)
                        .expect("the program answers up");
                let handle = stream.held.handle;
                let ready = [LinkWait::input(
                    stream.input_wait().expect("a wait for the owner"),
                )];
                assert_eq!(
                    spent_ms(|| waits.wait(&ready, 50_000)),
                    50,
                    "nothing queued: the wait is waited out"
                );

                scope(|threads| {
                    threads.spawn(|| {
                        transport.received(handle, b"in", None).unwrap();
                    });
                    assert_eq!(
                        spent_ms(|| waits.wait(&ready, 10_000_000)),
                        0,
                        "woken by the bytes, not the end of the wait"
                    );
                });
                assert_eq!(
                    spent_ms(|| waits.wait(&ready, 10_000_000)),
                    0,
                    "bytes are queued"
                );
                let mut buf = [0u8; 8];
                assert_eq!(stream.try_read(&mut buf), Ok(Some(2)));

                // The program takes two bytes of six and then would block: the link owes the rest,
                // and its owner waits for room as well as input. That wait is waited out until the
                // program says writable, and then ends at once.
                *script.answers.lock().unwrap() =
                    vec![ProgramSend::Wrote(2), ProgramSend::WouldBlock];
                assert_eq!(stream.write(b"abcdef"), Ok(2));
                assert_eq!(stream.write(b"cdef"), Ok(0), "nothing taken, not a failure");
                let owed = [LinkWait {
                    room: true,
                    ..ready[0]
                }];
                assert_eq!(
                    spent_ms(|| waits.wait(&owed, 50_000)),
                    50,
                    "a program that would block is waited on"
                );
                transport.event(handle, ProgramEvent::Writable).unwrap();
                assert_eq!(
                    spent_ms(|| waits.wait(&owed, 10_000_000)),
                    0,
                    "writable: the rest may be written"
                );
                assert_eq!(stream.write(b"cdef"), Ok(4));
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcdef");
            });
        }

        /// The owner's wait on a listener ends when the program accepts a stream on it, and on a
        /// datagram link when the program hands in a datagram.
        #[test]
        fn a_listeners_wait_ends_on_an_accept_and_a_datagram_links_on_a_datagram() {
            check(|| {
                let (_script, transport) = transport();
                let links = AppLinks::new(session(&transport, 64))
                    .woken()
                    .waited_by_owner();
                let waits = links.waits();
                let listener = links.open_listener(Locator::tcp(PEER)).expect("listening");
                let listening = listener.port.held.handle;
                let ready = [LinkWait::input(
                    listener.input_wait().expect("a wait for the owner"),
                )];
                assert_eq!(
                    spent_ms(|| waits.wait(&ready, 50_000)),
                    50,
                    "nothing accepted: the wait is waited out"
                );
                scope(|threads| {
                    threads.spawn(|| {
                        transport
                            .accepted(listening, "tcp/198.51.100.3:50000")
                            .unwrap();
                    });
                    assert_eq!(
                        spent_ms(|| waits.wait(&ready, 10_000_000)),
                        0,
                        "woken by the accept, not the end of the wait"
                    );
                });
                assert!(matches!(listener.accepted(), Ok(Some(_))));

                let socket =
                    AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
                let handle = socket.held.handle;
                let ready = [LinkWait::input(
                    socket.input_wait().expect("a wait for the owner"),
                )];
                scope(|threads| {
                    threads.spawn(|| {
                        transport
                            .received(handle, b"d", Some("udp/198.51.100.3:50000"))
                            .unwrap();
                    });
                    assert_eq!(
                        spent_ms(|| waits.wait(&ready, 10_000_000)),
                        0,
                        "woken by the datagram, not the end of the wait"
                    );
                });
            });
        }

        /// One wait over two links of a transport ends on the input of the second: every link shares
        /// the transport's one wake, so the waker the table keeps for the second link reaches the
        /// waiter. Turned red by a wake made per link, or by a wait that keeps a waker for its first
        /// entry alone.
        #[test]
        fn a_wait_over_two_links_ends_on_the_second_ones_input() {
            check(|| {
                let (_script, transport) = transport();
                let waits = AppWaits::new(transport.clone());
                let first =
                    AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
                let second =
                    AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
                let on = [
                    LinkWait::input(first.input_wait().expect("a wait for the owner")),
                    LinkWait::input(second.input_wait().expect("a wait for the owner")),
                ];
                assert_eq!(
                    spent_ms(|| waits.wait(&on, 50_000)),
                    50,
                    "nothing queued on either: the wait is waited out"
                );
                let handle = second.held.handle;
                scope(|threads| {
                    threads.spawn(|| {
                        transport
                            .received(handle, b"d", Some("udp/198.51.100.3:50000"))
                            .unwrap();
                    });
                    assert_eq!(
                        spent_ms(|| waits.wait(&on, 10_000_000)),
                        0,
                        "woken by the second link's datagram"
                    );
                });
            });
        }

        /// A link closed during the wait still gets the right verdict: the wait on it ends when the
        /// link goes, a wait on its handle after that answers at once (a handle is never reused, so it
        /// names no other link), and the read that follows, which is the verdict the session's step
        /// makes under its lock, finds the link ended. Turned red by a wait that keeps waiting on a
        /// link that has gone, or by a stale handle that is waited on as a live one.
        #[test]
        fn a_link_closed_during_the_wait_still_gets_the_right_verdict() {
            check(|| {
                let (_script, transport) = transport();
                let waits = AppWaits::new(transport.clone());
                let mut socket =
                    AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
                let on = [LinkWait::input(
                    socket.input_wait().expect("a wait for the owner"),
                )];
                let handle = socket.held.handle;
                scope(|threads| {
                    threads.spawn(|| {
                        transport.release(handle);
                    });
                    assert_eq!(
                        spent_ms(|| waits.wait(&on, 10_000_000)),
                        0,
                        "woken by the link's end, not the end of the wait"
                    );
                });
                assert_eq!(
                    spent_ms(|| waits.wait(&on, 10_000_000)),
                    0,
                    "a wait on a link that has gone answers at once"
                );
                assert!(
                    waits.wait_room(on[0].on, 10_000_000),
                    "and so does a wait for its room: the send that follows reports"
                );
                let mut buf = [0u8; 8];
                assert_eq!(socket.try_recv(&mut buf), Err(AppLinkError::Closed));
            });
        }

        /// The transport's wake ends a wait over its links once its waker is woken from another
        /// thread, though no link has anything, and also when it was woken before the wait began; the
        /// wait that finds it takes it. Before that, the wait sleeps its time. Turned red by a wait
        /// that sleeps past the wake, loses one that came first, or leaves it woken.
        #[test]
        fn the_transports_wake_ends_the_wait_beside_its_links() {
            check(|| {
                let (_script, transport) = transport();
                let waits = AppWaits::new(transport.clone());
                let socket =
                    AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
                let wake = waits
                    .wake()
                    .ok()
                    .flatten()
                    .expect("a host's transport makes a wake");
                let set = [
                    LinkWait::input(socket.input_wait().expect("a wait for the owner")),
                    LinkWait::input(wake.on),
                ];
                assert_eq!(
                    spent_ms(|| waits.wait(&set, 50_000)),
                    50,
                    "CONTROL: nothing woke it"
                );
                let waker = wake.waker.clone();
                scope(|threads| {
                    threads.spawn(move || waker.wake());
                    assert_eq!(
                        spent_ms(|| waits.wait(&set, 10_000_000)),
                        0,
                        "the wake ended the wait"
                    );
                });
                assert_eq!(
                    spent_ms(|| waits.wait(&set, 50_000)),
                    50,
                    "the wait that found the wake took it"
                );
                wake.waker.wake_by_ref();
                assert_eq!(
                    spent_ms(|| waits.wait(&set, 10_000_000)),
                    0,
                    "a wake that came before the wait began ends it"
                );
            });
        }

        /// A wake of another stack's that a test parks on: the system's of a session over both stacks,
        /// which a wait naming it waits on until it is woken or the time is up, and which the wait
        /// that finds it woken takes.
        #[cfg(feature = "link-settings")]
        struct ParkedWake {
            woken: wz_host_sync::Mutex<bool>,
            changed: wz_host_sync::Condvar,
            /// Whether the next write of the wake is left out, as no wake leaves one out.
            mute: AtomicBool,
        }

        #[cfg(feature = "link-settings")]
        impl ParkedWake {
            fn new(mute: bool) -> Arc<Self> {
                Arc::new(Self {
                    woken: wz_host_sync::Mutex::new(false),
                    changed: wz_host_sync::Condvar::new(),
                    mute: AtomicBool::new(mute),
                })
            }
        }

        #[cfg(feature = "link-settings")]
        impl alloc::task::Wake for ParkedWake {
            fn wake(self: Arc<Self>) {
                self.wake_by_ref();
            }

            fn wake_by_ref(self: &Arc<Self>) {
                if self.mute.swap(false, Ordering::SeqCst) {
                    return;
                }
                *self.woken.lock() = true;
                self.changed.notify_all();
            }
        }

        /// The system's waits beside the transport's: no socket of their own, and the wake above.
        #[cfg(feature = "link-settings")]
        #[derive(Clone)]
        struct Parked(Arc<ParkedWake>);

        #[cfg(feature = "link-settings")]
        const PARKED: WaitOn = WaitOn::Wake(41);

        #[cfg(feature = "link-settings")]
        impl LinkWaits for Parked {
            type Wake = StackWake;

            fn wait(&self, on: &[LinkWait], timeout_us: u64) {
                if !on.contains(&LinkWait::input(PARKED)) {
                    return;
                }
                let (mut woken, _) = self.0.changed.wait_timeout_while(
                    self.0.woken.lock(),
                    core::time::Duration::from_micros(timeout_us),
                    |woken| !*woken,
                );
                *woken = false;
            }

            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }

            fn wake(&self) -> Result<Option<StackWake>, crate::session_drive::WakeRefused> {
                Ok(Some(StackWake {
                    on: PARKED,
                    waker: core::task::Waker::from(Arc::clone(&self.0)),
                }))
            }
        }

        /// One wait over the links of both stacks parks on the system's wake, which the program's
        /// datagram wakes through the transport's own wake; a link of the program's that still holds
        /// its datagram is found without a park; and the system's wake ends the wait as well. Before
        /// anything comes, the wait sleeps its time. Turned red by a transport whose wake does not
        /// wake the one beside it (`wake_beside`), by a wait over both that parks on the system's
        /// entries alone, or by one that parks while a link of the program's has input.
        #[cfg(feature = "link-settings")]
        #[test]
        fn one_wait_over_both_stacks_ends_for_either_stack() {
            check(|| {
                use crate::either_links::JoinedWaits;
                use crate::session_drive::SessionWake;
                let (_script, transport) = transport();
                let waits = AppWaits::new(transport.clone());
                let mut socket =
                    AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
                // The open's answer marks the link until a read finds it empty.
                let unread = socket.try_recv(&mut [0u8; 8]);
                assert!(matches!(unread, Ok(None)), "nothing came yet");
                let system = Parked(ParkedWake::new(false));
                let both = JoinedWaits::joined(system, waits.clone());
                let program = LinkWait::input(socket.input_wait().expect("a wait for the owner"));
                let mut set = [LinkWait::input(WaitOn::Socket(7)), program];
                assert_eq!(
                    spent_ms(|| both.wait(&set, 50_000)),
                    50,
                    "CONTROL: nothing came for either stack"
                );
                let handle = socket.held.handle;
                scope(|threads| {
                    threads.spawn(|| {
                        transport
                            .received(handle, b"d", Some("udp/198.51.100.3:50000"))
                            .unwrap();
                    });
                    assert_eq!(
                        spent_ms(|| both.wait(&set, 10_000_000)),
                        0,
                        "the program's datagram woke the system's wake"
                    );
                });
                let mut found = 0;
                assert_eq!(
                    spent_ms(|| found = both.wait_ready(&mut set, 10_000_000)),
                    0,
                    "a link of the program's with input is found without a park"
                );
                assert!(found >= 1);
                assert_eq!(set[0], program, "found first");
                let mut buf = [0u8; 8];
                assert!(matches!(socket.try_recv(&mut buf), Ok(Some(_))));
                let wake = both.wake().ok().flatten().expect("the system's wake");
                scope(|threads| {
                    threads.spawn(move || wake.wake());
                    assert_eq!(
                        spent_ms(|| both.wait(&set, 10_000_000)),
                        0,
                        "the system's wake ended the wait"
                    );
                });
            });
        }

        /// Two links of the program's that come one after the other on another thread, taken by waits
        /// over both stacks that answer only what came, in every schedule: no wait sleeps while one
        /// of the two is untaken, and once both are taken a mark of the wake beside the program's
        /// links that still stands has its write still there to end the next wait. `mute` leaves
        /// out the first write of that wake, its mark raised.
        #[cfg(feature = "link-settings")]
        fn search_two_links_over_both(mute: bool) {
            check(move || {
                use crate::either_links::JoinedWaits;
                let queue = wz_session_core::limit_binding::Quota::at_most(64);
                let (_room, lent) = lent_rows(4, queue);
                let (_script, transport) = transport();
                let (links, waits, first) = listening(&transport, lent);
                let second = links.open_listener(Locator::tcp(PEER)).expect("listening");
                let wake = ParkedWake::new(mute);
                let both = JoinedWaits::joined(Parked(Arc::clone(&wake)), waits.clone());
                let ports = [first, second];
                let handles = [0, 1].map(|at: usize| ports[at].port.held.handle);
                scope(|threads| {
                    threads.spawn(|| {
                        for handle in handles {
                            transport
                                .accepted(handle, "tcp/198.51.100.3:50000")
                                .expect("accepted");
                        }
                    });
                    let mut taken = [false; 2];
                    let take = || {
                        while taken != [true; 2] {
                            let mut on = handles.map(|at| LinkWait::input(WaitOn::AppLink(at)));
                            let found = both.wait_ready(&mut on, 10_000_000);
                            for (at, port) in ports.iter().enumerate() {
                                let wait = LinkWait::input(WaitOn::AppLink(handles[at]));
                                if on[..found].contains(&wait) {
                                    taken[at] |= matches!(port.port.accept(), Ok(Some(_)));
                                }
                            }
                        }
                    };
                    assert_eq!(spent_ms(take), 0, "a wait slept past a link that came");
                });
                assert!(
                    !waits.wake.beside_marked() || *wake.woken.lock(),
                    "a mark stands with nothing written"
                );
            });
        }

        /// Turned red by a wait over both that parks with no look at what came before its waker was
        /// kept, by a mark lowered after the look that follows the park, or by one raised by a wake
        /// that writes nothing.
        #[cfg(feature = "link-settings")]
        #[test]
        fn no_schedule_of_two_links_over_both_sleeps_past_one() {
            search_two_links_over_both(false);
        }

        /// CONTROL: a mark raised with its write left out is a wake lost.
        #[cfg(feature = "link-settings")]
        #[test]
        #[should_panic(expected = "a wait slept past a link that came")]
        fn a_mark_whose_write_is_left_out_loses_a_wake() {
            search_two_links_over_both(true);
        }

        /// The system's waits of a session whose sends wait beside its reader: the reader's wake and the
        /// bell of the sends, each wait parked on the one of the two it names.
        #[cfg(feature = "link-settings")]
        struct ParkedApart(Parked, Arc<ParkedWake>);

        #[cfg(feature = "link-settings")]
        const RUNG: WaitOn = WaitOn::Wake(42);

        #[cfg(feature = "link-settings")]
        impl LinkWaits for ParkedApart {
            type Wake = StackWake;

            fn wait(&self, on: &[LinkWait], timeout_us: u64) {
                match on.contains(&LinkWait::input(RUNG)) {
                    true => {
                        Parked(Arc::clone(&self.1)).wait(&[LinkWait::input(PARKED)], timeout_us)
                    }
                    false => self.0.wait(on, timeout_us),
                }
            }

            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }

            fn wake(&self) -> Result<Option<StackWake>, crate::session_drive::WakeRefused> {
                self.0.wake()
            }

            fn bell(&self) -> Result<Option<StackWake>, crate::session_drive::WakeRefused> {
                Ok(Some(StackWake {
                    on: RUNG,
                    waker: core::task::Waker::from(Arc::clone(&self.1)),
                }))
            }
        }

        /// `sends` sends that wait for the room of a link of the program's, and the session's reader for
        /// the input of another where `reads`, over both stacks at once, while the program brings both, in
        /// every schedule: none of them sleeps past what it waits for.
        #[cfg(feature = "link-settings")]
        fn search_sends_over_both(sends: usize, reads: bool) {
            check(move || {
                use crate::either_links::JoinedWaits;
                let (script, transport) = transport();
                *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
                let waits = AppWaits::new(transport.clone());
                let blocked = AppStreamSocket::dial(&session(&transport, 4), &waits, PEER).unwrap();
                assert_eq!(blocked.write(b"ab"), Ok(0), "CONTROL: blocked");
                let mut read =
                    AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
                // The open's answer marks the link until a read finds it empty.
                let unread = read.try_recv(&mut [0u8; 8]);
                assert!(matches!(unread, Ok(None)), "nothing came yet");
                let system = ParkedApart(Parked(ParkedWake::new(false)), ParkedWake::new(false));
                let both = JoinedWaits::joined(system, waits.clone());
                let bell = both.bell().ok().flatten().expect("the system's bell");
                let room = LinkWait::room(WaitOn::AppLink(blocked.held.handle));
                assert!(both.parks_for_room(room.on, true), "apart from the reader");
                assert!(!both.parks_for_room(room.on, false), "in its place");
                let input = LinkWait::input(read.input_wait().expect("a wait for the owner"));
                let until = |on: LinkWait, beside: Option<LinkWait>| {
                    let named = [on, beside.unwrap_or(on)];
                    let named = named.get(..1 + usize::from(beside.is_some())).unwrap();
                    loop {
                        let mut set = named.to_vec();
                        let found = both.wait_ready(&mut set, 10_000_000);
                        if set[..found].contains(&on) {
                            return;
                        }
                    }
                };
                let spent = spent_ms(|| {
                    scope(|threads| {
                        for _ in 0..sends {
                            threads.spawn(|| until(room, Some(LinkWait::input(bell.on))));
                        }
                        if reads {
                            threads.spawn(|| until(input, None));
                        }
                        let from = Some("udp/198.51.100.3:50000");
                        transport.received(read.held.handle, b"d", from).unwrap();
                        transport
                            .event(blocked.held.handle, ProgramEvent::Writable)
                            .unwrap();
                    });
                });
                assert_eq!(spent, 0, "a wait slept past what it waits for");
            });
        }

        /// A send that waits for the room of a link of the program's beside the system's sockets takes
        /// nothing the session's reader is woken by, and the reader nothing of its. Turned red by a send
        /// that parks on the session's wake (`JoinedWaits::park`), by one counted asleep after the mark of
        /// the wake beside the links is lowered, and by a wake that rings no bell.
        #[cfg(feature = "link-settings")]
        #[test]
        fn no_schedule_of_a_send_beside_the_reader_over_both_sleeps_past_either() {
            search_sends_over_both(1, true);
        }

        /// Two sends that wait for the one room, woken by one bell, which the first to find takes. Turned
        /// red by a send that wakes and rings it for no other (`BellSleepers::wakes`).
        #[cfg(feature = "link-settings")]
        #[test]
        fn no_schedule_of_two_sends_over_both_leaves_one_asleep() {
            search_sends_over_both(2, false);
        }

        /// A handle of another stack's is not this transport's to wait on: the wait ends within a
        /// look, not at its timeout. Turned red by a wait that sleeps its whole timeout on a handle
        /// it cannot name.
        #[test]
        fn a_wait_on_a_handle_of_another_stack_is_a_look() {
            check(|| {
                let (_script, transport) = transport();
                let waits = AppWaits::new(transport.clone());
                assert_eq!(
                    spent_ms(|| waits.wait(&[LinkWait::input(WaitOn::Socket(3))], 10_000_000)),
                    1,
                    "a look is a millisecond"
                );
            });
        }

        /// A wait bounded at a look ends within it while the session's clock stands still, on a
        /// link's input and for its room alike: a send that looks for a room nothing announces (a
        /// program that took nothing and has not said it is writable) looks again however long the program leaves its clock
        /// where it is. Turned red by a look counted on the session's clock, which nothing here
        /// moves: the run then ends with no thread that can go on.
        #[test]
        fn a_look_ends_while_the_sessions_clock_stands_still() {
            check(|| {
                let (script, transport) = transport();
                *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
                let until = Until::new();
                let mut waits = AppWaits::new(transport.clone());
                let stream = AppStreamSocket::dial(&session(&transport, 4), &waits, PEER).unwrap();
                waits.wake.count_on(until.clock());
                assert_eq!(stream.write(b"abcd"), Ok(0), "the program takes nothing");
                let on = WaitOn::AppLink(stream.held.handle);
                assert_eq!(
                    spent_ms(|| waits.wait(&[LinkWait::input(on)], LOOK_US)),
                    1,
                    "a look for input is a millisecond"
                );
                assert_eq!(
                    spent_ms(|| assert!(!waits.wait_room(on, LOOK_US), "no room came")),
                    1,
                    "a look for room is a millisecond"
                );
            });
        }

        /// An event object a socket of another stack sets is not this transport's either: the wait
        /// ends within a look. Turned red by a `foreign` that names sockets alone, which would sleep
        /// the whole timeout on an event.
        #[test]
        fn a_wait_on_an_event_of_another_stack_is_a_look() {
            check(|| {
                let (_script, transport) = transport();
                let waits = AppWaits::new(transport.clone());
                assert_eq!(
                    spent_ms(|| waits.wait(&[LinkWait::input(WaitOn::Event(3))], 10_000_000)),
                    1,
                    "a look is a millisecond"
                );
            });
        }

        /// Links opened to be waited on by their owner give the owner a wait for each link and do not
        /// wait in the link's loop: the thread that steps the session never sleeps there with the
        /// session held, and a hundred turns of the loop take no tick each. That holds of a dialled
        /// stream and datagram link, of a stream a listener accepted and of a begun dial once the
        /// program reports it up. Each is read once first, as a step reads a link before it turns it:
        /// its open marked it, and a link marked is passed over by either wait. The CONTROL is the
        /// same links of links not opened so: no wait for the owner, and each turn of a stream's loop
        /// waits its tick for input.
        #[test]
        fn links_waited_by_their_owner_give_a_wait_and_do_not_wait_in_their_loop() {
            check(|| {
                use crate::session_drive::{OpenedLink, SessionDatagramLink};

                /// The links a session over `transport` holds: two dialled, one accepted, one begun.
                fn opened(
                    transport: &TransportHold,
                    links: &AppLinks<OneTask>,
                ) -> Vec<OpenedLink<AppPump<OneTask>>> {
                    let mut opened = vec![
                        links.open_initiator(Locator::tcp(PEER)).expect("a stream"),
                        links
                            .open_initiator(Locator::udp(PEER))
                            .expect("a datagram link"),
                    ];
                    let listener = links.open_listener(Locator::tcp(PEER)).expect("listening");
                    let listening = listener.port.held.handle;
                    transport
                        .accepted(listening, "tcp/198.51.100.3:50000")
                        .unwrap();
                    opened.push(
                        listener
                            .accepted()
                            .expect("the listener stands")
                            .expect("the accepted stream is a link"),
                    );
                    let mut begun = links
                        .begin_initiator(Locator::tcp(PEER))
                        .expect("the program is asked");
                    opened.push(
                        begun
                            .poll()
                            .expect("the program answered up at once")
                            .expect("the link is up"),
                    );
                    for link in &opened {
                        assert!(!link.pump().recv_with(&mut |_| {}), "nothing came yet");
                    }
                    opened
                }

                let (_script, own_transport) = transport();
                let own_loop = AppLinks::new(session(&own_transport, 64)).woken();
                let own = opened(&own_transport, &own_loop);
                for (at, link) in own.iter().enumerate() {
                    assert!(
                        link.pump().input_wait().is_none(),
                        "CONTROL: link {at} gives its owner no wait"
                    );
                }
                let stream = &own[0];
                let ticks = spent_ms(|| {
                    for _ in 0..20 {
                        stream.pump().service();
                    }
                });
                assert!(
                    ticks >= 20,
                    "CONTROL: each turn waits its tick in the loop ({ticks} ms)"
                );

                let (_script, transport) = transport();
                let owner = AppLinks::new(session(&transport, 64))
                    .woken()
                    .waited_by_owner();
                for (at, link) in opened(&transport, &owner).iter().enumerate() {
                    assert!(
                        link.pump().input_wait().is_some(),
                        "link {at} gives its owner a wait"
                    );
                    let waited = spent_ms(|| {
                        for _ in 0..100 {
                            link.pump().service();
                        }
                    });
                    assert_eq!(waited, 0, "link {at}: a turn of the loop waited");
                }
            });
        }

        /// In a session driven on the test's thread, a write made on another thread calls the
        /// program not at all, takes nothing and leaves the link open, so its link keeps the frame
        /// for the drive thread; the drive thread's write is taken. The CONTROL is the drive
        /// thread's write before it. Turned red by a send made off the drive thread, a write that
        /// answers bytes it kept of its own, and a link marked blocked by a send that never asked
        /// the program.
        #[test]
        fn a_write_off_the_drive_thread_takes_nothing_and_leaves_the_link_open() {
            check(|| {
                let (script, transport) = bindable();
                let stream = dialled_by(&driven(&transport, 64));
                assert_eq!(stream.write(b"ab"), Ok(2));
                assert_eq!(
                    script.sent.lock().unwrap().as_slice(),
                    b"ab",
                    "CONTROL: the drive thread's write is taken at once"
                );
                let written = scope(|threads| threads.spawn(|| stream.write(b"cde")).join());
                assert_eq!(written, Ok(0), "nothing taken off the drive thread");
                assert_eq!(
                    script.sent.lock().unwrap().as_slice(),
                    b"ab",
                    "the program was not called off the drive thread"
                );
                assert_eq!(
                    transport.with(|table| table.state(stream.held.handle)),
                    Some(wz_session_core::app_link::AppLinkState::Open),
                    "the link is not marked blocked"
                );
                assert_eq!(stream.write(b"cde"), Ok(3));
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcde");
            });
        }

        /// A sender that waits for room behind the datagram its link keeps is woken once the program
        /// says it is writable, and that datagram leaves before the sender's own.
        #[test]
        fn a_sender_behind_a_kept_datagram_waits_until_the_program_is_writable() {
            use wz_session_core::link::{BoxedLinkDriver, LinkRoom, LinkSendOutcome, RoomWait};
            use wz_session_core::reliability::Reliability;
            check(|| {
                let (script, transport) = transport();
                let links = AppLinks::new(session(&transport, 64)).woken();
                let udp = links
                    .open_initiator(Locator::udp(PEER))
                    .expect("a datagram link");
                let handle = port_of(&script, AppLinkKind::Datagram);
                let link = &**udp.sink();
                let sends = |bytes: &[u8]| {
                    assert_eq!(
                        link.send_blocking(bytes, Reliability::Reliable),
                        LinkSendOutcome::Sent
                    );
                };
                *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
                sends(b"kept,");
                scope(|threads| {
                    let program = threads.spawn(|| {
                        transport.event(handle, ProgramEvent::Writable).unwrap();
                    });
                    let wait = RoomWait::Block {
                        wait_us: 10_000_000,
                    };
                    let answer = link.wait_for_room(wz_session_core::qos::Priority::Data, wait);
                    assert_eq!(answer.room, LinkRoom::Free);
                    sends(b"next");
                    program.join();
                });
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"kept,next");
            });
        }

        /// A send's sleep on the room of a link the program blocked, beside its bell, ends as the
        /// program takes bytes again, and as the bell is rung, with none of its hour gone in any
        /// schedule. The bell is that sleep's alone: a wait of the session's reader takes the
        /// session's wake and leaves the bell, and the sleep the other way round. Turned red by a
        /// writable that wakes no such wait, by a bell that marks nothing, and by one mark for both.
        #[test]
        fn a_sends_sleep_ends_as_the_program_takes_bytes_again_or_its_bell_is_rung() {
            const HOUR_US: u64 = 3_600_000_000;
            for rings in [false, true] {
                check(move || {
                    let (script, transport) = transport();
                    *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
                    let waits = AppWaits::new(transport.clone());
                    let stream =
                        AppStreamSocket::dial(&session(&transport, 4), &waits, PEER).unwrap();
                    let handle = stream.held.handle;
                    assert_eq!(stream.write(b"ab"), Ok(0), "CONTROL: blocked");
                    let room = LinkWait::room(WaitOn::AppLink(handle));
                    assert!(waits.parks_for_room(room.on, true));
                    let wake = waits.wake().unwrap().expect("a wake of the heap");
                    let bell = waits.bell().unwrap().expect("a bell of the heap");
                    let rung = LinkWait::input(bell.on);
                    let woken = LinkWait::input(wake.on);
                    wake.waker.wake_by_ref();
                    let mut on = [room, rung];
                    assert_eq!(waits.wait_ready(&mut on, 0), 0, "the reader's wake");
                    assert_eq!(waits.wait_ready(&mut [woken], 0), 1, "left to the reader");
                    let spent = spent_ms(|| {
                        scope(|threads| {
                            threads.spawn(|| match rings {
                                true => bell.waker.wake_by_ref(),
                                false => transport.event(handle, ProgramEvent::Writable).unwrap(),
                            });
                            assert_eq!(waits.wait_ready(&mut on, HOUR_US), 1);
                        });
                    });
                    assert_eq!(spent, 0, "rings: {rings}");
                    assert_eq!(on[0], if rings { rung } else { room }, "rings: {rings}");
                    bell.waker.wake_by_ref();
                    assert_eq!(waits.wait_ready(&mut [woken], 0), 0, "the sends' bell");
                    assert_eq!(waits.wait_ready(&mut [rung], 0), 1, "left to the sends");
                    assert_eq!(waits.wait_ready(&mut [rung], 0), 0, "taken once");
                });
            }
        }

        /// The count of the datagrams lost stays at the most it holds, and starts anew once taken.
        /// Turned red by a count that wraps (`Waits::count_not_made`), which tells of none lost.
        #[test]
        fn the_datagrams_lost_are_counted_to_the_most_the_count_holds() {
            let waits = AppWaits::new(bindable().1);
            for _ in 0..=u16::MAX {
                waits.wake.count_not_made();
            }
            assert_eq!(waits.take_sends_not_made(), u32::from(u16::MAX));
            waits.wake.count_not_made();
            assert_eq!(waits.take_sends_not_made(), 1, "CONTROL");
        }

        /// In a session driven on the test's thread, a datagram offered on another thread is not
        /// sent there, and is refused for its link to keep and not counted as lost; the drive
        /// thread's is sent. Turned red by a count of what the link keeps (`Held::send_kept`).
        #[test]
        fn a_datagram_off_the_drive_thread_is_refused_for_its_link_to_keep() {
            check(|| {
                let (script, transport) = bindable();
                let waits = AppWaits::new(transport.clone());
                let socket = AppDatagramSocket::dial(&driven(&transport, 64), &waits, PEER)
                    .expect("the program answers up");
                let sent = scope(|threads| threads.spawn(|| socket.send_to(PEER, b"x")).join());
                assert_eq!(sent, Err(AppLinkError::WouldBlock));
                assert!(script.sent.lock().unwrap().is_empty());
                assert_eq!(waits.take_sends_not_made(), 0, "its link keeps it");
                assert_eq!(socket.send_to(PEER, b"y"), Ok(()));
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"y");
            });
        }

        /// A group's datagram sent off the drive thread is refused for the group's link to keep and
        /// not counted, whatever the session's policy has the link make of a full program: the drive
        /// thread's next step sends it. One handed to the joined transport itself, which keeps
        /// nothing, is counted for the session it is of and no other over the transport. CONTROL: the
        /// drive thread's own is sent and not counted. Turned red by a link that keeps it only under
        /// the policy (`AppGroupSocket::new`), and by a count of what the link keeps.
        #[test]
        fn a_group_datagram_off_the_drive_thread_is_counted_where_it_is_lost() {
            check(|| {
                let (script, transport) = bindable();
                let waits = AppWaits::new(transport.clone());
                let beside = AppWaits::new(transport.clone());
                let mut group = joined(&driven(&transport, 64), &waits).transport;
                let held = group.held.clone().expect("the joined link");
                for keeps in [false, true] {
                    let socket = AppGroupSocket::new(held.clone(), keeps);
                    assert!(socket.holds, "keeps {keeps}");
                    let off =
                        scope(|threads| threads.spawn(|| socket.send_to(UNNAMED, b"x")).join());
                    assert_eq!(off, Err(AppLinkError::WouldBlock));
                    assert!(script.sent.lock().unwrap().is_empty());
                    assert_eq!(waits.take_sends_not_made(), 0, "keeps {keeps}");
                }
                scope(|threads| threads.spawn(|| group.send_to_group(b"x")).join());
                assert!(script.sent.lock().unwrap().is_empty());
                assert_eq!(beside.take_sends_not_made(), 0, "another session's");
                assert_eq!(waits.take_sends_not_made(), 1, "nothing keeps it");
                let socket = AppGroupSocket::new(held, false);
                assert_eq!(socket.send_to(UNNAMED, b"y"), Ok(()));
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"y");
                assert_eq!(waits.take_sends_not_made(), 0, "CONTROL");
            });
        }
    }
}
