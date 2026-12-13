// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Links over a transport the program supplies, on the cooperative engine.
//!
//! The transport is the engine-neutral [`AppTransport`] of `wz-session-core`. This module makes
//! the cooperative engine's link seams of it: a [`StreamSocket`] and a [`DatagramSocket`] over a
//! link's handle, a [`StreamDial`] that opens streams through the program, a [`GroupTransport`]
//! over a group the program joins, and [`AppLinks`], the session shell's [`SessionLinks`] over all
//! of them, so a session of this engine opens no socket of the system's when a transport is given.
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
//! # The remainder
//!
//! The program may take part of what it is offered or none (would-block). Part of them taken is
//! not a would-block: the program takes bytes now and will say nothing more, so the rest is
//! offered again at once, until it has taken all of it or takes none. What it would not take is
//! held in the transport's table
//! ([`AppLinkTable::hold_remainder_within`](wz_session_core::app_link_table::AppLinkTable::hold_remainder_within)),
//! behind anything held before, and offered to the program again at the start of every send and
//! every turn of the link's loop (each read and wait), so the stream's bytes leave in order once
//! the program is writable. The remainder is bounded by the link's queue bound, the
//! `APP_LINK_QUEUE_BYTES` of the session that opened it ([`SessionTransport`]): a write takes
//! what the program takes and what the bound leaves room for behind what is held, and a write past
//! that room takes less, as a socket's send does when its buffer is full. The link then owes the
//! rest and writes it once the stream has room ([`StreamSocket::wait_writable`]), so a program
//! slower to take bytes than the session sends them holds the writer back and does not end the
//! link. Only on a transport bound to a drive thread does nothing wait, since the program's events
//! come on that thread after the call: there a write is held whole up to the bound and refused
//! past it (zext.h, THE DRIVE OF A SESSION). Only this
//! engine copies a remainder: the tokio engine's writer keeps its own offset.
//!
//! The remainder is the stream's send buffer, so the stream's room is the room left in it: a
//! frame has room while the remainder leaves room for one frame of the link's within the bound,
//! whether or not the program takes bytes this moment, as a socket is writable while its send
//! buffer has room ([`AppLinkTable::poll_stream_room`](wz_session_core::app_link_table::AppLinkTable::poll_stream_room)).
//! A frame is the most one frame of the session's negotiated batch takes, which the link tells
//! the stream once the session is established ([`StreamSocket::set_send_low_water`]), and the
//! largest a stream carries before; a sender that waits for room from outside the link's loop
//! ([`AppWaits`]) waits for the same room.
//! A message that may be dropped is dropped only once that room is gone for its wait, and a
//! blocking one waits only then, as zenoh drops and waits only on a queue that is full.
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

use alloc::rc::Rc;
use alloc::sync::Arc;
use core::ffi::c_int;
use core::marker::PhantomData;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use core::ptr::{addr_of_mut, NonNull};

use wz_session_core::app_link_table::{
    AcceptRead, AppLinkKind, DatagramFacts, DatagramRead, InboundRefusal, LinkHandle, LinkInterest,
    OpenProgress, SendGate, SendStep, StreamRead, DATAGRAM_MAX,
};
use wz_session_core::app_transport::{AppTransport, RowsLease, SessionTransport};
use wz_session_core::byte_cells::{ByteBuf, CellFlag};
use wz_session_core::group_locator::GroupLocator;
use wz_session_core::link::{LostCause, DEFAULT_LINK_MTU};
use wz_session_core::text_out::FixedText;

use crate::datagram_loss::DatagramLoss;
use crate::erased_socket::{ErasedSocket, HoldsSocket, OneOf, PlacedSockets};
use crate::group_transport::{
    GroupBuffer, GroupHalves, GroupOpen, GroupReceive, GroupRx, GroupSend, GroupSource,
    GroupTransport, JoinedPorts, SplitGroup,
};
use crate::ip_link::{owned_open_opened, BodyOf, OwnedLink};
use crate::ip_stack::heap_link;
use crate::kept::KeptHold;
use crate::link_body::LinkBody;
use crate::link_cells::{CellRc, CellSource, CountKind, OneTask};
use crate::link_storage::{BufferSource, LinkBuffers, RxOf, TxOf};
use crate::session_drive::{
    Dialled, LentRows, LinkListener, LinkProto, LinkWait, LinkWaits, Locator, NoWaits, OpenedLink,
    PendingDial, PortOpen, SessionLinks, StackWake, WaitOn, LONGEST_LOCATOR_LEN, LOOK_US,
};
use crate::stream_link::{
    stream_ends_fit, StreamDial, StreamEnds, StreamFlow, StreamListen, StreamSocket,
    STREAM_RX_CAPACITY,
};
use crate::udp_link::{datagram_ends_fit, DatagramFlow, DatagramSocket, Received, UDP_RX_CAPACITY};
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
    /// On a transport bound to a drive thread, where nothing waits for the program, the remainder
    /// held for it would pass the link's queue bound.
    Full,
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
#[cfg(any(unix, windows))]
mod wait_parked {
    use crate::atomic::{AtomicBool, Ordering};
    use alloc::sync::Arc;
    use alloc::task::Wake;
    use core::task::{Context, Waker};
    use core::time::Duration;

    use wz_host_sync::{Condvar, Mutex, MutexGuard};

    /// The count of the wakes a link has had, the condition variable its waiters wait on,
    /// whether the stack's wake was woken since a wait last took it, and the wake of another
    /// stack's that each of these wakes as well ([`Waits::wake_beside`]).
    struct LinkWake {
        wakes: Mutex<u64>,
        changed: Condvar,
        woken: AtomicBool,
        beside: Mutex<Option<Waker>>,
    }

    /// The stack's wake ([`Waits::stack_waker`]): it marks itself woken before it wakes the
    /// link's waiters, so a wait that begins after the wake still finds it, as a descriptor
    /// stays readable until it is read.
    struct StackWoken(Arc<LinkWake>);

