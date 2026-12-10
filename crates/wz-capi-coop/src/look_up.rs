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

use core::alloc::Layout;
use core::ptr::NonNull;

use alloc::string::String;

use wz_capi_port::ScoutAsk;

use crate::open_source::{as_written, EndpointReading};
use wz_runtime_coop::faces::NodeZid;
use wz_session_core::caps;
use wz_session_core::credential_identity::zid_from_wire;
use wz_session_core::locator_directory::LocatorText;
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::scouting_host::hello_table::{FirstHello, FIRST_HELLO_BYTES};
use wz_session_core::session_zid::SessionZid;

use crate::scout_port::{AskSockets, PortPlace, Scouting, Windows};
pub use crate::scout_port::{LookupPort, LookupSockets};

/// What a session whose node is looked up asks of its walk (`DialFrom::LookedUp`).
#[derive(Clone)]
pub struct LookAsk {
    /// The sockets the look asks by, of the ABI's platform, whose place the ABI's held places lay
    /// out (`HeldPlaces::with_lookup` of [`lookup_place`]).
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

/// What a look reads into and keeps of the Hello it takes, in the lookup's place after its
/// sockets: laid out only where a session may look its node up, and written in place, so neither
/// the session's state nor the frame of the open that makes the lookup holds these bytes.
struct LookBuffers {
    record: FirstHello,
    buffer: [u8; FIRST_HELLO_BYTES],
}

// A lookup's place is given back with no drop of its buffers.
const _: () = assert!(!core::mem::needs_drop::<LookBuffers>());

/// The layout of the place a lookup over `port` holds: its sockets first, where each of the
/// port's forwards reads them, then the record of the Hello its look took and the bytes each
/// datagram is read into ([`LookBuffers`]). What the open lays out for a session that may look its
/// node up (`HeldPlaces::with_lookup`).
pub const fn lookup_place(port: &LookupPort) -> Layout {
    place_of(port.layout()).0
}

/// The layout of the place of a lookup whose sockets lie in `sockets`, and where its buffers lie
/// in it, at their alignment after the sockets. Where the two are past the address space, the
/// sockets' layout and an offset no place reaches, which `Lookup::placed` refuses.
const fn place_of(sockets: Layout) -> (Layout, usize) {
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
    /// Declared before the block it lies in, so the sockets are let go of before it is given back.
    at: PortPlace,
    /// The allocation of the place where the tables take their memory on use, given back after
    /// the sockets in it were let go of.
    #[cfg(wz_on_use)]
    _block: crate::arena::OwnHandle,
    looking: Option<Scouting>,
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

impl Lookup {
    /// A lookup whose sockets are opened through `port` in `held`, the place the open claimed for
    /// them and its buffers ([`lookup_place`]), which holds no value; `None` where there is none,
    /// or it is too small for the sockets and the buffers or aligned short of them.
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
        let (at, buffers) = unsafe { Self::placed(port, held.as_ptr(), held.bytes()) }?;
        Some(Self::over(at, buffers))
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
        let place = block.place();
        // SAFETY: the caller's contract.
        let (at, buffers) = unsafe { Self::placed(port, place.as_ptr(), place.bytes()) }?;
        Some(Self::over(at, buffers, block))
    }

    /// `place`, of `bytes`, written with no sockets of `port`'s and buffers that hold no Hello:
    /// the sockets' place and the buffers after them; `None` where it is too small for them or
    /// aligned short of them.
    ///
    /// # Safety
    /// As [`Self::new`].
    unsafe fn placed(
        port: &'static LookupPort,
        place: NonNull<u8>,
        bytes: usize,
    ) -> Option<(PortPlace, NonNull<LookBuffers>)> {
        let (layout, buffers_at) = place_of(port.layout());
        let aligned = place.as_ptr().align_offset(layout.align()) == 0;
        let holds_buffers = buffers_at
            .checked_add(core::mem::size_of::<LookBuffers>())
            .is_some_and(|end| end <= bytes);
        if layout.size() > bytes || !aligned || !holds_buffers {
            return None;
        }
        // SAFETY: the caller's contract; the sockets lie at the start of the place, aligned for
        // them, as the place is aligned for the whole.
        let at = unsafe { PortPlace::new(port, place, bytes) }?;
        // SAFETY: the buffers lie inside the place at their alignment (`place_of`), past the
        // sockets, and each field is written where it stays.
        let buffers = unsafe {
            let buffers = place.add(buffers_at).cast::<LookBuffers>();
            core::ptr::addr_of_mut!((*buffers.as_ptr()).record).write(FirstHello::new());
            core::ptr::addr_of_mut!((*buffers.as_ptr()).buffer).write_bytes(0, 1);
            buffers
        };
        Some((at, buffers))
    }

    /// A lookup over the sockets' place `at` and the buffers `placed` wrote after them, in
    /// `block` where the tables take their memory on use.
    fn over(
        at: PortPlace,
        buffers: NonNull<LookBuffers>,
        #[cfg(wz_on_use)] block: crate::arena::OwnHandle,
    ) -> Self {
        Self {
            at,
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
        let sockets = AskSockets {
            interface: ask.sockets.interface.as_deref(),
            ttl: ask.sockets.ttl,
            loopback: ask.sockets.loopback,
        };
        let windows = Windows {
            exit_on_first: true,
            again: ask.asks_again,
        };
        self.looking = Scouting::begin(&self.at, &ask.scout, &sockets, asker, windows, now_us);
        self.looking.is_some()
    }

    /// Read what the sockets hold and the clock at `now_us` for the look under way: where the
    /// look stands. A look that found its node or none lets its sockets go.
    pub(crate) fn step(&mut self, now_us: u64) -> LookStep {
        let Some(looking) = self.looking.as_mut() else {
            return LookStep::Idle;
        };
        // SAFETY: `placed` wrote the buffers, which only this lookup reaches.
        let LookBuffers { record, buffer } = unsafe { self.buffers.as_mut() };
        let goes_on = looking.step(&self.at, record, buffer, now_us);
        if record.hello().is_some() {
            self.end();
            return LookStep::Found;
        }
        if !goes_on {
            self.end();
            return LookStep::NoneFound;
        }
        LookStep::Waiting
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
        self.at.close();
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
            .map(|looking| looking.until_ms().saturating_mul(1000))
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

#[cfg(all(test, feature = "std", not(wz_on_use)))]
mod tests;
