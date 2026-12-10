// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A client's lookup of its node in its dial walk. The dial role's face of a session that states
//! no endpoint to dial looks for the first node that answers its scouting and dials where that
//! node answers, at its open, as zenoh's client and zenoh-pico's open do
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `self.connect_first(&sockets, autoconnect, &addr, timeout)`,
//! `vendor/zenoh-pico/src/net/session.c` @
//! `_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`), and,
//! under the session's `lookup-after-loss` policy, each time its walk starts again after a loss, as
//! zenoh-pico's reopen does (`vendor/zenoh-pico/src/net/session.c` @
//! `z_result_t ret = _z_open(&zs, &s->_config, &s->_local_zid);`).
//!
//! The lookup is the dial of the walk's first row: the face's life asks for it as for any dial,
//! and the session's read steps it as a dial under way, so it runs on no thread and no task of its
//! own. The window's rules are the session's (`wz_session_core::scouting_host::window`), and its
//! record keeps the first Hello whole ([`FirstHello`]). The sockets are opened as a look begins
//! and let go of as it ends, in a place the open lays out in the session's arena
//! (`HeldPlaces::with_lookup`), which holds the record and the bytes each look reads into after
//! them, so a look after the open takes no memory. Which sockets is the
//! ABI's: a socket for each interface on a host (`scout::LookMembers`), one datagram socket where
//! the platform walks no interface (`scout_datagram::LookSocket`), each made into the one table of
//! calls the engine reads ([`LookupPort`]).

use alloc::string::String;
use core::alloc::Layout;
use core::ptr::NonNull;

use wz_capi_port::ScoutAsk;

use crate::open_source::{as_written, EndpointReading};
use wz_runtime_coop::faces::NodeZid;
use wz_session_core::caps;
use wz_session_core::credential_identity::zid_from_wire;
use wz_session_core::locator_directory::LocatorText;
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::scouting_host::hello_table::{FirstHello, FIRST_HELLO_BYTES};
use wz_session_core::scouting_host::window::ScoutWindow;
use wz_session_core::scouting_host::{ScoutParams, SCOUT_INITIAL_PERIOD_MS, SCOUT_MAX_PERIOD_MS};
use wz_session_core::session_zid::SessionZid;

/// What a session whose node is looked up asks of its walk (`DialFrom::LookedUp`).
#[derive(Clone)]
pub struct LookAsk {
    /// The sockets the look asks by, of the ABI's platform, whose place the ABI's held places lay
    /// out (`HeldPlaces::with_lookup` of [`LookupPort::layout`]).
    pub port: &'static LookupPort,
    /// The Scout each window asks, its roles and its group, and the budget of a look:
    /// `scouting/timeout`.
    pub scout: ScoutAsk,
    /// How a host's sockets are opened.
    pub sockets: LookSockets,
    /// Whether each Scout names the session's own zid, as zenoh-pico's lookup names its session's
    /// (`vendor/zenoh-pico/src/net/session.c` @
    /// `_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`);
    /// `false` for the zid the Scout itself names (`scout`), none in zenoh's client's.
    pub names_session: bool,
    /// Whether a look asks again within its budget, a Scout at the start of each window and each
    /// window twice the last, as zenoh's lookup surveys (`crate::scout::survey`); `false` for one
    /// window of the whole budget, as zenoh-pico's.
    pub asks_again: bool,
    /// Whether the walk looks again each time it starts again after a loss: the session's
    /// `lookup-after-loss` policy. Off, as zenoh's client, the session goes on without the node it
    /// lost.
    pub after_loss: bool,
    /// The most endpoints of the node it finds the walk dials, which the session's dial rows hold
    /// (`engine::dial_rows`): as its creator's runtime limits state them ([`Self::dials_under`]).
    pub dials: usize,
}

impl LookAsk {
    /// The most endpoints a walk that looks its node up dials under `limits`, the node's runtime
    /// limits: those of the node's Hello a lookup keeps (`SCOUT_HELLO_LOCATORS`), within the
    /// endpoints the node dials at most (`MAX_STATIC_CONNECT`), which a statement may hold to
    /// fewer than the build's.
    pub fn dials_under(limits: &wz_session_core::limits::RuntimeLimits) -> usize {
        let hello = caps::SCOUT_HELLO_LOCATORS;
        limits
            .max_static_connect()
            .most()
            .map_or(hello, |most| most.min(hello))
    }
}