    impl Wake for StackWoken {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.woken.store(true, Ordering::Release);
            Wake::wake_by_ref(&self.0);
        }
    }

    impl Wake for LinkWake {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            let mut wakes = lock(&self.wakes);
            *wakes = wakes.wrapping_add(1);
            drop(wakes);
            self.changed.notify_all();
            if let Some(beside) = self.beside.lock().as_ref() {
                beside.wake_by_ref();
            }
        }
    }

    /// The lock, taken as a panic left it: a count has no state a panic can leave half made.
    fn lock(wakes: &Mutex<u64>) -> MutexGuard<'_, u64> {
        wakes.lock()
    }

    /// Wait, with `guard` held, until the count is no longer `seen`, or `left` has passed when
    /// it is given.
    fn wait_past(changed: &Condvar, guard: MutexGuard<'_, u64>, seen: u64, left: Option<Duration>) {
        match left {
            Some(left) => drop(changed.wait_timeout_while(guard, left, |wakes| *wakes == seen)),
            None => {
                let mut guard = guard;
                while *guard == seen {
                    guard = changed.wait(guard);
                }
            }
        }
    }

    /// When a wait of `timeout_ms` ends: on the session's clock when the links were given one
    /// ([`Waits::count_on`]), else on the host's monotonic clock (`wz_host_sync::monotonic_ns`),
    /// with `std` or without. A session has one source of time, so a wait on a clock the program
    /// moves never reads the host's.
    struct Deadline<'a> {
        clock: Option<&'a super::OpenBound>,
        at_ns: u64,
    }

    impl<'a> Deadline<'a> {
        fn after_ms(clock: Option<&'a super::OpenBound>, timeout_ms: u64) -> Self {
            let at_ns = Self::now_ns(clock).saturating_add(timeout_ms.saturating_mul(1_000_000));
            Self { clock, at_ns }
        }

        fn now_ns(clock: Option<&super::OpenBound>) -> u64 {
            clock.map_or_else(wz_host_sync::monotonic_ns, |clock| clock.now_ns())
        }

        /// What is left of the wait, `None` once it has passed: on the host's clock the time
        /// left, a deadline past what the clock counts leaving the longest wait it counts; on the
        /// session's, no bound of the host's (`Some(None)`), since each move of that clock wakes
        /// the wait ([`super::OpenSleep::watch_moves`]) and it reads the clock again.
        fn left(&self) -> Option<Option<Duration>> {
            let now = Self::now_ns(self.clock);
            (now < self.at_ns).then(|| {
                self.clock
                    .is_none()
                    .then(|| Duration::from_nanos(self.at_ns.saturating_sub(now)))
            })
        }
    }

    /// The waits of one link: its wake and the waker made of it, once, when the link is opened.
    /// A clone is a second reference to the same wake, for a wait on the link made from outside
    /// the loop that owns it.
    #[derive(Clone)]
    pub(super) struct Waits {
        wake: Arc<LinkWake>,
        waker: Waker,
        /// The session's clock every bounded wait counts on, when it is one the program moves.
        /// Held here and not in the wake: the clock's watch holds the wake's waker.
        clock: Option<super::OpenBound>,
    }

    impl Waits {
        /// The waits of a new link, sharing one wake.
        pub(super) fn new() -> Self {
            let wake = Arc::new(LinkWake {
                wakes: Mutex::new(0),
                changed: Condvar::new(),
                woken: AtomicBool::new(false),
                beside: Mutex::new(None),
            });
            let waker = Waker::from(Arc::clone(&wake));
            Self {
                wake,
                waker,
                clock: None,
            }
        }

        /// Count every bounded wait on these, and on each clone made of them from now on, on
        /// `clock`, the session's, whose every move wakes them.
        pub(super) fn count_on(&mut self, clock: &super::OpenBound) {
            clock.watch_moves(self.waker.clone());
            self.clock = Some(Arc::clone(clock));
        }
    }

    impl Waits {
        /// The stack's wake of these: a waker of its own, made when asked, that ends a wait on
        /// them from any thread, and is taken by the wait that finds it ([`Self::take_woken`]).
        pub(super) fn stack_waker(&self) -> Option<Waker> {
            Some(Waker::from(Arc::new(StackWoken(Arc::clone(&self.wake)))))
        }

        /// Whether the stack's wake was woken since a wait last took it; taking it makes it quiet.
        pub(super) fn take_woken(&self) -> bool {
            self.wake.woken.swap(false, Ordering::AcqRel)
        }

        /// The waker every wait on these hands the program's calls.
        pub(super) fn waker(&self) -> Option<&Waker> {
            Some(&self.waker)
        }

        /// Wake `waker` as well at every wake of these from now on, in place of any named before.
        pub(super) fn wake_beside(&self, waker: &Waker) -> bool {
            *self.wake.beside.lock() = Some(waker.clone());
            true
        }

        /// How many wakes the link has had: read before `pending` is asked, so a wake that comes
        /// between the answer and the wait ends the wait at once.
        fn seen(&self) -> u64 {
            *lock(&self.wake.wakes)
        }

        /// Wait up to `timeout_ms` while `pending` answers `true`, handing it the waker the
        /// program's calls wake the link's waiters by.
        pub(super) fn wait_while(
            &self,
            timeout_ms: u64,
            mut pending: impl FnMut(Option<&Waker>) -> bool,
        ) {
            // A wait of no time is a look: it makes no deadline and reads no clock.
            if timeout_ms == 0 {
                let _ = pending(Some(&self.waker));
                return;
            }
            let deadline = Deadline::after_ms(self.clock.as_ref(), timeout_ms);
            loop {
                let seen = self.seen();
                if !pending(Some(&self.waker)) {
                    return;
                }
                let Some(left) = deadline.left() else {
                    return;
                };
                wait_past(&self.wake.changed, lock(&self.wake.wakes), seen, left);
            }
        }

        /// Wait while `pending` answers `true` and `bound`, armed for `ms` of the session's
        /// clock, has not ended: the program's calls and the clock's move both wake the link's
        /// waker, and the wall clock bounds nothing. The sleep is let go of once the wait ends.
        pub(super) fn wait_while_bound(
            &self,
            bound: &super::OpenBound,
            ms: u64,
            mut pending: impl FnMut(Option<&Waker>) -> bool,
        ) {
            let mut cx = Context::from_waker(&self.waker);
            bound.arm(ms);
            loop {
                let seen = self.seen();
                if !pending(Some(&self.waker)) {
                    break;
                }
                if bound.poll_armed(&mut cx).is_ready() {
                    break;
                }
                wait_past(&self.wake.changed, lock(&self.wake.wakes), seen, None);
            }
            bound.disarm();
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod wait_turns {
    use core::task::Waker;

    /// How many times a wait looks at the table before it returns to the engine's loop.
    const TURNS: u32 = 1 << 12;

    /// The waits of one link on an image, which has no thread to park: nothing to hold.
    #[derive(Clone)]
    pub(super) struct Waits;

    impl Waits {
        /// The waits of a new link: nothing to make.
        pub(super) const fn new() -> Self {
            Self
        }

        /// Nothing to count: an image's wait is bounded by its turns, never by a clock.
        pub(super) fn count_on(&mut self, _clock: &super::OpenBound) {}

        /// No wake: an image's wait looks and returns, and has no thread for one to wake.
        pub(super) fn stack_waker(&self) -> Option<Waker> {
            None
        }

        /// Never woken: an image makes no wake.
        pub(super) fn take_woken(&self) -> bool {
            false
        }

        /// None: an image's wait hands the program's calls no waker.
        pub(super) fn waker(&self) -> Option<&Waker> {
            None
        }

        /// No wake to chain another to: an image's wait looks and returns.
        pub(super) fn wake_beside(&self, _waker: &Waker) -> bool {
            false
        }

        /// Look while `pending` answers `true`, for a bounded number of turns: an image's loop
        /// comes back.
        pub(super) fn wait_while(
            &self,
            _timeout_ms: u64,
            mut pending: impl FnMut(Option<&Waker>) -> bool,
        ) {
            for _ in 0..TURNS {
                if !pending(None) {
                    return;
                }
                core::hint::spin_loop();
            }
        }

        /// [`Self::wait_while`] whatever the clock: the turns bound an image's look, and the
        /// open's own deadline on the session's clock is the engine's, so the sleep is not armed.
        pub(super) fn wait_while_bound(
            &self,
            _bound: &super::OpenBound,
            _ms: u64,
            pending: impl FnMut(Option<&Waker>) -> bool,
        ) {
            self.wait_while(0, pending);
        }
    }
}

/// The sleep of a session's clock that its opens over the program's transport wait on: given for a
/// clock the program moves (a time base it supplies), whose sleeps end when the program says its
/// time has passed them and not when the wall clock's do ([`AppLinks::with_open_bound`]).
///
/// The sleep lies in one place the session made when it opened, and each open arms it there again,
/// so an open after the session's (a dial again, a group joined again) takes no memory. A session
/// makes its opens one at a time, under its lock, so one place serves them all.
pub trait OpenSleep: Send + Sync {
    /// Arm the sleep to end once `ms` milliseconds of the session's clock have passed from now, in
    /// place of whatever was armed before.
    fn arm(&self, ms: u64);

    /// `Ready` once the armed sleep has ended, or when none is armed; else `Pending`, and the
    /// waker of `cx` is woken when it ends.
    fn poll_armed(&self, cx: &mut core::task::Context<'_>) -> core::task::Poll<()>;

    /// Let go of the armed sleep: the open it bounded has ended, and it wakes nothing more.
    fn disarm(&self);

    /// The session's clock now, in nanoseconds: what every bounded wait of the links counts on.
    fn now_ns(&self) -> u64;

    /// Wake `waker` at every move of the session's clock from now on, in place of any waker named
    /// before, so a wait the clock bounds reads it again ([`AppLinks::with_open_bound`]).
    fn watch_moves(&self, waker: core::task::Waker);
}

/// How a session's clock bounds an open over the program's transport ([`OpenSleep`]).
pub type OpenBound = Arc<dyn OpenSleep>;

/// The socket address a locator names, or the unspecified address when it names none.
fn socket_of(locator: &str) -> SocketAddr {
    let address = locator
        .split_once('#')
        .map_or(locator, |(address, _)| address);
    let address = address
        .split_once('/')
        .map_or(address, |(_, address)| address);
    address
        .parse()
        .unwrap_or(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
}

/// zenoh's text of a locator as the program is handed it for a link of `kind`, written in place
/// ([`Locator::text`]), so naming a link to the program takes nothing of the heap. A text past
/// its kind's bound (`AppLinkKind::longest_locator`), which the transport hands no program, names
/// no link this engine can open over it, a refusal a retry would meet again.
fn handed_text(
    kind: AppLinkKind,
    text: &FixedText<LONGEST_LOCATOR_LEN>,
) -> Result<&str, LinkOpenError> {
    handed_within(kind.longest_locator(), text)
}

/// [`handed_text`] against `bound` bytes.
fn handed_within(
    bound: usize,
    text: &FixedText<LONGEST_LOCATOR_LEN>,
) -> Result<&str, LinkOpenError> {
    text.finish()
        .ok()
        .filter(|text| text.len() <= bound)
        .ok_or(LinkOpenError::Unsupported)
}

/// Ask the program to open a link of `kind` for `locator`, held to the session's queue bound,
/// with no wait for its answer: the link, under way until the program reports it up
/// ([`Held::open_answer`]), and let go of when it drops. Every open of the links begins so: the
/// one that waits ([`open_link`]), a port's ([`open_port`]) and a dial begun
/// (`AppLinks::begin_initiator`).
fn begin_link(
    session: &SessionTransport,
    waits: &AppWaits,
    kind: AppLinkKind,
    locator: &str,
) -> Result<Held, LinkOpenError> {
    // A session that lent the table its rows has a link in each: the link is refused as one a
    // stack has no buffer left for, and asked again once one of them closes.
    let handle = session
        .begin_open(kind, locator)
        .ok_or(LinkOpenError::Exhausted)?;
    Ok(Held {
        transport: Arc::clone(&session.transport),
        handle,
        // The transport's one wake, so the open's wait and every wait after it, on this link or
        // on several of the transport's at once, hand the table the same waker.
        waits: waits.wake.clone(),
    })
}

/// Open a link of `kind` for `locator`, held to the session's queue bound, and wait until the
/// program says it is up: for [`OPEN_WAIT_MS`] of the wall clock, or of the session's clock when
/// `bound` gives a sleep of it.
fn open_link(
    session: &SessionTransport,
    waits: &AppWaits,
    kind: AppLinkKind,
    locator: &str,
    bound: Option<&OpenBound>,
) -> Result<Held, LinkOpenError> {
    let held = begin_link(session, waits, kind, locator)?;
    let (transport, handle) = (&held.transport, held.handle);
    let mut progress = OpenProgress::Opening;
    let opening = |waker: Option<&core::task::Waker>| {
        progress = transport.with(|table| table.poll_open(handle, waker));
        progress == OpenProgress::Opening
    };
    // A bound transport's program says the link is up on the drive thread alone, after this call:
    // the open looks once and a link not up yet is refused, as one not up in time is.
    match bound {
        _ if transport.waits_are_looks() => held.waits.wait_while(0, opening),
        Some(bound) => held.waits.wait_while_bound(bound, OPEN_WAIT_MS, opening),
        None => held.waits.wait_while(OPEN_WAIT_MS, opening),
    }
    match progress {
        OpenProgress::Open => Ok(held),
        // Not up in time, or refused: the link is let go of as it drops, and the dial is one the
        // other end did not take, which the engine tries again later.
        OpenProgress::Opening | OpenProgress::Closed => Err(LinkOpenError::Refused),
    }
}

/// Open a port of `kind` for `locator`, a listener's or a group's: as [`open_link`] waits for a
/// link, where a wait can see the program's answer. A bound transport's program says the port
/// listens on the drive thread alone, after this call, so there the port is kept under way and its
/// listener, or the group's receive, answers where its open stands at the session's steps
/// ([`Port::answer`]), as a dial begun is asked (`PendingAppLink`); a port the program refused at
/// once is refused.
fn open_port(
    session: &SessionTransport,
    waits: &AppWaits,
    kind: AppLinkKind,
    locator: &str,
    bound: Option<&OpenBound>,
) -> Result<Port, LinkOpenError> {
    if !session.transport.waits_are_looks() {
        return open_link(session, waits, kind, locator, bound).map(Port::listening);
    }
    let held = begin_link(session, waits, kind, locator)?;
    match held.open_answer() {
        Some(Err(refused)) => Err(refused),
        Some(Ok(())) => Ok(Port::listening(held)),
        None => Ok(Port {
            held,
            under_way: true,
        }),
    }
}

/// A port of the program's transport: its link, and whether its open was under way when its
/// listen returned ([`open_port`]).
struct Port {
    held: Held,
    /// Whether the port's open is asked of the program at the session's steps: kept under way by
    /// its listen; a port whose listen waited for it listens from the start.
    under_way: bool,
}

impl Port {
    /// Whether the listener is asked for a link once a wait found it ready
    /// (`LinkListener::asked_when_ready`): a link the program accepted wakes the listener's
    /// wait, while on a transport bound to a drive thread the program hands it in between steps,
    /// where no wait sees it come, and the listener is asked at every step.
    fn asked_when_ready(&self) -> bool {
        !self.held.transport.waits_are_looks()
    }

    /// A port whose listen waited until the program said it listens.
    fn listening(held: Held) -> Self {
        Self {
            held,
            under_way: false,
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
    transport: Arc<AppTransport>,
    handle: LinkHandle,
    /// The transport's wake ([`AppWaits`]), which every wait on the link hands the program's
    /// calls.
    waits: wait::Waits,
}

impl Held {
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
    fn accepted(transport: &Arc<AppTransport>, waits: &wait::Waits, handle: LinkHandle) -> Self {
        Self {
            transport: Arc::clone(transport),
            handle,
            waits: waits.clone(),
        }
    }

    /// Offer the program `bytes` once, as far as it takes them now: how many it took, 0 when it
    /// would block (or the link is not writable yet).
    /// Off the drive thread of a bound transport the program is not called and nothing of the
    /// link is marked: it took nothing, and the drive thread's next step offers what is held.
    fn send_once(&self, bytes: &[u8]) -> Result<usize, AppLinkError> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let caller = self.transport.caller();
        loop {
            let gate = self.transport.with(|table| {
                table
                    .may_call(caller)
                    .then(|| table.begin_send(self.handle, None))
            });
            let ticket = match gate {
                Some(SendGate::Go(ticket)) => ticket,
                None | Some(SendGate::Blocked | SendGate::Opening | SendGate::Busy) => {
                    return Ok(0)
                }
                Some(SendGate::Closed) => return Err(self.ended(AppLinkError::Closed)),
            };
            let answer = self.transport.call(|port| port.send(self.handle, bytes));
            let (step, effects) = self
                .transport
                .with(|table| table.send_answered(ticket, bytes.len(), answer));
            self.transport.perform(effects);
            match step {
                SendStep::Retry => {}
                SendStep::Wrote(taken) => return Ok(taken),
                SendStep::Blocked => return Ok(0),
                SendStep::Closed => return Err(self.ended(AppLinkError::Closed)),
                SendStep::Failed => return Err(self.ended(AppLinkError::Failed)),
            }
        }
    }

    /// Offer the program what is held for it, until it takes none of it (it would block, or
    /// another send is out) or has taken all of it: each run lent in place by the transport
    /// ([`AppTransport::offer_remainder`]) and offered with no lock held, nothing copied. A run
    /// taken in part is offered on from where the program stopped, since nothing it does would
    /// announce that it takes the rest. Another writer offering the link's remainder now offers
    /// it for this one.
    fn flush(&self) -> Result<(), AppLinkError> {
        // What a thread that may not call the program left due is made first, on the drive thread.
        self.transport.settle();
        loop {
            let mut sent = Ok(0);
            let Some((taken, _)) = self.transport.offer_remainder(self.handle, |bytes| {
                sent = self.send_once(bytes);
                sent.as_ref().map_or(0, |taken| *taken)
            }) else {
                return Ok(());
            };
            sent?;
            if taken == 0 {
                return Ok(());
            }
        }
    }

    /// Send `bytes` behind what is held, offered on from where the program stopped while it
    /// takes part of them, and hold for it what it takes none of as far as the link's bound leaves
    /// room: how many of `bytes` were taken, sent or held. What is held is the stream's send
    /// buffer, and a send past its room takes less, as a socket's send does when its buffer is
    /// full: the writer waits for room ([`Self::wait_room`]) and sends the rest. On a transport
    /// bound to a drive thread nothing waits for the program, whose events come on that thread
    /// after this call: there the rest is held whole up to the bound and refused past it
    /// ([`AppLinkError::Full`]), as zext.h states of a session the application drives.
    fn send_all(&self, bytes: &[u8]) -> Result<usize, AppLinkError> {
        self.flush()?;
        let held = self
            .transport
            .with(|table| table.holds_remainder(self.handle));
        let mut rest = bytes;
        if !held {
            while !rest.is_empty() {
                let taken = self.send_once(rest)?;
                if taken == 0 {
                    break;
                }
                // The table refuses a count past what was offered, so `taken` is within `rest`.
                rest = rest.get(taken..).unwrap_or_default();
            }
        }
        if rest.is_empty() {
            return Ok(bytes.len());
        }
        if self.transport.waits_are_looks() {
            self.transport
                .with(|table| table.hold_remainder(self.handle, rest))
                .map_err(|_| AppLinkError::Full)?;
            return Ok(bytes.len());
        }
        let kept = self
            .transport
            .with(|table| table.hold_remainder_within(self.handle, rest))
            .map_err(|refusal| match refusal {
                InboundRefusal::Full => AppLinkError::Full,
                _ => self.ended(AppLinkError::Closed),
            })?;
        Ok(bytes.len().saturating_sub(rest.len()).saturating_add(kept))
    }

    /// Offer the program one datagram, whole or not at all, as [`Self::send_once`] does. A datagram
    /// offered from a thread that may not call the program is not sent and is counted on the
    /// transport ([`AppTransport::count_send_not_made`]), never dropped unseen.
    fn send_datagram(&self, datagram: &[u8]) -> Result<usize, AppLinkError> {
        if !self.transport.may_call() {
            self.transport.count_send_not_made();
            return Ok(0);
        }
        self.send_once(datagram)
    }

    /// Wait up to `timeout_ms` for input, offering what is held on the way.
    fn wait_readable(&self, timeout_ms: c_int) {
        let _ = self.flush();
        let timeout_ms = looked(&self.transport, u64::try_from(timeout_ms).unwrap_or(0));
        self.waits.wait_while(timeout_ms, |waker| {
            !self
                .transport
                .with(|table| table.poll_readable(self.handle, waker))
        });
    }

    /// Wait up to `timeout_ms` for the program to take bytes again, offering what is held on the
    /// way: `true` once the link is open and holds nothing for the program (or has ended, which
    /// the send that follows reports).
    fn wait_writable(&self, timeout_ms: u64) -> bool {
        until_writable(
            &self.transport,
            self.handle,
            &self.waits,
            timeout_ms,
            || {
                let _ = self.flush();
            },
        )
    }

    /// Wait up to `timeout_ms` for a stream's room for a frame of its link's ([`until_room`]),
    /// offering what is held on the way.
    fn wait_room(&self, timeout_ms: u64) -> bool {
        until_room(
            &self.transport,
            self.handle,
            &self.waits,
            timeout_ms,
            || {
                let _ = self.flush();
            },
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

    /// What a read just made let the program know of: the links it refused that are read down.
    fn tell_drained(&self) {
        let drained = self.transport.with(|table| table.take_drained());
        self.transport.perform(drained);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.transport.release(self.handle);
    }
}

/// The longest a wait for a program event may take: `timeout_ms`, or none on a transport bound to
/// a drive thread ([`AppTransport::waits_are_looks`]), whose program hands its events in on that
/// thread alone, after the call that would wait for them: the wait is a look.
fn looked(transport: &AppTransport, timeout_ms: u64) -> u64 {
    if transport.waits_are_looks() {
        0
    } else {
        timeout_ms
    }
}

/// Wait up to `timeout_ms` for the program to take bytes on `handle` again, calling `offer` before
/// each look: `true` once the table answers the link writable (open and holding nothing for the
/// program, or ended, which the send that follows reports).
fn until_writable(
    transport: &AppTransport,
    handle: LinkHandle,
    waits: &wait::Waits,
    timeout_ms: u64,
    mut offer: impl FnMut(),
) -> bool {
    let mut writable = false;
    let timeout_ms = looked(transport, timeout_ms);
    waits.wait_while(timeout_ms, |waker| {
        offer();
        writable = transport.with(|table| table.poll_writable(handle, waker));
        !writable
    });
    writable
}

/// Wait up to `timeout_ms` for room on `handle` for a frame of its link's, calling `offer` before
/// each look: `true` once the table answers that what the link holds leaves room for one within
/// its bound (`AppLinkTable::poll_stream_room`), a link that is not a stream once it is writable,
/// or once the link has ended, which the send that follows reports.
fn until_room(
    transport: &AppTransport,
    handle: LinkHandle,
    waits: &wait::Waits,
    timeout_ms: u64,
    mut offer: impl FnMut(),
) -> bool {
    let mut room = false;
    let timeout_ms = looked(transport, timeout_ms);
    waits.wait_while(timeout_ms, |waker| {
        offer();
        room = transport.with(|table| table.poll_stream_room(handle, waker));
        !room
    });
    room
}

/// The waits of the links of one program's transport ([`LinkWaits`]): the transport, and its one
/// wake, made with the stack and shared by every link it opens. Every wait on any of its links,
/// the link's own loop's and a waiter's from outside over several of them, hands the table the
/// same waker, so the one waker the table keeps for a side of a link is never another waiter's
/// and the program's call that brings the side wakes them all; each looks again under its lock.
#[derive(Clone)]
pub struct AppWaits {
    transport: Arc<AppTransport>,
    wake: wait::Waits,
}

impl AppWaits {
    /// The waits of the links of `transport`, with a wake of their own.
    pub fn new(transport: Arc<AppTransport>) -> Self {
        Self {
            transport,
            wake: wait::Waits::new(),
        }
    }

    /// Whether `wait` already has what it waits for, keeping `waker` for each side it asks when it
    /// has not: input, room when it asks for it, a link whose handle names none any more, or bytes
    /// the link holds for a program that takes bytes again (it said it is writable, or another
    /// send was out when they were held), which a step offers and no later call of the program's
    /// announces. A handle of another stack's is never ready here; [`LinkWaits::wait`] bounds the
    /// wait at a look for it.
    fn ready(&self, wait: LinkWait, waker: Option<&core::task::Waker>) -> bool {
        let handle = match wait.on {
            WaitOn::AppLink(handle) => handle,
            WaitOn::Wake(_) => return self.wake.take_woken(),
            // A socket or an event is not this transport's: [`LinkWaits::wait`] bounds the wait at
            // a look.
            WaitOn::Socket(_) | WaitOn::Event(_) => return false,
        };
        let interest = LinkInterest {
            input: wait.input,
            room: wait.room,
        };
        self.transport.with(|table| {
            let held = table.state(handle) == Some(wz_session_core::app_link::AppLinkState::Open)
                && table.holds_remainder(handle);
            held || match waker {
                Some(waker) => table.wait_link(handle, interest, waker),
                None => {
                    table.state(handle).is_none()
                        || (interest.input && table.poll_readable(handle, None))
                        || (interest.room && table.poll_writable(handle, None))
                }
            }
        })
    }
}

impl LinkWaits for AppWaits {
    type Wake = StackWake;

    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        // A wait is made by a step: what a thread that may not call the program left due is made
        // first, on the drive thread.
        self.transport.settle();
        if on.is_empty() {
            return;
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
        let timeout_ms = looked(&self.transport, timeout_us.div_ceil(1_000));
        // `any` stops at the first that is ready, whose wait then ends: only a wait that goes on
        // needs every waker kept, and it has asked every entry.
        self.wake.wait_while(timeout_ms, |waker| {
            !on.iter().any(|wait| self.ready(*wait, waker))
        });
    }

    // The room a sender outside the link's loop waits for is the room the link's own write asks
    // for (`Held::wait_room`): a frame behind what the link holds, not an empty remainder.
    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        let WaitOn::AppLink(handle) = on else {
            return true;
        };
        until_room(
            &self.transport,
            handle,
            &self.wake,
            timeout_us.div_ceil(1_000),
            || {},
        )
    }

    // The transport's one wake, which a wait beside it takes when it finds it woken. An image
    // has no thread to park, and no wake to give.
    fn wake(&self) -> Option<StackWake> {
        Some(StackWake {
            on: WaitOn::Wake(0),
            waker: self.wake.stack_waker()?,
        })
    }

    // Every wait on the transport's links hands the table the one waker of the transport's wake,
    // so the program's call that brings a link input or room wakes `waker` through it.
    fn wake_beside(&self, waker: &core::task::Waker) -> bool {
        self.wake.wake_beside(waker)
    }

    // Asked as a wait is (`LinkWaits::wait`): what the drive thread owes the program is made
    // first, and each link asked that has nothing keeps the transport's waker.
    fn any_ready(&self, on: &[LinkWait]) -> bool {
        self.transport.settle();
        let waker = self.wake.waker();
        on.iter()
            .filter(|wait| matches!(wait.on, WaitOn::AppLink(_)))
            .any(|wait| self.ready(*wait, waker))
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

    // What the program does not take now is held for it as far as the link's bound leaves room,
    // and a write past that room takes less: the caller waits for room (`wait_writable`) and
    // writes the rest, as it does over a socket whose send buffer is full. The write itself never
    // waits. A link that asks for room before every frame (`WRITES_NOW` left false: what the
    // write took into the remainder says nothing of the program taking bytes) meets a short take
    // only when another writer filled the remainder after the question.
    fn write(&self, bytes: &[u8]) -> Result<usize, AppLinkError> {
        self.held.send_all(bytes)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        self.held.wait_readable(timeout_ms);
    }

    // The remainder is the stream's send buffer: a frame has room while it leaves room for one
    // within the link's bound, whether or not the program takes bytes now. The wait keeps no
    // clock.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let room = self.held.wait_room(timeout_us.div_ceil(1_000));
        (room, if room { 0 } else { timeout_us })
    }

    // The mark is kept in the link's row, beside the bound it is judged against, so a sender that
    // waits for room from outside the link's loop (`AppWaits`) reads it too.
    fn set_send_low_water(&self, bytes: usize) {
        let handle = self.held.handle;
        self.held
            .transport
            .with(|table| table.set_send_low_water(handle, bytes));
    }

    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, AppLinkError> {
        // A turn of the link's loop: what is held for the program is offered again.
        self.held.flush()?;
        let handle = self.held.handle;
        let (read, end) = self.held.transport.with(|table| {
            (
                table.read_stream(handle, buf, None),
                table.end_cause(handle),
            )
        });
        self.held.tell_drained();
        match (read, end) {
            (StreamRead::Bytes(n), _) => Ok(Some(n)),
            (StreamRead::Empty, _) => Ok(None),
            // The peer's close is the stream's own end, read as a socket's is.
            (StreamRead::End, None | Some(LostCause::PeerClosed)) => Ok(Some(0)),
            // Any other end is a failure with the cause the end was told as.
            (StreamRead::End, Some(cause)) => Err(AppLinkError::Ended(cause)),
        }
    }

    fn shutdown(&self) {
        self.held.transport.release(self.held.handle);
    }

    // A host parks the owner's thread until the program's calls wake it; an image has no thread to
    // park, and its link waits in its loop.
    #[cfg(any(unix, windows))]
    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.handle))
    }
}

/// How this engine opens streams over the program's transport: its [`StreamDial`].
#[derive(Clone)]
pub struct AppStreamDial {
    transport: SessionTransport,
    /// The waits of the transport, whose wake every link this opens shares ([`AppWaits`]).
    waits: AppWaits,
    /// What an open waits on, when it is a clock of the session's ([`AppLinks::with_open_bound`]).
    open_bound: Option<OpenBound>,
}

impl StreamDial for AppStreamDial {
    type Stream = AppStreamSocket;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Listener = AppStreamListener;

    fn dial(&self, to: SocketAddr) -> Result<AppStreamSocket, LinkOpenError> {
        let text = Locator::tcp(to).text();
        let held = open_link(
            &self.transport,
            &self.waits,
            AppLinkKind::StreamDial,
            handed_text(AppLinkKind::StreamDial, &text)?,
            self.open_bound.as_ref(),
        )?;
        Ok(AppStreamSocket {
            held,
            local: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
            peer: to,
        })
    }

    fn listen(&self, at: SocketAddr) -> Result<AppStreamListener, LinkOpenError> {
        let text = Locator::tcp(at).text();
        let held = open_link(
            &self.transport,
            &self.waits,
            AppLinkKind::StreamListen,
            handed_text(AppLinkKind::StreamListen, &text)?,
            self.open_bound.as_ref(),
        )?;
        Ok(AppStreamListener {
            port: Port::listening(held),
            at,
        })
    }
}

impl AppStreamDial {
    /// A stream port on `at` as the session's links open one ([`open_port`]): kept under way on
    /// a bound transport, whose program says it listens only at the session's steps.
    fn port(&self, at: SocketAddr) -> Result<AppStreamListener, LinkOpenError> {
        let text = Locator::tcp(at).text();
        let port = open_port(
            &self.transport,
            &self.waits,
            AppLinkKind::StreamListen,
            handed_text(AppLinkKind::StreamListen, &text)?,
            self.open_bound.as_ref(),
        )?;
        Ok(AppStreamListener { port, at })
    }
}

/// A dial of [`AppLinks`] ([`SessionLinks::begin_initiator`]): a link made when it was begun, or
/// one the program was asked to open and has not reported up.
pub struct AppDial<N: CountKind = OneTask, P = AppSockets>(AppDialing<N, P>);

/// A link of [`AppLinks`] as its session's pump reads it: a reference that counts nothing on the
/// link its session's sink owns, read behind the table of the session's link.
pub type AppPump<N> = OwnedLink<dyn crate::session_drive::SessionDatagramLink, N>;

/// Where an [`AppDial`] stands.
// Held by value in its face's row of the dials, as `ip_stack::LinkDial` is: not boxed.
#[allow(clippy::large_enum_variant)]
enum AppDialing<N: CountKind, P> {
    Made(Dialled<AppPump<N>, N>),
    Pending(PendingAppLink<N, P>),
}

impl<N: CountKind, P: PlacedSockets> PendingDial<AppPump<N>, N> for AppDial<N, P>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    fn poll(&mut self) -> Option<Result<OpenedLink<AppPump<N>, N>, LinkOpenError>> {
        match &mut self.0 {
            AppDialing::Made(made) => made.poll(),
            AppDialing::Pending(pending) => pending.poll(),
        }
    }

    fn answered_between_steps(&self) -> bool {
        match &self.0 {
            AppDialing::Made(_) => false,
            AppDialing::Pending(pending) => pending.answered_between_steps(),
        }
    }

    fn answer_wait(&self) -> Option<WaitOn> {
        match &self.0 {
            AppDialing::Made(_) => None,
            AppDialing::Pending(pending) => pending.answer_wait(),
        }
    }

    const NAMES_ANSWER: bool = true;
}

impl<N: CountKind, P> From<OpenedLink<AppPump<N>, N>> for AppDial<N, P> {
    fn from(opened: OpenedLink<AppPump<N>, N>) -> Self {
        Self(AppDialing::Made(Dialled::new(opened)))
    }
}

/// A link the program was asked to open and has not reported up ([`AppLinks`]'s begun dial):
/// asked without waiting whether it is up. Dropped before it is, it releases the link, which the
/// program is told to close.
struct PendingAppLink<N: CountKind, P> {
    held: Option<Held>,
    buffers: Option<LinkBuffers<N>>,
    to: SocketAddr,
    /// A `udp/` link once up, else a `tcp/` one.
    datagram: bool,
    /// How the link is set once it is up, as its links' are.
    making: LinkMaking,
    /// Where the link is placed once it is up, as its links' are.
    cells: N::Cells,
    /// The place the link holds its socket in, as its links' do.
    place: PhantomData<fn() -> P>,
}

impl<N: CountKind, P: PlacedSockets> PendingDial<AppPump<N>, N> for PendingAppLink<N, P>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    fn poll(&mut self) -> Option<Result<OpenedLink<AppPump<N>, N>, LinkOpenError>> {
        match self.held.as_ref()?.open_answer()? {
            // Refused by the program, or closed before it was up: as a waiting open that ends so.
            Err(refused) => {
                self.held = None;
                self.buffers = None;
                Some(Err(refused))
            }
            Ok(()) => {
                let held = self.held.take()?;
                let (rx, tx) = self.buffers.take()?;
                Some(if self.datagram {
                    let socket = AppDatagramSocket {
                        held,
                        peer: self.to,
                        reads_sources: true,
                    };
                    self.making
                        .place_datagram::<N, P>(&self.cells, socket, self.to, rx, tx)
                } else {
                    let stream = AppStreamSocket {
                        held,
                        local: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
                        peer: self.to,
                    };
                    self.making
                        .place_stream::<N, P>(&self.cells, stream, rx, tx)
                })
            }
        }
    }

    // A bound transport's program reports the link up or refused on the drive thread alone,
    // between two steps, and no wait of a step sees it come.
    fn answered_between_steps(&self) -> bool {
        self.held
            .as_ref()
            .is_some_and(|held| held.transport.waits_are_looks())
    }

    // The program's report that the link is up or refused wakes what waits on the link's room
    // (`AppLinkTable::poll_writable` keeps the opener's waker while it opens).
    fn answer_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.as_ref()?.handle))
    }

    const NAMES_ANSWER: bool = true;
}

