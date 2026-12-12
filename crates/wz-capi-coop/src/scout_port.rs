// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one stepped scout every host of a window drives: the sockets it asks by, through a table of
//! their calls ([`LookupPort`]) over a place laid out for them, and the windows it runs over them
//! (`Scouting`), each step reading what the sockets hold and the clock it is handed.
//!
//! A dial walk's lookup (`crate::look_up`) steps it at each turn of the session's read, which
//! waits; `z_scout` runs it to the end of its budget on the caller's thread (`scout_once`), the
//! sockets on its own frame. One body for both, and for every platform's sockets: zenoh-pico's open
//! looks its node up by the scout's own loop (`vendor/zenoh-pico/src/net/session.c` @
//! `_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`). The
//! one driver is the stepped one, since a lookup that blocked the read for its budget would stall
//! every other face's turn.

use core::alloc::Layout;
#[cfg(feature = "scout-datagram")]
use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_capi_port::ScoutAsk;
use wz_runtime_coop::udp_link::ReadDatagram;
#[cfg(feature = "scout-datagram")]
use wz_runtime_coop::ClockSource;
use wz_session_core::policy::MulticastLoopback;
#[cfg(feature = "scout-datagram")]
use wz_session_core::scouting_host::hello_table::HelloTable;
#[cfg(feature = "scout-datagram")]
use wz_session_core::scouting_host::window::IDLE_WAIT_MS;
use wz_session_core::scouting_host::window::{HelloRecord, ScoutWindow};
use wz_session_core::scouting_host::{ScoutParams, SCOUT_INITIAL_PERIOD_MS, SCOUT_MAX_PERIOD_MS};
use wz_session_core::session_zid::SessionZid;

/// What a scout's ask sockets are opened with beyond its ask, as zenoh's scout reads them from
/// its config (`zenoh/src/api/scouting.rs` @ `Runtime::bind_ucast_port(iface, multicast_ttl).ok()`)
/// and zenoh-pico's from its locator's `#iface=`.
#[derive(Clone, Copy, Debug)]
pub struct AskSockets<'a> {
    /// The interfaces the Scout leaves by, each an address or an interface's name,
    /// comma-separated: zenoh's `scouting/multicast/interface`, or the one zenoh-pico's `#iface=`
    /// names; `None` for upstream's `auto`, every interface that is up and can carry multicast.
    pub interface: Option<&'a str>,
    /// `scouting/multicast/ttl`: the Scout's hop limit, `None` for the system's.
    pub ttl: Option<u32>,
    /// Whether the Scout is looped back to this host's own sockets: the session's
    /// `multicast-loopback` policy.
    pub loopback: MulticastLoopback,
}

