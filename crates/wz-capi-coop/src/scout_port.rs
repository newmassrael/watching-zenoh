// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one stepped scout every host of a window drives: the sockets it asks by, through the one
//! function of their calls ([`LookupPort`]) over a place laid out for them, and the windows it
//! runs over them (`Scouting`), each step reading what the sockets hold and the clock it is handed.
//!
//! A dial walk's lookup (`crate::look_up`) steps it at each turn of the session's read, which
//! waits; `z_scout` runs it to the end of its budget on the caller's thread (`scout_once`), the
//! sockets on its own frame. One body for both, and for every platform's sockets: zenoh-pico's open
//! looks its node up by the scout's own loop (`vendor/zenoh-pico/src/net/session.c` @
//! `_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`). The
//! one driver is the stepped one, since a lookup that blocked the read for its budget would stall
//! every other face's turn.

#[cfg(feature = "lookup-walk")]
use core::alloc::Layout;
#[cfg(feature = "scout-datagram")]
use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_capi_port::ScoutAsk;
use wz_runtime_coop::udp_link::ReadDatagram;
use wz_runtime_coop::ClockSource;
use wz_session_core::policy::MulticastLoopback;
#[cfg(feature = "scout-datagram")]
use wz_session_core::scouting_host::held_hello::HeldHello;
use wz_session_core::scouting_host::held_hello::HelloMarks;
use wz_session_core::scouting_host::window::ScoutWindow;
#[cfg(feature = "scout-datagram")]
use wz_session_core::scouting_host::window::IDLE_WAIT_MS;
use wz_session_core::scouting_host::ScoutParams;
#[cfg(feature = "scout-survey")]
use wz_session_core::scouting_host::{SCOUT_INITIAL_PERIOD_MS, SCOUT_MAX_PERIOD_MS};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::transport_refusal::LinkOpenError;

/// What a scout's ask sockets are opened with beyond its ask, as zenoh's scout reads them from
/// its config (`zenoh/src/api/scouting.rs` @ `Runtime::bind_ucast_port(iface, multicast_ttl).ok()`)
/// and zenoh-pico's from its locator's `#iface=`.
#[derive(Clone, Copy, Debug)]
pub struct AskSockets<'a> {
    /// The interfaces the Scout leaves by, each an address or an interface's name,
    /// comma-separated: zenoh's `scouting/multicast/interface`, or the one zenoh-pico's `#iface=`
    /// names; `None` for upstream's `auto`, every interface that is up and can carry multicast.
    pub interface: Option<&'a str>,
    /// Whether `interface` is a locator's `#iface=`, and not the config key's.
    pub of_locator: OfLocator,
    /// `scouting/multicast/ttl`: the Scout's hop limit, `None` for the system's.
    pub ttl: Option<u32>,
    /// Whether the Scout is looped back to this host's own sockets: the session's
    /// `multicast-loopback` policy.
    pub loopback: MulticastLoopback,
}