/// A stream listener over the program's transport: the streams the program accepts on it.
pub struct AppStreamListener {
    port: Port,
    at: SocketAddr,
}

impl StreamListen for AppStreamListener {
    type Stream = AppStreamSocket;

    fn local(&self) -> SocketAddr {
        self.at
    }

    fn accept(&self) -> Result<Option<AppStreamSocket>, LinkOpenError> {
        let held = &self.port.held;
        let next = held.transport.with(|table| {
            table.next_accepted(held.handle, None, |handle, remote| {
                (handle, socket_of(remote))
            })
        });
        match next {
            AcceptRead::Accepted((handle, peer)) => Ok(Some(AppStreamSocket {
                held: Held::accepted(&held.transport, &held.waits, handle),
                local: self.at,
                peer,
            })),
            AcceptRead::Empty => Ok(None),
            AcceptRead::End => Err(LinkOpenError::Unsupported),
        }
    }

    // Ready when the program has accepted a stream on the listener, which wakes it.
    #[cfg(any(unix, windows))]
    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.port.held.handle))
    }
}

/// A datagram link over the program's transport: this engine's [`DatagramSocket`] over a link.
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
    /// Open a datagram link to `to` over `transport`, held to the session's queue bound and waited
    /// on with `waits`, the transport's ([`AppLinks::waits`](SessionLinks::waits)).
    pub fn dial(
        transport: &SessionTransport,
        waits: &AppWaits,
        to: SocketAddr,
    ) -> Result<Self, LinkOpenError> {
        Self::dial_bounded(transport, waits, to, None)
    }

    /// [`Self::dial`] whose open waits on `bound`, a sleep of the session's clock, when there is
    /// one ([`AppLinks::with_open_bound`]).
    pub fn dial_bounded(
        transport: &SessionTransport,
        waits: &AppWaits,
        to: SocketAddr,
        bound: Option<&OpenBound>,
    ) -> Result<Self, LinkOpenError> {
        let text = Locator::udp(to).text();
        let held = open_link(
            transport,
            waits,
            AppLinkKind::Datagram,
            handed_text(AppLinkKind::Datagram, &text)?,
            bound,
        )?;
        Ok(Self {
            held,
            peer: to,
            reads_sources: true,
        })
    }

    /// The datagram link of the source the program accepted on a datagram listener as `handle`,
    /// at `peer`, the address of the locator the program named for it.
    fn accepted(
        transport: &Arc<AppTransport>,
        waits: &wait::Waits,
        handle: LinkHandle,
        peer: SocketAddr,
    ) -> Self {
        Self {
            held: Held::accepted(transport, waits, handle),
            peer,
            reads_sources: false,
        }
    }

    /// Take the next datagram into `buf`: its length and source, told cut where it was longer than
    /// `buf`.
    fn take(&self, buf: &mut [u8]) -> Result<Option<Received>, AppLinkError> {
        let handle = self.held.handle;
        let read = self.held.transport.with(|table| {
            table.read_datagram(handle, None, |datagram| {
                let source = match datagram.source() {
                    Some(named) if self.reads_sources => socket_of(named),
                    _ => self.peer,
                };
                let room = buf.len();
                datagram.copy_to(buf);
                Received::copied(datagram.len(), room, source)
            })
        });
        self.held.tell_drained();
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

    /// A datagram the program does not take now is lost, as one a full socket buffer drops is,
    /// and the link takes the next once the program has room (`send_to` below); a closed or
    /// failed link is the writer's end.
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
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
    }

    fn send_to(&self, _to: SocketAddr, bytes: &[u8]) -> Result<(), AppLinkError> {
        // A datagram goes whole or not at all: one the program cannot take now is dropped, as a
        // socket whose buffer is full drops it.
        match self.held.send_datagram(bytes)? {
            taken if taken == bytes.len() => Ok(()),
            0 => Err(AppLinkError::WouldBlock),
            _ => Err(AppLinkError::Failed),
        }
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        self.held.wait_readable(timeout_ms);
    }

    fn times_out(&self) -> bool {
        false
    }

    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, AppLinkError> {
        self.take(buf)
    }

    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, AppLinkError> {
        self.take(buf)
    }

    #[cfg(any(unix, windows))]
    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.handle))
    }
}

/// A group the program joins over its transport: this engine's [`GroupTransport`]. Leaving the
/// group is closing the link, once both its halves let go of it: the half that sends and the half
/// that receives hold the link apart, so a send made while a datagram the receive lent is read (a
/// reply its reader answers) reaches the program.
pub struct AppGroupTransport {
    held: Option<Rc<Held>>,
    /// The half that receives, while the transport is held whole ([`Self::join`]); a stack's join
    /// hands it apart ([`Self::join_bounded`]).
    receive: Option<AppGroupReceive>,
}

/// The half of an [`AppGroupTransport`] that receives.
pub struct AppGroupReceive {
    held: Option<Rc<Held>>,
    /// Whether the join was kept under way by its open ([`open_port`]): asked of the program
    /// until it said how it went.
    under_way: bool,
    /// What each datagram the program hands in is copied into, and kept until the next receive so
    /// that a datagram asked to be kept is lent again whole: a buffer the session lent, as long
    /// as the group's batch, or one of the transport's own, room for the widest datagram, both
    /// taken when the group is joined.
    rx: GroupRx<alloc::vec::Vec<u8>>,
    /// How many bytes of `rx` the datagram the last receive lent holds.
    len: usize,
    /// The source of the datagram in `rx`, `None` while it holds none.
    lent_from: Option<SocketAddr>,
    /// Whether the next receive lends `rx` again ([`GroupTransport::keep`]).
    kept: bool,
    /// Datagrams longer than a lent buffer, dropped: see [`AppGroupTransport::oversized`].
    oversized: u64,
}

impl AppGroupTransport {
    /// Join the group `locator` names (a `udp/` locator with `#iface=`) over `transport`, the
    /// group's link held to the session's queue bound, its two halves held as one transport.
    pub fn join(
        transport: &SessionTransport,
        waits: &AppWaits,
        locator: &str,
    ) -> Result<Self, LinkOpenError> {
        Self::join_bounded(transport, waits, locator, None, GroupBuffer::Unsized).map(Self::whole)
    }

    /// The two halves of a group held as one transport, which receives through its own reads.
    fn whole(halves: GroupHalves<Self>) -> Self {
        Self {
            receive: Some(halves.receive),
            ..halves.transport
        }
    }

    /// [`Self::join`] whose open waits on `bound`, a sleep of the session's clock, when there is
    /// one ([`AppLinks::with_open_bound`]), its two halves made apart, receiving into what the
    /// session gave the group
    /// (`SessionLinks::lend_groups`): a buffer it lent, or one of the group's own of the length it
    /// sized or of the widest datagram. A buffer of its own the heap refuses is
    /// [`LinkOpenError::NoMemory`], before the program is asked.
    pub fn join_bounded(
        transport: &SessionTransport,
        waits: &AppWaits,
        locator: &str,
        bound: Option<&OpenBound>,
        rx: GroupBuffer,
    ) -> Result<GroupHalves<Self>, LinkOpenError> {
        let rx = GroupRx::of_heap(rx, DATAGRAM_MAX).ok_or(LinkOpenError::NoMemory)?;
        // A join the program of a bound transport answers later is kept under way, and no session
        // is seated on the group until its receive says it joined (`GroupReceive::opening`).
        let Port { held, under_way } =
            open_port(transport, waits, AppLinkKind::Group, locator, bound)?;
        let held = Rc::new(held);
        Ok(GroupHalves {
            transport: Self {
                held: Some(Rc::clone(&held)),
                receive: None,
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

    /// How many datagrams the program handed in that were longer than the buffer the session
    /// lent, each dropped whole rather than read cut: a member that sends batches longer than
    /// this node's group batch. A buffer of the transport's own holds the widest datagram, and
    /// drops none. Counted by the receive while it is the transport's.
    pub fn oversized(&self) -> u64 {
        self.receive.as_ref().map_or(0, |receive| receive.oversized)
    }
}

impl AppGroupReceive {
    /// Lend the next datagram to `f`: the one kept, or the program's next, copied into `rx`
    /// first, so the link is not held while `f` runs.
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
            let read = held.transport.with(|table| {
                table.read_datagram(held.handle, None, |datagram| {
                    let buf = rx.as_mut_slice();
                    // A datagram the buffer cannot hold whole is not read cut.
                    let copied = (datagram.len() <= buf.len()).then(|| datagram.copy_to(buf));
                    // The table holds a group's datagrams only with their source.
                    let source = datagram.source().map_or(
                        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
                        socket_of,
                    );
                    (copied, source)
                })
            });
            held.tell_drained();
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

impl GroupTransport for AppGroupTransport {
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
        if let Some(receive) = self.receive.as_mut() {
            receive.leave();
        }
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
            Some(held) => held.wait_writable(timeout_us.div_ceil(1_000)),
            None => true,
        }
    }

    // The link's handle, by which the table answers its room; a group that was left gives none.
    fn room_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.held.as_ref()?.handle))
    }

    // The link's handle, by which the table answers its input from outside the group's loop; a
    // group that was left gives none.
    fn input_wait(&self) -> Option<WaitOn> {
        GroupReceive::input_wait(self.receive.as_ref()?)
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        match self.receive.as_mut() {
            Some(receive) => receive.receive(f),
            None => false,
        }
    }

    // The datagram the table handed over is the transport's until the next receive.
    fn keeps_input(&self) -> bool {
        true
    }

    fn keep(&mut self) {
        if let Some(receive) = self.receive.as_mut() {
            GroupReceive::keep(receive);
        }
    }

    fn lends_until_next_receive(&self) -> bool {
        self.receive
            .as_ref()
            .is_some_and(GroupReceive::lends_until_next_receive)
    }

    fn give_back_rx(&mut self) -> Option<ByteBuf> {
        GroupReceive::give_back_rx(self.receive.as_mut()?)
    }
}

impl SplitGroup for AppGroupTransport {
    type Receive = AppGroupReceive;
}

impl GroupReceive for AppGroupReceive {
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