/// How a host's lookup sockets are opened, as zenoh's scout reads them from its config
/// (`zenoh/src/api/scouting.rs` @ `Runtime::bind_ucast_port(iface, multicast_ttl).ok()`).
#[derive(Clone, Debug)]
pub struct LookSockets {
    /// `scouting/multicast/interface`: the interfaces the Scout leaves by, each an address or an
    /// interface's name, comma-separated; `None` for upstream's `auto`.
    pub interface: Option<String>,
    /// `scouting/multicast/ttl`: the Scout's hop limit, `None` for the system's.
    pub ttl: Option<u32>,
    /// Whether the Scout is looped back to this host's own sockets: the session's
    /// `multicast-loopback` policy.
    pub loopback: MulticastLoopback,
}

/// The sockets a look asks by, of the ABI's platform: opened when a look begins, read by the
/// session's read while it runs, and dropped when it ends.
pub trait LookupSockets: Sized + Send + 'static {
    /// The sockets a look of `ask` asks by; `None` where none opens, a look nobody answers.
    fn open(ask: &LookAsk) -> Option<Self>;
    /// Write `scout` from every socket that asks: whether one sent it.
    fn send(&mut self, scout: &[u8]) -> bool;
    /// Read every datagram waiting into `buffer`, handing each to `on_datagram`. A socket whose
    /// read fails is let go of.
    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8]));
    /// Whether no socket is left to read.
    fn gone(&self) -> bool;
}

/// A port's read of every datagram waiting at its place (`LookupSockets::drain`).
type Drain = unsafe fn(NonNull<u8>, &mut [u8], &mut dyn FnMut(&[u8]));

/// The calls of one type of [`LookupSockets`], over the place the open laid out for them
/// (`HeldPlaces::with_lookup`): each a forward to the type's own, so the engine that reads them
/// is one body for every platform's sockets. An ABI names its table as a `static`, which the
/// places of its sessions name: two tables are the same where they are the same `static`.
pub struct LookupPort {
    layout: Layout,
    /// Where in the place the lookup's buffers lie, after the sockets ([`LookBuffers`]).
    buffers_at: usize,
    init: unsafe fn(NonNull<u8>),
    open: unsafe fn(NonNull<u8>, &LookAsk) -> bool,
    send: unsafe fn(NonNull<u8>, &[u8]) -> bool,
    drain: Drain,
    gone: unsafe fn(NonNull<u8>) -> bool,
    close: unsafe fn(NonNull<u8>),
}

impl LookupPort {
    /// The table of `T`'s calls.
    pub const fn of<T: LookupSockets>() -> Self {
        let (layout, buffers_at) = place_of::<T>();
        Self {
            layout,
            buffers_at,
            init: init::<T>,
            open: open::<T>,
            send: send::<T>,
            drain: drain::<T>,
            gone: gone::<T>,
            close: close::<T>,
        }
    }