/// The sockets a scout asks by, of the ABI's platform: opened when it begins, read while it runs,
/// and dropped when it ends.
pub trait LookupSockets: Sized + Send + 'static {
    /// The sockets a scout of `ask` asks by, opened as `sockets` states; `None` where none
    /// opens, a scout nobody answers.
    fn open(ask: &ScoutAsk, sockets: &AskSockets<'_>) -> Option<Self>;
    /// Write `scout` from every socket that asks: whether one sent it.
    fn send(&mut self, scout: &[u8]) -> bool;
    /// Read the datagrams waiting one at a time, each to the start of `buffer`, handing each to
    /// `on_datagram` while it answers `true`: `buffer` is left as the one it answered `false` to
    /// was read. A datagram longer than `buffer` is handed on as the head of it the buffer took,
    /// told cut, and a socket whose read fails is let go of.
    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(ReadDatagram<'_>) -> bool);
    /// Whether no socket is left to read.
    fn gone(&self) -> bool;
    /// Wait up to `ms` milliseconds for a datagram on any socket, returning at once when one
    /// has one: what a scout run on the caller's thread waits on between its reads.
    fn wait(&mut self, ms: u32);
}

/// A port's read of the datagrams waiting at its place (`LookupSockets::drain`).
type Drain = unsafe fn(NonNull<u8>, &mut [u8], &mut dyn FnMut(ReadDatagram<'_>) -> bool);

/// The calls of one type of [`LookupSockets`], over the place laid out for them: each a forward to
/// the type's own, so the driver that reads them is one body for every platform's sockets. An ABI
/// names its table as a `static`, which the places of its sessions name: two tables are the same
/// where they are the same `static`.
pub struct LookupPort {
    layout: Layout,
    /// The place of a lookup over these sockets, and where in it what a look keeps lies
    /// (`look_up::place_of`).
    #[cfg(feature = "lookup-walk")]
    pub(crate) look: (Layout, usize),
    init: unsafe fn(NonNull<u8>),
    open: unsafe fn(NonNull<u8>, &ScoutAsk, &AskSockets<'_>) -> bool,
    send: unsafe fn(NonNull<u8>, &[u8]) -> bool,
    drain: Drain,
    gone: unsafe fn(NonNull<u8>) -> bool,
    #[cfg(feature = "scout-datagram")]
    wait: unsafe fn(NonNull<u8>, u32),
    close: unsafe fn(NonNull<u8>),
}

impl LookupPort {
    /// The table of `T`'s calls.
    pub const fn of<T: LookupSockets>() -> Self {
        Self {
            layout: Layout::new::<Option<T>>(),
            #[cfg(feature = "lookup-walk")]
            look: crate::look_up::place_of(Layout::new::<Option<T>>()),
            init: init::<T>,
            open: open::<T>,
            send: send::<T>,
            drain: drain::<T>,
            gone: gone::<T>,
            #[cfg(feature = "scout-datagram")]
            wait: wait::<T>,
            close: close::<T>,
        }
    }

    /// The layout of the place the sockets are held in.
    pub const fn layout(&self) -> Layout {
        self.layout
    }
}

impl PartialEq for LookupPort {
    fn eq(&self, other: &Self) -> bool {
        core::ptr::eq(self, other)
    }
}

impl Eq for LookupPort {}

impl core::fmt::Debug for LookupPort {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LookupPort")
            .field("layout", &self.layout)
            .finish_non_exhaustive()
    }
}

/// The place of the sockets of a port of `T`, as each forward reads it.
///
/// # Safety
/// `place` is a place of the port's layout that `init::<T>` wrote, reached by nothing else for
/// the borrow.
unsafe fn sockets<'a, T>(place: NonNull<u8>) -> &'a mut Option<T> {
    // SAFETY: the caller's contract.
    unsafe { &mut *place.cast::<Option<T>>().as_ptr() }
}

/// Write no sockets at `place`.
///
/// # Safety
/// `place` is valid for writes of `Option<T>` and aligned for it, and holds no value to drop.
unsafe fn init<T>(place: NonNull<u8>) {
    // SAFETY: the caller's contract.
    unsafe { place.cast::<Option<T>>().as_ptr().write(None) }
}

/// # Safety
/// As [`sockets`].
unsafe fn open<T: LookupSockets>(
    place: NonNull<u8>,
    ask: &ScoutAsk,
    sockets_asked: &AskSockets<'_>,
) -> bool {
    // SAFETY: the caller's contract.
    let held = unsafe { sockets::<T>(place) };
    *held = T::open(ask, sockets_asked);
    held.is_some()
}

/// # Safety
/// As [`sockets`].
unsafe fn send<T: LookupSockets>(place: NonNull<u8>, scout: &[u8]) -> bool {
    // SAFETY: the caller's contract.
    unsafe { sockets::<T>(place) }
        .as_mut()
        .is_some_and(|held| held.send(scout))
}

/// # Safety
/// As [`sockets`].
unsafe fn drain<T: LookupSockets>(
    place: NonNull<u8>,
    buffer: &mut [u8],
    on_datagram: &mut dyn FnMut(ReadDatagram<'_>) -> bool,
) {
    // SAFETY: the caller's contract.
    if let Some(held) = unsafe { sockets::<T>(place) }.as_mut() {
        held.drain(buffer, on_datagram);
    }
}

/// # Safety
/// As [`sockets`].
unsafe fn gone<T: LookupSockets>(place: NonNull<u8>) -> bool {
    // SAFETY: the caller's contract.
    unsafe { sockets::<T>(place) }.as_ref().is_none_or(T::gone)
}

/// # Safety
/// As [`sockets`].
#[cfg(feature = "scout-datagram")]
unsafe fn wait<T: LookupSockets>(place: NonNull<u8>, ms: u32) {
    // SAFETY: the caller's contract.
    if let Some(held) = unsafe { sockets::<T>(place) }.as_mut() {
        held.wait(ms);
    }
}

/// # Safety
/// As [`sockets`].
unsafe fn close<T>(place: NonNull<u8>) {
    // SAFETY: the caller's contract.
    *unsafe { sockets::<T>(place) } = None;
}

/// The sockets of a port in the place laid out for them, let go of when it is dropped.
pub(crate) struct PortPlace {
    port: &'static LookupPort,
    place: NonNull<u8>,
}

impl PortPlace {
    /// `place`, which holds the port's layout, aligned for it, written with no sockets of `port`'s.
    ///
    /// # Safety
    /// The place is of the port's layout, valid for reads and writes for as long as the value is,
    /// holds no value to drop, and is reached by nothing else.
    pub(crate) unsafe fn over(port: &'static LookupPort, place: NonNull<u8>) -> Self {
        // SAFETY: the caller's contract.
        unsafe { (port.init)(place) };
        Self { port, place }
    }

    /// The place of what a look keeps beside the sockets ([`LookupPort`]'s `look`).
    ///
    /// # Safety
    /// The place is one of a lookup over the port, `look`'s layout.
    #[cfg(feature = "lookup-walk")]
    pub(crate) unsafe fn beside(&self) -> NonNull<u8> {
        // SAFETY: the caller's contract.
        unsafe { self.place.add(self.port.look.1) }
    }

    /// Open the sockets of a scout of `ask`, as `sockets` states: whether one opened.
    fn open(&self, ask: &ScoutAsk, sockets: &AskSockets<'_>) -> bool {
        // SAFETY: `new` wrote the place for the port's sockets, which only this value reaches.
        unsafe { (self.port.open)(self.place, ask, sockets) }
    }

    fn send(&self, scout: &[u8]) -> bool {
        // SAFETY: as in `open`.
        unsafe { (self.port.send)(self.place, scout) }
    }

    fn drain(&self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(ReadDatagram<'_>) -> bool) {
        // SAFETY: as in `open`.
        unsafe { (self.port.drain)(self.place, buffer, on_datagram) }
    }

    fn gone(&self) -> bool {
        // SAFETY: as in `open`.
        unsafe { (self.port.gone)(self.place) }
    }

    #[cfg(feature = "scout-datagram")]
    fn wait(&self, ms: u32) {
        // SAFETY: as in `open`.
        unsafe { (self.port.wait)(self.place, ms) }
    }

    /// Let the sockets go.
    pub(crate) fn close(&self) {
        // SAFETY: as in `open`.
        unsafe { (self.port.close)(self.place) }
    }
}

impl Drop for PortPlace {
    fn drop(&mut self) {
        self.close();
    }
}

/// How a scout's windows are asked: whether each ends at the first Hello it takes, and whether
/// the scout asks again within its budget, a Scout at the start of each window and each window
/// twice the last, as zenoh's scout does (`zenoh/src/net/runtime/orchestrator.rs` @
/// `if delay * SCOUT_PERIOD_INCREASE_FACTOR <= SCOUT_MAX_PERIOD {`); otherwise one window of the
/// whole budget, as zenoh-pico's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Windows {
    pub(crate) exit_on_first: bool,
    pub(crate) again: bool,
}

/// A scout under way: its window, when its budget ends and when its window does, the length of
/// that window, which the next one doubles where it asks again, and whether the windows read
/// their verdicts.
pub(crate) struct Scouting {
    window: ScoutWindow,
    verdicts: bool,
    again: bool,
    until_ms: u64,
    window_end_ms: u64,
    period_ms: u64,
}

impl Scouting {
    /// Begin a scout of `ask` over the sockets `at` opens as `sockets` states, at `now_us`, its
    /// Scouts naming `asker` and its windows asked as `windows` says: the first Scout sent.
    /// `None` where no socket opens: a scout nobody answers.
    ///
    /// Out of line, as [`Self::step`] and the window it opens are: the lookup's walk and the
    /// scout's own loop each call them.
    #[inline(never)]
    pub(crate) fn begin(
        at: &PortPlace,
        ask: &ScoutAsk,
        sockets: &AskSockets<'_>,
        asker: Option<SessionZid>,
        windows: Windows,
        now_us: u64,
    ) -> Option<Self> {
        if !at.open(ask, sockets) {
            return None;
        }
        // Read rounded up, as a window reads its start, so the budget is the least time it runs.
        let now_ms = now_us.div_ceil(1000);
        let budget_ms = ask.budget_ms;
        let period_ms = if windows.again {
            SCOUT_INITIAL_PERIOD_MS.min(budget_ms)
        } else {
            budget_ms
        };
        let params = ScoutParams {
            what: ask.what,
            zid: asker,
            timeout_ms: period_ms,
            exit_on_first: windows.exit_on_first,
        };
        Some(Self {
            window: Self::window(at, params, ask.rx_verdicts, now_ms),
            verdicts: ask.rx_verdicts,
            again: windows.again,
            until_ms: now_ms.saturating_add(budget_ms),
            window_end_ms: now_ms.saturating_add(period_ms),
            period_ms,
        })
    }

    /// A window of `params` from `now_ms`, its Scout sent from the sockets at `at`.
    #[inline(never)]
    fn window(at: &PortPlace, params: ScoutParams, verdicts: bool, now_ms: u64) -> ScoutWindow {
        let mut window = ScoutWindow::new(params);
        window.read_verdicts(verdicts);
        let sent = window.open().is_some_and(|scout| at.send(scout.as_slice()));
        window.sent(now_ms, sent);
        window
    }

    /// Read the next datagram the sockets at `at` hold into `room` and hand it to the window,
    /// each Hello the window takes to `takes`: whether one was read and the window reads on. One
    /// a call: a Hello `takes` keeps where it was read holds `room` from then on, so the next is
    /// read into the room its holder lends after it. Kept out of line: the scout's loop and the
    /// lookup's share one body.
    #[inline(never)]
    pub(crate) fn read(
        &mut self,
        at: &PortPlace,
        takes: &mut dyn HelloRecord,
        room: &mut [u8],
    ) -> bool {
        let window = &mut self.window;
        let mut read = false;
        at.drain(room, &mut |datagram| {
            read = true;
            hand(window, takes, datagram);
            false
        });
        read && !answered(window)
    }

    /// The clock at `now_us`, once what the sockets at `at` hold is read ([`Self::read`]):
    /// whether the scout goes on. It ends when its budget has passed, its sockets are gone, or a
    /// window that ends at the first Hello took one.
    pub(crate) fn step(&mut self, at: &PortPlace, now_us: u64) -> bool {
        let window = &mut self.window;
        let now_ms = now_us / 1000;
        window.tick(now_ms);
        let gone = at.gone();
        if !gone && !window.resolved() {
            return true;
        }
        if gone || answered(window) || !self.again || now_ms >= self.until_ms {
            return false;
        }
        // A window ends early only where its Scout could not be sent; the next Scout still waits
        // for the end of its period, as zenoh's does after a failed send.
        if now_ms < self.window_end_ms {
            return true;
        }
        let period_ms = self.period_ms.saturating_mul(2).min(SCOUT_MAX_PERIOD_MS);
        let window_ms = period_ms.min(self.until_ms.saturating_sub(now_ms));
        let params = ScoutParams {
            timeout_ms: window_ms,
            ..self.window.params().clone()
        };
        self.window = Self::window(at, params, self.verdicts, now_ms);
        self.period_ms = period_ms;
        self.window_end_ms = now_ms.saturating_add(window_ms);
        true
    }

    /// When the scout's budget ends, on the clock it is stepped by, in milliseconds.
    #[cfg(feature = "lookup-walk")]
    pub(crate) fn until_ms(&self) -> u64 {
        self.until_ms
    }
}

/// Hand `datagram` to `window`, each Hello it takes to `takes`. Out of the closure that reads it,
/// whose body each entry of its vtable repeats.
#[inline(never)]
fn hand(window: &mut ScoutWindow, takes: &mut dyn HelloRecord, datagram: ReadDatagram<'_>) {
    // A datagram read after the window ended is no answer to it.
    if window.resolved() {
        return;
    }
    match datagram {
        ReadDatagram::Whole(bytes) => window.datagram(takes, bytes),
        ReadDatagram::Cut(head) => window.cut(takes, head),
    }
}

/// Whether `window` ends at the first Hello it takes and took one.
fn answered(window: &ScoutWindow) -> bool {
    window.params().exit_on_first && window.trace().record_hello != 0
}

/// One window of `ask`'s whole budget over sockets of `T` held on this call's frame, as
/// `sockets` states, each datagram read into the bytes of `table` after the Hellos it keeps and
/// each Hello the window takes kept there, run on the calling thread to the end of the budget on `clock`, as zenoh-pico's
/// scout runs `_z_scout_inner` (`vendor/zenoh-pico/src/session/scout.c` @
/// `while (z_clock_elapsed_ms(&start) < timeout) {`). Sockets that do not open are a window
/// nobody answers: nothing sent, nothing recorded, no wait.
#[cfg(feature = "scout-datagram")]
pub(crate) fn scout_once<T: LookupSockets>(
    clock: &dyn ClockSource,
    ask: &ScoutAsk,
    sockets: &AskSockets<'_>,
    table: &mut HelloTable<'_>,
) {
    let port: &'static LookupPort = const { &LookupPort::of::<T>() };
    let mut place = MaybeUninit::<Option<T>>::uninit();
    // SAFETY: the place is this frame's, laid out as the port's sockets are, holds no value, and
    // outlives the port's place, which alone reaches it.
    let at = unsafe { PortPlace::over(port, NonNull::from(&mut place).cast()) };
    run_on(&at, clock, ask, sockets, table);
}

/// [`scout_once`] over the sockets at `at`: one body for every type of sockets.
#[cfg(feature = "scout-datagram")]
fn run_on(
    at: &PortPlace,
    clock: &dyn ClockSource,
    ask: &ScoutAsk,
    sockets: &AskSockets<'_>,
    table: &mut HelloTable<'_>,
) {
    let windows = Windows {
        exit_on_first: false,
        again: false,
    };
    let Some(mut scouting) = Scouting::begin(at, ask, sockets, ask.zid, windows, clock.now_us())
    else {
        return;
    };
    loop {
        // A Hello the table keeps holds the bytes it was read into, so the room each datagram is
        // read into is asked of the table again after each.
        loop {
            let (takes, room) = table.reading();
            if !scouting.read(at, takes, room) {
                break;
            }
        }
        if !scouting.step(at, clock.now_us()) {
            break;
        }
        at.wait(IDLE_WAIT_MS);
    }
}

#[cfg(all(test, feature = "std", feature = "scout-datagram"))]
mod tests;