    // Asked once the group is left, when no receive copies into the buffer again.
    fn give_back_rx(&mut self) -> Option<ByteBuf> {
        self.rx.give_back()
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
/// How [`AppLinks::make_in`] sets the links it makes: what the builders of [`AppLinks`] set one
/// by one.
pub struct AppMaking {
    /// The length of each datagram link's receive buffer ([`AppLinks::with_rx_capacity`]).
    pub rx_capacity: usize,
    /// Whether the links' owner waits for their input ([`AppLinks::waited_by_owner`]).
    pub owner_waits: bool,
    /// The sleep every bounded open of the links waits on, on the session's clock
    /// ([`AppLinks::with_open_bound`]); `None` for the wall clock's.
    pub open_bound: Option<OpenBound>,
}

pub struct AppLinks<N: CountKind = OneTask, P = AppSockets> {
    transport: SessionTransport,
    /// The waits of the transport, made with the links: every link they open shares its wake.
    waits: AppWaits,
    dial: AppStreamDial,
    datagram_rx: usize,
    open_bound: Option<OpenBound>,
    /// Where every link's buffers are taken ([`SessionLinks::lend_buffers`]): the tables of the
    /// session the links serve when it lent some, where every link claims its buffers and none
    /// allocates; the link's own otherwise, or always where the kind's buffers are the heap's.
    lent: N::Buffers,
    /// How each link is set where it lies ([`Self::waited_by_owner`]).
    making: LinkMaking,
    /// Where every link is placed ([`SessionLinks::lend_cells`]): in a cell of the session's
    /// table when it lent the links one, and none on the heap; on the heap otherwise.
    cells: N::Cells,
    /// Where the receive buffers of the groups the links join come from, as the session gave it
    /// ([`SessionLinks::lend_groups`]): a table it lent, or the length of each group's own; a
    /// group of links given none has the transport's own buffer.
    group_rx: N::Groups,
    /// The port of each group the links joined, which a group on another's port is refused by:
    /// the program tells no datagram's destination. A place for each group a session joins at
    /// most: one task cell each (`caps::MAX_TASKS`).
    joined: JoinedPorts<{ wz_session_core::caps::MAX_TASKS }>,
    /// The place the links hold their sockets in.
    place: PhantomData<fn() -> P>,
    /// The session's lend of rows to the transport's table ([`SessionLinks::lend_program_queues`]),
    /// given back as the links are dropped, and a count of the memory the rows lie in after them.
    rows: Option<RowsLease<KeptHold>>,
}

/// The place of the sockets of [`AppLinks`]: the longest and most aligned of its stream and its
/// datagram socket ([`OneOf`]), which is all its links hold.
pub type AppSockets = OneOf<AppStreamSocket, AppDatagramSocket>;

/// How the links of an [`AppLinks`] are set where they lie, carried to the links a begun dial and
/// a listener make later: whether each is waited on by its owner ([`AppLinks::waited_by_owner`]).
#[derive(Debug, Clone, Copy)]
struct LinkMaking {
    owner_waits: bool,
    /// Whether each stream link reads a handshake message longer than its buffer through
    /// (`SessionLinks::read_handshakes_through`).
    #[cfg(feature = "handshake-sieve")]
    reads_through: bool,
}

impl LinkMaking {
    /// Links waited on in their loop, each stream link reading a long handshake through.
    const DEFAULT: Self = Self {
        owner_waits: false,
        #[cfg(feature = "handshake-sieve")]
        reads_through: true,
    };

    /// A stream link as the links open it, set where it lies.
    fn stream<P: PlacedSockets, C: CellFlag>(
        self,
        link: &mut StreamFlow<P, C>,
    ) -> &mut StreamFlow<P, C> {
        if self.owner_waits {
            link.wait_by_owner();
        }
        #[cfg(feature = "handshake-sieve")]
        link.read_handshakes_through(self.reads_through);
        link
    }

    /// A datagram link as the links open it, set where it lies.
    fn datagram<P: PlacedSockets, C: CellFlag>(
        self,
        link: &mut DatagramFlow<P, C>,
    ) -> &mut DatagramFlow<P, C> {
        if self.owner_waits {
            link.wait_by_owner();
        }
        link
    }

    /// The datagram link over `socket` to `peer`, placed through `cells`.
    /// Every datagram link these links dial, finish dialling or accept is placed here: out of
    /// line, since the placement and the driver it builds were a copy at each of the three.
    #[inline(never)]
    fn place_datagram<N: CountKind, P: PlacedSockets>(
        self,
        cells: &N::Cells,
        socket: AppDatagramSocket,
        peer: SocketAddr,
        rx: RxOf<N>,
        tx: TxOf<N>,
    ) -> Result<OpenedLink<AppPump<N>, N>, LinkOpenError>
    where
        N::Flag: HoldsSocket<AppDatagramSocket>,
    {
        let link = heap_link::<BodyOf<N, P>, N>(cells, datagram_ends_fit(&socket, Some(peer)))?
            .made(|place| {
                LinkBody::datagram_in(place, |flow| {
                    self.datagram(flow.write(DatagramFlow::initiator_in(socket, peer, rx, tx)))
                })
            })?;
        Ok(owned_open_opened(link))
    }

    /// The stream link over `stream`, placed as [`Self::place_datagram`] places a datagram link,
    /// for the same three callers.
    #[inline(never)]
    fn place_stream<N: CountKind, P: PlacedSockets>(
        self,
        cells: &N::Cells,
        stream: AppStreamSocket,
        rx: RxOf<N>,
        tx: TxOf<N>,
    ) -> Result<OpenedLink<AppPump<N>, N>, LinkOpenError>
    where
        N::Flag: HoldsSocket<AppStreamSocket>,
    {
        let link =
            heap_link::<BodyOf<N, P>, N>(cells, stream_ends_fit(&stream))?.made(|place| {
                LinkBody::stream_in(place, |flow| {
                    self.stream(StreamFlow::over_in(flow, stream, rx, tx))
                })
            })?;
        Ok(owned_open_opened(link))
    }
}

impl AppLinks {
    /// Links over `transport`, as the session whose bound it carries opens them.
    pub fn new(transport: SessionTransport) -> Self {
        let waits = AppWaits::new(Arc::clone(&transport.transport));
        Self {
            dial: AppStreamDial {
                transport: transport.clone(),
                waits: waits.clone(),
                open_bound: None,
            },
            transport,
            waits,
            datagram_rx: UDP_RX_CAPACITY,
            open_bound: None,
            lent: None,
            making: LinkMaking::DEFAULT,
            cells: None,
            group_rx: None,
            joined: JoinedPorts::default(),
            place: PhantomData,
            rows: None,
        }
    }
}

impl<N: CountKind, P> AppLinks<N, P> {
    /// The same links, for sessions that count the handles on a link as `M` does: asked before a
    /// session is opened over them, which is when it lends them its cells.
    pub fn counted_by<M: CountKind>(self) -> AppLinks<M, P> {
        debug_assert!(
            self.cells.table().is_none()
                && self.lent.tables().is_none()
                && self.group_rx.table().is_none(),
            "cells and buffers are lent after the links are made"
        );
        AppLinks {
            transport: self.transport,
            waits: self.waits,
            dial: self.dial,
            datagram_rx: self.datagram_rx,
            open_bound: self.open_bound,
            lent: Default::default(),
            making: self.making,
            cells: Default::default(),
            group_rx: Default::default(),
            joined: self.joined,
            place: PhantomData,
            rows: self.rows,
        }
    }

    /// The same links, holding their sockets in the place `Q` a composer states for these links and
    /// others beside them, so the drivers of all are one body
    /// ([`IpLinks::placed_in`](crate::ip_stack::IpLinks::placed_in) states the same of a host's).
    /// A place that does not hold both sockets of these links is refused at compile time.
    pub fn placed_in<Q>(self) -> AppLinks<N, Q> {
        const {
            assert!(
                ErasedSocket::<Q>::fits::<AppSockets>(),
                "the place holds both sockets of the program's links"
            );
        }
        AppLinks {
            transport: self.transport,
            waits: self.waits,
            dial: self.dial,
            datagram_rx: self.datagram_rx,
            open_bound: self.open_bound,
            lent: self.lent,
            making: self.making,
            cells: self.cells,
            group_rx: self.group_rx,
            joined: self.joined,
            place: PhantomData,
            rows: self.rows,
        }
    }

    /// Make links over `transport` where they lie, at `at`, set as `making` says: the links
    /// [`AppLinks::new`] then [`Self::counted_by`], [`Self::placed_in`],
    /// [`Self::with_rx_capacity`], [`Self::waited_by_owner`] and [`Self::with_open_bound`] make,
    /// each field written once where it stays, so the links are never a value on the stack of what
    /// makes them, however many groups' ports they hold room for. A place that does not hold both
    /// sockets of these links is refused at compile time.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it.
    pub unsafe fn make_in(at: NonNull<Self>, transport: SessionTransport, making: AppMaking) {
        const {
            assert!(
                ErasedSocket::<P>::fits::<AppSockets>(),
                "the place holds both sockets of the program's links"
            );
        }
        let AppMaking {
            rx_capacity,
            owner_waits,
            open_bound,
        } = making;
        let mut waits = AppWaits::new(Arc::clone(&transport.transport));
        // The links' every bounded wait counts on the clock the bound sleeps on: a session has one.
        if let Some(bound) = &open_bound {
            waits.wake.count_on(bound);
        }
        // Every field named, so a field added to the links and not written here does not compile.
        let _every_field = |links: &Self| {
            let Self {
                transport: _,
                waits: _,
                dial: _,
                datagram_rx: _,
                open_bound: _,
                lent: _,
                making: _,
                cells: _,
                group_rx: _,
                joined: _,
                place: _,
                rows: _,
            } = links;
        };
        let mut link_making = LinkMaking::DEFAULT;
        link_making.owner_waits = owner_waits;
        let at = at.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it.
        unsafe {
            addr_of_mut!((*at).dial).write(AppStreamDial {
                transport: transport.clone(),
                waits: waits.clone(),
                open_bound: open_bound.as_ref().map(Arc::clone),
            });
            addr_of_mut!((*at).transport).write(transport);
            addr_of_mut!((*at).waits).write(waits);
            addr_of_mut!((*at).datagram_rx).write(rx_capacity.clamp(1, DEFAULT_LINK_MTU));
            addr_of_mut!((*at).open_bound).write(open_bound);
            addr_of_mut!((*at).lent).write(Default::default());
            addr_of_mut!((*at).making).write(link_making);
            addr_of_mut!((*at).cells).write(Default::default());
            addr_of_mut!((*at).group_rx).write(Default::default());
            addr_of_mut!((*at).joined).write(JoinedPorts::default());
            addr_of_mut!((*at).place).write(PhantomData);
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
        self.making.owner_waits = true;
        self
    }

    /// Links whose datagram links receive into buffers of `bytes` each, as
    /// [`IpLinks::with_rx_capacity`](crate::ip_stack::IpLinks::with_rx_capacity) states it.
    #[must_use]
    pub fn with_rx_capacity(mut self, bytes: usize) -> Self {
        self.datagram_rx = bytes.clamp(1, DEFAULT_LINK_MTU);
        self
    }

    /// Links whose opens wait for the program to report a link up for `OPEN_WAIT_MS` of the
    /// session's clock, which `bound` sleeps on, in place of the wall clock's: the clock of a
    /// session timed by a time base the program supplies. Every open of the links, its stream
    /// dial's among them, arms that one sleep, and every other bounded wait of theirs counts on
    /// that clock and reads no other.
    #[must_use]
    pub fn with_open_bound(mut self, bound: OpenBound) -> Self {
        // The links' every other bounded wait counts on the same clock: a session has one.
        self.waits.wake.count_on(&bound);
        self.dial.waits = self.waits.clone();
        self.dial.open_bound = Some(Arc::clone(&bound));
        self.open_bound = Some(bound);
        self
    }
}

impl<N: CountKind, P: PlacedSockets> SessionLinks<N> for AppLinks<N, P>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    type Pump = AppPump<N>;

    type Dial = AppDial<N, P>;

    // A group the program joins over its transport, held as this engine's own type.
    type Group = AppGroupTransport;

    // A port the program listens on, held by value in the row the session keeps it in.
    type Listener = AppListener<N, P>;

    type Waits = AppWaits;

    fn waits(&self) -> AppWaits {
        self.waits.clone()
    }

    // Every stream link these links open from now on, and every one a listener opened after this
    // takes, carries it (`LinkMaking`).
    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        self.making.reads_through = through;
    }

    fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        // A datagram port that takes whoever sends first is a socket of the system's; the
        // program's transport accepts streams and datagram sources on listeners
        // (`open_listener`).
        Err(LinkOpenError::Unsupported)
    }

    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        // The buffers are claimed before the program is asked for a link, so a session whose
        // tables are full asks it for none.
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        match ip.proto {
            LinkProto::Udp => {
                let (rx, tx) = self.lent.buffers(self.datagram_rx, 0, 0)?;
                let socket = AppDatagramSocket::dial_bounded(
                    &self.transport,
                    &self.waits,
                    ip.at,
                    self.open_bound.as_ref(),
                )?;
                self.making
                    .place_datagram::<N, P>(&self.cells, socket, ip.at, rx, tx)
            }
            LinkProto::Tcp => {
                let (rx, tx) = self.lent.buffers(STREAM_RX_CAPACITY, 0, 0)?;
                let stream = self.dial.dial(ip.at)?;
                self.making
                    .place_stream::<N, P>(&self.cells, stream, rx, tx)
            }
            LinkProto::Tls => Err(LinkOpenError::Unsupported),
        }
    }

    /// The program is asked for the link and the dial returned before it reports the link up
    /// (`PendingAppLink`), so an open the program finishes late does not hold whoever holds the
    /// session: the engine asks between its steps and gives the open up at its own open deadline,
    /// on the session's clock, in place of the `OPEN_WAIT_MS` a waiting open is held to. The
    /// buffers are claimed before the program is asked, as a waiting open's are, and go back with
    /// an open that is refused or given up.
    fn begin_initiator(&self, to: Locator) -> Result<Self::Dial, LinkOpenError> {
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        let (kind, rx, datagram) = match ip.proto {
            LinkProto::Udp => (AppLinkKind::Datagram, self.datagram_rx, true),
            LinkProto::Tcp => (AppLinkKind::StreamDial, STREAM_RX_CAPACITY, false),
            LinkProto::Tls => return Err(LinkOpenError::Unsupported),
        };
        let text = to.text();
        let locator = handed_text(kind, &text)?;
        let buffers = self.lent.buffers(rx, 0, 0)?;
        let held = begin_link(&self.transport, &self.waits, kind, locator)?;
        Ok(AppDial(AppDialing::Pending(PendingAppLink {
            held: Some(held),
            buffers: Some(buffers),
            to: ip.at,
            datagram,
            making: self.making,
            cells: self.cells,
            place: PhantomData,
        })))
    }

    fn open_listener(&self, at: Locator) -> Result<AppListener<N, P>, LinkOpenError> {
        let Some(ip) = at.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        let port = match ip.proto {
            LinkProto::Tcp => AppPortListener::Stream(AppLinkListener {
                listener: self.dial.port(ip.at)?,
                lent: self.lent,
                making: self.making,
                cells: self.cells,
                place: PhantomData::<fn() -> P>,
            }),
            LinkProto::Udp => {
                let text = Locator::udp(ip.at).text();
                let port = open_port(
                    &self.transport,
                    &self.waits,
                    AppLinkKind::DatagramListen,
                    handed_text(AppLinkKind::DatagramListen, &text)?,
                    self.open_bound.as_ref(),
                )?;
                AppPortListener::Datagram(AppDatagramListener {
                    port,
                    at: ip.at,
                    datagram_rx: self.datagram_rx,
                    lent: self.lent,
                    making: self.making,
                    cells: self.cells,
                    place: PhantomData::<fn() -> P>,
                })
            }
            LinkProto::Tls => return Err(LinkOpenError::Unsupported),
        };
        Ok(AppListener(port))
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
        self.dial.transport.rows = self.transport.rows;
    }

    /// The cell of these links, a datagram link's and a stream link's alike: the body both are.
    const LINK_CELL_BYTES: usize = CellRc::<BodyOf<N, P>>::cell_bytes();

    /// Every link opened from now on, and every one a listener opened after this takes, is placed
    /// through `cells`.
    fn lend_cells(&mut self, cells: N::Cells) {
        self.cells = cells;
    }

    /// Every group the links join from now on takes its receive buffer through `groups`.
    fn lend_groups(&mut self, groups: N::Groups) {
        self.group_rx = groups;
    }

    // The table hands each group link the datagrams sent to its group alone where the program
    // hands each group datagram's destination (`AppLinkTable::received_meta`).
    fn tells_groups_apart(&self) -> bool {
        self.transport
            .transport
            .datagram_facts()
            .contains(DatagramFacts::DESTINATION)
    }

    // A group the program joins names the interface it is joined on, as a listen on a group's
    // address that names none is a datagram listen (`kind_for_locator`).
    fn open_group(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
    ) -> Result<GroupHalves<AppGroupTransport>, LinkOpenError> {
        let Some(udp) = group.udp().filter(|udp| udp.iface().is_some()) else {
            return Err(LinkOpenError::Unsupported);
        };
        // The program's stack owns the group's sockets: a loopback the session states of the
        // group is a choice no call of the transport carries, so the group is not joined without it.
        if options.loopback.is_some() {
            return Err(LinkOpenError::Unsupported);
        }
        // A destination tells apart groups that share a port, but not one group joined on two
        // interfaces: that takes the interface each datagram arrived on as well.
        let facts = self.transport.transport.datagram_facts();
        if facts.contains(DatagramFacts::DESTINATION)
            && !facts.contains(DatagramFacts::INTERFACE)
            && self.joined.joined_on_another_interface(udp)
        {
            return Err(LinkOpenError::GroupPortShared);
        }
        let first = self
            .joined
            .port_of(udp, self.tells_groups_apart())?
            .is_none();
        // A session that lent a table of group buffers gives the group one of them, and a group
        // that finds every one held is not joined; one that sized them has the group make its own
        // of that length; given none, the group makes its own of the widest datagram.
        let rx = self.group_rx.buffer()?;
        let joined = AppGroupTransport::join_bounded(
            &self.transport,
            &self.waits,
            endpoint,
            self.open_bound.as_ref(),
            rx,
        )?;
        // The port as named: one the program gives a group named on port 0 is not told here.
        if first {
            self.joined.keep(udp, udp.group().port());
        }
        Ok(joined)
    }
}

/// A `udp/` listener of [`AppLinks`]: each source the program accepts on it is a datagram link.
struct AppDatagramListener<N: CountKind, P> {
    port: Port,
    at: SocketAddr,
    /// The receive buffer each accepted link reads into, as [`AppLinks::with_rx_capacity`] set it.
    datagram_rx: usize,
    /// Where each accepted link's buffers are taken, as its links' are ([`AppLinks`]).
    lent: N::Buffers,
    /// How each accepted link is set where it lies, as its links' are.
    making: LinkMaking,
    /// Where each accepted link is placed, as its links' are.
    cells: N::Cells,
    /// The place each accepted link holds its socket in, as its links' do.
    place: PhantomData<fn() -> P>,
}