    /// The layout of the place a lookup holds: its sockets, then the record of the Hello its look
    /// took and the bytes each datagram is read into ([`LookBuffers`]).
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

/// What a look reads into and keeps of the Hello it takes, in the lookup's place after its
/// sockets: laid out only where a session may look its node up, and written in place, so neither
/// the session's state nor the frame of the open that makes the lookup holds these bytes.
struct LookBuffers {
    record: FirstHello,
    buffer: [u8; FIRST_HELLO_BYTES],
}

// A lookup's place is given back with no drop of its buffers.
const _: () = assert!(!core::mem::needs_drop::<LookBuffers>());

/// The layout of the place of a port of `T` and where its buffers lie in it: the sockets first,
/// where each forward reads them, then the buffers at their alignment. Where the two are past the
/// address space, the sockets' layout and an offset no place reaches, which `Lookup::placed`
/// refuses.
const fn place_of<T>() -> (Layout, usize) {
    let sockets = Layout::new::<Option<T>>();
    let buffers = Layout::new::<LookBuffers>();
    let align = if sockets.align() > buffers.align() {
        sockets.align()
    } else {
        buffers.align()
    };
    if let Some(at) = sockets.size().checked_next_multiple_of(buffers.align()) {
        if let Some(size) = at.checked_add(buffers.size()) {
            if let Ok(layout) = Layout::from_size_align(size, align) {
                return (layout, at);
            }
        }
    }
    (sockets, usize::MAX)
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
unsafe fn open<T: LookupSockets>(place: NonNull<u8>, ask: &LookAsk) -> bool {
    // SAFETY: the caller's contract.
    let held = unsafe { sockets::<T>(place) };
    *held = T::open(ask);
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
    on_datagram: &mut dyn FnMut(&[u8]),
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
unsafe fn close<T>(place: NonNull<u8>) {
    // SAFETY: the caller's contract.
    *unsafe { sockets::<T>(place) } = None;
}

/// Where a step of a look leaves it ([`Lookup::step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LookStep {
    /// No look is under way.
    Idle,
    /// The look waits for a Hello.
    Waiting,
    /// A node answered: its locators are the walk's to write ([`Lookup::write_rows`]).
    Found,
    /// No node answered within the look's budget, or the look has no socket left.
    NoneFound,
}

/// What a dial walk that looks its node up keeps: the place of its sockets and the port they are
/// opened through, the look under way, the record of the Hello it took and the bytes each datagram
/// is read into, both in that place ([`LookBuffers`]), and the node the last look found.
pub(crate) struct Lookup {
    port: &'static LookupPort,
    place: NonNull<u8>,
    /// The allocation of the place where the tables take their memory on use, given back after
    /// the sockets in it were let go of.
    #[cfg(wz_on_use)]
    _block: crate::arena::OwnHandle,
    looking: Option<Looking>,
    /// The buffers in the place, which `placed` wrote.
    buffers: NonNull<LookBuffers>,
    found: Option<NodeZid>,
    /// How each locator a node answered with is read into the text the walk dials: the ABI's
    /// reading of the endpoints it states (`OpenEndpoints::reading`).
    reading: EndpointReading,
}

// SAFETY: the place is the session's arena's, laid out for this lookup alone, and reached only
// through `&mut self`; the sockets held there are `Send` (`LookupSockets`), and its buffers are
// bytes.
unsafe impl Send for Lookup {}
// SAFETY: a shared reference reads none of the place.
unsafe impl Sync for Lookup {}

/// The look under way: its window, when its budget ends and when its window does, and the length
/// of that window, which the next one doubles where the look asks again.
struct Looking {
    window: ScoutWindow,
    /// The zid each Scout of the look names.
    asker: Option<SessionZid>,
    until_ms: u64,
    window_end_ms: u64,
    period_ms: u64,
}

impl Lookup {
    /// A lookup whose sockets are opened through `port` in `held`, the place the open claimed for
    /// them, which holds no value; `None` where there is none, or it is too small for the port's
    /// sockets or aligned short of them.
    ///
    /// # Safety
    /// The place is valid for reads and writes of its bytes for as long as the lookup is, and
    /// reached by nothing else.
    #[cfg(not(wz_on_use))]
    pub(crate) unsafe fn new(
        port: &'static LookupPort,
        held: Option<crate::arena::HandlePlace>,
    ) -> Option<Self> {
        let held = held?;
        // SAFETY: the caller's contract.
        let place = unsafe { Self::placed(port, held.as_ptr(), held.bytes()) }?;
        Some(Self::over(port, place))
    }

    /// [`Self::new`] in a place of its own, which the lookup holds and gives back.
    ///
    /// # Safety
    /// As [`Self::new`].
    #[cfg(wz_on_use)]
    pub(crate) unsafe fn new(
        port: &'static LookupPort,
        held: Option<crate::arena::OwnHandle>,
    ) -> Option<Self> {
        let block = held?;
        let at = block.place();
        // SAFETY: the caller's contract.
        let place = unsafe { Self::placed(port, at.as_ptr(), at.bytes()) }?;
        Some(Self::over(port, place, block))
    }

    /// `place`, of `bytes`, written with no sockets of `port`'s and buffers that hold no Hello;
    /// `None` where it is too small for them or aligned short of them.
    ///
    /// # Safety
    /// As [`Self::new`].
    unsafe fn placed(
        port: &'static LookupPort,
        place: NonNull<u8>,
        bytes: usize,
    ) -> Option<NonNull<u8>> {
        let layout = port.layout();
        let aligned = place.as_ptr().align_offset(layout.align()) == 0;
        let holds_buffers = port
            .buffers_at
            .checked_add(core::mem::size_of::<LookBuffers>())
            .is_some_and(|end| end <= bytes);
        if layout.size() > bytes || !aligned || !holds_buffers {
            return None;
        }
        // SAFETY: the place holds the port's layout, aligned, and no value; the buffers lie inside
        // it at their alignment (`place_of`), and each field is written where it stays.
        unsafe {
            (port.init)(place);
            let buffers = place.as_ptr().add(port.buffers_at).cast::<LookBuffers>();
            core::ptr::addr_of_mut!((*buffers).record).write(FirstHello::new());
            core::ptr::addr_of_mut!((*buffers).buffer).write_bytes(0, 1);
        }
        Some(place)
    }

    /// A lookup over `place`, which `placed` wrote, in `block` where the tables take their memory
    /// on use.
    fn over(
        port: &'static LookupPort,
        place: NonNull<u8>,
        #[cfg(wz_on_use)] block: crate::arena::OwnHandle,
    ) -> Self {
        // SAFETY: `placed` held the place to the port's layout, which holds the buffers at
        // `buffers_at`; a place is never null.
        let buffers = unsafe { place.add(port.buffers_at) }.cast::<LookBuffers>();
        Self {
            port,
            place,
            #[cfg(wz_on_use)]
            _block: block,
            looking: None,
            buffers,
            found: None,
            reading: as_written,
        }
    }

    /// Read each locator a node answers with as `reading` reads it: the ABI's reading of the
    /// endpoints its open states, so a found locator is dialled as a stated one would be.
    pub(crate) fn read_found_by(&mut self, reading: EndpointReading) {
        self.reading = reading;
    }

    /// Begin a look as `ask` says at `now_us`, its Scouts naming `asker`: the node a look before
    /// found forgotten, the sockets opened and the first Scout sent. `false` where no socket
    /// opens: the look ends at once with no node.
    pub(crate) fn begin(&mut self, ask: &LookAsk, asker: Option<SessionZid>, now_us: u64) -> bool {
        self.end();
        self.found = None;
        let record = &mut self.buffers_mut().record;
        record.clear();
        record.read_chains_by(ask.scout.chains, ask.scout.chain_rules);
        // SAFETY: `new` wrote the place for the port's sockets, which only this lookup reaches.
        if !unsafe { (self.port.open)(self.place, ask) } {
            return false;
        }
        // Read rounded up, as a window reads its start, so the budget is the least time it runs.
        let now_ms = now_us.div_ceil(1000);
        let budget_ms = ask.scout.budget_ms;
        let period_ms = if ask.asks_again {
            SCOUT_INITIAL_PERIOD_MS.min(budget_ms)
        } else {
            budget_ms
        };
        let window = Self::window_of(self.port, self.place, ask, asker, now_ms, period_ms);
        self.looking = Some(Looking {
            window,
            asker,
            until_ms: now_ms.saturating_add(budget_ms),
            window_end_ms: now_ms.saturating_add(period_ms),
            period_ms,
        });
        true
    }

    /// Read what the sockets hold and the clock at `now_us` for the look under way of `ask`:
    /// where the look stands. A look that found its node or none lets its sockets go.
    pub(crate) fn step(&mut self, ask: &LookAsk, now_us: u64) -> LookStep {
        let Some(looking) = self.looking.as_mut() else {
            return LookStep::Idle;
        };
        let window = &mut looking.window;
        // SAFETY: `placed` wrote the buffers, which only this lookup reaches.
        let LookBuffers { record, buffer } = unsafe { self.buffers.as_mut() };
        // SAFETY: as in `begin`.
        unsafe {
            (self.port.drain)(self.place, buffer, &mut |datagram| {
                // A datagram read after the window ended is no answer to it.
                if !window.resolved() {
                    window.datagram(record, datagram);
                }
            });
        }
        let now_ms = now_us / 1000;
        window.tick(now_ms);
        if record.hello().is_some() {
            self.end();
            return LookStep::Found;
        }
        // SAFETY: as in `begin`.
        let gone = unsafe { (self.port.gone)(self.place) };
        if !gone && !window.resolved() {
            return LookStep::Waiting;
        }
        if gone || !ask.asks_again || now_ms >= looking.until_ms {
            self.end();
            return LookStep::NoneFound;
        }
        // A window ends early only where its Scout could not be sent; the next Scout still waits
        // for the end of its period, as zenoh's does after a failed send.
        if now_ms < looking.window_end_ms {
            return LookStep::Waiting;
        }
        let period_ms = looking.period_ms.saturating_mul(2).min(SCOUT_MAX_PERIOD_MS);
        let window_ms = period_ms.min(looking.until_ms.saturating_sub(now_ms));
        looking.window =
            Self::window_of(self.port, self.place, ask, looking.asker, now_ms, window_ms);
        looking.period_ms = period_ms;
        looking.window_end_ms = now_ms.saturating_add(window_ms);
        LookStep::Waiting
    }

    /// A window of `window_ms` from `now_ms` over the sockets `port` holds at `place`, its Scout
    /// naming `asker` sent from them: read apart from the look under way, which the caller
    /// replaces.
    fn window_of(
        port: &'static LookupPort,
        place: NonNull<u8>,
        ask: &LookAsk,
        asker: Option<SessionZid>,
        now_ms: u64,
        window_ms: u64,
    ) -> ScoutWindow {
        let mut window = ScoutWindow::new(ScoutParams {
            what: ask.scout.what,
            zid: asker,
            timeout_ms: window_ms,
            exit_on_first: true,
        });
        window.read_verdicts(ask.scout.rx_verdicts);
        // SAFETY: as in `begin`.
        let sent = window
            .open()
            .is_some_and(|scout| unsafe { (port.send)(place, scout.as_slice()) });
        window.sent(now_ms, sent);
        window
    }

    /// End the look under way, its sockets let go of: whether one was under way.
    pub(crate) fn give_up(&mut self) -> bool {
        let was = self.looking.is_some();
        self.end();
        was
    }

    /// The look ended, its sockets let go of.
    fn end(&mut self) {
        self.looking = None;
        // SAFETY: as in `begin`.
        unsafe { (self.port.close)(self.place) };
    }

    /// Hand each locator of the node the last look found to `write`, read as the ABI reads its
    /// endpoints ([`Self::read_found_by`]), in the order its Hello names them, as many as a
    /// Hello's row holds: the number `write` took. The node is kept for each link dialled to it
    /// ([`Self::found`]).
    pub(crate) fn write_rows(&mut self, mut write: impl FnMut(&str) -> bool) -> usize {
        // SAFETY: as in `step`.
        let Some(hello) = unsafe { self.buffers.as_ref() }.record.hello() else {
            return 0;
        };
        let mut views = [""; caps::SCOUT_HELLO_LOCATORS];
        let Some(summary) = hello.read(&mut views) else {
            return 0;
        };
        self.found = zid_from_wire(summary.zid);
        let reading = self.reading;
        views
            .get(..summary.kept)
            .unwrap_or_default()
            .iter()
            .filter(|text| {
                let mut kept = LocatorText::new();
                write(reading(text, &mut kept))
            })
            .count()
    }

    /// When the look under way ends unanswered, on the session's clock in microseconds: the
    /// deadline of the walk's dial that the look is. `None` where no look is under way.
    pub(crate) fn until_us(&self) -> Option<u64> {
        self.looking
            .as_ref()
            .map(|looking| looking.until_ms.saturating_mul(1000))
    }

    /// The buffers in the lookup's place.
    fn buffers_mut(&mut self) -> &mut LookBuffers {
        // SAFETY: `placed` wrote the buffers, which only this lookup reaches, through `&mut self`.
        unsafe { self.buffers.as_mut() }
    }

    /// The node the last look found, whose zid the InitAck of each link dialled to it must carry;
    /// `None` before a look found one.
    pub(crate) fn found(&self) -> Option<NodeZid> {
        self.found
    }
}

impl Drop for Lookup {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(all(test, feature = "std", not(wz_on_use)))]
mod tests;