/// Whether the text of an interface is a locator's `#iface=`, where the word `auto` is the one
/// interface a group of that locator is joined on (`wz_session_core::group_locator::IFACE_AUTO`). A
/// build without `group-interface-auto` reads the word as a name in any text, and this holds nothing
/// there.
#[derive(Clone, Copy, Debug)]
pub struct OfLocator(#[cfg(feature = "group-interface-auto")] bool);

impl OfLocator {
    /// A locator's.
    pub const YES: Self = Self(
        #[cfg(feature = "group-interface-auto")]
        true,
    );
    /// The config key's.
    pub const NO: Self = Self(
        #[cfg(feature = "group-interface-auto")]
        false,
    );

    /// Whether `name`, of that text, leaves the interface to the library.
    #[cfg(all(feature = "group-interface-auto", feature = "scout"))]
    pub(crate) fn leaves(self, name: &str) -> bool {
        self.0 && name == wz_session_core::group_locator::IFACE_AUTO
    }
}

/// The sockets a scout asks by, of the ABI's platform: opened when it begins, read while it runs,
/// and dropped when it ends.
pub trait LookupSockets: Sized + Send + 'static {
    /// The sockets a scout of `ask` asks by, opened as `sockets` states, or why none opened, a
    /// scout nobody answers.
    fn open(ask: &ScoutAsk, sockets: &AskSockets<'_>) -> Result<Self, LinkOpenError>;
    /// Write `scout` from every socket that asks: whether one sent it.
    fn send(&mut self, scout: &[u8]) -> bool;
    /// Read the datagrams waiting one at a time, each to the start of `buffer`, handing each to
    /// `taker` while it answers `true` ([`Taker::take`]): `buffer` is left as the one it
    /// answered `false` to was read. A datagram longer than `buffer` is handed on as the head of
    /// it the buffer took, told cut, and a socket whose read fails is let go of.
    fn drain(&mut self, buffer: &mut [u8], taker: &mut Taker<'_>);
    /// Whether no socket is left to read.
    fn gone(&self) -> bool;
    /// Wait up to `ms` milliseconds for a datagram on any socket, returning at once when one
    /// has one: what a scout run on the caller's thread waits on between its reads.
    fn wait(&mut self, ms: u32);
}

/// A call of a port's sockets at their place (`port_call`).
enum PortCall<'c, 't> {
    /// The layout of the place of a lookup over the sockets (`look_up::place_of`). Reads no place.
    #[cfg(feature = "lookup-walk")]
    Look(&'c mut Layout),
    /// Write no sockets at the place, which holds no value to drop.
    Init,
    /// Open the sockets, why none did written where it says.
    Open(&'c ScoutAsk, &'c AskSockets<'c>, &'c mut LinkOpenError),
    Send(&'c [u8]),
    Drain(&'c mut [u8], &'c mut Taker<'t>),
    Gone,
    #[cfg(feature = "scout-datagram")]
    Wait(u32),
    Close,
}

/// The calls of one type of [`LookupSockets`], over the place laid out for them, as the one
/// function that makes each: the driver that reads them is one body for every platform's sockets,
/// and an image holds no table of them, whose addresses a loader would relocate.
#[derive(Clone, Copy)]
pub struct LookupPort(unsafe fn(NonNull<u8>, PortCall<'_, '_>) -> bool);

impl LookupPort {
    /// The calls of `T`.
    pub const fn of<T: LookupSockets>() -> Self {
        Self(port_call::<T>)
    }

    /// The layout of the place of a lookup over the sockets.
    #[cfg(feature = "lookup-walk")]
    pub(crate) fn look(self) -> Layout {
        let mut look = Layout::new::<()>();
        // SAFETY: the call reads no place.
        unsafe { (self.0)(NonNull::dangling(), PortCall::Look(&mut look)) };
        look
    }

    /// Whether the calls are the ones `other` makes.
    #[cfg(all(test, feature = "lookup-walk", feature = "open-plan"))]
    pub(crate) fn is(self, other: Self) -> bool {
        core::ptr::fn_addr_eq(self.0, other.0)
    }
}

/// The sockets of a port of `T` at `place`.
///
/// # Safety
/// `place` is a place of `Option<T>`'s layout that [`PortCall::Init`] wrote, reached by nothing
/// else for the borrow.
unsafe fn sockets_at<'a, T>(place: NonNull<u8>) -> &'a mut Option<T> {
    // SAFETY: the caller's contract.
    unsafe { place.cast::<Option<T>>().as_mut() }
}

/// The call `call` of the sockets of a port of `T` at `place`: what a send and an open came to,
/// whether no socket is left for [`PortCall::Gone`], and `true` for a call that answers nothing.
///
/// # Safety
/// As [`sockets_at`]; for [`PortCall::Init`], a place valid for writes that holds no value to
/// drop; for a call that reads no place, any.
// Out of line, so a type's calls are one function, whose address names them.
#[inline(never)]
unsafe fn port_call<T: LookupSockets>(place: NonNull<u8>, call: PortCall<'_, '_>) -> bool {
    match call {
        #[cfg(feature = "lookup-walk")]
        PortCall::Look(look) => {
            *look = const { crate::look_up::place_of(Layout::new::<Option<T>>()) };
            true
        }
        PortCall::Init => {
            // SAFETY: the caller's contract for this call.
            unsafe { place.cast::<Option<T>>().write(None) };
            true
        }
        PortCall::Open(ask, sockets, why) => {
            // SAFETY: the caller's contract.
            let held = unsafe { sockets_at::<T>(place) };
            *held = T::open(ask, sockets).map_err(|refused| *why = refused).ok();
            held.is_some()
        }
        // SAFETY: the caller's contract.
        PortCall::Send(scout) => unsafe { sockets_at::<T>(place) }
            .as_mut()
            .is_some_and(|held| held.send(scout)),
        PortCall::Drain(buffer, taker) => {
            // SAFETY: the caller's contract.
            if let Some(held) = unsafe { sockets_at::<T>(place) } {
                held.drain(buffer, taker);
            }
            true
        }
        // SAFETY: the caller's contract.
        PortCall::Gone => unsafe { sockets_at::<T>(place) }
            .as_ref()
            .is_none_or(T::gone),
        #[cfg(feature = "scout-datagram")]
        PortCall::Wait(ms) => {
            // SAFETY: the caller's contract.
            if let Some(held) = unsafe { sockets_at::<T>(place) } {
                held.wait(ms);
            }
            true
        }
        PortCall::Close => {
            // SAFETY: the caller's contract.
            *unsafe { sockets_at::<T>(place) } = None;
            true
        }
    }
}

/// The sockets of a port in the place laid out for them, let go of when it is dropped.
pub(crate) struct PortPlace {
    port: LookupPort,
    place: NonNull<u8>,
}

impl PortPlace {
    /// `place`, which holds the port's layout, aligned for it, written with no sockets of `port`'s.
    ///
    /// # Safety
    /// The place is of the port's layout, valid for reads and writes for as long as the value is,
    /// holds no value to drop, and is reached by nothing else.
    pub(crate) unsafe fn over(port: LookupPort, place: NonNull<u8>) -> Self {
        // SAFETY: the caller's contract.
        unsafe { (port.0)(place, PortCall::Init) };
        Self { port, place }
    }

    /// Where the sockets lie, by the pointer the value was made over.
    #[cfg(feature = "lookup-walk")]
    pub(crate) fn at(&self) -> NonNull<u8> {
        self.place
    }

    /// The call `call` of the sockets.
    fn call(&self, call: PortCall<'_, '_>) -> bool {
        // SAFETY: `over` wrote the place for the port's sockets, which only this value reaches.
        unsafe { (self.port.0)(self.place, call) }
    }

    /// Open the sockets of a scout of `ask`, as `sockets` states: whether one opened, and in
    /// `why` why none did.
    fn open(&self, ask: &ScoutAsk, sockets: &AskSockets<'_>, why: &mut LinkOpenError) -> bool {
        self.call(PortCall::Open(ask, sockets, why))
    }

    fn send(&self, scout: &[u8]) -> bool {
        self.call(PortCall::Send(scout))
    }

    fn drain(&self, buffer: &mut [u8], taker: &mut Taker<'_>) {
        self.call(PortCall::Drain(buffer, taker));
    }

    /// Whether no socket is left to read ([`LookupSockets::gone`]).
    pub(crate) fn gone(&self) -> bool {
        self.call(PortCall::Gone)
    }

    #[cfg(feature = "scout-datagram")]
    fn wait(&self, ms: u32) {
        self.call(PortCall::Wait(ms));
    }

    /// Let the sockets go.
    pub(crate) fn close(&self) {
        self.call(PortCall::Close);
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
/// whole budget, as zenoh-pico's, which is the one scout of a build without `scout-survey`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Windows {
    pub(crate) exit_on_first: bool,
    pub(crate) again: bool,
}

/// A scout under way: its window, and for one that may ask again whether it does and when its
/// budget ends. A scout of one window ends with it, and a window holds its own end and its length,
/// which the next one doubles.
pub(crate) struct Scouting {
    window: ScoutWindow,
    #[cfg(feature = "scout-survey")]
    again: bool,
    #[cfg(feature = "scout-survey")]
    until_ms: u64,
    /// Whether one of its Scouts left a socket ([`Self::asked`]).
    #[cfg(feature = "lookup-walk")]
    asked: bool,
}

impl Scouting {
    /// Begin a scout of `ask` over the sockets `at` opens as `sockets` states, its Scouts naming
    /// `asker` and its windows asked as `windows` says: the first Scout sent. `None` where no
    /// socket opens, why in `why`: a scout nobody answers.
    ///
    /// `clock` is read once the Scout left, so none of the budget goes to the walk of the
    /// interfaces or to the sockets' opening, however long the host holds them: zenoh-pico's scout
    /// starts its clock there too (`vendor/zenoh-pico/src/session/scout.c` @
    /// `z_clock_t start = z_clock_now();`).
    ///
    /// Out of line, as [`Self::read_one`], [`Self::turn`] and the window it opens are: the lookup's walk and the
    /// scout's own loop each call them.
    #[inline(never)]
    pub(crate) fn begin(
        at: &PortPlace,
        ask: &ScoutAsk,
        sockets: &AskSockets<'_>,
        asker: Option<SessionZid>,
        windows: Windows,
        clock: &dyn ClockSource,
        why: &mut LinkOpenError,
    ) -> Option<Self> {
        if !at.open(ask, sockets, why) {
            return None;
        }
        #[cfg(feature = "scout-survey")]
        let period_ms = if windows.again {
            SCOUT_INITIAL_PERIOD_MS.min(ask.budget_ms)
        } else {
            ask.budget_ms
        };
        #[cfg(not(feature = "scout-survey"))]
        let period_ms = ask.budget_ms;
        debug_assert!(
            cfg!(feature = "scout-survey") || !windows.again,
            "a build without scout-survey asks once"
        );
        let params = ScoutParams {
            what: ask.what,
            zid: asker,
            timeout_ms: period_ms,
            exit_on_first: windows.exit_on_first,
        };
        let (mut window, sent) = Self::ask(at, params, ask.rx_verdicts);
        // Read rounded up, as a window reads its start, so the budget is the least time it runs.
        let now_ms = clock.now_us().div_ceil(1000);
        window.sent(now_ms, sent);
        Some(Self {
            window,
            #[cfg(feature = "scout-survey")]
            again: windows.again,
            #[cfg(feature = "scout-survey")]
            until_ms: now_ms.saturating_add(ask.budget_ms),
            #[cfg(feature = "lookup-walk")]
            asked: sent,
        })
    }

    /// A window of `params` whose Scout was handed to the sockets at `at`, and whether one sent it:
    /// what its start is told with ([`ScoutWindow::sent`]).
    #[cfg_attr(feature = "scout-survey", inline(never))]
    fn ask(at: &PortPlace, params: ScoutParams, verdicts: bool) -> (ScoutWindow, bool) {
        let mut window = ScoutWindow::new(params);
        window.read_verdicts(verdicts);
        let sent = window.open().is_some_and(|scout| at.send(scout.as_slice()));
        (window, sent)
    }

    /// Whether a Scout of the scout left a socket: one that ends with no Hello was answered by no
    /// node only where one did.
    #[cfg(feature = "lookup-walk")]
    pub(crate) fn asked(&self) -> bool {
        self.asked
    }

    /// Read one datagram the sockets at `at` hold into `bytes`, over whatever lay there, a Hello
    /// the window takes marked in `takes`: whether there may be another to read, which there is not
    /// once none was there or a window that ends at the first Hello took it.
    ///
    /// One a call, as the bytes of a Hello taken are its reader's before the next is read into
    /// them.
    // Out of line: the lookup's walk and the scout's own loop each call it.
    #[inline(never)]
    pub(crate) fn read_one(
        &mut self,
        at: &PortPlace,
        takes: &mut HelloMarks,
        bytes: &mut [u8],
    ) -> bool {
        let mut taker = Taker {
            window: &mut self.window,
            takes,
            read: false,
        };
        at.drain(bytes, &mut taker);
        taker.read && !self.answered()
    }

    /// Read the clock at `now_us`, every datagram that was waiting read before it
    /// ([`Self::read_one`]): whether the scout goes on. It ends when its budget has passed, its
    /// sockets are gone, or a window that ends at the first Hello took one.
    // Out of line, as `Self::read_one` is.
    #[inline(never)]
    pub(crate) fn turn(&mut self, at: &PortPlace, now_us: u64) -> bool {
        let now_ms = now_us / 1000;
        self.window.tick(now_ms);
        if at.gone() {
            return false;
        }
        if !self.window.resolved() {
            return true;
        }
        #[cfg(feature = "scout-survey")]
        {
            self.asks_again(at, now_us)
        }
        #[cfg(not(feature = "scout-survey"))]
        {
            false
        }
    }

    /// Whether the window took the Hello it ends at. A scout that asks again reads on past a window
    /// over for another cause, so that what arrived before its next Scout is no answer to it; a
    /// scout of one window ends with it, whatever ended it.
    fn answered(&self) -> bool {
        #[cfg(feature = "scout-survey")]
        {
            self.window.params().exit_on_first && self.window.trace().record_hello != 0
        }
        #[cfg(not(feature = "scout-survey"))]
        {
            self.window.resolved()
        }
    }

    /// Open the next window of a scout that asks again, its last one over at `now_us`: whether the
    /// scout goes on, which one that took the Hello it ends at, asks once or is past its budget does
    /// not.
    #[cfg(feature = "scout-survey")]
    fn asks_again(&mut self, at: &PortPlace, now_us: u64) -> bool {
        let now_ms = now_us / 1000;
        if self.answered() || !self.again || now_ms >= self.until_ms {
            return false;
        }
        // A window ends early only where its Scout could not be sent; the next Scout still waits
        // for the end of its period, as zenoh's does after a failed send.
        if now_ms < self.window.ends_ms() {
            return true;
        }
        // The window's start is read rounded up, as the first's is ([`Self::begin`]), so its period is
        // the least time it runs. In the budget's last millisecond nothing is left to ask in.
        let starts_ms = now_us.div_ceil(1000);
        let left_ms = self.until_ms.saturating_sub(starts_ms);
        if left_ms == 0 {
            return true;
        }
        // The last window alone is shorter than its period, and no window follows it.
        let last = self.window.params();
        let period_ms = last.timeout_ms.saturating_mul(2).min(SCOUT_MAX_PERIOD_MS);
        let params = ScoutParams {
            timeout_ms: period_ms.min(left_ms),
            ..last.clone()
        };
        let (mut window, sent) = Self::ask(at, params, self.window.reads_verdicts());
        // The step's own reading: a Hello is taken in whichever window it is read, so only the
        // budget, counted from the first Scout, says when none came.
        window.sent(starts_ms, sent);
        self.window = window;
        #[cfg(feature = "lookup-walk")]
        {
            self.asked |= sent;
        }
        true
    }

    /// When the scout's budget ends, on the clock it is stepped by, in milliseconds.
    #[cfg(feature = "lookup-walk")]
    pub(crate) fn until_ms(&self) -> u64 {
        #[cfg(feature = "scout-survey")]
        {
            self.until_ms
        }
        #[cfg(not(feature = "scout-survey"))]
        {
            self.window.ends_ms()
        }
    }
}

/// What a drain hands each datagram it reads to ([`LookupSockets::drain`]): the window it is
/// read for and the marks of the Hello it takes. A type rather than a closure, so
/// the one body of [`Taker::take`] is what every drain calls.
pub struct Taker<'a> {
    window: &'a mut ScoutWindow,
    takes: &'a mut HelloMarks,
    /// Whether a datagram was handed over.
    read: bool,
}

impl Taker<'_> {
    /// Hand `datagram` to the window: whether the drain reads on, which it does not, as a Hello
    /// the window takes holds the bytes it was read into.
    #[inline(never)]
    pub fn take(&mut self, datagram: ReadDatagram<'_>) -> bool {
        self.read = true;
        // A datagram read after the window ended is no answer to it.
        if !self.window.resolved() {
            match datagram {
                ReadDatagram::Whole(bytes) => self.window.datagram(self.takes, bytes),
                ReadDatagram::Cut(head) => self.window.cut(head),
            }
        }
        false
    }
}

/// One window of `ask`'s whole budget over sockets of `T` held on this call's frame, as
/// `sockets` states, run on the calling thread to the end of the budget on `clock`, as
/// zenoh-pico's scout runs `_z_scout_inner` (`vendor/zenoh-pico/src/session/scout.c` @
/// `while (z_clock_elapsed_ms(&start) < timeout) {`). Each datagram is read into the first
/// `longest` of `bytes`, and each Hello the window takes handed to `on_hello` before the next is
/// read, with the bytes past it, which are `on_hello`'s for the call: every node that answers is
/// told of, however many they are. Sockets that do not open are a window nobody answers: nothing
/// sent, nothing handed over, no wait, and why is answered.
///
/// Nothing is locked while `on_hello` runs, so it may scout or open a session itself. The time it
/// takes is the window's own: what arrived meanwhile waits in the sockets and is read before the
/// clock ends the window.
#[cfg(feature = "scout-datagram")]
pub(crate) fn scout_once<T: LookupSockets>(
    clock: &dyn ClockSource,
    ask: &ScoutAsk,
    sockets: &AskSockets<'_>,
    bytes: &mut [u8],
    longest: usize,
    on_hello: impl FnMut(HeldHello<'_>, &mut [u8]),
) -> Result<(), LinkOpenError> {
    let mut place = MaybeUninit::<Option<T>>::uninit();
    // SAFETY: the place is this frame's, laid out as the port's sockets are, holds no value, and
    // outlives the port's place, which alone reaches it.
    let at = unsafe { PortPlace::over(LookupPort::of::<T>(), NonNull::from(&mut place).cast()) };
    run_on(&at, clock, ask, sockets, bytes, longest, on_hello)
}

/// [`scout_once`] over the sockets at `at`: one body for every type of sockets.
#[cfg(feature = "scout-datagram")]
fn run_on(
    at: &PortPlace,
    clock: &dyn ClockSource,
    ask: &ScoutAsk,
    sockets: &AskSockets<'_>,
    bytes: &mut [u8],
    longest: usize,
    mut on_hello: impl FnMut(HeldHello<'_>, &mut [u8]),
) -> Result<(), LinkOpenError> {
    let windows = Windows {
        exit_on_first: false,
        again: false,
    };
    let mut why = LinkOpenError::Refused;
    let begun = Scouting::begin(at, ask, sockets, ask.zid, windows, clock, &mut why);
    let Some(mut scouting) = begun else {
        return Err(why);
    };
    let longest = longest.min(bytes.len());
    let mut takes = HelloMarks::new();
    // The Hello's chain is read, as the window's other datagrams are, by the session's policies.
    takes.read_chains_by(ask.chains);
    loop {
        loop {
            let room = bytes.get_mut(..longest).unwrap_or_default();
            let more = scouting.read_one(at, &mut takes, room);
            if let Some((hello, past)) = takes.take(bytes) {
                on_hello(hello, past);
            }
            if !more {
                break;
            }
        }
        if !scouting.turn(at, clock.now_us()) {
            return Ok(());
        }
        at.wait(IDLE_WAIT_MS);
    }
}

#[cfg(all(test, feature = "std", feature = "scout-datagram"))]
mod tests;