impl<N: CountKind, P: PlacedSockets> LinkListener<AppPump<N>, N> for AppDatagramListener<N, P>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    fn local(&self) -> Locator {
        Locator::udp(self.at)
    }

    fn accept(&self) -> Result<Option<OpenedLink<AppPump<N>, N>>, LinkOpenError> {
        let held = &self.port.held;
        let next = held.transport.with(|table| {
            table.next_accepted(held.handle, None, |handle, remote| {
                (handle, socket_of(remote))
            })
        });
        let socket = match next {
            AcceptRead::Accepted((handle, peer)) => {
                AppDatagramSocket::accepted(&held.transport, &held.waits, handle, peer)
            }
            AcceptRead::Empty => return Ok(None),
            AcceptRead::End => return Err(LinkOpenError::Unsupported),
        };
        // The program told this source apart from the others, so the link's remote end is known
        // from the start, as a dialled link's is; the session over it still runs as the acceptor.
        let peer = socket.peer;
        // Claimed once the source is taken, as an IP listener claims: one the session's tables
        // have no buffers left for is let go of, not left waiting.
        let (rx, tx) = self.lent.buffers(self.datagram_rx, 0, 0)?;
        self.making
            .place_datagram::<N, P>(&self.cells, socket, peer, rx, tx)
            .map(Some)
    }

    // Ready when the program has accepted a source on the listener, which wakes it.
    #[cfg(any(unix, windows))]
    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::AppLink(self.port.held.handle))
    }

    fn asked_when_ready(&self) -> bool {
        self.port.asked_when_ready()
    }

    fn opening(&self) -> PortOpen {
        self.port.opening()
    }
}

/// A `tcp/` listener of [`AppLinks`]: each stream the program accepts is a link.
struct AppLinkListener<N: CountKind, P> {
    listener: AppStreamListener,
    /// Where each accepted link's buffers are taken, as its links' are ([`AppLinks`]).
    lent: N::Buffers,
    /// How each accepted link is set where it lies, as its links' are.
    making: LinkMaking,
    /// Where each accepted link is placed, as its links' are.
    cells: N::Cells,
    /// The place each accepted link holds its socket in, as its links' do.
    place: PhantomData<fn() -> P>,
}

impl<N: CountKind, P: PlacedSockets> LinkListener<AppPump<N>, N> for AppLinkListener<N, P>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    fn local(&self) -> Locator {
        Locator::tcp(self.listener.local())
    }

    fn accept(&self) -> Result<Option<OpenedLink<AppPump<N>, N>>, LinkOpenError> {
        let Some(stream) = self.listener.accept()? else {
            return Ok(None);
        };
        let (rx, tx) = self.lent.buffers(STREAM_RX_CAPACITY, 0, 0)?;
        self.making
            .place_stream::<N, P>(&self.cells, stream, rx, tx)
            .map(Some)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.listener.input_wait()
    }

    fn asked_when_ready(&self) -> bool {
        self.listener.port.asked_when_ready()
    }

    fn opening(&self) -> PortOpen {
        self.listener.port.opening()
    }
}

/// A port [`AppLinks`] listens on, a `tcp/` or a `udp/` one as its locator named: one type for
/// both, so the session holds it by value in the row it keeps the port in and a port listened on
/// after the open takes nothing of the heap.
pub struct AppListener<N: CountKind, P>(AppPortListener<N, P>);

/// The variants of an [`AppListener`].
enum AppPortListener<N: CountKind, P> {
    /// A `tcp/` port, whose links are the streams the program accepts.
    Stream(AppLinkListener<N, P>),
    /// A `udp/` port, whose links are the sources the program tells apart.
    Datagram(AppDatagramListener<N, P>),
}

/// Every call of an [`AppListener`], answered by the variant it is.
macro_rules! on_app_port {
    ($self:ident, $port:ident => $body:expr) => {
        match &$self.0 {
            AppPortListener::Stream($port) => $body,
            AppPortListener::Datagram($port) => $body,
        }
    };
}

impl<N: CountKind, P: PlacedSockets> LinkListener<AppPump<N>, N> for AppListener<N, P>
where
    N::Flag: HoldsSocket<AppDatagramSocket> + HoldsSocket<AppStreamSocket>,
{
    fn local(&self) -> Locator {
        on_app_port!(self, port => port.local())
    }

    fn accept(&self) -> Result<Option<OpenedLink<AppPump<N>, N>>, LinkOpenError> {
        on_app_port!(self, port => port.accept())
    }

    fn input_wait(&self) -> Option<WaitOn> {
        on_app_port!(self, port => port.input_wait())
    }

    fn asked_when_ready(&self) -> bool {
        on_app_port!(self, port => port.asked_when_ready())
    }

    fn accept_may_start_work(&self) -> bool {
        on_app_port!(self, port => port.accept_may_start_work())
    }

    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        on_app_port!(self, port => port.waits_for_room())
    }

    fn wake_on_progress(&self, waker: &core::task::Waker) {
        on_app_port!(self, port => port.wake_on_progress(waker));
    }

    #[cfg(feature = "quic")]
    fn step_due_ms(&self) -> Option<u64> {
        on_app_port!(self, port => port.step_due_ms())
    }

    fn opening(&self) -> PortOpen {
        on_app_port!(self, port => port.opening())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use alloc::boxed::Box;
    use alloc::vec::Vec;

    /// The program is handed a locator's own text, written in place, and one longer than the
    /// bound names no link, a refusal no retry changes. The CONTROL is the widest IPv6 dial against
    /// a bound that holds it, handed as zenoh writes it. Turned red by a bound read a byte short
    /// (the control refused) or not read at all (the short bound accepted).
    #[test]
    fn a_locator_past_the_bound_names_no_link_for_good() {
        use alloc::string::ToString;
        use core::net::{Ipv6Addr, SocketAddrV6};
        let widest = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(
                0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
            ),
            u16::MAX,
            0,
            u32::MAX,
        ));
        for locator in [
            Locator::tcp(widest),
            Locator::udp(SocketAddr::from(([192, 0, 2, 1], 7447))),
        ] {
            let text = locator.text();
            let written = locator.to_string();
            assert_eq!(
                handed_within(written.len(), &text),
                Ok(written.as_str()),
                "CONTROL: {written} within its own length"
            );
            assert_eq!(
                handed_within(written.len() - 1, &text),
                Err(LinkOpenError::Unsupported),
                "{written} a byte past the bound"
            );
        }
        let ipv4 = Locator::tcp(SocketAddr::from(([192, 0, 2, 1], 7447))).text();
        assert_eq!(
            handed_text(AppLinkKind::StreamDial, &ipv4),
            Ok("tcp/192.0.2.1:7447")
        );
    }

    /// The group `endpoint` names, read as the transport reads it before it asks the links.
    fn group_of(endpoint: &str) -> GroupLocator {
        wz_session_core::group_locator::parse_group_locator(endpoint).expect("a group endpoint")
    }

    /// What `link` holds for the program, read through the offer a writer makes, with nothing
    /// taken: the front run, which is all of it while it has not wrapped.
    fn held(transport: &AppTransport, link: LinkHandle) -> Vec<u8> {
        let mut seen = Vec::new();
        let _ = transport.offer_remainder(link, |bytes| {
            seen = bytes.to_vec();
            0
        });
        seen
    }
    use alloc::string::String;
    use alloc::vec;
    use std::sync::Mutex;
    use wz_session_core::app_link_table::{AppLinkTable, ProgramEvent, ProgramOpen, ProgramSend};
    use wz_session_core::app_transport::{AppPort, LockedCall, TableLock};

    /// The table's lock, the host's: what the program's thread and a waiting one take it in turn
    /// by, which a test of the two under the model checker is searched over.
    struct HostLock(wz_host_sync::Mutex<AppLinkTable>);

    impl HostLock {
        fn new() -> Self {
            Self(wz_host_sync::Mutex::new(AppLinkTable::new()))
        }
    }

    impl TableLock for HostLock {
        fn lock_with(&self, f: &mut dyn FnMut(&mut AppLinkTable) -> LockedCall) -> LockedCall {
            f(&mut self.0.lock())
        }
    }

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

    impl AppPort for Port {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            self.0
                .opens
                .lock()
                .unwrap()
                .push((link, kind, String::from(locator)));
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
            self.0.closes.lock().unwrap().push(link);
        }
    }

    fn transport() -> (Arc<Script>, Arc<AppTransport>) {
        let script = Arc::new(Script::default());
        let transport = Arc::new(AppTransport::new(
            Box::new(HostLock::new()),
            Box::new(Port(Arc::clone(&script))),
        ));
        (script, transport)
    }

    /// `transport` as a session whose links queue at most `bound` bytes opens links over it.
    fn session(transport: &Arc<AppTransport>, bound: usize) -> SessionTransport {
        SessionTransport {
            transport: Arc::clone(transport),
            queue: wz_session_core::limit_binding::Quota::at_most(bound),
            rows: None,
        }
    }

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9)), 7447);

    #[test]
    fn a_dial_opens_a_stream_through_the_program_named_by_its_locator() {
        let (script, transport) = transport();
        let stream = AppStreamDial {
            transport: session(&transport, 64),
            waits: AppWaits::new(Arc::clone(&transport)),
            open_bound: None,
        }
        .dial(PEER)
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

    #[test]
    fn what_the_program_does_not_take_is_held_and_leaves_in_order_once_writable() {
        let (script, transport) = transport();
        *script.answers.lock().unwrap() = vec![ProgramSend::Wrote(2), ProgramSend::WouldBlock];
        let stream = AppStreamDial {
            transport: session(&transport, 64),
            waits: AppWaits::new(Arc::clone(&transport)),
            open_bound: None,
        }
        .dial(PEER)
        .unwrap();
        // The seam takes every byte: two leave, the rest is held.
        assert_eq!(stream.write(b"abcdef"), Ok(6), "held, not failed");
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"ab");
        assert_eq!(held(&transport, stream.held.handle), b"cdef");
        // A later send queues behind the remainder rather than overtaking it.
        assert_eq!(stream.write(b"gh"), Ok(2));
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"ab");
        transport
            .event(stream.held.handle, ProgramEvent::Writable)
            .unwrap();
        // The next turn of the loop offers it again.
        let mut buf = [0u8; 4];
        assert_eq!(stream.try_read(&mut buf), Ok(None));
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcdefgh");
        assert!(!transport.with(|table| table.holds_remainder(stream.held.handle)));
    }

    /// A program that takes part of what it is offered is offered the rest at once, from where it
    /// stopped, until it has taken all of it: nothing is held for it, as nothing it does would
    /// announce that it takes more. Turned red by a send that holds the rest after a part taken.
    #[test]
    fn a_part_taken_is_followed_by_the_rest_at_once() {
        let (script, transport) = transport();
        *script.answers.lock().unwrap() = vec![ProgramSend::Wrote(2), ProgramSend::Wrote(1)];
        let stream = AppStreamDial {
            transport: session(&transport, 64),
            waits: AppWaits::new(Arc::clone(&transport)),
            open_bound: None,
        }
        .dial(PEER)
        .unwrap();
        assert_eq!(stream.write(b"abcdef"), Ok(6));
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcdef");
        assert!(
            !transport.with(|table| table.holds_remainder(stream.held.handle)),
            "nothing is held for a program that takes bytes"
        );
    }

    /// What is held across a would-block is offered on, once the program is writable, through
    /// every part it takes, in one turn of the link's loop. The CONTROL is the turn before the
    /// writable, which offers nothing. Turned red by a flush that stops at the first part taken.
    #[test]
    fn a_held_remainder_is_offered_on_through_every_part_the_program_takes() {
        let (script, transport) = transport();
        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        let stream = AppStreamDial {
            transport: session(&transport, 64),
            waits: AppWaits::new(Arc::clone(&transport)),
            open_bound: None,
        }
        .dial(PEER)
        .unwrap();
        assert_eq!(stream.write(b"abcdef"), Ok(6), "held, not failed");
        let mut buf = [0u8; 4];
        assert_eq!(stream.try_read(&mut buf), Ok(None));
        assert!(
            script.sent.lock().unwrap().is_empty(),
            "CONTROL: a program that would block is offered nothing"
        );
        *script.answers.lock().unwrap() = vec![ProgramSend::Wrote(1), ProgramSend::Wrote(2)];
        transport
            .event(stream.held.handle, ProgramEvent::Writable)
            .unwrap();
        assert_eq!(stream.try_read(&mut buf), Ok(None));
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcdef");
        assert!(!transport.with(|table| table.holds_remainder(stream.held.handle)));
    }

    /// A stream whose program would block has room for the next frame while what it holds leaves
    /// room for one within the link's bound: the frame is held behind the rest and leaves in order
    /// once the program is writable. The CONTROL is a link whose bound holds no whole frame, which
    /// has no room while it holds anything. Turned red by a room that reads the program's
    /// would-block as a full stream.
    #[test]
    fn a_stream_whose_program_would_block_has_room_while_its_remainder_leaves_a_frame() {
        let (small_script, small_over) = transport();
        *small_script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        let small = AppStreamDial {
            transport: session(&small_over, 64),
            waits: AppWaits::new(Arc::clone(&small_over)),
            open_bound: None,
        }
        .dial(PEER)
        .unwrap();
        assert_eq!(small.write(b"abc"), Ok(3), "held, not failed");
        assert_eq!(
            small.wait_writable(0),
            (false, 0),
            "CONTROL: a bound below a frame has no room behind what is held"
        );

        let (script, over) = transport();
        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        let stream = AppStreamDial {
            transport: session(&over, 2 * wz_session_core::app_link_table::STREAM_FRAME_MAX),
            waits: AppWaits::new(Arc::clone(&over)),
            open_bound: None,
        }
        .dial(PEER)
        .unwrap();
        assert_eq!(stream.write(b"abc"), Ok(3), "held, not failed");
        assert_eq!(
            stream.wait_writable(0),
            (true, 0),
            "room for a frame behind what is held"
        );
        assert_eq!(stream.write(b"def"), Ok(3));
        assert!(
            script.sent.lock().unwrap().is_empty(),
            "nothing is offered to a program that would block"
        );
        over.event(stream.held.handle, ProgramEvent::Writable)
            .unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(stream.try_read(&mut buf), Ok(None));
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcdef");
    }

    /// A stream told the frame of its session's batch has room for one behind what it holds while
    /// its bound leaves room for it, where the largest frame a stream carries finds none, and a
    /// sender that waits for room from outside the link's loop finds the same room. The CONTROL
    /// is the stream before it is told, under the same bound and with the same bytes held, which
    /// has none either way. Turned red by a room asked for the largest frame after the link told
    /// its own, or a wait from outside that asks for an empty remainder.
    #[test]
    fn a_stream_has_room_for_a_frame_of_the_batch_its_link_states() {
        const BATCH: usize = 1024;
        let (script, over) = transport();
        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        let waits = AppWaits::new(Arc::clone(&over));
        let stream = AppStreamDial {
            transport: session(&over, 4 * BATCH),
            waits: waits.clone(),
            open_bound: None,
        }
        .dial(PEER)
        .unwrap();
        let outside = WaitOn::AppLink(stream.held.handle);
        assert_eq!(stream.write(&[0x5a; BATCH]), Ok(BATCH), "held, not failed");
        assert_eq!(
            stream.wait_writable(0),
            (false, 0),
            "CONTROL: no room behind what is held for the largest frame"
        );
        assert!(!waits.wait_room(outside, 0), "CONTROL: nor from outside");
        stream.set_send_low_water(BATCH);
        assert_eq!(
            stream.wait_writable(0),
            (true, 0),
            "room for a frame of the batch"
        );
        assert!(waits.wait_room(outside, 0), "and from outside");
        assert_eq!(stream.write(&[0x5a; 2 * BATCH]), Ok(2 * BATCH));
        assert_eq!(
            stream.wait_writable(0),
            (true, 0),
            "three held, room for the fourth"
        );
        assert_eq!(stream.write(&[0x5a; 1]), Ok(1));
        assert_eq!(
            stream.wait_writable(0),
            (false, 0),
            "no room for a whole frame more"
        );
        assert!(!waits.wait_room(outside, 0), "nor from outside");
    }

    #[test]
    fn a_stream_reads_what_the_program_hands_in_and_ends_when_it_closes() {
        let (_script, transport) = transport();
        let stream = AppStreamDial {
            transport: session(&transport, 64),
            waits: AppWaits::new(Arc::clone(&transport)),
            open_bound: None,
        }
        .dial(PEER)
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
            Ok(Some(0)),
            "the end of the stream"
        );
    }

    /// A stream the program failed with a cause reads its bytes, then ends with the cause as its
    /// error, which the link's loss is told as; an error with no cause is a failure with no
    /// number. Turned red by an end read as the peer's close although a cause was said.
    #[test]
    fn a_stream_the_program_failed_ends_with_the_cause_it_said() {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        let (_script, transport) = transport();
        let stream = AppStreamDial {
            transport: session(&transport, 64),
            waits: AppWaits::new(Arc::clone(&transport)),
            open_bound: None,
        }
        .dial(PEER)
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
    fn told_by_read(stream: &AppStreamSocket) -> LostCause {
        let mut buf = [0u8; 8];
        match stream.try_read(&mut buf) {
            Ok(Some(0)) => LostCause::PeerClosed,
            Err(error) => AppStreamSocket::lost_cause_of(&error),
            other => panic!("the link has ended, read {other:?}"),
        }
    }

    /// Each reach of a stream that meets its end tells the cause the event that ended the link
    /// decided, whichever reach meets it first: the program's close and a send it answered closed
    /// as the peer's close, a send it failed as a failure with no number, a failure it stated as
    /// its cause, each with the write first and with the read first. The write first after the
    /// program's close is the order a session's link lost the peer's close in. Turned red by a
    /// write that tells its own failure in place of the end's cause (`Held::ended` not reached),
    /// or a read that tells the peer's close of an end that was not one.
    #[test]
    fn each_reach_of_a_stream_tells_the_cause_its_end_was_decided_by() {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        let reset = LinkCause::new(LinkCauseKind::Reset, 104);
        for (end, told) in [
            (StreamEnd::Close, LostCause::PeerClosed),
            (StreamEnd::Send(ProgramSend::Closed), LostCause::PeerClosed),
            (StreamEnd::Send(ProgramSend::Failed), LostCause::OsError(0)),
            (StreamEnd::Failed(reset), LostCause::Stated(reset)),
        ] {
            for write_first in [true, false] {
                let (script, transport) = transport();
                let stream = AppStreamDial {
                    transport: session(&transport, 64),
                    waits: AppWaits::new(Arc::clone(&transport)),
                    open_bound: None,
                }
                .dial(PEER)
                .unwrap();
                let handle = stream.held.handle;
                let order = if write_first {
                    "write first"
                } else {
                    "read first"
                };
                match end {
                    StreamEnd::Close => transport.event(handle, ProgramEvent::Closed).unwrap(),
                    StreamEnd::Failed(cause) => transport.failed(handle, cause).unwrap(),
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
                    (told_by_write(&stream), told_by_read(&stream))
                } else {
                    (told_by_read(&stream), told_by_write(&stream))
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
        let dial = |transport: &Arc<AppTransport>| {
            AppStreamDial {
                transport: session(transport, 64),
                waits: AppWaits::new(Arc::clone(transport)),
                open_bound: None,
            }
            .dial(PEER)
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
                StreamEnd::Failed(cause) => transport.failed(handle, cause).unwrap(),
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
        crossing.perform(let_go);
        drop(stream);
        assert_eq!(
            script.closes.lock().unwrap().as_slice(),
            [handle],
            "a link whose end crosses the session's close"
        );
    }

    #[test]
    fn a_datagram_goes_whole_or_is_dropped() {
        let (script, transport) = transport();
        let socket = AppDatagramSocket::dial(
            &session(&transport, 64),
            &AppWaits::new(Arc::clone(&transport)),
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

    /// A datagram the program does not take now is lost alone, which the link's driver answers as
    /// a full buffer and not as its writer's end; a send on a link the program closed is the
    /// writer's end. Turned red by a `lost_datagram` that reads every refused send alike.
    #[test]
    fn a_datagram_the_program_does_not_take_now_is_lost_and_ends_nothing() {
        let (script, transport) = transport();
        let socket = AppDatagramSocket::dial(
            &session(&transport, 64),
            &AppWaits::new(Arc::clone(&transport)),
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

    /// A datagram link the program ends reads what it queued, then ends: with the cause the
    /// program said, else as the peer's close, which is what the link's loss is told as. Turned
    /// red by an end read with no cause although one was said, or a send failure read as an end.
    #[test]
    fn a_datagram_link_the_program_ends_ends_with_the_cause_it_said() {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        let (_script, transport) = transport();
        let cause = LinkCause::new(LinkCauseKind::Unreachable, 113);
        for stated in [Some(cause), None] {
            let socket = AppDatagramSocket::dial(
                &session(&transport, 64),
                &AppWaits::new(Arc::clone(&transport)),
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
            let told = stated.map_or(LostCause::PeerClosed, LostCause::Stated);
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
        let mut group = AppGroupTransport::join(
            &session(&transport, 64),
            &AppWaits::new(Arc::clone(&transport)),
            "udp/239.7.7.7:7447#iface=lan7",
        )
        .expect("joined");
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
        let mut group = AppGroupTransport::join(
            &session(&transport, 64),
            &AppWaits::new(Arc::clone(&transport)),
            "udp/239.7.7.7:7447#iface=lan7",
        )
        .expect("joined");
        assert!(group.open());
        assert!(group.carrier_up());
        let handle = group.held.as_ref().unwrap().handle;
        group.send_to_group(b"join");
        assert_eq!(script.sent.lock().unwrap().as_slice(), b"join");
        transport
            .received(handle, b"member", Some("udp/198.51.100.20:7447"))
            .unwrap();
        let mut seen = Vec::new();
        assert!(group.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        assert_eq!(
            seen,
            [(
                b"member".to_vec(),
                SocketAddr::from(([198, 51, 100, 20], 7447))
            )]
        );
        assert!(!group.recv_with(&mut |_, _| {}));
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
        let mut group = AppGroupTransport::join(
            &session(&transport, 64),
            &AppWaits::new(Arc::clone(&transport)),
            "udp/239.7.7.7:7447#iface=lan7",
        )
        .expect("joined");
        assert!(group.keeps_input());
        let handle = group.held.as_ref().unwrap().handle;
        for bytes in [b"one".as_slice(), b"two".as_slice()] {
            transport
                .received(handle, bytes, Some("udp/198.51.100.20:7447"))
                .unwrap();
        }
        let member = SocketAddr::from(([198, 51, 100, 20], 7447));
        let mut seen = Vec::new();
        assert!(group.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        group.keep();
        assert!(group.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        assert!(group.recv_with(&mut |bytes, src| seen.push((bytes.to_vec(), src))));
        assert_eq!(
            seen,
            [
                (b"one".to_vec(), member),
                (b"one".to_vec(), member),
                (b"two".to_vec(), member)
            ],
            "the kept datagram once more, then the next, and the next is not lent twice"
        );
        assert!(!group.recv_with(&mut |_, _| {}));
        group.keep();
        group.close();
        assert!(
            !group.recv_with(&mut |_, _| {}),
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
        } = AppGroupTransport::join_bounded(
            &session(&transport, 64),
            &AppWaits::new(Arc::clone(&transport)),
            "udp/239.7.7.7:7447#iface=lan7",
            None,
            GroupBuffer::Unsized,
        )
        .expect("joined");
        let handle = group.held.as_ref().unwrap().handle;
        assert!(group.receive.is_none(), "the transport holds no receive");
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
        let waits = AppWaits::new(Arc::clone(&transport));
        let mut group = AppGroupTransport::join(
            &session(&transport, 64),
            &waits,
            "udp/239.7.7.7:7447#iface=lan7",
        )
        .expect("joined");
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

        group.close();
        assert_eq!(group.try_send_to_group(b"left"), GroupSend::Failed);
        assert!(group.wait_for_room(0));
        assert!(
            waits.wait_room(outside, 0),
            "a wait made after the leave answers at once"
        );
    }

    #[test]
    fn the_links_open_a_stream_and_a_datagram_link_and_refuse_tls() {
        let (_script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64));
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

    fn deferred() -> (Arc<Script>, Arc<AppTransport>) {
        let script = Arc::new(Script::default());
        let transport = Arc::new(AppTransport::new(
            Box::new(HostLock::new()),
            Box::new(Deferred(Arc::clone(&script))),
        ));
        (script, transport)
    }

    /// A begun dial asks the program for its link and waits for nothing: asked while the program
    /// has not reported the link up it answers nothing, however often, and once the program
    /// reports it up it answers the link, once.
    #[test]
    fn a_begun_dial_waits_for_no_open_and_is_made_once_the_program_reports_it_up() {
        let (script, transport) = deferred();
        let links = AppLinks::new(session(&transport, 64));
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
        let links = AppLinks::new(session(&transport, 64));
        let waits = AppWaits::new(Arc::clone(&transport));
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
        assert_eq!(made.answer_wait(), Some(WaitOn::AppLink(first)));
        assert_eq!(refused.answer_wait(), Some(WaitOn::AppLink(second)));
        fn names_answer<
            P: crate::session_drive::SharedPump<N>,
            N: CountKind,
            D: PendingDial<P, N>,
        >(
            _: &D,
        ) -> bool {
            D::NAMES_ANSWER
        }
        assert!(
            names_answer(&made),
            "the program's dials say they name their answers, so a read gathers them"
        );
        let woken = Arc::new(Count(std::sync::atomic::AtomicUsize::new(0)));
        let waker = core::task::Waker::from(Arc::clone(&woken));
        let answer = |handle| LinkWait::room(WaitOn::AppLink(handle));
        let wakes = || woken.0.load(std::sync::atomic::Ordering::SeqCst);
        assert!(
            !waits.ready(answer(first), Some(&waker)) && !waits.ready(answer(second), Some(&waker)),
            "CONTROL: nothing answered before the program's word"
        );
        assert_eq!(
            wakes(),
            0,
            "CONTROL: nothing woken before the program's word"
        );
        transport.event(first, ProgramEvent::Connected).unwrap();
        assert!(wakes() >= 1, "the word that the link is up wakes the wait");
        assert!(waits.ready(answer(first), None), "up: its answer is ready");
        assert!(!waits.ready(answer(second), Some(&waker)));
        let before = wakes();
        transport.event(second, ProgramEvent::Closed).unwrap();
        assert!(
            wakes() > before,
            "the word that the link is refused wakes the wait"
        );
        assert!(
            waits.ready(answer(second), None),
            "refused: its answer is ready"
        );
        assert!(matches!(made.poll(), Some(Ok(_))));
        assert!(matches!(refused.poll(), Some(Err(LinkOpenError::Refused))));
        assert_eq!(made.answer_wait(), None, "an answered dial names nothing");
        assert_eq!(
            refused.answer_wait(),
            None,
            "an answered dial names nothing"
        );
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
        let links = AppLinks::new(session(&transport, 64));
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
            Some(LostCause::PeerClosed),
            "its link ended by the peer's close"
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
        let links = AppLinks::new(session(&transport, 64));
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
        let links = AppLinks::new(session(&transport, 64));
        let listener = links.open_listener(Locator::tcp(PEER)).expect("listening");
        assert!(matches!(listener.accept(), Ok(None)));
        let listening = transport.with(|table| {
            (1..=8)
                .find(|handle| table.kind(*handle) == Some(AppLinkKind::StreamListen))
                .expect("the listener's link")
        });
        transport
            .accepted(listening, "tcp/198.51.100.3:50000")
            .unwrap();
        assert!(matches!(listener.accept(), Ok(Some(_))));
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
        let links = AppLinks::new(session(&transport, 64));
        let listener = links
            .open_listener(Locator::udp(PEER))
            .expect("a udp/ listen is carried");
        assert_eq!(listener.local(), Locator::udp(PEER));
        let (listening, locator) = datagram_listener_of(&script);
        assert_eq!(locator, "udp/192.0.2.9:7447");
        assert!(matches!(listener.accept(), Ok(None)), "no source yet");
        transport
            .accepted(listening, "udp/198.51.100.3:50000")
            .expect("a datagram listener accepts");
        let opened = listener
            .accept()
            .expect("the listener stands")
            .expect("the accepted source is a link");
        assert!(
            !wz_session_core::link::BoxedLinkDriver::batch_length_prefixed(&**opened.sink()),
            "an accepted source carries datagrams, each a batch"
        );
        assert!(matches!(listener.accept(), Ok(None)), "one link per source");
        // A listener the program closed is broken for good, and the engine lets it go.
        transport.event(listening, ProgramEvent::Closed).unwrap();
        assert!(matches!(listener.accept(), Err(LinkOpenError::Unsupported)));
    }

    /// A listener of the program's, of either kind, is asked for a link once a wait found the
    /// program's accept, which wakes the wait; on a transport bound to a drive thread, whose
    /// program hands its accepts in between steps where no wait sees them, it is asked at every
    /// step. Turned red by a listener that answers either way for both
    /// (`Port::asked_when_ready`).
    #[test]
    fn a_listener_is_asked_when_ready_unless_its_transport_is_bound_to_a_drive_thread() {
        let (_script, transport) = bindable();
        let links = AppLinks::new(session(&transport, 64));
        let stream = links.open_listener(Locator::tcp(PEER)).expect("listening");
        let datagram = links
            .open_listener(Locator::udp(PEER))
            .expect("a udp/ listen is carried");
        assert!(
            stream.asked_when_ready(),
            "a stream listener, its accept waited for"
        );
        assert!(datagram.asked_when_ready(), "a datagram listener, likewise");
        let word = transport.bind_drive().expect("the test's thread binds");
        assert!(
            !stream.asked_when_ready(),
            "a bound transport's stream listener is asked at every step"
        );
        assert!(
            !datagram.asked_when_ready(),
            "and so is its datagram listener"
        );
        transport.release_drive(word);
    }

    #[test]
    fn an_accepted_source_reads_every_datagram_as_its_own() {
        let (script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64));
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
        let socket = AppDatagramSocket::accepted(&transport, &wait::Waits::new(), handle, peer);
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
        let dialled = AppDatagramSocket::dial(
            &session(&transport, 64),
            &AppWaits::new(Arc::clone(&transport)),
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

    /// A group joined over a buffer the session lent reads each datagram into it, where it lies
    /// until the next receive, drops and counts one longer than the buffer instead of reading it
    /// cut, reads the next in its place, and gives the buffer back once as it is left. The
    /// CONTROL is a group over its own buffer, which holds the longer datagram whole and gives
    /// nothing back.
    #[test]
    fn a_group_over_a_lent_buffer_reads_into_it_and_drops_what_it_cannot_hold() {
        use wz_session_core::byte_cells::{ByteCells, ByteSource};

        static CELLS: ByteCells<8, 1> = ByteCells::new();
        let member = SocketAddr::from(([198, 51, 100, 20], 7447));
        let (_script, transport) = transport();
        let waits = AppWaits::new(Arc::clone(&transport));
        let join = |rx| {
            AppGroupTransport::join_bounded(
                &session(&transport, 64),
                &waits,
                "udp/239.7.7.7:7447#iface=lan7",
                None,
                rx,
            )
            .map(AppGroupTransport::whole)
            .expect("joined")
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
        assert_eq!(own.oversized(), 0);
        assert!(!own.lends_until_next_receive());
        own.close();
        assert!(
            own.give_back_rx().is_none(),
            "CONTROL: its own buffer stays"
        );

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
        assert_eq!(lent.oversized(), 1, "the dropped datagram is counted");
        assert!(!lent.recv_with(&mut |_, _| {}));
        lent.close();
        let back = lent.give_back_rx().expect("the lent buffer");
        assert!(lent.give_back_rx().is_none(), "given back once");
        assert_eq!(CELLS.in_use(), 1, "the session holds it until it lets go");
        drop(back);
        assert_eq!(CELLS.in_use(), 0);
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
        let bytes = Arena::byte_cells_bytes(group_len, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every buffer claimed from it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let groups = arena
            .lend_byte_cells(group_len, 1)
            .expect("the group table");

        let (script, transport) = transport();
        let mut links = AppLinks::new(session(&transport, 64));
        links.lend_groups(Some(groups));
        let group = group_of(GROUP);
        let mut first = links
            .open_group(
                GROUP,
                &group,
                crate::group_transport::GroupOptions::default(),
            )
            .expect("a group in the table's buffer");
        assert!(first.receive.lends_until_next_receive());
        assert_eq!(groups.in_use(), 1, "the group took the table's buffer");
        assert!(
            matches!(
                links.open_group(
                    GROUP,
                    &group,
                    crate::group_transport::GroupOptions::default()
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
        drop(first.receive.give_back_rx().expect("the lent buffer"));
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
            let links = AppLinks::new(session(&transport, 64));
            let apart = links.tells_groups_apart();
            let _first = links
                .open_group(FIRST, &group_of(FIRST), GroupOptions::default())
                .expect("the first group");
            let second = links
                .open_group(second, &group_of(second), GroupOptions::default())
                .map(drop);
            (apart, second)
        };
        let beside = "udp/239.7.7.2:7447#iface=lan7";
        let other_iface = "udp/239.7.7.1:7447#iface=lan8";
        let own_port = "udp/239.7.7.3:7448#iface=lan7";
        let shared = Err(LinkOpenError::GroupPortShared);
        assert_eq!(join(0, beside), (false, shared));
        assert_eq!(join(1, beside), (true, Ok(())));
        assert_eq!(
            join(1, other_iface),
            (true, shared),
            "the interface is not told"
        );
        assert_eq!(join(3, other_iface), (true, Ok(())));
        assert_eq!(
            join(0, own_port),
            (false, Ok(())),
            "CONTROL: a port of its own"
        );
    }

    #[test]
    fn the_links_join_a_group_through_the_program_and_refuse_what_names_none() {
        let (script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64));
        // A group that names no interface is a datagram listen on the group's address, not a
        // group the program joins: refused, with nothing asked of the program.
        let unpinned = "udp/239.7.7.7:7447";
        assert!(matches!(
            links.open_group(
                unpinned,
                &group_of(unpinned),
                crate::group_transport::GroupOptions::default()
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
            links.open_group(pinned, &group_of(pinned), stated),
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

    /// A sleep of a clock the test moves, in the one place every open of its links arms it: it
    /// ends once the test says the clock passed it, and wakes whoever waits on it then. It counts
    /// how often it was armed, for how long the last time, and how often it was let go of.
    #[cfg(any(unix, windows))]
    #[derive(Default)]
    struct Until {
        passed: std::sync::atomic::AtomicBool,
        waker: wz_host_sync::Mutex<Option<core::task::Waker>>,
        arms: std::sync::atomic::AtomicUsize,
        armed_ms: std::sync::atomic::AtomicU64,
        disarms: std::sync::atomic::AtomicUsize,
        /// The clock's reading, which only the test moves ([`Until::move_to`]).
        now_ns: std::sync::atomic::AtomicU64,
        /// How often the clock was read.
        reads: std::sync::atomic::AtomicUsize,
        /// The waker every move of the clock wakes ([`OpenSleep::watch_moves`]).
        moves: wz_host_sync::Mutex<Option<core::task::Waker>>,
    }

    #[cfg(any(unix, windows))]
    impl Until {
        /// The test's clock reads `ns` from now on, and the waker its moves wake is woken.
        fn move_to(&self, ns: u64) {
            self.now_ns.store(ns, std::sync::atomic::Ordering::SeqCst);
            self.wake_moves();
        }

        /// The waker the clock's moves wake is woken, the clock left where it stands.
        fn wake_moves(&self) {
            let waker = self.moves.lock().clone();
            if let Some(waker) = waker {
                waker.wake();
            }
        }

        /// The test's clock passes the sleep, and whoever waits on it is woken.
        fn pass(&self) {
            self.passed.store(true, std::sync::atomic::Ordering::SeqCst);
            let waker = self.waker.lock().take();
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }

    #[cfg(any(unix, windows))]
    impl OpenSleep for Until {
        fn arm(&self, ms: u64) {
            self.arms.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.armed_ms.store(ms, std::sync::atomic::Ordering::SeqCst);
        }

        fn poll_armed(&self, cx: &mut core::task::Context<'_>) -> core::task::Poll<()> {
            let passed = || self.passed.load(std::sync::atomic::Ordering::SeqCst);
            if passed() {
                return core::task::Poll::Ready(());
            }
            *self.waker.lock() = Some(cx.waker().clone());
            if passed() {
                core::task::Poll::Ready(())
            } else {
                core::task::Poll::Pending
            }
        }

        fn disarm(&self) {
            self.disarms
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            *self.waker.lock() = None;
        }

        fn now_ns(&self) -> u64 {
            self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.now_ns.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn watch_moves(&self, waker: core::task::Waker) {
            *self.moves.lock() = Some(waker);
        }
    }

    /// A wait of no time on links counted on the session's clock is a look: what it waits for is
    /// asked once and no clock is read, the session's or the host's. Turned red by a look that
    /// makes a deadline (the early return in `wait_parked::Waits::wait_while` taken away).
    #[cfg(any(unix, windows))]
    #[test]
    fn a_look_reads_no_clock() {
        let until = Arc::new(Until::default());
        let mut waits = wait::Waits::new();
        waits.count_on(&(Arc::clone(&until) as OpenBound));
        let mut asked = 0;
        waits.wait_while(0, |_| {
            asked += 1;
            true
        });
        assert_eq!(asked, 1, "a look asks once");
        assert_eq!(
            until.reads.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "a look reads no clock"
        );
    }

    /// A bounded wait on links counted on the session's clock ends when that clock passes its
    /// bound, however few of the host's moments went by: the session's clock passes a minute at
    /// the wait's first look, and the wait ends there. Every later look wakes the wait again, so a
    /// wait that goes on past its bound looks again at once, and the test counts the looks rather
    /// than reading a clock of its own. Turned red by a wait bounded on the host's clock
    /// (`Deadline::now_ns` reading `wz_host_sync::monotonic_ns` whatever the clock), which looks
    /// on past the session's bound, or by `count_on` not watching the clock's moves.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_wait_on_the_sessions_clock_ends_when_that_clock_passes_its_bound() {
        const BOUND_MS: u64 = 60_000;
        // The looks after which a wait still going has missed its bound.
        const STALL: usize = 64;
        let until = Arc::new(Until::default());
        let mut waits = wait::Waits::new();
        waits.count_on(&(Arc::clone(&until) as OpenBound));
        assert!(
            until.moves.lock().is_some(),
            "the waits watch the clock's moves"
        );
        let mut looks = 0;
        waits.wait_while(BOUND_MS, |_| {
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
        assert_eq!(
            until.reads.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "the bound was made and judged on the session's clock"
        );
    }

    /// A bounded wait on links counted on the session's clock is not ended while that clock
    /// stands still, whatever wakes it: woken again and again with the clock unmoved, it looks
    /// each time until what it waits for comes, and every bound it judges is read on the
    /// session's clock. Turned red by a wait bounded on the host's clock, which never reads the
    /// session's (`Deadline::now_ns` reading `wz_host_sync::monotonic_ns` whatever the clock),
    /// or by a wake that ends the wait with the clock short of its bound.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_wait_on_the_sessions_clock_standing_still_ends_only_on_what_it_waits_for() {
        const WAKES: usize = 16;
        let until = Arc::new(Until::default());
        let mut waits = wait::Waits::new();
        waits.count_on(&(Arc::clone(&until) as OpenBound));
        let mut looks = 0;
        waits.wait_while(1, |_| {
            looks += 1;
            // A wake that moves no clock.
            until.wake_moves();
            looks <= WAKES
        });
        assert_eq!(
            looks,
            WAKES + 1,
            "every wake was looked at, and only what came ended the wait"
        );
        assert_eq!(
            until.reads.load(std::sync::atomic::Ordering::SeqCst),
            WAKES + 1,
            "the bound was read on the session's clock when made and at every wake"
        );
    }

    /// Every bounded open of one session's links, its dials of either kind and its listens, made
    /// again and again as a session dials again, arms the one sleep the session gave its links,
    /// for the bound of an open, and lets go of it once the open ends: no open makes a sleep of
    /// its own. Turned red by an open that waits on a sleep it makes, an open the links' stream
    /// dial bounds by another place, or a wait that ends with its sleep still armed.
    #[cfg(any(unix, windows))]
    #[test]
    fn every_bounded_open_arms_the_one_sleep_of_its_links_and_lets_it_go() {
        const ROUNDS: usize = 3;
        let transport = Arc::new(AppTransport::new(
            Box::new(HostLock::new()),
            Box::new(Unanswered),
        ));
        let until = Arc::new(Until::default());
        // The clock has passed every bound already, so each open is given up at once.
        until.pass();
        let links =
            AppLinks::new(session(&transport, 64)).with_open_bound(Arc::clone(&until) as OpenBound);
        for round in 0..ROUNDS {
            assert!(
                links.open_initiator(Locator::udp(PEER)).is_err(),
                "round {round}: a datagram dial never reported up is refused"
            );
            assert!(
                links.open_initiator(Locator::tcp(PEER)).is_err(),
                "round {round}: a stream dial never reported up is refused"
            );
            assert!(
                links.open_listener(Locator::udp(PEER)).is_err(),
                "round {round}: a listen never reported up is refused"
            );
        }
        let ordering = std::sync::atomic::Ordering::SeqCst;
        assert_eq!(until.arms.load(ordering), 3 * ROUNDS, "each open armed it");
        assert_eq!(
            until.disarms.load(ordering),
            3 * ROUNDS,
            "each open let it go once it ended"
        );
        assert_eq!(until.armed_ms.load(ordering), OPEN_WAIT_MS);
    }

    /// Links made where they lie are set as the builders set them: the receive buffer cut to a
    /// link's MTU, the owner waiting, and every bounded open, the stream dial's among them, arming
    /// the one sleep they were given. The CONTROL makes the same links by the builders. Turned red
    /// by a field `AppLinks::make_in` leaves at the default the builders do not, or a dial that
    /// bounds its open by another sleep.
    #[cfg(any(unix, windows))]
    #[test]
    fn links_made_where_they_lie_are_set_as_the_builders_set_them() {
        let transport = Arc::new(AppTransport::new(
            Box::new(HostLock::new()),
            Box::new(Unanswered),
        ));
        let until = Arc::new(Until::default());
        until.pass();
        let built = AppLinks::new(session(&transport, 64))
            .with_rx_capacity(usize::MAX)
            .waited_by_owner()
            .with_open_bound(Arc::clone(&until) as OpenBound);
        let mut place = core::mem::MaybeUninit::<AppLinks>::uninit();
        // SAFETY: the place is an `AppLinks`'s, aligned for it, and read once made.
        let made = unsafe {
            <AppLinks>::make_in(
                NonNull::from(&mut place).cast(),
                session(&transport, 64),
                AppMaking {
                    rx_capacity: usize::MAX,
                    owner_waits: true,
                    open_bound: Some(Arc::clone(&until) as OpenBound),
                },
            );
            place.assume_init()
        };
        assert_eq!(made.datagram_rx, DEFAULT_LINK_MTU);
        assert_eq!(made.datagram_rx, built.datagram_rx);
        assert!(made.making.owner_waits && built.making.owner_waits);
        assert!(made.open_bound.is_some() && made.dial.open_bound.is_some());
        assert!(
            made.open_initiator(Locator::tcp(PEER)).is_err(),
            "a stream dial past its bound is refused"
        );
        assert!(
            made.open_initiator(Locator::udp(PEER)).is_err(),
            "a datagram dial past its bound is refused"
        );
        let ordering = std::sync::atomic::Ordering::SeqCst;
        assert_eq!(
            until.arms.load(ordering),
            2,
            "each open armed the one sleep"
        );
    }

    /// Links made where they lie with nothing asked are the links `AppLinks::new` makes: a
    /// receive buffer of at least one byte, waited on in their loop, bounded by the wall clock.
    /// Turned red by a making that sets what was not asked.
    #[cfg(any(unix, windows))]
    #[test]
    fn links_made_where_they_lie_with_nothing_asked_are_the_new_ones() {
        let transport = Arc::new(AppTransport::new(
            Box::new(HostLock::new()),
            Box::new(Unanswered),
        ));
        let fresh = AppLinks::new(session(&transport, 64));
        let mut place = core::mem::MaybeUninit::<AppLinks>::uninit();
        // SAFETY: the place is an `AppLinks`'s, aligned for it, and read once made.
        let made = unsafe {
            <AppLinks>::make_in(
                NonNull::from(&mut place).cast(),
                session(&transport, 64),
                AppMaking {
                    rx_capacity: 0,
                    owner_waits: false,
                    open_bound: None,
                },
            );
            place.assume_init()
        };
        assert_eq!(made.datagram_rx, 1, "a buffer is at least one byte");
        assert!(!made.making.owner_waits && !fresh.making.owner_waits);
        assert!(made.open_bound.is_none() && made.dial.open_bound.is_none());
        assert!(fresh.open_bound.is_none());
    }

    /// The links open each link held by its session's sink, the one owner, and read by its pump
    /// through a reference on that very link: a dialled stream and datagram link, and a begun dial
    /// once the program reports it up. Turned red by links that hand a counted handle on, or a
    /// pump that reads another link than its sink holds.
    #[test]
    fn links_made_owned_hold_each_link_by_its_sink() {
        use crate::link_cells::{CellOwner, CellRef};
        use crate::session_drive::SessionDatagramLink;
        use wz_session_core::link::BoxedLinkDriver;

        let (_script, transport) = transport();
        let links = AppLinks::new(session(&transport, 64));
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
            let sink: &CellOwner<dyn BoxedLinkDriver> = opened.sink();
            // SAFETY: the copy is read while the opened link, which holds its sink, lives.
            let read: CellRef<dyn SessionDatagramLink> = unsafe { opened.pump().reference() };
            assert!(
                core::ptr::addr_eq(
                    &**sink as *const dyn BoxedLinkDriver,
                    CellRef::as_ptr(&read)
                ),
                "the pump reads the link its sink owns"
            );
            assert!(!opened.pump().recv_with(&mut |_| {}));
        }
    }

    std::thread_local! {
        static MARK: u8 = const { 0 };
    }

    /// The calling thread's word: the address of its own mark, which no other running thread
    /// shares, and never 0.
    fn this_thread() -> usize {
        MARK.with(|mark| core::ptr::from_ref(mark) as usize)
    }

    /// A transport over `Port` that can be bound to a drive thread.
    fn bindable() -> (Arc<Script>, Arc<AppTransport>) {
        let script = Arc::new(Script::default());
        let transport = Arc::new(
            AppTransport::new(
                Box::new(HostLock::new()),
                Box::new(Port(Arc::clone(&script))),
            )
            .with_thread_reader(this_thread),
        );
        (script, transport)
    }

    /// A stream dialled over `transport` from the calling thread.
    fn dialled(transport: &Arc<AppTransport>) -> AppStreamSocket {
        AppStreamDial {
            transport: session(transport, 64),
            waits: AppWaits::new(Arc::clone(transport)),
            open_bound: None,
        }
        .dial(PEER)
        .expect("the program answers up")
    }

    /// On a transport bound to a drive thread nothing waits for the program, whose events come on
    /// that thread after the call: a write is held whole up to the link's bound and refused past
    /// it, as zext.h states of a session the application drives. The CONTROL is a write on the same
    /// link before the transport is bound, which takes what fits. Turned red by a bound transport's
    /// write that takes part, which its writer would retry on the drive thread with no event able
    /// to come.
    #[test]
    fn a_write_past_the_bound_of_a_bound_transport_is_refused() {
        let (script, transport) = bindable();
        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        let stream = AppStreamDial {
            transport: session(&transport, 4),
            waits: AppWaits::new(Arc::clone(&transport)),
            open_bound: None,
        }
        .dial(PEER)
        .unwrap();
        assert_eq!(
            stream.write(b"abcdef"),
            Ok(4),
            "CONTROL: unbound, the bound's room is taken"
        );
        let word = transport.bind_drive().expect("the test's thread binds");
        assert_eq!(stream.write(b"g"), Err(AppLinkError::Full));
        assert_eq!(held(&transport, stream.held.handle), b"abcd");
        transport.release_drive(word);
    }

    /// The build's bound of a program's link carries whole the widest unit its own batches let a
    /// peer send at once: a group's datagram of one whole multicast batch, handed in by one call
    /// and read back whole, and a stream's frame of one whole unicast batch with its two length
    /// bytes, which a writer on a transport bound to a drive thread holds whole when the program
    /// takes none of it. The CONTROL is the same two at a bound short of each, zenoh-pico's own of
    /// one 2,048-byte batch and its length where that is short of it, else one byte short: the
    /// datagram is refused whole and the frame is refused, so the link closes under traffic its
    /// own batches allow. Turned red by a build whose bound is under either batch.
    #[test]
    fn the_builds_bound_carries_a_whole_batch_of_either_kind() {
        use wz_session_core::caps::{
            APP_LINK_QUEUE_BYTES, PICO_MULTICAST_BATCH_BYTES, PICO_UNICAST_BATCH_BYTES,
        };
        const PICO_OWN_BOUND: usize = 2050;
        const MEMBER: &str = "udp/198.51.100.20:7447";
        let datagram = vec![0x5a_u8; PICO_MULTICAST_BATCH_BYTES];
        let frame = vec![0xa5_u8; PICO_UNICAST_BATCH_BYTES + 2];
        let short_of = |unit: usize| PICO_OWN_BOUND.min(unit - 1);

        let group_reads_whole = |bound: usize| -> bool {
            let (_script, transport) = transport();
            let mut group = AppGroupTransport::join(
                &session(&transport, bound),
                &AppWaits::new(Arc::clone(&transport)),
                "udp/239.7.7.7:7447#iface=lan7",
            )
            .expect("joined");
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
        let bound_writer_holds = |bound: usize| -> bool {
            let (script, transport) = bindable();
            let stream = AppStreamDial {
                transport: session(&transport, bound),
                waits: AppWaits::new(Arc::clone(&transport)),
                open_bound: None,
            }
            .dial(PEER)
            .expect("the program answers up");
            *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
            let word = transport.bind_drive().expect("the test's thread binds");
            let written = stream.write(&frame);
            let held_whole = held(&transport, stream.held.handle) == frame;
            transport.release_drive(word);
            match written {
                Ok(len) => len == frame.len() && held_whole,
                Err(AppLinkError::Full) => false,
                Err(other) => panic!("a frame of one batch is refused otherwise: {other:?}"),
            }
        };

        assert!(
            group_reads_whole(APP_LINK_QUEUE_BYTES),
            "a group's datagram of one whole batch ({PICO_MULTICAST_BATCH_BYTES} bytes) is taken \
             at the build's bound ({APP_LINK_QUEUE_BYTES})"
        );
        assert!(
            bound_writer_holds(APP_LINK_QUEUE_BYTES),
            "a frame of one whole batch and its length ({} bytes) is held by a bound writer at \
             the build's bound ({APP_LINK_QUEUE_BYTES})",
            frame.len()
        );
        assert!(
            !group_reads_whole(short_of(datagram.len())),
            "CONTROL: under the batch the datagram is refused whole"
        );
        assert!(
            !bound_writer_holds(short_of(frame.len())),
            "CONTROL: under the batch and its length the bound writer's frame is refused"
        );
    }

    /// A dial under way over a transport bound to its drive thread is answered between the steps
    /// that ask it, so each step asks it; unbound, the program may answer it while a step waits,
    /// and a dial that answered is under way no more. The CONTROL is the same dial before the
    /// transport is bound. Turned red by a bound transport's dial asked only at the pace of a dial
    /// the stack gives no word of, which the step right after the program's answer does not ask.
    #[test]
    fn a_dial_over_a_bound_transport_is_answered_between_steps() {
        let script = Arc::new(Script::default());
        let transport = Arc::new(
            AppTransport::new(
                Box::new(HostLock::new()),
                Box::new(Deferred(Arc::clone(&script))),
            )
            .with_thread_reader(this_thread),
        );
        let links = AppLinks::new(session(&transport, 64));
        let mut pending = links
            .begin_initiator(Locator::tcp(PEER))
            .expect("the program is asked");
        assert!(
            !pending.answered_between_steps(),
            "CONTROL: unbound, a wait sees the answer come"
        );
        let word = transport.bind_drive().expect("the test's thread binds");
        assert!(
            pending.answered_between_steps(),
            "bound: asked at each step"
        );
        let handle = script.opens.lock().unwrap()[0].0;
        transport.event(handle, ProgramEvent::Closed).unwrap();
        assert!(matches!(pending.poll(), Some(Err(LinkOpenError::Refused))));
        assert!(
            !pending.answered_between_steps(),
            "a dial that answered is under way no more"
        );
        transport.release_drive(word);
    }

    /// On a bound transport a wait for a program event is a look: the program may hand its events
    /// in on the drive thread alone, after the call that would wait. A link the program blocked,
    /// with nothing to read, answers each wait at once, however long the wait asked: a wait would
    /// end only after ten minutes, failing the run. Turned red by a wait on a bound transport.
    #[test]
    fn the_waits_of_a_bound_transport_are_looks() {
        const LONG_MS: u64 = 600_000;
        let (script, transport) = bindable();
        *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
        let stream = dialled(&transport);
        assert_eq!(stream.write(b"abc"), Ok(3));
        assert_eq!(
            transport.with(|table| table.state(stream.held.handle)),
            Some(wz_session_core::app_link::AppLinkState::Blocked),
            "CONTROL: the program blocked the link"
        );
        let word = transport.bind_drive().expect("the test's thread binds");
        assert!(!stream.held.wait_writable(LONG_MS));
        stream.held.wait_readable(c_int::MAX);
        let waits = AppWaits::new(Arc::clone(&transport));
        assert!(!waits.wait_room(WaitOn::AppLink(stream.held.handle), LONG_MS * 1_000));
        transport.release_drive(word);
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

    /// The port of each kind the links open on a transport bound to the test's thread, its
    /// program answering the open as under way: the listen returns the port under way, a
    /// connection is asked of it only once it listens, and its listener answers where it stands
    /// at each ask, listening once the program reports it up and refused once it reports it
    /// closed. The CONTROL is the same port on a program that answers up at once, which listens
    /// from its listen. Turned red by a port of a bound transport opened through the wait of
    /// `open_link` (`open_port` refusing what is under way), and by a listener whose `opening`
    /// answers listening whatever the program said (`Port::opening`).
    #[test]
    fn a_port_of_a_bound_transport_is_kept_under_way_until_the_program_reports_it() {
        for (at, kind) in [
            (Locator::tcp(PEER), AppLinkKind::StreamListen),
            (Locator::udp(PEER), AppLinkKind::DatagramListen),
        ] {
            let (script, transport) = bindable();
            let word = transport.bind_drive().expect("the test's thread binds");
            let links = AppLinks::new(session(&transport, 64));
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
            transport.release_drive(word);
        }
    }

    /// A port of a bound transport that the program refuses at once is refused by its listen, as
    /// a port of any transport is. Turned red by a port kept under way whatever the program
    /// answered.
    #[test]
    fn a_port_of_a_bound_transport_the_program_refuses_at_once_is_refused() {
        let (script, transport) = bindable();
        let word = transport.bind_drive().expect("the test's thread binds");
        *script.open_answer.lock().unwrap() = Some(ProgramOpen::Refused);
        let links = AppLinks::new(session(&transport, 64));
        for at in [Locator::tcp(PEER), Locator::udp(PEER)] {
            assert!(matches!(
                links.open_listener(at),
                Err(LinkOpenError::Refused)
            ));
        }
        transport.release_drive(word);
    }

    /// A stream port kept under way hands out the streams the program accepts on it once it
    /// listens, as a port up at once does. Turned red by a listener that reads its port from
    /// another link than the one its listen opened.
    #[test]
    fn a_port_reported_up_late_hands_out_the_streams_the_program_accepts() {
        let (script, transport) = bindable();
        let word = transport.bind_drive().expect("the test's thread binds");
        *script.open_answer.lock().unwrap() = Some(ProgramOpen::Pending);
        let links = AppLinks::new(session(&transport, 64));
        let listener = links.open_listener(Locator::tcp(PEER)).expect("under way");
        let port = port_of(&script, AppLinkKind::StreamListen);
        transport.event(port, ProgramEvent::Connected).unwrap();
        assert_eq!(listener.opening(), PortOpen::Listening);
        assert!(matches!(listener.accept(), Ok(None)), "CONTROL: none yet");
        transport.accepted(port, "tcp/198.51.100.3:50000").unwrap();
        assert!(matches!(listener.accept(), Ok(Some(_))));
        transport.release_drive(word);
    }

    /// A group joined on a transport bound to the test's thread, its program answering the join
    /// as under way: the join returns the group, which is not open and whose receive answers
    /// under way until the program reports it, joined once it reports it up and refused once it
    /// reports it closed. The CONTROL is the same join on a transport no thread drives, which
    /// waits for the program's answer and so is joined from its join. Turned red by a join of a
    /// bound transport opened through the wait of `open_link` (`join_bounded` dropping
    /// `under_way`), and by a receive whose `opening` answers joined whatever the program said.
    #[test]
    fn a_group_join_of_a_bound_transport_is_kept_under_way_until_the_program_reports_it() {
        let endpoint = "udp/239.7.7.7:7447#iface=lan7";
        let (_, unbound) = transport();
        let joined = AppLinks::new(session(&unbound, 64))
            .open_group(
                endpoint,
                &group_of(endpoint),
                crate::group_transport::GroupOptions::default(),
            )
            .expect("CONTROL: a group joined at once");
        assert_eq!(joined.receive.opening(), GroupOpen::Joined, "CONTROL");

        let (script, transport) = bindable();
        let word = transport.bind_drive().expect("the test's thread binds");
        let links = AppLinks::new(session(&transport, 64));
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
        transport.release_drive(word);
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

        /// A write past the room the link's bound leaves takes what fits and no more, and the link
        /// lives: what is held is the stream's send buffer, and the writer waits for room as over a
        /// socket. `write_all` then writes every byte in order once the program is writable again. Turned red
        /// by a write that fails past the bound, which ended a session over the program's transport
        /// whenever its peer read more slowly than it sent.
        #[test]
        fn a_write_past_the_bound_takes_what_fits_and_the_rest_waits_for_room() {
            check(|| {
                let (script, transport) = transport();
                *script.answers.lock().unwrap() = vec![ProgramSend::WouldBlock];
                let stream = AppStreamDial {
                    transport: session(&transport, 4),
                    waits: AppWaits::new(Arc::clone(&transport)),
                    open_bound: None,
                }
                .dial(PEER)
                .unwrap();
                let handle = stream.held.handle;
                assert_eq!(
                    stream.write(b"abcdef"),
                    Ok(4),
                    "the bound's room, not a failure"
                );
                assert_eq!(held(&transport, handle), b"abcd");
                assert_eq!(
                    stream.write(b"ef"),
                    Ok(0),
                    "no room behind a full remainder"
                );
                assert_eq!(
                    transport.with(|table| table.state(handle)),
                    Some(wz_session_core::app_link::AppLinkState::Blocked),
                    "the link lives, blocked"
                );
                let written = scope(|threads| {
                    let writer = threads.spawn(|| stream.write_all(b"efgh"));
                    transport.event(handle, ProgramEvent::Writable).unwrap();
                    writer.join()
                });
                assert_eq!(written, Ok(()));
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcdefgh");
                assert!(!transport.with(|table| table.holds_remainder(handle)));
            });
        }

        /// A group's wait for input, made from outside the group's loop through the box the links
        /// hand the group out in: it is waited out while nothing is queued, returns once the program
        /// hands in a datagram from another thread, and returns at once while one is queued and once
        /// the group was left. A group that was left gives no wait.
        #[test]
        fn a_groups_wait_for_input_returns_when_the_program_hands_in_a_datagram() {
            check(|| {
                let (_script, transport) = transport();
                let waits = AppWaits::new(Arc::clone(&transport));
                let joined = AppGroupTransport::join(
                    &session(&transport, 64),
                    &waits,
                    "udp/239.7.7.7:7447#iface=lan7",
                )
                .expect("joined");
                let handle = joined.held.as_ref().unwrap().handle;
                let mut group: Box<dyn GroupTransport> = Box::new(joined);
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

        /// An open bounded by the session's clock is given up when that clock passes the bound, long
        /// before the host's clock reaches the bound's length; while it has not, the open is still
        /// waiting, in every schedule of the two. Turned red by an open bounded on the host's clock,
        /// or one that ends while the session's stands still.
        #[test]
        fn an_open_bounded_on_the_sessions_clock_is_given_up_when_that_clock_passes() {
            check(|| {
                let transport = Arc::new(AppTransport::new(
                    Box::new(HostLock::new()),
                    Box::new(Unanswered),
                ));
                let until = Arc::new(Until::default());
                let bound = Arc::clone(&until) as OpenBound;
                let ended = AtomicBool::new(false);
                scope(|threads| {
                    let opening = threads.spawn(|| {
                        let mut refused = false;
                        let took = spent_ms(|| {
                            refused = AppDatagramSocket::dial_bounded(
                                &session(&transport, 64),
                                &AppWaits::new(Arc::clone(&transport)),
                                PEER,
                                Some(&bound),
                            )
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
                    let transport = Arc::new(AppTransport::new(
                        Box::new(HostLock::new()),
                        Box::new(Unanswered),
                    ));
                    let until = Arc::new(Until::default());
                    let bound = Arc::clone(&until) as OpenBound;
                    // The links stay on the thread that opens them, as a session's links stay behind
                    // its engine's lock: the buffers a session lends them are not `Send`. The clock is
                    // moved from another thread, as a program's time base moves it.
                    let links = AppLinks::new(session(&transport, 64)).with_open_bound(bound);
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

                let waits = wait::Waits::new();
                let ready = AtomicBool::new(false);
                let held: wz_host_sync::Mutex<Option<Waker>> = wz_host_sync::Mutex::new(None);
                let waited = spent_ms(|| {
                    scope(|threads| {
                        let wait_on_link = || {
                            waits.wait_while(10_000, |waker| {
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
        /// program hands in from another thread, at once while bytes are queued, and at once while the
        /// link holds bytes for a program that said it is writable again, which the step after the
        /// wait offers; while the program would block the wait is for its word that the link is
        /// writable.
        #[test]
        fn a_streams_wait_for_its_owner_ends_on_input_and_on_bytes_owed_to_the_program() {
            check(|| {
                let (script, transport) = transport();
                let waits = AppWaits::new(Arc::clone(&transport));
                let stream = AppStreamDial {
                    transport: session(&transport, 64),
                    waits: waits.clone(),
                    open_bound: None,
                }
                .dial(PEER)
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

                // The program takes two bytes of six and then would block: the rest is held, and the wait
                // is waited out until it says writable, then ends on the bytes owed to it, and the next
                // offer leaves the rest.
                *script.answers.lock().unwrap() =
                    vec![ProgramSend::Wrote(2), ProgramSend::WouldBlock];
                assert_eq!(stream.write(b"abcdef"), Ok(6), "held, not failed");
                assert_eq!(held(&transport, handle), b"cdef");
                assert_eq!(
                    spent_ms(|| waits.wait(&ready, 50_000)),
                    50,
                    "a program that would block is waited on"
                );
                transport.event(handle, ProgramEvent::Writable).unwrap();
                assert_eq!(
                    spent_ms(|| waits.wait(&ready, 10_000_000)),
                    0,
                    "writable: the rest is offered"
                );
                assert_eq!(stream.try_read(&mut buf), Ok(None));
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcdef");
            });
        }

        /// The owner's wait on a listener ends when the program accepts a stream on it, and on a
        /// datagram link when the program hands in a datagram.
        #[test]
        fn a_listeners_wait_ends_on_an_accept_and_a_datagram_links_on_a_datagram() {
            check(|| {
                let (_script, transport) = transport();
                let links = AppLinks::new(session(&transport, 64)).waited_by_owner();
                let waits = links.waits();
                let listener = links.open_listener(Locator::tcp(PEER)).expect("listening");
                let listening = transport.with(|table| {
                    (1..=8)
                        .find(|handle| table.kind(*handle) == Some(AppLinkKind::StreamListen))
                        .expect("the listener's link")
                });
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
                assert!(matches!(listener.accept(), Ok(Some(_))));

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
                let waits = AppWaits::new(Arc::clone(&transport));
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
                let waits = AppWaits::new(Arc::clone(&transport));
                let socket =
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
                let waits = AppWaits::new(Arc::clone(&transport));
                let socket =
                    AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
                let wake = waits.wake().expect("a host's transport makes a wake");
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
        }

        #[cfg(feature = "link-settings")]
        impl alloc::task::Wake for ParkedWake {
            fn wake(self: Arc<Self>) {
                self.wake_by_ref();
            }

            fn wake_by_ref(self: &Arc<Self>) {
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

            fn wake(&self) -> Option<StackWake> {
                Some(StackWake {
                    on: PARKED,
                    waker: core::task::Waker::from(Arc::clone(&self.0)),
                })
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
                use crate::either_links::BothWaits;
                let (_script, transport) = transport();
                let waits = AppWaits::new(Arc::clone(&transport));
                let socket =
                    AppDatagramSocket::dial(&session(&transport, 64), &waits, PEER).unwrap();
                let system = Parked(Arc::new(ParkedWake {
                    woken: wz_host_sync::Mutex::new(false),
                    changed: wz_host_sync::Condvar::new(),
                }));
                let both = BothWaits::new(system, waits.clone());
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
                let waker = both.wake().expect("the system's wake").waker;
                scope(|threads| {
                    threads.spawn(move || waker.wake());
                    assert_eq!(
                        spent_ms(|| both.wait(&set, 10_000_000)),
                        0,
                        "the system's wake ended the wait"
                    );
                });
            });
        }

        /// A handle of another stack's is not this transport's to wait on: the wait ends within a
        /// look, not at its timeout. Turned red by a wait that sleeps its whole timeout on a handle
        /// it cannot name.
        #[test]
        fn a_wait_on_a_handle_of_another_stack_is_a_look() {
            check(|| {
                let (_script, transport) = transport();
                let waits = AppWaits::new(Arc::clone(&transport));
                assert_eq!(
                    spent_ms(|| waits.wait(&[LinkWait::input(WaitOn::Socket(3))], 10_000_000)),
                    1,
                    "a look is a millisecond"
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
                let waits = AppWaits::new(Arc::clone(&transport));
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
        /// program reports it up. The CONTROL is the same links of links not opened so: no wait for the
        /// owner, and each turn of a stream's loop waits its tick for input.
        #[test]
        fn links_waited_by_their_owner_give_a_wait_and_do_not_wait_in_their_loop() {
            check(|| {
                use crate::ip_stack::OwnedHeapLink;
                use crate::session_drive::SessionDatagramLink;

                /// The links a session over `transport` holds: two dialled, one accepted, one begun.
                fn opened(
                    transport: &Arc<AppTransport>,
                    links: &AppLinks<OneTask>,
                ) -> Vec<OpenedLink<OwnedHeapLink>> {
                    let mut opened = vec![
                        links.open_initiator(Locator::tcp(PEER)).expect("a stream"),
                        links
                            .open_initiator(Locator::udp(PEER))
                            .expect("a datagram link"),
                    ];
                    let listener = links.open_listener(Locator::tcp(PEER)).expect("listening");
                    let listening = transport.with(|table| {
                        (1..=16)
                            .find(|handle| table.kind(*handle) == Some(AppLinkKind::StreamListen))
                            .expect("the listener's link")
                    });
                    transport
                        .accepted(listening, "tcp/198.51.100.3:50000")
                        .unwrap();
                    opened.push(
                        listener
                            .accept()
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
                    opened
                }

                let (_script, own_transport) = transport();
                let own_loop = AppLinks::new(session(&own_transport, 64));
                for (at, link) in opened(&own_transport, &own_loop).iter().enumerate() {
                    assert!(
                        link.pump().input_wait().is_none(),
                        "CONTROL: link {at} gives its owner no wait"
                    );
                }
                let stream = own_loop
                    .open_initiator(Locator::tcp(PEER))
                    .expect("a stream");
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
                let owner = AppLinks::new(session(&transport, 64)).waited_by_owner();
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

        /// On a transport bound to the test's thread, a write made on another thread calls the program
        /// not at all and leaves the link open, its bytes held; the drive thread's next read offers
        /// them, in order behind nothing. The CONTROL is the same write on the drive thread, which the
        /// program takes at once. Turned red by a send made off the drive thread, and by a link marked
        /// blocked by a send that never asked the program.
        #[test]
        fn a_write_off_the_drive_thread_is_held_and_leaves_at_the_drive_threads_next_read() {
            check(|| {
                let (script, transport) = bindable();
                let stream = dialled(&transport);
                let word = transport.bind_drive().expect("the test's thread binds");
                assert_eq!(stream.write(b"ab"), Ok(2));
                assert_eq!(
                    script.sent.lock().unwrap().as_slice(),
                    b"ab",
                    "CONTROL: the drive thread's write is taken at once"
                );
                let written = scope(|threads| threads.spawn(|| stream.write(b"cde")).join());
                assert_eq!(written, Ok(3), "held, not failed");
                assert_eq!(
                    script.sent.lock().unwrap().as_slice(),
                    b"ab",
                    "the program was not called off the drive thread"
                );
                assert_eq!(held(&transport, stream.held.handle), b"cde");
                assert_eq!(
                    transport.with(|table| table.state(stream.held.handle)),
                    Some(wz_session_core::app_link::AppLinkState::Open),
                    "the link is not marked blocked"
                );
                let mut buf = [0u8; 8];
                assert_eq!(stream.try_read(&mut buf), Ok(None), "nothing to read");
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"abcde");
                assert!(held(&transport, stream.held.handle).is_empty());
                transport.release_drive(word);
            });
        }

        /// On a transport bound to the test's thread, a datagram sent on another thread is not sent and
        /// is counted; the drive thread's is sent. Turned red by a datagram dropped with no count, and
        /// by one sent off the drive thread.
        #[test]
        fn a_datagram_off_the_drive_thread_is_counted_not_sent() {
            check(|| {
                let (script, transport) = bindable();
                let socket = AppDatagramSocket::dial(
                    &session(&transport, 64),
                    &AppWaits::new(Arc::clone(&transport)),
                    PEER,
                )
                .expect("the program answers up");
                let word = transport.bind_drive().expect("the test's thread binds");
                let sent = scope(|threads| threads.spawn(|| socket.send_to(PEER, b"x")).join());
                assert_eq!(sent, Err(AppLinkError::WouldBlock));
                assert!(script.sent.lock().unwrap().is_empty());
                assert_eq!(transport.take_sends_not_made(), 1);
                assert_eq!(socket.send_to(PEER, b"y"), Ok(()));
                assert_eq!(script.sent.lock().unwrap().as_slice(), b"y");
                assert_eq!(
                    transport.take_sends_not_made(),
                    0,
                    "CONTROL: the drive thread's datagram is not counted"
                );
                transport.release_drive(word);
            });
        }
    }
}
